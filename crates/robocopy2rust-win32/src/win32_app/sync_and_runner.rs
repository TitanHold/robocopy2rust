use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use chrono::Utc;
use robocopy2rust_core::format::{format_bytes, format_duration};
use robocopy2rust_core::{
    CopyFlags, DirCopyFlags, FileAttrFlags, LogFileMode, RobocopyJob, RunHistoryEntry, ScheduleCadence, ScheduleSpec,
    SparseMode, ValidationSeverity, build_schtasks_command, parse_rcj,
};
use robocopy2rust_report::{ReportFormat, write_report};
use robocopy2rust_runner::{RunResult, RunnerEvent, spawn_job_runner};
use winsafe::{self as w, co, gui, msg, prelude::*};

use super::Win32App;
use crate::win32_dialogs::{pick_folder, pick_open_file, pick_save_file};
use crate::win32_state::{
    ActionFilter, BatchStatus, Win32State, join_tokens, read_rcj_bounded, report_save_dialog_spec, split_tokens,
};

const TAB_CONSOLE_IDX: u32 = 5;

impl Win32App {
    pub(super) fn select_tab_index(&self, idx: u32) {
        // SAFETY: `self.tab.hwnd()` is a live Win32 Tab control handle owned by `Win32App` on the UI thread,
        // and `TCM_SETCURSEL` accepts an integer tab index by value without pointer dereferencing.
        unsafe {
            self.tab.hwnd().SendMessage(msg::TcmSetCurSel { index: idx });
        }
        self.layout_active_tab_page(idx);
    }

    pub(super) fn layout_active_tab_page(&self, active_idx: u32) {
        for (i, pg) in self.tab_pages.iter().enumerate() {
            if i != active_idx as usize {
                let _ = pg.hwnd().ShowWindow(co::SW::HIDE);
            }
        }
        if let Some(pg) = self.tab_pages.get(active_idx as usize)
            && let Ok(tab_rc) = self.tab.hwnd().GetWindowRect()
            && let Ok(mut rc) = self.wnd.hwnd().ScreenToClientRc(tab_rc)
        {
            // SAFETY: `self.tab.hwnd()` is a live Win32 Tab control handle on the UI thread and `&mut rc`
            // points to a stack-allocated `RECT` valid for the synchronous `TCM_ADJUSTRECT` message call.
            unsafe {
                self.tab.hwnd().SendMessage(msg::TcmAdjustRect {
                    display_rect: false,
                    rect: &mut rc,
                });
            }
            let _ = pg.hwnd().SetWindowPos(
                w::HwndPlace::None,
                w::POINT::with(rc.left, rc.top),
                w::SIZE::with((rc.right - rc.left).max(10), (rc.bottom - rc.top).max(10)),
                co::SWP::NOZORDER | co::SWP::SHOWWINDOW,
            );
        }
    }

    pub(super) fn sync_job_to_controls(&self) {
        self.suppress_sync.store(true, Ordering::SeqCst);
        let st = self.lock_state();
        let j = &st.job;

        let _ = self.src_edit.set_text(&j.source);
        let _ = self.dst_edit.set_text(&j.destination);
        let _ = self.files_edit.set_text(&join_tokens(&j.file_specs));

        let _ = self.designer.job_name.set_text(&j.name);
        let _ = self.designer.job_desc.set_text(&j.description);

        // Copy tab
        self.copy_pg.s_non_empty.set_check(j.copy.subdirectories_non_empty);
        self.copy_pg
            .e_incl_empty
            .set_check(j.copy.subdirectories_including_empty);
        self.copy_pg.mir.set_check(j.copy.mirror);
        self.copy_pg.purge.set_check(j.copy.purge);
        self.copy_pg.mov_files.set_check(j.copy.move_files);
        self.copy_pg.move_all.set_check(j.copy.move_files_and_dirs);
        let _ = self
            .copy_pg
            .lev_edit
            .set_text(&j.copy.max_levels.map(|v| v.to_string()).unwrap_or_default());
        let _ = self
            .copy_pg
            .mt_edit
            .set_text(&j.copy.multithreaded.map(|v| v.to_string()).unwrap_or_default());
        self.copy_pg.z_restart.set_check(j.copy.restartable);
        self.copy_pg.b_backup.set_check(j.copy.backup_mode);
        self.copy_pg.zb_both.set_check(j.copy.restartable_or_backup);
        self.copy_pg.j_unbuf.set_check(j.copy.unbuffered_io);
        self.copy_pg.efsraw.set_check(j.copy.efs_raw);
        self.copy_pg.compress.set_check(j.copy.network_compress);
        self.copy_pg.no_offload.set_check(j.copy.no_offload);
        self.copy_pg.no_clone.set_check(j.copy.no_clone);
        let sp_idx = match j.copy.sparse_mode {
            SparseMode::Default => 0,
            SparseMode::Enable => 1,
            SparseMode::Disable => 2,
        };
        self.copy_pg.sparse_combo.items().select(Some(sp_idx));
        self.copy_pg.copy_d.set_check(j.copy.copy_flags.data);
        self.copy_pg.copy_a.set_check(j.copy.copy_flags.attributes);
        self.copy_pg.copy_t.set_check(j.copy.copy_flags.timestamps);
        self.copy_pg.copy_s.set_check(j.copy.copy_flags.security);
        self.copy_pg.copy_o.set_check(j.copy.copy_flags.owner);
        self.copy_pg.copy_u.set_check(j.copy.copy_flags.auditing);
        self.copy_pg.copy_x.set_check(j.copy.copy_flags.skip_alt_data_streams);
        self.copy_pg.no_copy.set_check(j.copy.no_copy);
        self.copy_pg.dcopy_d.set_check(j.copy.dir_copy_flags.data);
        self.copy_pg.dcopy_a.set_check(j.copy.dir_copy_flags.attributes);
        self.copy_pg.dcopy_t.set_check(j.copy.dir_copy_flags.timestamps);
        self.copy_pg
            .dcopy_e
            .set_check(j.copy.dir_copy_flags.extended_attributes);
        self.copy_pg
            .dcopy_x
            .set_check(j.copy.dir_copy_flags.skip_alt_data_streams);
        self.copy_pg.no_dcopy.set_check(j.copy.no_dir_copy);
        self.copy_pg.secfix.set_check(j.copy.sec_fix);
        self.copy_pg.timfix.set_check(j.copy.tim_fix);
        self.copy_pg.create_tree.set_check(j.copy.create_tree_only);
        self.copy_pg.fat_names.set_check(j.copy.fat_names);
        self.copy_pg.no_256.set_check(j.copy.disable_long_paths);
        self.copy_pg.copy_sj.set_check(j.copy.copy_junctions);
        self.copy_pg.copy_sl.set_check(j.copy.copy_symlinks);
        let _ = self.copy_pg.add_attrs.set_text(&j.copy.add_attributes.to_flag_string());
        let _ = self
            .copy_pg
            .rem_attrs
            .set_text(&j.copy.remove_attributes.to_flag_string());

        // Selection tab
        let _ = self.sel_pg.xf_edit.set_text(&join_tokens(&j.selection.exclude_files));
        let _ = self.sel_pg.xd_edit.set_text(&join_tokens(&j.selection.exclude_dirs));
        self.sel_pg.xj.set_check(j.selection.exclude_junctions);
        self.sel_pg.xjd.set_check(j.selection.exclude_dir_junctions);
        self.sel_pg.xjf.set_check(j.selection.exclude_file_symlinks);
        self.sel_pg.xc.set_check(j.selection.exclude_changed);
        self.sel_pg.xn.set_check(j.selection.exclude_newer);
        self.sel_pg.xo.set_check(j.selection.exclude_older);
        self.sel_pg.xx.set_check(j.selection.exclude_extra);
        self.sel_pg.xl.set_check(j.selection.exclude_lonely);
        self.sel_pg.is_same.set_check(j.selection.include_same);
        self.sel_pg.it_tweaked.set_check(j.selection.include_tweaked);
        self.sel_pg.im_modified.set_check(j.selection.include_modified);
        self.sel_pg.fft.set_check(j.selection.fat_file_times);
        self.sel_pg.dst.set_check(j.selection.compensate_dst);
        self.sel_pg.a_arch.set_check(j.selection.archive_only);
        self.sel_pg.m_reset.set_check(j.selection.archive_and_reset);
        let _ = self
            .sel_pg
            .ia_edit
            .set_text(&j.selection.include_attrs.to_flag_string());
        let _ = self
            .sel_pg
            .xa_edit
            .set_text(&j.selection.exclude_attrs.to_flag_string());
        let _ = self
            .sel_pg
            .max_sz
            .set_text(&j.selection.max_size_bytes.map(|v| v.to_string()).unwrap_or_default());
        let _ = self
            .sel_pg
            .min_sz
            .set_text(&j.selection.min_size_bytes.map(|v| v.to_string()).unwrap_or_default());
        let _ = self
            .sel_pg
            .max_age
            .set_text(j.selection.max_age.as_deref().unwrap_or(""));
        let _ = self
            .sel_pg
            .min_age
            .set_text(j.selection.min_age.as_deref().unwrap_or(""));
        let _ = self
            .sel_pg
            .max_lad
            .set_text(j.selection.max_last_access.as_deref().unwrap_or(""));
        let _ = self
            .sel_pg
            .min_lad
            .set_text(j.selection.min_last_access.as_deref().unwrap_or(""));

        // Perf & Retry tab
        let _ = self
            .perf_pg
            .r_edit
            .set_text(&j.retry.retries.map(|v| v.to_string()).unwrap_or_default());
        let _ = self
            .perf_pg
            .w_edit
            .set_text(&j.retry.wait_seconds.map(|v| v.to_string()).unwrap_or_default());
        self.perf_pg.tbd.set_check(j.retry.wait_for_sharenames);
        self.perf_pg.reg.set_check(j.retry.save_defaults_to_registry);
        self.perf_pg.lfsm.set_check(j.retry.low_free_space_mode);
        let _ = self
            .perf_pg
            .lfsm_floor
            .set_text(j.retry.low_free_space_floor.as_deref().unwrap_or(""));
        let _ = self
            .perf_pg
            .io_max_size
            .set_text(j.throttle.io_max_size.as_deref().unwrap_or(""));
        let _ = self
            .perf_pg
            .io_rate
            .set_text(j.throttle.io_rate.as_deref().unwrap_or(""));
        let _ = self
            .perf_pg
            .threshold
            .set_text(j.throttle.threshold.as_deref().unwrap_or(""));
        let _ = self
            .perf_pg
            .ipg_ms
            .set_text(&j.copy.inter_packet_gap_ms.map(|v| v.to_string()).unwrap_or_default());
        let _ = self
            .perf_pg
            .mon_n
            .set_text(&j.copy.monitor_changes.map(|v| v.to_string()).unwrap_or_default());
        let _ = self
            .perf_pg
            .mot_m
            .set_text(&j.copy.monitor_minutes.map(|v| v.to_string()).unwrap_or_default());
        let _ = self
            .perf_pg
            .rh_window
            .set_text(j.copy.run_hours.as_deref().unwrap_or(""));
        self.perf_pg.pf_per_file.set_check(j.copy.per_file_run_hours);

        // Logging & Jobs tab
        self.log_pg.l_list_only.set_check(j.logging.list_only);
        self.log_pg.x_extra.set_check(j.logging.report_extra);
        self.log_pg.v_verbose.set_check(j.logging.verbose);
        self.log_pg.ts_stamps.set_check(j.logging.include_timestamps);
        self.log_pg.fp_full.set_check(j.logging.full_paths);
        self.log_pg.bytes_flag.set_check(j.logging.sizes_in_bytes);
        self.log_pg.unicode_out.set_check(j.logging.unicode_output);
        self.log_pg.ns_nosize.set_check(j.logging.no_sizes);
        self.log_pg.nc_noclass.set_check(j.logging.no_classes);
        self.log_pg.nfl_nofile.set_check(j.logging.no_file_list);
        self.log_pg.ndl_nodir.set_check(j.logging.no_dir_list);
        self.log_pg.np_noprog.set_check(j.logging.no_progress);
        self.log_pg.eta_flag.set_check(j.logging.show_eta);
        self.log_pg.njh_flag.set_check(j.logging.no_job_header);
        self.log_pg.njs_flag.set_check(j.logging.no_job_summary);
        self.log_pg.tee_flag.set_check(j.logging.tee);
        let lm_idx = match j.logging.log_mode {
            LogFileMode::None => 0,
            LogFileMode::Overwrite => 1,
            LogFileMode::Append => 2,
            LogFileMode::UnicodeOverwrite => 3,
            LogFileMode::UnicodeAppend => 4,
        };
        self.log_pg.log_mode.items().select(Some(lm_idx));
        let _ = self
            .log_pg
            .log_path
            .set_text(j.logging.log_path.as_deref().unwrap_or(""));
        let _ = self
            .log_pg
            .job_load
            .set_text(j.job_files.load_job.as_deref().unwrap_or(""));
        let _ = self
            .log_pg
            .job_save
            .set_text(j.job_files.save_job.as_deref().unwrap_or(""));
        self.log_pg.quit_flag.set_check(j.job_files.quit_after_parse);
        self.log_pg.nosd_flag.set_check(j.job_files.no_source_dir);
        self.log_pg.nodd_flag.set_check(j.job_files.no_dest_dir);
        let _ = self.log_pg.extra_args.set_text(&join_tokens(&j.extra_args));

        drop(st);
        self.suppress_sync.store(false, Ordering::SeqCst);
        self.refresh_derived_views();
    }

    pub(super) fn sync_controls_to_job(&self) {
        if self.suppress_sync.load(Ordering::SeqCst) {
            return;
        }

        let parse_opt_u32 = |e: &gui::Edit| -> Option<u32> { e.text().ok().and_then(|s| s.trim().parse().ok()) };
        let parse_opt_u16 = |e: &gui::Edit| -> Option<u16> { e.text().ok().and_then(|s| s.trim().parse().ok()) };
        let parse_opt_u64 = |e: &gui::Edit| -> Option<u64> { e.text().ok().and_then(|s| s.trim().parse().ok()) };
        let parse_opt_str =
            |e: &gui::Edit| -> Option<String> { e.text().ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) };

        {
            let mut st = self.lock_state();
            let j = &mut st.job;
            j.source = self.src_edit.text().unwrap_or_default();
            j.destination = self.dst_edit.text().unwrap_or_default();
            j.file_specs = split_tokens(&self.files_edit.text().unwrap_or_default());
            j.name = self.designer.job_name.text().unwrap_or_default();
            j.description = self.designer.job_desc.text().unwrap_or_default();

            j.copy.subdirectories_non_empty = self.copy_pg.s_non_empty.is_checked();
            j.copy.subdirectories_including_empty = self.copy_pg.e_incl_empty.is_checked();
            j.copy.mirror = self.copy_pg.mir.is_checked();
            j.copy.purge = self.copy_pg.purge.is_checked();
            j.copy.move_files = self.copy_pg.mov_files.is_checked();
            j.copy.move_files_and_dirs = self.copy_pg.move_all.is_checked();
            j.copy.max_levels = parse_opt_u32(&self.copy_pg.lev_edit);
            j.copy.multithreaded = parse_opt_u16(&self.copy_pg.mt_edit);
            j.copy.restartable = self.copy_pg.z_restart.is_checked();
            j.copy.backup_mode = self.copy_pg.b_backup.is_checked();
            j.copy.restartable_or_backup = self.copy_pg.zb_both.is_checked();
            j.copy.unbuffered_io = self.copy_pg.j_unbuf.is_checked();
            j.copy.efs_raw = self.copy_pg.efsraw.is_checked();
            j.copy.network_compress = self.copy_pg.compress.is_checked();
            j.copy.no_offload = self.copy_pg.no_offload.is_checked();
            j.copy.no_clone = self.copy_pg.no_clone.is_checked();
            j.copy.sparse_mode = match self.copy_pg.sparse_combo.items().selected_index() {
                Some(1) => SparseMode::Enable,
                Some(2) => SparseMode::Disable,
                _ => SparseMode::Default,
            };
            j.copy.copy_flags = CopyFlags {
                data: self.copy_pg.copy_d.is_checked(),
                attributes: self.copy_pg.copy_a.is_checked(),
                timestamps: self.copy_pg.copy_t.is_checked(),
                security: self.copy_pg.copy_s.is_checked(),
                owner: self.copy_pg.copy_o.is_checked(),
                auditing: self.copy_pg.copy_u.is_checked(),
                skip_alt_data_streams: self.copy_pg.copy_x.is_checked(),
            };
            j.copy.no_copy = self.copy_pg.no_copy.is_checked();
            j.copy.dir_copy_flags = DirCopyFlags {
                data: self.copy_pg.dcopy_d.is_checked(),
                attributes: self.copy_pg.dcopy_a.is_checked(),
                timestamps: self.copy_pg.dcopy_t.is_checked(),
                extended_attributes: self.copy_pg.dcopy_e.is_checked(),
                skip_alt_data_streams: self.copy_pg.dcopy_x.is_checked(),
            };
            j.copy.no_dir_copy = self.copy_pg.no_dcopy.is_checked();
            j.copy.sec_fix = self.copy_pg.secfix.is_checked();
            j.copy.tim_fix = self.copy_pg.timfix.is_checked();
            j.copy.create_tree_only = self.copy_pg.create_tree.is_checked();
            j.copy.fat_names = self.copy_pg.fat_names.is_checked();
            j.copy.disable_long_paths = self.copy_pg.no_256.is_checked();
            j.copy.copy_junctions = self.copy_pg.copy_sj.is_checked();
            j.copy.copy_symlinks = self.copy_pg.copy_sl.is_checked();
            if let Ok(f) = FileAttrFlags::from_flag_string(&self.copy_pg.add_attrs.text().unwrap_or_default()) {
                j.copy.add_attributes = f;
            }
            if let Ok(f) = FileAttrFlags::from_flag_string(&self.copy_pg.rem_attrs.text().unwrap_or_default()) {
                j.copy.remove_attributes = f;
            }

            j.selection.exclude_files = split_tokens(&self.sel_pg.xf_edit.text().unwrap_or_default());
            j.selection.exclude_dirs = split_tokens(&self.sel_pg.xd_edit.text().unwrap_or_default());
            j.selection.exclude_junctions = self.sel_pg.xj.is_checked();
            j.selection.exclude_dir_junctions = self.sel_pg.xjd.is_checked();
            j.selection.exclude_file_symlinks = self.sel_pg.xjf.is_checked();
            j.selection.exclude_changed = self.sel_pg.xc.is_checked();
            j.selection.exclude_newer = self.sel_pg.xn.is_checked();
            j.selection.exclude_older = self.sel_pg.xo.is_checked();
            j.selection.exclude_extra = self.sel_pg.xx.is_checked();
            j.selection.exclude_lonely = self.sel_pg.xl.is_checked();
            j.selection.include_same = self.sel_pg.is_same.is_checked();
            j.selection.include_tweaked = self.sel_pg.it_tweaked.is_checked();
            j.selection.include_modified = self.sel_pg.im_modified.is_checked();
            j.selection.fat_file_times = self.sel_pg.fft.is_checked();
            j.selection.compensate_dst = self.sel_pg.dst.is_checked();
            j.selection.archive_only = self.sel_pg.a_arch.is_checked();
            j.selection.archive_and_reset = self.sel_pg.m_reset.is_checked();
            if let Ok(f) = FileAttrFlags::from_flag_string(&self.sel_pg.ia_edit.text().unwrap_or_default()) {
                j.selection.include_attrs = f;
            }
            if let Ok(f) = FileAttrFlags::from_flag_string(&self.sel_pg.xa_edit.text().unwrap_or_default()) {
                j.selection.exclude_attrs = f;
            }
            j.selection.max_size_bytes = parse_opt_u64(&self.sel_pg.max_sz);
            j.selection.min_size_bytes = parse_opt_u64(&self.sel_pg.min_sz);
            j.selection.max_age = parse_opt_str(&self.sel_pg.max_age);
            j.selection.min_age = parse_opt_str(&self.sel_pg.min_age);
            j.selection.max_last_access = parse_opt_str(&self.sel_pg.max_lad);
            j.selection.min_last_access = parse_opt_str(&self.sel_pg.min_lad);

            j.retry.retries = parse_opt_u32(&self.perf_pg.r_edit);
            j.retry.wait_seconds = parse_opt_u32(&self.perf_pg.w_edit);
            j.retry.wait_for_sharenames = self.perf_pg.tbd.is_checked();
            j.retry.save_defaults_to_registry = self.perf_pg.reg.is_checked();
            j.retry.low_free_space_mode = self.perf_pg.lfsm.is_checked();
            j.retry.low_free_space_floor = parse_opt_str(&self.perf_pg.lfsm_floor);
            j.throttle.io_max_size = parse_opt_str(&self.perf_pg.io_max_size);
            j.throttle.io_rate = parse_opt_str(&self.perf_pg.io_rate);
            j.throttle.threshold = parse_opt_str(&self.perf_pg.threshold);
            j.copy.inter_packet_gap_ms = parse_opt_u32(&self.perf_pg.ipg_ms);
            j.copy.monitor_changes = parse_opt_u32(&self.perf_pg.mon_n);
            j.copy.monitor_minutes = parse_opt_u32(&self.perf_pg.mot_m);
            j.copy.run_hours = parse_opt_str(&self.perf_pg.rh_window);
            j.copy.per_file_run_hours = self.perf_pg.pf_per_file.is_checked();

            j.logging.list_only = self.log_pg.l_list_only.is_checked();
            j.logging.report_extra = self.log_pg.x_extra.is_checked();
            j.logging.verbose = self.log_pg.v_verbose.is_checked();
            j.logging.include_timestamps = self.log_pg.ts_stamps.is_checked();
            j.logging.full_paths = self.log_pg.fp_full.is_checked();
            j.logging.sizes_in_bytes = self.log_pg.bytes_flag.is_checked();
            j.logging.unicode_output = self.log_pg.unicode_out.is_checked();
            j.logging.no_sizes = self.log_pg.ns_nosize.is_checked();
            j.logging.no_classes = self.log_pg.nc_noclass.is_checked();
            j.logging.no_file_list = self.log_pg.nfl_nofile.is_checked();
            j.logging.no_dir_list = self.log_pg.ndl_nodir.is_checked();
            j.logging.no_progress = self.log_pg.np_noprog.is_checked();
            j.logging.show_eta = self.log_pg.eta_flag.is_checked();
            j.logging.no_job_header = self.log_pg.njh_flag.is_checked();
            j.logging.no_job_summary = self.log_pg.njs_flag.is_checked();
            j.logging.tee = self.log_pg.tee_flag.is_checked();
            j.logging.log_mode = match self.log_pg.log_mode.items().selected_index() {
                Some(1) => LogFileMode::Overwrite,
                Some(2) => LogFileMode::Append,
                Some(3) => LogFileMode::UnicodeOverwrite,
                Some(4) => LogFileMode::UnicodeAppend,
                _ => LogFileMode::None,
            };
            j.logging.log_path = parse_opt_str(&self.log_pg.log_path);
            j.job_files.load_job = parse_opt_str(&self.log_pg.job_load);
            j.job_files.save_job = parse_opt_str(&self.log_pg.job_save);
            j.job_files.quit_after_parse = self.log_pg.quit_flag.is_checked();
            j.job_files.no_source_dir = self.log_pg.nosd_flag.is_checked();
            j.job_files.no_dest_dir = self.log_pg.nodd_flag.is_checked();
            j.extra_args = split_tokens(&self.log_pg.extra_args.text().unwrap_or_default());

            st.refresh_derived();
        }
        self.refresh_derived_views();
    }

    pub(super) fn refresh_derived_views(&self) {
        let st = self.lock_state();
        let _ = self.cmd_edit.set_text(&st.cached_command);
        let _ = self.designer.import_cmd.set_text(&st.cached_command);
        self.update_schtasks_preview(&st.cached_command);

        self.designer.diag_list.set_redraw(false);
        let _ = self.designer.diag_list.items().delete_all();
        if st.findings.is_empty() {
            let _ = self.designer.diag_list.items().add(
                &["OK", "VALID", "No configuration conflicts or hazards detected.", "-"],
                None,
                (),
            );
        } else {
            for f in &st.findings {
                let sev = match f.severity {
                    ValidationSeverity::Error => "ERROR",
                    ValidationSeverity::Warning => "WARN",
                    ValidationSeverity::Info => "INFO",
                };
                let _ = self.designer.diag_list.items().add(
                    &[sev, &f.code, &f.message, f.suggestion.as_deref().unwrap_or("-")],
                    None,
                    (),
                );
            }
        }
        self.designer.diag_list.set_redraw(true);

        self.refresh_status_bar(&st);
    }

    pub(super) fn update_schtasks_preview(&self, cmd_line: &str) {
        let task_name = self.designer.sch_name.text().unwrap_or_default();
        let cadence = match self.designer.sch_cadence.items().selected_index() {
            Some(1) => ScheduleCadence::Weekly,
            Some(2) => ScheduleCadence::Hourly,
            Some(3) => ScheduleCadence::OnStart,
            Some(4) => ScheduleCadence::OnLogon,
            _ => ScheduleCadence::Daily,
        };
        let days_raw = self
            .designer
            .sch_days
            .text()
            .unwrap_or_else(|_| "MON,WED,FRI".to_string());
        let days_trimmed = days_raw.trim().to_string();
        let spec = ScheduleSpec {
            cadence,
            start_time: self.designer.sch_time.text().unwrap_or_else(|_| "02:00".to_string()),
            days: Some(if days_trimmed.is_empty() {
                "MON,WED,FRI".to_string()
            } else {
                days_trimmed
            }),
            run_highest: self.designer.sch_highest.is_checked(),
        };
        let cmd = build_schtasks_command(&task_name, cmd_line, &spec);
        let _ = self.designer.sch_preview.set_text(&cmd);
    }

    pub(super) fn refresh_status_bar(&self, st: &Win32State) {
        let _ = self.status_bar.parts().get(0).set_text(&st.status_message);
        let diag = if st.error_count() > 0 {
            format!("{} Err / {} Warn", st.error_count(), st.warning_count())
        } else if st.warning_count() > 0 {
            format!("{} Warning(s)", st.warning_count())
        } else {
            "Config Valid".to_string()
        };
        let _ = self.status_bar.parts().get(1).set_text(&diag);

        let run_seg = if st.is_running {
            format!("RUNNING ({:.0}%)", st.live_progress_pct)
        } else if let Some(res) = &st.last_result {
            format!("Last: {}", res.exit_info.short_label)
        } else {
            "Idle".to_string()
        };
        let _ = self.status_bar.parts().get(2).set_text(&run_seg);

        let env_seg = if st.env.robocopy_available {
            "Pure Rust - Native Win32 Ready"
        } else {
            "Pure Rust - Win32 (No robocopy)"
        };
        let _ = self.status_bar.parts().get(3).set_text(env_seg);
    }

    pub(super) fn refresh_profile_combo(&self) {
        let st = self.lock_state();
        self.profile_combo.items().delete_all();
        let names: Vec<String> = st.profiles.iter().map(|p| p.name.clone()).collect();
        if !names.is_empty() {
            let _ = self.profile_combo.items().add(&names);
            self.profile_combo.items().select(Some(0));
        }
    }

    pub(super) fn refresh_batch_and_history_lists(&self) {
        let st = self.lock_state();

        self.batch_pg.batch_list.set_redraw(false);
        let _ = self.batch_pg.batch_list.items().delete_all();
        for (i, item) in st.batch_items.iter().enumerate() {
            let idx_str = (i + 1).to_string();
            let status_str = item.status.label();
            let _ = self.batch_pg.batch_list.items().add(
                &[
                    &idx_str,
                    &item.job.name,
                    &item.job.source,
                    &item.job.destination,
                    &status_str,
                    &item.note,
                ],
                None,
                (),
            );
        }
        self.batch_pg.batch_list.set_redraw(true);

        self.batch_pg.hist_list.set_redraw(false);
        let _ = self.batch_pg.hist_list.items().delete_all();
        for h in &st.run_history {
            let mode = if h.dry_run { "Dry-Run" } else { "Live" };
            let files = format!("{}/{}", h.files_copied, h.files_failed);
            let paths = format!("{} -> {}", h.source, h.destination);
            let _ = self.batch_pg.hist_list.items().add(
                &[&h.timestamp, &h.job_name, mode, &h.exit_label, &files, &paths],
                None,
                (),
            );
        }
        self.batch_pg.hist_list.set_redraw(true);
    }

    pub(super) fn refresh_action_list(&self) {
        let st = self.lock_state();
        let filter = ActionFilter::from_index(self.console_pg.filter_combo.items().selected_index());
        self.console_pg.actions_list.set_redraw(false);
        let _ = self.console_pg.actions_list.items().delete_all();
        for rec in &st.live_file_actions {
            if !filter.matches(rec) {
                continue;
            }
            let sz = rec.size_bytes.map(format_bytes).unwrap_or_else(|| "-".to_string());
            let ts = rec.timestamp.as_deref().unwrap_or("-");
            let _ = self
                .console_pg
                .actions_list
                .items()
                .add(&[rec.kind.label(), &sz, ts, &rec.path], None, ());
        }
        self.console_pg.actions_list.set_redraw(true);
    }

    pub(super) fn trigger_dry_run(&self) {
        let dry = {
            let st = self.lock_state();
            if st.is_running {
                return;
            }
            st.job.with_list_only()
        };
        let _ = self.start_execution(dry);
    }

    pub(super) fn trigger_execute(&self) {
        let job = {
            let mut st = self.lock_state();
            if st.is_running {
                return;
            }
            st.refresh_derived();
            if st.error_count() > 0 {
                st.status_message = "Cannot run: fix validation errors first.".to_string();
                self.refresh_status_bar(&st);
                let _ = self.wnd.hwnd().MessageBox(
                    "Please resolve the red configuration errors shown in Designer & Diagnostics before running.",
                    "Validation Error",
                    co::MB::ICONERROR,
                );
                return;
            }
            st.job.clone()
        };

        if job.has_destructive_flags() {
            let flags = job.destructive_switch_names().join(", ");
            let msg_txt = format!(
                "Destructive option(s) active: {flags}\n\nSource: {}\nDestination: {}\n\nClick YES to Execute destructively.\nClick NO to run a safe Dry-Run (/L) preview instead.\nClick CANCEL to abort.",
                job.source, job.destination
            );
            match self.wnd.hwnd().MessageBox(
                &msg_txt,
                "Confirm Destructive Robocopy Execution",
                co::MB::YESNOCANCEL | co::MB::ICONWARNING,
            ) {
                Ok(co::DLGID::YES) => {
                    let _ = self.start_execution(job);
                }
                Ok(co::DLGID::NO) => {
                    let _ = self.start_execution(job.with_list_only());
                }
                _ => {}
            }
            return;
        }
        let _ = self.start_execution(job);
    }

    pub(super) fn start_batch_from(&self, mut idx: usize) {
        loop {
            let next_job = {
                let mut st = self.lock_state();
                if !st.batch_running || idx >= st.batch_items.len() {
                    st.batch_running = false;
                    st.active_batch_idx = None;
                    self.refresh_status_bar(&st);
                    None
                } else {
                    st.active_batch_idx = Some(idx);
                    st.batch_items[idx].status = BatchStatus::Running;
                    st.batch_items[idx].note = "Running...".to_string();
                    let j = if st.batch_dry_run {
                        st.batch_items[idx].job.with_list_only()
                    } else {
                        st.batch_items[idx].job.clone()
                    };
                    Some(j)
                }
            };
            self.refresh_batch_and_history_lists();
            let Some(job) = next_job else {
                return;
            };
            if self.start_execution(job) {
                return;
            }
            let should_continue = {
                let mut st = self.lock_state();
                if idx < st.batch_items.len() {
                    st.batch_items[idx].status = BatchStatus::Failed(16);
                    st.batch_items[idx].note = "Validation error".to_string();
                }
                if st.batch_stop_on_error {
                    st.batch_running = false;
                    st.active_batch_idx = None;
                    st.status_message = format!("Batch stopped at item #{} (validation error).", idx + 1);
                    self.refresh_status_bar(&st);
                    false
                } else {
                    true
                }
            };
            self.refresh_batch_and_history_lists();
            if !should_continue {
                return;
            }
            idx += 1;
        }
    }

    fn start_execution(&self, job: RobocopyJob) -> bool {
        let errs: Vec<_> = robocopy2rust_core::validate_job(&job)
            .into_iter()
            .filter(|f| f.severity == ValidationSeverity::Error)
            .collect();
        if !errs.is_empty() {
            let _ = self
                .wnd
                .hwnd()
                .MessageBox(&errs[0].message, "Validation Error", co::MB::ICONERROR);
            return false;
        }

        self.select_tab_index(TAB_CONSOLE_IDX);
        self.console_pg.progress.set_range(0, 100);
        self.console_pg.progress.set_position(0);
        self.console_pg.actions_list.set_redraw(false);
        let _ = self.console_pg.actions_list.items().delete_all();
        self.console_pg.actions_list.set_redraw(true);
        let _ = self.console_pg.raw_log_edit.set_text("");

        let (rx, cancel) = spawn_job_runner(job.clone(), None);
        {
            let mut st = self.lock_state();
            st.is_running = true;
            st.cancel_token = Some(cancel);
            st.live_progress_pct = 0.0;
            st.live_current_file = None;
            st.live_summary = Default::default();
            st.live_log_lines.clear();
            st.live_file_actions.clear();
            st.live_errors.clear();
            st.last_result = None;
            st.status_message = if job.logging.list_only {
                format!("Running Dry-Run (/L): {} -> {}", job.source, job.destination)
            } else {
                format!("Running Robocopy: {} -> {}", job.source, job.destination)
            };
            self.refresh_status_bar(&st);
        }
        let _ = self
            .console_pg
            .summary_lbl
            .hwnd()
            .SetWindowText("Executing Robocopy... streaming events...");

        let app = self.clone();
        std::thread::spawn(move || {
            let mut last_flush = Instant::now();
            let mut pending_lines: Vec<String> = Vec::new();
            let mut pending_actions = Vec::new();
            let mut latest_pct: Option<f32> = None;
            let mut latest_summary = None;
            let mut finished: Option<RunResult> = None;

            loop {
                match rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(ev) => match ev {
                        RunnerEvent::Started { command_line } => pending_lines.push(format!("> {command_line}")),
                        RunnerEvent::LogLine(line) => pending_lines.push(line),
                        RunnerEvent::FileAction(rec) => {
                            pending_lines.push(rec.raw_line.clone());
                            pending_actions.push(rec);
                        }
                        RunnerEvent::Progress { percent, .. } => latest_pct = Some(percent),
                        RunnerEvent::Error(err) => pending_lines.push(format!("[ERROR] {err}")),
                        RunnerEvent::Summary(sum) => latest_summary = Some(sum),
                        RunnerEvent::Finished(res) => {
                            finished = Some(*res);
                            break;
                        }
                    },
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }

                if last_flush.elapsed() >= Duration::from_millis(45)
                    && (!pending_lines.is_empty()
                        || !pending_actions.is_empty()
                        || latest_pct.is_some()
                        || latest_summary.is_some())
                {
                    let lines_batch = std::mem::take(&mut pending_lines);
                    let actions_batch = std::mem::take(&mut pending_actions);
                    let pct_opt = latest_pct.take();
                    let sum_opt = latest_summary.take();
                    let app2 = app.clone();
                    app.wnd.run_ui_thread(move || {
                        app2.apply_runner_batch(lines_batch, actions_batch, pct_opt, sum_opt);
                        Ok(())
                    });
                    last_flush = Instant::now();
                }
            }

            if !pending_lines.is_empty()
                || !pending_actions.is_empty()
                || latest_pct.is_some()
                || latest_summary.is_some()
                || finished.is_some()
            {
                let app2 = app.clone();
                app.wnd.run_ui_thread(move || {
                    app2.apply_runner_batch(pending_lines, pending_actions, latest_pct, latest_summary);
                    if let Some(res) = finished {
                        app2.finish_runner(res);
                    }
                    Ok(())
                });
            }
        });
        true
    }

    fn apply_runner_batch(
        &self,
        lines: Vec<String>,
        actions: Vec<robocopy2rust_runner::FileActionRecord>,
        pct: Option<f32>,
        summary: Option<robocopy2rust_runner::RunSummary>,
    ) {
        let mut st = self.lock_state();
        for l in lines {
            st.push_log_line(l);
        }
        let filter = ActionFilter::from_index(self.console_pg.filter_combo.items().selected_index());
        if !actions.is_empty() {
            self.console_pg.actions_list.set_redraw(false);
            for rec in actions {
                if filter.matches(&rec) {
                    let sz = rec.size_bytes.map(format_bytes).unwrap_or_else(|| "-".to_string());
                    let ts = rec.timestamp.as_deref().unwrap_or("-");
                    let _ = self
                        .console_pg
                        .actions_list
                        .items()
                        .add(&[rec.kind.label(), &sz, ts, &rec.path], None, ());
                }
                st.live_file_actions.push(rec);
            }
            self.console_pg.actions_list.set_redraw(true);
        }

        if let Some(p) = pct {
            st.live_progress_pct = p;
            #[allow(clippy::cast_possible_truncation)]
            let pos = p.clamp(0.0, 100.0) as u32;
            self.console_pg.progress.set_position(pos);
        }
        if let Some(s) = summary {
            st.live_summary = s;
        }

        // Keep raw Win32 Edit updated with tail of log (UTF-16 CRLF for Edit control)
        let tail_start = st.live_log_lines.len().saturating_sub(600);
        let tail: String = st
            .live_log_lines
            .iter()
            .skip(tail_start)
            .cloned()
            .collect::<Vec<_>>()
            .join("\r\n");
        let _ = self.console_pg.raw_log_edit.set_text(&tail);
        let len = i32::try_from(tail.len()).unwrap_or(i32::MAX);
        self.console_pg.raw_log_edit.set_selection(len, len);

        let sum_txt = format!(
            "Files: {}/{} | Copied: {} | Extras: {} | Failed: {}",
            st.live_summary.files.copied,
            st.live_summary.files.total,
            format_bytes(st.live_summary.bytes.copied),
            st.live_summary.files.extras,
            st.live_summary.files.failed
        );
        let _ = self.console_pg.summary_lbl.hwnd().SetWindowText(&sum_txt);
        self.refresh_status_bar(&st);
    }

    fn finish_runner(&self, res: RunResult) {
        let next_batch = {
            let mut st = self.lock_state();
            st.is_running = false;
            st.cancel_token = None;
            st.live_progress_pct = if res.exit_info.is_success {
                100.0
            } else {
                st.live_progress_pct
            };
            #[allow(clippy::cast_possible_truncation)]
            let pos = st.live_progress_pct.clamp(0.0, 100.0) as u32;
            self.console_pg.progress.set_position(pos);
            st.live_summary = res.summary.clone();
            st.status_message = format!(
                "{} finished: {} ({} files copied, {} failed)",
                if res.dry_run { "Dry-Run (/L)" } else { "Robocopy" },
                res.exit_info.short_label,
                res.summary.files.copied,
                res.summary.files.failed
            );

            let sum_txt = format!(
                "Code {} ({}) | Files {}/{} | {} | {}",
                res.exit_code,
                res.exit_info.short_label,
                res.summary.files.copied,
                res.summary.files.total,
                format_bytes(res.summary.bytes.copied),
                format_duration(res.duration_secs)
            );
            let _ = self.console_pg.summary_lbl.hwnd().SetWindowText(&sum_txt);

            let entry = RunHistoryEntry {
                id: format!("run-{}", Utc::now().timestamp_millis()),
                timestamp: res.ended_at.clone(),
                job_name: res.job_name.clone(),
                source: res.source.clone(),
                destination: res.destination.clone(),
                dry_run: res.dry_run,
                command_line: res.command_line.clone(),
                exit_code: res.exit_code,
                exit_label: res.exit_info.short_label.clone(),
                is_success: res.exit_info.is_success,
                duration_secs: res.duration_secs,
                files_copied: res.summary.files.copied,
                files_failed: res.summary.files.failed,
                bytes_copied: res.summary.bytes.copied,
                summary_text: res.exit_info.summary.clone(),
            };
            if let Ok(updated) = st.store.append_history(entry) {
                st.run_history = updated;
            }

            let was_ok = res.exit_info.is_success;
            let code = res.exit_code;
            let copied = res.summary.files.copied;
            st.last_result = Some(res);

            let mut next_batch_idx = None;
            if st.batch_running
                && let Some(idx) = st.active_batch_idx
            {
                if idx < st.batch_items.len() {
                    st.batch_items[idx].status = if was_ok {
                        BatchStatus::Succeeded(code)
                    } else {
                        BatchStatus::Failed(code)
                    };
                    st.batch_items[idx].note = format!("Code {code} | {copied} files");
                }
                if !was_ok && st.batch_stop_on_error {
                    st.batch_running = false;
                    st.active_batch_idx = None;
                    st.status_message = format!("Batch stopped at item #{} (exit code {code}).", idx + 1);
                } else if idx + 1 < st.batch_items.len() {
                    next_batch_idx = Some(idx + 1);
                } else {
                    st.batch_running = false;
                    st.active_batch_idx = None;
                    st.status_message = "Batch queue completed.".to_string();
                }
            }
            self.refresh_status_bar(&st);
            next_batch_idx
        };

        self.refresh_batch_and_history_lists();
        if let Some(next_idx) = next_batch {
            self.start_batch_from(next_idx);
        }
    }

    pub(super) fn export_report(&self, fmt: ReportFormat) {
        let res_opt = self.lock_state().last_result.clone();
        let Some(res) = res_opt else {
            let _ = self.wnd.hwnd().MessageBox(
                "Run or dry-run a job first before exporting an audit report.",
                "No Run Result",
                co::MB::ICONINFORMATION,
            );
            return;
        };

        let target = if fmt == ReportFormat::All {
            pick_folder(
                self.wnd.hwnd(),
                "Select Folder for HTML + JSON + Markdown Report Bundle",
            )
            .ok()
            .flatten()
            .map(std::path::PathBuf::from)
        } else {
            let (default_name, default_ext, filter_label, filter_pattern) = report_save_dialog_spec(fmt);
            pick_save_file(
                self.wnd.hwnd(),
                "Save Robocopy2Rust Audit Report",
                default_name,
                default_ext,
                &[(filter_label, filter_pattern), ("All Files (*.*)", "*.*")],
            )
            .ok()
            .flatten()
        };

        if let Some(path) = target {
            match write_report(&res, fmt, &path) {
                Ok(files) => {
                    let mut st = self.lock_state();
                    st.status_message = format!(
                        "Saved report: {}",
                        files
                            .iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                    self.refresh_status_bar(&st);
                }
                Err(e) => {
                    let _ = self
                        .wnd
                        .hwnd()
                        .MessageBox(&e.to_string(), "Report Error", co::MB::ICONERROR);
                }
            }
        }
    }

    pub(super) fn save_current_profile(&self) {
        let mut st = self.lock_state();
        let mut name = st.job.name.trim().to_string();
        if name.is_empty() {
            name = format!("Profile_{}", Utc::now().format("%Y%m%d_%H%M%S"));
            st.job.name = name.clone();
        }
        let desc = st.job.description.clone();
        let job_clone = st.job.clone();
        match st.store.upsert_profile(&name, &desc, job_clone) {
            Ok(updated) => {
                st.profiles = updated;
                st.status_message = format!("Saved profile '{name}'.");
                self.refresh_status_bar(&st);
            }
            Err(e) => {
                let _ = self
                    .wnd
                    .hwnd()
                    .MessageBox(&e.to_string(), "Profile Error", co::MB::ICONERROR);
            }
        }
        drop(st);
        self.refresh_profile_combo();
    }

    pub(super) fn import_rcj_dialog(&self) {
        if let Ok(Some(path)) = pick_open_file(
            self.wnd.hwnd(),
            "Import Microsoft Robocopy Job (.rcj)",
            &[("Robocopy Job (*.rcj)", "*.rcj"), ("All Files", "*.*")],
        ) {
            match read_rcj_bounded(&path).and_then(|b| parse_rcj(&b)) {
                Ok((job, warnings)) => {
                    {
                        let mut st = self.lock_state();
                        st.job = job;
                        st.refresh_derived();
                        st.status_message = if warnings.is_empty() {
                            format!("Imported .rcj: {}", path.display())
                        } else {
                            format!("Imported .rcj with {} warning(s).", warnings.len())
                        };
                    }
                    self.sync_job_to_controls();
                }
                Err(e) => {
                    let _ = self
                        .wnd
                        .hwnd()
                        .MessageBox(&e.to_string(), "Import Error", co::MB::ICONERROR);
                }
            }
        }
    }

    pub(super) fn export_text_artifact(
        &self,
        title: &str,
        default_name: &str,
        ext: &str,
        filter: (&str, &str),
        content: String,
    ) {
        if let Ok(Some(path)) = pick_save_file(self.wnd.hwnd(), title, default_name, ext, &[filter]) {
            match std::fs::write(&path, content) {
                Ok(_) => {
                    let mut st = self.lock_state();
                    st.status_message = format!("Exported {}", path.display());
                    self.refresh_status_bar(&st);
                }
                Err(e) => {
                    let _ = self
                        .wnd
                        .hwnd()
                        .MessageBox(&e.to_string(), "Export Error", co::MB::ICONERROR);
                }
            }
        }
    }
}
