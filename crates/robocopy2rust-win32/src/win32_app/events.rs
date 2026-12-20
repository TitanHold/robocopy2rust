use std::sync::atomic::Ordering;

use robocopy2rust_core::{
    CopyFlags, RobocopyJob, build_batch_script, build_powershell_script, decode_exit_code, parse_command_line,
    serialize_rcj,
};
use robocopy2rust_report::ReportFormat;
use winsafe::{co, gui, prelude::*};

use super::{
    IDM_ABOUT, IDM_COPY_CMD, IDM_DRY_RUN, IDM_EXIT, IDM_EXPORT_BAT, IDM_EXPORT_PS1, IDM_EXPORT_RCJ, IDM_IMPORT_RCJ,
    IDM_QUEUE_ADD, IDM_REPORT_ALL, IDM_REPORT_HTML, IDM_REPORT_JSON, IDM_REPORT_MD, IDM_RESET_JOB, IDM_RUN_JOB,
    IDM_SAVE_PROFILE, IDM_STOP_JOB, IDM_SWAP_PATHS, Win32App,
};
use crate::win32_dialogs::{copy_to_clipboard, pick_folder, pick_save_file};
use crate::win32_state::BatchStatus;

impl Win32App {
    pub(super) fn register_events(&self) {
        // Populate initial combos, edits & lists on WM_CREATE
        let self2 = self.clone();
        self.wnd.on().wm_create(move |_| {
            {
                let st = self2.state.lock().unwrap();
                let preset_names: Vec<String> = st.presets.iter().map(|p| p.name.clone()).collect();
                let _ = self2.preset_combo.items().add(&preset_names);
                self2.preset_combo.items().select(Some(0));
            }
            self2.suppress_sync.store(true, Ordering::SeqCst);
            let _ = self2.designer.sch_name.set_text("Robocopy2Rust_DailySync");
            let _ = self2.designer.sch_time.set_text("02:00");
            let _ = self2.designer.sch_days.set_text("MON,WED,FRI");
            self2.designer.sch_highest.set_check(true);
            let _ = self2.batch_pg.code_edit.set_text("1");
            self2.batch_pg.chk_stop_err.set_check(true);
            self2.suppress_sync.store(false, Ordering::SeqCst);

            self2.refresh_profile_combo();
            self2.sync_job_to_controls();
            self2.refresh_batch_and_history_lists();
            self2.layout_active_tab_page(0);
            Ok(0)
        });

        // Keep active TabPage cleanly sized on window resize and tab click
        let self2 = self.clone();
        self.wnd.on().wm_size(move |_| {
            let idx = self2.tab.items().selected().map(|i| i.index()).unwrap_or(0);
            self2.layout_active_tab_page(idx);
            Ok(())
        });

        let self2 = self.clone();
        self.tab.on().tcn_sel_change(move || {
            let idx = self2.tab.items().selected().map(|i| i.index()).unwrap_or(0);
            self2.layout_active_tab_page(idx);
            Ok(())
        });

        // Wire live edits & checkboxes -> sync_controls_to_job
        let wire_edit = |ed: &gui::Edit| {
            let app = self.clone();
            ed.on().en_change(move || {
                app.sync_controls_to_job();
                Ok(())
            });
        };
        let wire_chk = |cb: &gui::CheckBox| {
            let app = self.clone();
            cb.on().bn_clicked(move || {
                app.sync_controls_to_job();
                Ok(())
            });
        };
        let wire_cmb = |cm: &gui::ComboBox| {
            let app = self.clone();
            cm.on().cbn_sel_change(move || {
                app.sync_controls_to_job();
                Ok(())
            });
        };

        wire_edit(&self.src_edit);
        wire_edit(&self.dst_edit);
        wire_edit(&self.files_edit);
        wire_edit(&self.designer.job_name);
        wire_edit(&self.designer.job_desc);

        // Scheduler preview live edits
        for ed in [
            &self.designer.sch_name,
            &self.designer.sch_time,
            &self.designer.sch_days,
        ] {
            let app = self.clone();
            ed.on().en_change(move || {
                let cmd = app.state.lock().unwrap().cached_command.clone();
                app.update_schtasks_preview(&cmd);
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.designer.sch_cadence.on().cbn_sel_change(move || {
                let cmd = app.state.lock().unwrap().cached_command.clone();
                app.update_schtasks_preview(&cmd);
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.designer.sch_highest.on().bn_clicked(move || {
                let cmd = app.state.lock().unwrap().cached_command.clone();
                app.update_schtasks_preview(&cmd);
                Ok(())
            });
        }

        for ed in [
            &self.copy_pg.lev_edit,
            &self.copy_pg.mt_edit,
            &self.copy_pg.add_attrs,
            &self.copy_pg.rem_attrs,
            &self.sel_pg.xf_edit,
            &self.sel_pg.xd_edit,
            &self.sel_pg.ia_edit,
            &self.sel_pg.xa_edit,
            &self.sel_pg.max_sz,
            &self.sel_pg.min_sz,
            &self.sel_pg.max_age,
            &self.sel_pg.min_age,
            &self.sel_pg.max_lad,
            &self.sel_pg.min_lad,
            &self.perf_pg.r_edit,
            &self.perf_pg.w_edit,
            &self.perf_pg.lfsm_floor,
            &self.perf_pg.io_max_size,
            &self.perf_pg.io_rate,
            &self.perf_pg.threshold,
            &self.perf_pg.ipg_ms,
            &self.perf_pg.mon_n,
            &self.perf_pg.mot_m,
            &self.perf_pg.rh_window,
            &self.log_pg.log_path,
            &self.log_pg.job_load,
            &self.log_pg.job_save,
            &self.log_pg.extra_args,
        ] {
            wire_edit(ed);
        }

        for cb in [
            &self.copy_pg.purge,
            &self.copy_pg.z_restart,
            &self.copy_pg.b_backup,
            &self.copy_pg.zb_both,
            &self.copy_pg.j_unbuf,
            &self.copy_pg.efsraw,
            &self.copy_pg.compress,
            &self.copy_pg.no_offload,
            &self.copy_pg.no_clone,
            &self.copy_pg.copy_d,
            &self.copy_pg.copy_a,
            &self.copy_pg.copy_t,
            &self.copy_pg.copy_s,
            &self.copy_pg.copy_o,
            &self.copy_pg.copy_u,
            &self.copy_pg.copy_x,
            &self.copy_pg.no_copy,
            &self.copy_pg.dcopy_d,
            &self.copy_pg.dcopy_a,
            &self.copy_pg.dcopy_t,
            &self.copy_pg.dcopy_e,
            &self.copy_pg.dcopy_x,
            &self.copy_pg.no_dcopy,
            &self.copy_pg.secfix,
            &self.copy_pg.timfix,
            &self.copy_pg.create_tree,
            &self.copy_pg.fat_names,
            &self.copy_pg.no_256,
            &self.copy_pg.copy_sj,
            &self.copy_pg.copy_sl,
            &self.sel_pg.xj,
            &self.sel_pg.xjd,
            &self.sel_pg.xjf,
            &self.sel_pg.xc,
            &self.sel_pg.xn,
            &self.sel_pg.xo,
            &self.sel_pg.xx,
            &self.sel_pg.xl,
            &self.sel_pg.is_same,
            &self.sel_pg.it_tweaked,
            &self.sel_pg.im_modified,
            &self.sel_pg.fft,
            &self.sel_pg.dst,
            &self.perf_pg.tbd,
            &self.perf_pg.reg,
            &self.perf_pg.lfsm,
            &self.perf_pg.pf_per_file,
            &self.log_pg.l_list_only,
            &self.log_pg.x_extra,
            &self.log_pg.v_verbose,
            &self.log_pg.ts_stamps,
            &self.log_pg.fp_full,
            &self.log_pg.bytes_flag,
            &self.log_pg.unicode_out,
            &self.log_pg.ns_nosize,
            &self.log_pg.nc_noclass,
            &self.log_pg.nfl_nofile,
            &self.log_pg.ndl_nodir,
            &self.log_pg.np_noprog,
            &self.log_pg.eta_flag,
            &self.log_pg.njh_flag,
            &self.log_pg.njs_flag,
            &self.log_pg.tee_flag,
            &self.log_pg.quit_flag,
            &self.log_pg.nosd_flag,
            &self.log_pg.nodd_flag,
        ] {
            wire_chk(cb);
        }
        {
            let app = self.clone();
            self.copy_pg.s_non_empty.on().bn_clicked(move || {
                if app.copy_pg.s_non_empty.is_checked() {
                    app.copy_pg.e_incl_empty.set_check(false);
                    app.copy_pg.mir.set_check(false);
                }
                app.sync_controls_to_job();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.copy_pg.e_incl_empty.on().bn_clicked(move || {
                if app.copy_pg.e_incl_empty.is_checked() {
                    app.copy_pg.s_non_empty.set_check(false);
                } else {
                    app.copy_pg.mir.set_check(false);
                }
                app.sync_controls_to_job();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.copy_pg.mir.on().bn_clicked(move || {
                if app.copy_pg.mir.is_checked() {
                    app.copy_pg.e_incl_empty.set_check(true);
                    app.copy_pg.purge.set_check(true);
                    app.copy_pg.s_non_empty.set_check(false);
                }
                app.sync_controls_to_job();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.copy_pg.mov_files.on().bn_clicked(move || {
                if app.copy_pg.mov_files.is_checked() {
                    app.copy_pg.move_all.set_check(false);
                }
                app.sync_controls_to_job();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.copy_pg.move_all.on().bn_clicked(move || {
                if app.copy_pg.move_all.is_checked() {
                    app.copy_pg.mov_files.set_check(false);
                }
                app.sync_controls_to_job();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.sel_pg.a_arch.on().bn_clicked(move || {
                if app.sel_pg.a_arch.is_checked() {
                    app.sel_pg.m_reset.set_check(false);
                }
                app.sync_controls_to_job();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.sel_pg.m_reset.on().bn_clicked(move || {
                if app.sel_pg.m_reset.is_checked() {
                    app.sel_pg.a_arch.set_check(false);
                }
                app.sync_controls_to_job();
                Ok(())
            });
        }
        wire_cmb(&self.copy_pg.sparse_combo);
        wire_cmb(&self.log_pg.log_mode);

        // Quick /COPY buttons
        {
            let app = self.clone();
            self.copy_pg.btn_copy_dat.on().bn_clicked(move || {
                {
                    let mut st = app.state.lock().unwrap();
                    st.job.copy.copy_flags = CopyFlags::default();
                    st.job.copy.no_copy = false;
                    st.refresh_derived();
                }
                app.sync_job_to_controls();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.copy_pg.btn_copy_sec.on().bn_clicked(move || {
                {
                    let mut st = app.state.lock().unwrap();
                    st.job.copy.copy_flags = CopyFlags::sec();
                    st.job.copy.no_copy = false;
                    st.refresh_derived();
                }
                app.sync_job_to_controls();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.copy_pg.btn_copy_all.on().bn_clicked(move || {
                {
                    let mut st = app.state.lock().unwrap();
                    st.job.copy.copy_flags = CopyFlags::copy_all();
                    st.job.copy.no_copy = false;
                    st.refresh_derived();
                }
                app.sync_job_to_controls();
                Ok(())
            });
        }

        // Toolbar buttons
        {
            let app = self.clone();
            self.btn_src_browse.on().bn_clicked(move || {
                if let Ok(Some(path)) = pick_folder(app.wnd.hwnd(), "Select Robocopy Source Directory") {
                    let _ = app.src_edit.set_text(&path);
                    app.sync_controls_to_job();
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_dst_browse.on().bn_clicked(move || {
                if let Ok(Some(path)) = pick_folder(app.wnd.hwnd(), "Select Robocopy Destination Directory") {
                    let _ = app.dst_edit.set_text(&path);
                    app.sync_controls_to_job();
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_swap.on().bn_clicked(move || {
                {
                    let mut st = app.state.lock().unwrap();
                    let j = &mut st.job;
                    std::mem::swap(&mut j.source, &mut j.destination);
                    st.refresh_derived();
                }
                app.sync_job_to_controls();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_apply_preset.on().bn_clicked(move || {
                if let Some(idx) = app.preset_combo.items().selected_index() {
                    let mut st = app.state.lock().unwrap();
                    if let Some(p) = st.presets.get(idx as usize).cloned() {
                        st.apply_preset_preserving_paths(p.job);
                        st.status_message = format!("Applied preset '{}'.", p.name);
                    }
                    drop(st);
                    app.sync_job_to_controls();
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_load_prof.on().bn_clicked(move || {
                if let Some(idx) = app.profile_combo.items().selected_index() {
                    let mut st = app.state.lock().unwrap();
                    if let Some(p) = st.profiles.get(idx as usize).cloned() {
                        st.job = p.job;
                        st.refresh_derived();
                        st.status_message = format!("Loaded profile '{}'.", p.name);
                    }
                    drop(st);
                    app.sync_job_to_controls();
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_save_prof.on().bn_clicked(move || {
                app.save_current_profile();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_del_prof.on().bn_clicked(move || {
                if let Some(idx) = app.profile_combo.items().selected_index() {
                    let mut st = app.state.lock().unwrap();
                    if let Some(p) = st.profiles.get(idx as usize).cloned()
                        && let Ok((_, updated)) = st.store.delete_profile(&p.id)
                    {
                        st.profiles = updated;
                        st.status_message = format!("Deleted profile '{}'.", p.name);
                        app.refresh_status_bar(&st);
                    }
                    drop(st);
                    app.refresh_profile_combo();
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_dry_run.on().bn_clicked(move || {
                app.trigger_dry_run();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_run_job.on().bn_clicked(move || {
                app.trigger_execute();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_queue_add.on().bn_clicked(move || {
                {
                    let mut st = app.state.lock().unwrap();
                    st.add_current_to_batch();
                    app.refresh_status_bar(&st);
                }
                app.refresh_batch_and_history_lists();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_stop_job.on().bn_clicked(move || {
                let mut st = app.state.lock().unwrap();
                if let Some(tok) = &st.cancel_token {
                    tok.cancel();
                    st.batch_running = false;
                    st.active_batch_idx = None;
                    st.status_message = "Cancellation requested...".to_string();
                    app.refresh_status_bar(&st);
                }
                Ok(())
            });
        }

        // Designer parse & schtasks copy
        {
            let app = self.clone();
            self.designer.btn_parse_cmd.on().bn_clicked(move || {
                let raw = app.designer.import_cmd.text().unwrap_or_default();
                let parsed = parse_command_line(&raw);
                {
                    let mut st = app.state.lock().unwrap();
                    st.job = parsed.job;
                    st.refresh_derived();
                    st.status_message = if parsed.warnings.is_empty() {
                        "Parsed Robocopy command line into GUI.".to_string()
                    } else {
                        format!("Parsed with {} notice(s).", parsed.warnings.len())
                    };
                }
                app.sync_job_to_controls();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.designer.btn_copy_sch.on().bn_clicked(move || {
                let cmd = app.designer.sch_preview.text().unwrap_or_default();
                if copy_to_clipboard(&cmd) {
                    let mut st = app.state.lock().unwrap();
                    st.status_message = "Copied schtasks command to clipboard.".to_string();
                    app.refresh_status_bar(&st);
                }
                Ok(())
            });
        }

        // Logging log file browse
        {
            let app = self.clone();
            self.log_pg.btn_log_browse.on().bn_clicked(move || {
                if let Ok(Some(path)) = pick_save_file(
                    app.wnd.hwnd(),
                    "Select Robocopy Log Output Path",
                    "robocopy.log",
                    "log",
                    &[("Log File (*.log)", "*.log"), ("All Files", "*.*")],
                ) {
                    let _ = app.log_pg.log_path.set_text(&path.display().to_string());
                    if app.log_pg.log_mode.items().selected_index() == Some(0) {
                        app.log_pg.log_mode.items().select(Some(1));
                    }
                    app.sync_controls_to_job();
                }
                Ok(())
            });
        }

        // Live console filter & exports
        {
            let app = self.clone();
            self.console_pg.filter_combo.on().cbn_sel_change(move || {
                app.refresh_action_list();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.console_pg.btn_copy_log.on().bn_clicked(move || {
                let txt = {
                    let st = app.state.lock().unwrap();
                    st.live_log_lines.iter().cloned().collect::<Vec<_>>().join("\n")
                };
                if copy_to_clipboard(&txt) {
                    let mut st = app.state.lock().unwrap();
                    st.status_message = "Copied console log to clipboard.".to_string();
                    app.refresh_status_bar(&st);
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.console_pg.btn_export_html.on().bn_clicked(move || {
                app.export_report(ReportFormat::Html);
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.console_pg.btn_export_all.on().bn_clicked(move || {
                app.export_report(ReportFormat::All);
                Ok(())
            });
        }

        // Batch Queue & History controls
        {
            let app = self.clone();
            self.batch_pg.btn_add.on().bn_clicked(move || {
                {
                    let mut st = app.state.lock().unwrap();
                    st.add_current_to_batch();
                    app.refresh_status_bar(&st);
                }
                app.refresh_batch_and_history_lists();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.chk_stop_err.on().bn_clicked(move || {
                let checked = app.batch_pg.chk_stop_err.is_checked();
                app.state.lock().unwrap().batch_stop_on_error = checked;
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_clear_queue.on().bn_clicked(move || {
                {
                    let mut st = app.state.lock().unwrap();
                    if !st.is_running {
                        st.batch_items.clear();
                    }
                }
                app.refresh_batch_and_history_lists();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_move_up.on().bn_clicked(move || {
                if let Some(sel) = app.batch_pg.batch_list.items().iter_selected().next() {
                    let idx = sel.index() as usize;
                    let mut st = app.state.lock().unwrap();
                    if !st.is_running && idx > 0 && idx < st.batch_items.len() {
                        st.batch_items.swap(idx, idx - 1);
                        st.status_message = format!("Moved queued job #{} up.", idx + 1);
                        app.refresh_status_bar(&st);
                    }
                }
                app.refresh_batch_and_history_lists();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_move_down.on().bn_clicked(move || {
                if let Some(sel) = app.batch_pg.batch_list.items().iter_selected().next() {
                    let idx = sel.index() as usize;
                    let mut st = app.state.lock().unwrap();
                    if !st.is_running && idx + 1 < st.batch_items.len() {
                        st.batch_items.swap(idx, idx + 1);
                        st.status_message = format!("Moved queued job #{} down.", idx + 1);
                        app.refresh_status_bar(&st);
                    }
                }
                app.refresh_batch_and_history_lists();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_duplicate.on().bn_clicked(move || {
                if let Some(sel) = app.batch_pg.batch_list.items().iter_selected().next() {
                    let idx = sel.index() as usize;
                    let mut st = app.state.lock().unwrap();
                    if !st.is_running && idx < st.batch_items.len() {
                        let mut dup = st.batch_items[idx].clone();
                        dup.status = BatchStatus::Pending;
                        dup.note = "Duplicated".to_string();
                        st.batch_items.insert(idx + 1, dup);
                        st.status_message = format!("Duplicated queued job #{}.", idx + 1);
                        app.refresh_status_bar(&st);
                    }
                }
                app.refresh_batch_and_history_lists();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_load_designer.on().bn_clicked(move || {
                if let Some(sel) = app.batch_pg.batch_list.items().iter_selected().next() {
                    let idx = sel.index() as usize;
                    let loaded = {
                        let mut st = app.state.lock().unwrap();
                        if let Some(item) = st.batch_items.get(idx).cloned() {
                            st.job = item.job;
                            st.refresh_derived();
                            st.status_message = format!("Loaded queued job #{} into Designer.", idx + 1);
                            true
                        } else {
                            false
                        }
                    };
                    if loaded {
                        app.sync_job_to_controls();
                        app.select_tab_index(0);
                    }
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_remove.on().bn_clicked(move || {
                if let Some(sel) = app.batch_pg.batch_list.items().iter_selected().next() {
                    let idx = sel.index() as usize;
                    let mut st = app.state.lock().unwrap();
                    if !st.is_running && idx < st.batch_items.len() {
                        st.batch_items.remove(idx);
                    }
                }
                app.refresh_batch_and_history_lists();
                Ok(())
            });
        }
        for (button, dry_mode) in [
            (&self.batch_pg.btn_dry_queue, true),
            (&self.batch_pg.btn_run_queue, false),
        ] {
            let app = self.clone();
            button.on().bn_clicked(move || {
                let destructive_flags = {
                    let st = app.state.lock().unwrap();
                    if st.is_running || st.batch_items.is_empty() {
                        return Ok(());
                    }
                    if !dry_mode {
                        st.batch_items
                            .iter()
                            .flat_map(|item| item.job.destructive_switch_names())
                            .collect::<Vec<_>>()
                    } else {
                        Vec::new()
                    }
                };
                let effective_dry = if !destructive_flags.is_empty() {
                    let mut uniq: Vec<&str> = destructive_flags.to_vec();
                    uniq.sort_unstable();
                    uniq.dedup();
                    let prompt = format!(
                        "WARNING: Queued job(s) contain destructive flag(s) ({}).\n\n\
                         Yes: Execute live batch queue\n\
                         No: Run entire queue safely as Dry-Run (/L)\n\
                         Cancel: Abort",
                        uniq.join(", ")
                    );
                    match app.wnd.hwnd().MessageBox(
                        &prompt,
                        "Confirm Destructive Batch Execution",
                        co::MB::YESNOCANCEL | co::MB::ICONWARNING,
                    ) {
                        Ok(co::DLGID::YES) => false,
                        Ok(co::DLGID::NO) => true,
                        _ => return Ok(()),
                    }
                } else {
                    dry_mode
                };
                {
                    let mut st = app.state.lock().unwrap();
                    if st.is_running || st.batch_items.is_empty() {
                        return Ok(());
                    }
                    for item in &mut st.batch_items {
                        item.status = BatchStatus::Pending;
                        item.note = "Pending".to_string();
                    }
                    st.batch_running = true;
                    st.batch_dry_run = effective_dry;
                    st.active_batch_idx = Some(0);
                }
                app.start_batch_from(0);
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_reload_hist.on().bn_clicked(move || {
                if let Some(sel) = app.batch_pg.hist_list.items().iter_selected().next() {
                    let idx = sel.index() as usize;
                    let mut st = app.state.lock().unwrap();
                    if let Some(entry) = st.run_history.get(idx).cloned() {
                        st.job = parse_command_line(&entry.command_line).job;
                        st.refresh_derived();
                        st.status_message = format!("Reloaded command from '{}'.", entry.job_name);
                    }
                    drop(st);
                    app.sync_job_to_controls();
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_clear_hist.on().bn_clicked(move || {
                {
                    let mut st = app.state.lock().unwrap();
                    let _ = st.store.clear_history();
                    st.run_history.clear();
                }
                app.refresh_batch_and_history_lists();
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.batch_pg.btn_decode.on().bn_clicked(move || {
                let code: i32 = app
                    .batch_pg
                    .code_edit
                    .text()
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0);
                let info = decode_exit_code(code);
                let _ = app
                    .batch_pg
                    .decode_lbl
                    .hwnd()
                    .SetWindowText(&format!("{} | {}", info.short_label, info.summary));
                Ok(())
            });
        }

        // Bottom Command Bar
        {
            let app = self.clone();
            self.btn_copy_cmd.on().bn_clicked(move || {
                let cmd = app.state.lock().unwrap().cached_command.clone();
                if copy_to_clipboard(&cmd) {
                    let mut st = app.state.lock().unwrap();
                    st.status_message = "Copied Robocopy command line to clipboard.".to_string();
                    app.refresh_status_bar(&st);
                }
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_exp_rcj.on().bn_clicked(move || {
                let content = serialize_rcj(&app.state.lock().unwrap().job);
                app.export_text_artifact(
                    "Export .rcj Job File",
                    "robocopy_job.rcj",
                    "rcj",
                    ("Robocopy Job (*.rcj)", "*.rcj"),
                    content,
                );
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_exp_bat.on().bn_clicked(move || {
                let content = build_batch_script(&app.state.lock().unwrap().job);
                app.export_text_artifact(
                    "Export .bat Script",
                    "robocopy_job.bat",
                    "bat",
                    ("Batch Script (*.bat)", "*.bat"),
                    content,
                );
                Ok(())
            });
        }
        {
            let app = self.clone();
            self.btn_exp_ps1.on().bn_clicked(move || {
                let content = build_powershell_script(&app.state.lock().unwrap().job);
                app.export_text_artifact(
                    "Export PowerShell Script",
                    "robocopy_job.ps1",
                    "ps1",
                    ("PowerShell Script (*.ps1)", "*.ps1"),
                    content,
                );
                Ok(())
            });
        }

        // Native Menu Bar Commands
        let wire_menu = |id: u16, handler: Box<dyn Fn(&Win32App)>| {
            let app = self.clone();
            self.wnd.on().wm_command_acc_menu(id, move || {
                handler(&app);
                Ok(())
            });
        };
        wire_menu(IDM_IMPORT_RCJ, Box::new(|a| a.import_rcj_dialog()));
        wire_menu(
            IDM_EXPORT_RCJ,
            Box::new(|a| {
                let content = serialize_rcj(&a.state.lock().unwrap().job);
                a.export_text_artifact(
                    "Export .rcj Job File",
                    "robocopy_job.rcj",
                    "rcj",
                    ("Robocopy Job (*.rcj)", "*.rcj"),
                    content,
                );
            }),
        );
        wire_menu(
            IDM_EXPORT_BAT,
            Box::new(|a| {
                let content = build_batch_script(&a.state.lock().unwrap().job);
                a.export_text_artifact(
                    "Export .bat Script",
                    "robocopy_job.bat",
                    "bat",
                    ("Batch Script (*.bat)", "*.bat"),
                    content,
                );
            }),
        );
        wire_menu(
            IDM_EXPORT_PS1,
            Box::new(|a| {
                let content = build_powershell_script(&a.state.lock().unwrap().job);
                a.export_text_artifact(
                    "Export PowerShell Script",
                    "robocopy_job.ps1",
                    "ps1",
                    ("PowerShell Script (*.ps1)", "*.ps1"),
                    content,
                );
            }),
        );
        wire_menu(IDM_REPORT_HTML, Box::new(|a| a.export_report(ReportFormat::Html)));
        wire_menu(IDM_REPORT_JSON, Box::new(|a| a.export_report(ReportFormat::Json)));
        wire_menu(IDM_REPORT_MD, Box::new(|a| a.export_report(ReportFormat::Markdown)));
        wire_menu(IDM_REPORT_ALL, Box::new(|a| a.export_report(ReportFormat::All)));
        wire_menu(
            IDM_EXIT,
            Box::new(|a| {
                let _ = a.wnd.hwnd().DestroyWindow();
            }),
        );
        wire_menu(
            IDM_RESET_JOB,
            Box::new(|a| {
                {
                    let mut st = a.state.lock().unwrap();
                    st.job = RobocopyJob::default();
                    st.refresh_derived();
                    st.status_message = "Reset to default Robocopy job.".to_string();
                }
                a.sync_job_to_controls();
            }),
        );
        wire_menu(
            IDM_SWAP_PATHS,
            Box::new(|a| {
                {
                    let mut st = a.state.lock().unwrap();
                    let j = &mut st.job;
                    std::mem::swap(&mut j.source, &mut j.destination);
                    st.refresh_derived();
                }
                a.sync_job_to_controls();
            }),
        );
        wire_menu(
            IDM_COPY_CMD,
            Box::new(|a| {
                let cmd = a.state.lock().unwrap().cached_command.clone();
                if copy_to_clipboard(&cmd) {
                    let mut st = a.state.lock().unwrap();
                    st.status_message = "Copied Robocopy command line to clipboard.".to_string();
                    a.refresh_status_bar(&st);
                }
            }),
        );
        wire_menu(IDM_SAVE_PROFILE, Box::new(|a| a.save_current_profile()));
        wire_menu(
            IDM_QUEUE_ADD,
            Box::new(|a| {
                {
                    let mut st = a.state.lock().unwrap();
                    st.add_current_to_batch();
                    a.refresh_status_bar(&st);
                }
                a.refresh_batch_and_history_lists();
            }),
        );
        wire_menu(IDM_DRY_RUN, Box::new(|a| a.trigger_dry_run()));
        wire_menu(IDM_RUN_JOB, Box::new(|a| a.trigger_execute()));
        wire_menu(
            IDM_STOP_JOB,
            Box::new(|a| {
                let mut st = a.state.lock().unwrap();
                if let Some(tok) = &st.cancel_token {
                    tok.cancel();
                    st.batch_running = false;
                    st.active_batch_idx = None;
                    st.status_message = "Cancellation requested...".to_string();
                    a.refresh_status_bar(&st);
                }
            }),
        );
        wire_menu(
            IDM_ABOUT,
            Box::new(|a| {
                let _ = a.wnd.hwnd().MessageBox(
                    concat!(
                        "Robocopy2Rust Management Console v",
                        env!("CARGO_PKG_VERSION"),
                        "\nNative Win32 Edition (WinSafe, zero GPU dependencies)\nPart of the GUAP Ecosystem (guap.ca)\nLicensed under Apache-2.0",
                    ),
                    "About Robocopy2Rust",
                    co::MB::ICONINFORMATION,
                );
            }),
        );
    }
}
