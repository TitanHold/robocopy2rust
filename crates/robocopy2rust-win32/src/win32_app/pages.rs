use winsafe::{self as w, co, gui, prelude::*};

pub(super) fn lbl(parent: &(impl GuiParent + 'static), text: &str, x: i32, y: i32, w_dp: i32) -> gui::Label {
    gui::Label::new(
        parent,
        gui::LabelOpts {
            text,
            position: gui::dpi(x, y),
            size: gui::dpi(w_dp, 18),
            ..Default::default()
        },
    )
}

pub(super) fn edit(
    parent: &(impl GuiParent + 'static),
    x: i32,
    y: i32,
    w_dp: i32,
    h_dp: i32,
    resize: (gui::Horz, gui::Vert),
) -> gui::Edit {
    gui::Edit::new(
        parent,
        gui::EditOpts {
            position: gui::dpi(x, y),
            width: gui::dpi_x(w_dp),
            height: gui::dpi_y(h_dp),
            resize_behavior: resize,
            ..Default::default()
        },
    )
}

pub(super) fn chk(parent: &(impl GuiParent + 'static), text: &str, x: i32, y: i32) -> gui::CheckBox {
    gui::CheckBox::new(
        parent,
        gui::CheckBoxOpts {
            text,
            position: gui::dpi(x, y),
            ..Default::default()
        },
    )
}

pub(super) fn btn(
    parent: &(impl GuiParent + 'static),
    text: &str,
    x: i32,
    y: i32,
    w_dp: i32,
    h_dp: i32,
    resize: (gui::Horz, gui::Vert),
) -> gui::Button {
    gui::Button::new(
        parent,
        gui::ButtonOpts {
            text,
            position: gui::dpi(x, y),
            width: gui::dpi_x(w_dp),
            height: gui::dpi_y(h_dp),
            resize_behavior: resize,
            ..Default::default()
        },
    )
}

fn tab_page(parent: &(impl GuiParent + 'static)) -> gui::TabPage {
    gui::TabPage::new(
        parent,
        gui::TabPageOpts {
            class_bg_brush: gui::Brush::Color(co::COLOR::BTNFACE),
            ..Default::default()
        },
    )
}

fn move_ctrl(ctrl: &impl GuiWindow, x: i32, y: i32, w: i32, h: i32) {
    if *ctrl.hwnd() != w::HWND::NULL {
        let _ = ctrl.hwnd().SetWindowPos(
            w::HwndPlace::None,
            w::POINT::with(x, y),
            w::SIZE::with(w.max(10), h.max(10)),
            co::SWP::NOZORDER,
        );
    }
}

fn repos_ctrl(ctrl: &impl GuiWindow, x: i32, y: i32) {
    if *ctrl.hwnd() != w::HWND::NULL {
        let _ = ctrl.hwnd().SetWindowPos(
            w::HwndPlace::None,
            w::POINT::with(x, y),
            w::SIZE::default(),
            co::SWP::NOZORDER | co::SWP::NOSIZE,
        );
    }
}

#[derive(Clone)]
pub(super) struct DesignerPage {
    pub(super) page: gui::TabPage,
    pub(super) job_name: gui::Edit,
    pub(super) job_desc: gui::Edit,
    pub(super) import_cmd: gui::Edit,
    pub(super) btn_parse_cmd: gui::Button,
    pub(super) sch_name: gui::Edit,
    pub(super) sch_cadence: gui::ComboBox,
    pub(super) sch_time: gui::Edit,
    pub(super) sch_days: gui::Edit,
    pub(super) sch_highest: gui::CheckBox,
    pub(super) sch_preview: gui::Edit,
    pub(super) btn_copy_sch: gui::Button,
    pub(super) diag_list: gui::ListView,
}

impl DesignerPage {
    pub(super) fn new(parent: &(impl GuiParent + 'static)) -> Self {
        let page = tab_page(parent);

        lbl(&page, "Job Name:", 10, 12, 70);
        let job_name = edit(&page, 85, 9, 260, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "Notes:", 360, 12, 48);
        let job_desc = edit(&page, 412, 9, 500, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "Import CLI:", 10, 42, 70);
        let import_cmd = edit(&page, 85, 39, 710, 22, (gui::Horz::None, gui::Vert::None));
        let btn_parse_cmd = btn(
            &page,
            "Parse && Load",
            805,
            38,
            108,
            24,
            (gui::Horz::None, gui::Vert::None),
        );

        lbl(&page, "Task Name:", 10, 74, 68);
        let sch_name = edit(&page, 80, 71, 145, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "Cadence:", 232, 74, 55);
        let sch_cadence = gui::ComboBox::new(
            &page,
            gui::ComboBoxOpts {
                position: gui::dpi(290, 71),
                width: gui::dpi_x(95),
                items: &["DAILY", "WEEKLY", "HOURLY", "ONSTART", "ONLOGON"],
                selected_item: Some(0),
                ..Default::default()
            },
        );
        lbl(&page, "Time:", 392, 74, 34);
        let sch_time = edit(&page, 428, 71, 52, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "Days:", 488, 74, 36);
        let sch_days = edit(&page, 526, 71, 100, 22, (gui::Horz::None, gui::Vert::None));
        let sch_highest = chk(&page, "/RL HIGHEST", 634, 73);
        let btn_copy_sch = btn(
            &page,
            "Copy schtasks",
            805,
            70,
            108,
            24,
            (gui::Horz::None, gui::Vert::None),
        );

        lbl(&page, "schtasks:", 10, 104, 70);
        let sch_preview = gui::Edit::new(
            &page,
            gui::EditOpts {
                position: gui::dpi(85, 101),
                width: gui::dpi_x(828),
                height: gui::dpi_y(22),
                control_style: co::ES::AUTOHSCROLL | co::ES::READONLY,
                resize_behavior: (gui::Horz::None, gui::Vert::None),
                ..Default::default()
            },
        );

        lbl(&page, "Real-Time Validation Diagnostics:", 10, 134, 240);
        let diag_list = gui::ListView::new(
            &page,
            gui::ListViewOpts {
                position: gui::dpi(10, 156),
                size: gui::dpi(903, 330),
                columns: &[
                    ("Severity", gui::dpi_x(85)),
                    ("Code", gui::dpi_x(175)),
                    ("Message", gui::dpi_x(370)),
                    ("Suggestion", gui::dpi_x(265)),
                ],
                resize_behavior: (gui::Horz::None, gui::Vert::None),
                ..Default::default()
            },
        );

        {
            let job_desc = job_desc.clone();
            let import_cmd = import_cmd.clone();
            let btn_parse_cmd = btn_parse_cmd.clone();
            let btn_copy_sch = btn_copy_sch.clone();
            let sch_preview = sch_preview.clone();
            let diag_list = diag_list.clone();
            page.on().wm_size(move |p| {
                if p.request == co::SIZE_R::MINIMIZED || p.client_area.cx <= 0 || p.client_area.cy <= 0 {
                    return Ok(());
                }
                let w = p.client_area.cx;
                let h = p.client_area.cy;
                let pad = gui::dpi_x(10);
                let gap = gui::dpi_x(8);
                let bw = gui::dpi_x(108);
                let bx = (w - pad - bw).max(gui::dpi_x(400));

                move_ctrl(
                    &job_desc,
                    gui::dpi_x(412),
                    gui::dpi_y(9),
                    (w - gui::dpi_x(412) - pad).max(gui::dpi_x(120)),
                    gui::dpi_y(22),
                );
                move_ctrl(
                    &import_cmd,
                    gui::dpi_x(85),
                    gui::dpi_y(39),
                    (bx - gap - gui::dpi_x(85)).max(gui::dpi_x(120)),
                    gui::dpi_y(22),
                );
                move_ctrl(&btn_parse_cmd, bx, gui::dpi_y(38), bw, gui::dpi_y(24));
                move_ctrl(&btn_copy_sch, bx, gui::dpi_y(70), bw, gui::dpi_y(24));
                move_ctrl(
                    &sch_preview,
                    gui::dpi_x(85),
                    gui::dpi_y(101),
                    (w - gui::dpi_x(85) - pad).max(gui::dpi_x(120)),
                    gui::dpi_y(22),
                );
                move_ctrl(
                    &diag_list,
                    pad,
                    gui::dpi_y(156),
                    (w - 2 * pad).max(gui::dpi_x(200)),
                    (h - gui::dpi_y(156) - gui::dpi_y(10)).max(gui::dpi_y(80)),
                );
                Ok(())
            });
        }

        Self {
            page,
            job_name,
            job_desc,
            import_cmd,
            btn_parse_cmd,
            sch_name,
            sch_cadence,
            sch_time,
            sch_days,
            sch_highest,
            sch_preview,
            btn_copy_sch,
            diag_list,
        }
    }
}

#[derive(Clone)]
pub(super) struct CopyPage {
    pub(super) page: gui::TabPage,
    pub(super) s_non_empty: gui::CheckBox,
    pub(super) e_incl_empty: gui::CheckBox,
    pub(super) mir: gui::CheckBox,
    pub(super) purge: gui::CheckBox,
    pub(super) mov_files: gui::CheckBox,
    pub(super) move_all: gui::CheckBox,
    pub(super) lev_edit: gui::Edit,
    pub(super) mt_edit: gui::Edit,
    pub(super) z_restart: gui::CheckBox,
    pub(super) b_backup: gui::CheckBox,
    pub(super) zb_both: gui::CheckBox,
    pub(super) j_unbuf: gui::CheckBox,
    pub(super) efsraw: gui::CheckBox,
    pub(super) compress: gui::CheckBox,
    pub(super) no_offload: gui::CheckBox,
    pub(super) no_clone: gui::CheckBox,
    pub(super) sparse_combo: gui::ComboBox,
    pub(super) copy_d: gui::CheckBox,
    pub(super) copy_a: gui::CheckBox,
    pub(super) copy_t: gui::CheckBox,
    pub(super) copy_s: gui::CheckBox,
    pub(super) copy_o: gui::CheckBox,
    pub(super) copy_u: gui::CheckBox,
    pub(super) copy_x: gui::CheckBox,
    pub(super) no_copy: gui::CheckBox,
    pub(super) btn_copy_dat: gui::Button,
    pub(super) btn_copy_sec: gui::Button,
    pub(super) btn_copy_all: gui::Button,
    pub(super) dcopy_d: gui::CheckBox,
    pub(super) dcopy_a: gui::CheckBox,
    pub(super) dcopy_t: gui::CheckBox,
    pub(super) dcopy_e: gui::CheckBox,
    pub(super) dcopy_x: gui::CheckBox,
    pub(super) no_dcopy: gui::CheckBox,
    pub(super) secfix: gui::CheckBox,
    pub(super) timfix: gui::CheckBox,
    pub(super) create_tree: gui::CheckBox,
    pub(super) fat_names: gui::CheckBox,
    pub(super) no_256: gui::CheckBox,
    pub(super) copy_sj: gui::CheckBox,
    pub(super) copy_sl: gui::CheckBox,
    pub(super) add_attrs: gui::Edit,
    pub(super) rem_attrs: gui::Edit,
}

impl CopyPage {
    pub(super) fn new(parent: &(impl GuiParent + 'static)) -> Self {
        let page = tab_page(parent);

        lbl(&page, "Recursion && Sync:", 10, 12, 130);
        let s_non_empty = chk(&page, "/S (Subdirs non-empty)", 145, 10);
        let e_incl_empty = chk(&page, "/E (Subdirs + empty)", 320, 10);
        let purge = chk(&page, "/PURGE (Delete dest extras)", 485, 10);
        let mir = chk(&page, "/MIR (Mirror = /E + /PURGE)", 685, 10);

        let mov_files = chk(&page, "/MOV (Move files)", 145, 38);
        let move_all = chk(&page, "/MOVE (Move files + dirs)", 320, 38);
        lbl(&page, "/LEV:n:", 510, 40, 50);
        let lev_edit = edit(&page, 562, 37, 65, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/MT:n (1-128):", 645, 40, 88);
        let mt_edit = edit(&page, 738, 37, 65, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "Transfer && Engine:", 10, 74, 130);
        let z_restart = chk(&page, "/Z (Restartable)", 145, 72);
        let b_backup = chk(&page, "/B (Backup)", 280, 72);
        let zb_both = chk(&page, "/ZB (Restart/Backup)", 395, 72);
        let j_unbuf = chk(&page, "/J (Unbuffered I/O)", 565, 72);
        let efsraw = chk(&page, "/EFSRAW", 720, 72);

        let compress = chk(&page, "/COMPRESS (SMB)", 145, 100);
        let no_offload = chk(&page, "/NOOFFLOAD", 280, 100);
        let no_clone = chk(&page, "/NOCLONE", 395, 100);
        lbl(&page, "/SPARSE:", 510, 102, 58);
        let sparse_combo = gui::ComboBox::new(
            &page,
            gui::ComboBoxOpts {
                position: gui::dpi(572, 99),
                width: gui::dpi_x(130),
                items: &["Default", "/SPARSE:Y", "/SPARSE:N"],
                selected_item: Some(0),
                ..Default::default()
            },
        );

        lbl(&page, "File /COPY Flags:", 10, 140, 130);
        let copy_d = chk(&page, "D (Data)", 145, 138);
        let copy_a = chk(&page, "A (Attr)", 225, 138);
        let copy_t = chk(&page, "T (Times)", 300, 138);
        let copy_s = chk(&page, "S (ACL)", 385, 138);
        let copy_o = chk(&page, "O (Owner)", 465, 138);
        let copy_u = chk(&page, "U (Audit)", 555, 138);
        let copy_x = chk(&page, "X (No ADS)", 640, 138);
        let no_copy = chk(&page, "/NOCOPY", 740, 138);

        let btn_copy_dat = btn(
            &page,
            "DAT Default",
            145,
            166,
            95,
            24,
            (gui::Horz::None, gui::Vert::None),
        );
        let btn_copy_sec = btn(
            &page,
            "/SEC (DATS)",
            248,
            166,
            95,
            24,
            (gui::Horz::None, gui::Vert::None),
        );
        let btn_copy_all = btn(&page, "/COPYALL", 351, 166, 95, 24, (gui::Horz::None, gui::Vert::None));
        let secfix = chk(&page, "/SECFIX", 480, 169);
        let timfix = chk(&page, "/TIMFIX", 575, 169);

        lbl(&page, "Dir /DCOPY Flags:", 10, 206, 130);
        let dcopy_d = chk(&page, "D (Data)", 145, 204);
        let dcopy_a = chk(&page, "A (Attr)", 225, 204);
        let dcopy_t = chk(&page, "T (Times)", 300, 204);
        let dcopy_e = chk(&page, "E (EAs)", 385, 204);
        let dcopy_x = chk(&page, "X (No ADS)", 465, 204);
        let no_dcopy = chk(&page, "/NODCOPY", 565, 204);

        lbl(&page, "Tree && Links:", 10, 244, 130);
        let create_tree = chk(&page, "/CREATE (0-byte tree)", 145, 242);
        let fat_names = chk(&page, "/FAT (8.3 names)", 315, 242);
        let no_256 = chk(&page, "/256 (No long paths)", 465, 242);
        let copy_sj = chk(&page, "/SJ (Copy junctions)", 635, 242);
        let copy_sl = chk(&page, "/SL (Copy symlinks)", 790, 242);

        lbl(&page, "/A+: (Add Attrs):", 10, 282, 130);
        let add_attrs = edit(&page, 145, 279, 140, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/A-: (Remove Attrs):", 310, 282, 135);
        let rem_attrs = edit(&page, 450, 279, 140, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "Valid attr chars: R A S H C N E T O", 605, 282, 240);

        Self {
            page,
            s_non_empty,
            e_incl_empty,
            mir,
            purge,
            mov_files,
            move_all,
            lev_edit,
            mt_edit,
            z_restart,
            b_backup,
            zb_both,
            j_unbuf,
            efsraw,
            compress,
            no_offload,
            no_clone,
            sparse_combo,
            copy_d,
            copy_a,
            copy_t,
            copy_s,
            copy_o,
            copy_u,
            copy_x,
            no_copy,
            btn_copy_dat,
            btn_copy_sec,
            btn_copy_all,
            dcopy_d,
            dcopy_a,
            dcopy_t,
            dcopy_e,
            dcopy_x,
            no_dcopy,
            secfix,
            timfix,
            create_tree,
            fat_names,
            no_256,
            copy_sj,
            copy_sl,
            add_attrs,
            rem_attrs,
        }
    }
}

#[derive(Clone)]
pub(super) struct SelectionPage {
    pub(super) page: gui::TabPage,
    pub(super) xf_edit: gui::Edit,
    pub(super) xd_edit: gui::Edit,
    pub(super) xj: gui::CheckBox,
    pub(super) xjd: gui::CheckBox,
    pub(super) xjf: gui::CheckBox,
    pub(super) xc: gui::CheckBox,
    pub(super) xn: gui::CheckBox,
    pub(super) xo: gui::CheckBox,
    pub(super) xx: gui::CheckBox,
    pub(super) xl: gui::CheckBox,
    pub(super) is_same: gui::CheckBox,
    pub(super) it_tweaked: gui::CheckBox,
    pub(super) im_modified: gui::CheckBox,
    pub(super) fft: gui::CheckBox,
    pub(super) dst: gui::CheckBox,
    pub(super) a_arch: gui::CheckBox,
    pub(super) m_reset: gui::CheckBox,
    pub(super) ia_edit: gui::Edit,
    pub(super) xa_edit: gui::Edit,
    pub(super) max_sz: gui::Edit,
    pub(super) min_sz: gui::Edit,
    pub(super) max_age: gui::Edit,
    pub(super) min_age: gui::Edit,
    pub(super) max_lad: gui::Edit,
    pub(super) min_lad: gui::Edit,
}

impl SelectionPage {
    pub(super) fn new(parent: &(impl GuiParent + 'static)) -> Self {
        let page = tab_page(parent);

        lbl(&page, "/XF Exclude Files:", 10, 12, 130);
        let xf_edit = edit(&page, 145, 9, 760, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/XD Exclude Dirs:", 10, 42, 130);
        let xd_edit = edit(&page, 145, 39, 760, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "Reparse Points:", 10, 74, 130);
        let xj = chk(&page, "/XJ (Exclude all junctions && symlinks)", 145, 72);
        let xjd = chk(&page, "/XJD (Exclude dir junctions)", 415, 72);
        let xjf = chk(&page, "/XJF (Exclude file symlinks)", 635, 72);

        lbl(&page, "Compare Classes:", 10, 108, 130);
        let xc = chk(&page, "/XC (Excl Changed)", 145, 106);
        let xn = chk(&page, "/XN (Excl Newer)", 295, 106);
        let xo = chk(&page, "/XO (Excl Older)", 440, 106);
        let xx = chk(&page, "/XX (Excl Extra)", 585, 106);
        let xl = chk(&page, "/XL (Excl Lonely)", 720, 106);

        let is_same = chk(&page, "/IS (Incl Same)", 145, 134);
        let it_tweaked = chk(&page, "/IT (Incl Tweaked)", 295, 134);
        let im_modified = chk(&page, "/IM (Incl Modified)", 440, 134);
        let fft = chk(&page, "/FFT (2s FAT time)", 585, 134);
        let dst = chk(&page, "/DST (1h DST)", 720, 134);

        lbl(&page, "Attributes:", 10, 172, 130);
        let a_arch = chk(&page, "/A (Archive bit)", 145, 170);
        let m_reset = chk(&page, "/M (Archive + reset)", 295, 170);
        lbl(&page, "/IA:", 455, 172, 32);
        let ia_edit = edit(&page, 490, 169, 120, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/XA:", 625, 172, 32);
        let xa_edit = edit(&page, 660, 169, 120, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "/MAX:n (bytes):", 10, 212, 130);
        let max_sz = edit(&page, 145, 209, 130, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/MIN:n (bytes):", 300, 212, 110);
        let min_sz = edit(&page, 415, 209, 130, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "/MAXAGE (days/date):", 10, 244, 130);
        let max_age = edit(&page, 145, 241, 130, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/MINAGE:", 300, 244, 110);
        let min_age = edit(&page, 415, 241, 130, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "/MAXLAD:", 10, 276, 130);
        let max_lad = edit(&page, 145, 273, 130, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/MINLAD:", 300, 276, 110);
        let min_lad = edit(&page, 415, 273, 130, 22, (gui::Horz::None, gui::Vert::None));

        {
            let xf_edit = xf_edit.clone();
            let xd_edit = xd_edit.clone();
            page.on().wm_size(move |p| {
                if p.request == co::SIZE_R::MINIMIZED || p.client_area.cx <= 0 || p.client_area.cy <= 0 {
                    return Ok(());
                }
                let w = p.client_area.cx;
                let pad = gui::dpi_x(10);
                let ew = (w - gui::dpi_x(145) - pad).max(gui::dpi_x(120));
                move_ctrl(&xf_edit, gui::dpi_x(145), gui::dpi_y(9), ew, gui::dpi_y(22));
                move_ctrl(&xd_edit, gui::dpi_x(145), gui::dpi_y(39), ew, gui::dpi_y(22));
                Ok(())
            });
        }

        Self {
            page,
            xf_edit,
            xd_edit,
            xj,
            xjd,
            xjf,
            xc,
            xn,
            xo,
            xx,
            xl,
            is_same,
            it_tweaked,
            im_modified,
            fft,
            dst,
            a_arch,
            m_reset,
            ia_edit,
            xa_edit,
            max_sz,
            min_sz,
            max_age,
            min_age,
            max_lad,
            min_lad,
        }
    }
}

#[derive(Clone)]
pub(super) struct PerfRetryPage {
    pub(super) page: gui::TabPage,
    pub(super) r_edit: gui::Edit,
    pub(super) w_edit: gui::Edit,
    pub(super) tbd: gui::CheckBox,
    pub(super) reg: gui::CheckBox,
    pub(super) lfsm: gui::CheckBox,
    pub(super) lfsm_floor: gui::Edit,
    pub(super) io_max_size: gui::Edit,
    pub(super) io_rate: gui::Edit,
    pub(super) threshold: gui::Edit,
    pub(super) ipg_ms: gui::Edit,
    pub(super) mon_n: gui::Edit,
    pub(super) mot_m: gui::Edit,
    pub(super) rh_window: gui::Edit,
    pub(super) pf_per_file: gui::CheckBox,
}

impl PerfRetryPage {
    pub(super) fn new(parent: &(impl GuiParent + 'static)) -> Self {
        let page = tab_page(parent);

        lbl(&page, "/R:n (Retries):", 10, 12, 135);
        let r_edit = edit(&page, 150, 9, 100, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/W:n (Wait secs):", 275, 12, 115);
        let w_edit = edit(&page, 395, 9, 100, 22, (gui::Horz::None, gui::Vert::None));
        let tbd = chk(&page, "/TBD (Wait for sharenames)", 520, 11);
        let reg = chk(&page, "/REG (Save /R && /W)", 715, 11);

        let lfsm = chk(&page, "/LFSM (Low Free Space Mode)", 150, 44);
        lbl(&page, "/LFSM:n[KMG] Floor:", 370, 46, 130);
        let lfsm_floor = edit(&page, 505, 43, 120, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "/IoMaxSize:n[KMG]:", 10, 88, 135);
        let io_max_size = edit(&page, 150, 85, 110, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/IoRate:n[KMG]:", 275, 88, 115);
        let io_rate = edit(&page, 395, 85, 110, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/Threshold:n[KMG]:", 520, 88, 130);
        let threshold = edit(&page, 655, 85, 110, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "/IPG:n (Gap ms):", 10, 122, 135);
        let ipg_ms = edit(&page, 150, 119, 110, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "/MON:n (Changes):", 10, 162, 135);
        let mon_n = edit(&page, 150, 159, 110, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/MOT:m (Minutes):", 275, 162, 115);
        let mot_m = edit(&page, 395, 159, 110, 22, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "/RH:hhmm-hhmm:", 10, 196, 135);
        let rh_window = edit(&page, 150, 193, 130, 22, (gui::Horz::None, gui::Vert::None));
        let pf_per_file = chk(&page, "/PF (Check run hours per file)", 295, 195);

        Self {
            page,
            r_edit,
            w_edit,
            tbd,
            reg,
            lfsm,
            lfsm_floor,
            io_max_size,
            io_rate,
            threshold,
            ipg_ms,
            mon_n,
            mot_m,
            rh_window,
            pf_per_file,
        }
    }
}

#[derive(Clone)]
pub(super) struct LoggingPage {
    pub(super) page: gui::TabPage,
    pub(super) l_list_only: gui::CheckBox,
    pub(super) x_extra: gui::CheckBox,
    pub(super) v_verbose: gui::CheckBox,
    pub(super) ts_stamps: gui::CheckBox,
    pub(super) fp_full: gui::CheckBox,
    pub(super) bytes_flag: gui::CheckBox,
    pub(super) unicode_out: gui::CheckBox,
    pub(super) ns_nosize: gui::CheckBox,
    pub(super) nc_noclass: gui::CheckBox,
    pub(super) nfl_nofile: gui::CheckBox,
    pub(super) ndl_nodir: gui::CheckBox,
    pub(super) np_noprog: gui::CheckBox,
    pub(super) eta_flag: gui::CheckBox,
    pub(super) njh_flag: gui::CheckBox,
    pub(super) njs_flag: gui::CheckBox,
    pub(super) tee_flag: gui::CheckBox,
    pub(super) log_mode: gui::ComboBox,
    pub(super) log_path: gui::Edit,
    pub(super) btn_log_browse: gui::Button,
    pub(super) job_load: gui::Edit,
    pub(super) job_save: gui::Edit,
    pub(super) quit_flag: gui::CheckBox,
    pub(super) nosd_flag: gui::CheckBox,
    pub(super) nodd_flag: gui::CheckBox,
    pub(super) extra_args: gui::Edit,
}

impl LoggingPage {
    pub(super) fn new(parent: &(impl GuiParent + 'static)) -> Self {
        let page = tab_page(parent);

        let l_list_only = chk(&page, "/L (List only - Dry Run)", 10, 10);
        let x_extra = chk(&page, "/X (Report extras)", 195, 10);
        let v_verbose = chk(&page, "/V (Verbose)", 340, 10);
        let ts_stamps = chk(&page, "/TS (Timestamps)", 460, 10);
        let fp_full = chk(&page, "/FP (Full paths)", 595, 10);
        let bytes_flag = chk(&page, "/BYTES", 720, 10);
        let unicode_out = chk(&page, "/UNICODE", 805, 10);

        let ns_nosize = chk(&page, "/NS (No sizes)", 10, 38);
        let nc_noclass = chk(&page, "/NC (No classes)", 140, 38);
        let nfl_nofile = chk(&page, "/NFL (No files)", 275, 38);
        let ndl_nodir = chk(&page, "/NDL (No dirs)", 400, 38);
        let np_noprog = chk(&page, "/NP (No %)", 520, 38);
        let eta_flag = chk(&page, "/ETA", 625, 38);
        let njh_flag = chk(&page, "/NJH", 695, 38);
        let njs_flag = chk(&page, "/NJS", 760, 38);
        let tee_flag = chk(&page, "/TEE", 825, 38);

        lbl(&page, "Log Mode:", 10, 76, 75);
        let log_mode = gui::ComboBox::new(
            &page,
            gui::ComboBoxOpts {
                position: gui::dpi(90, 73),
                width: gui::dpi_x(135),
                items: &["None", "/LOG:", "/LOG+:", "/UNILOG:", "/UNILOG+:"],
                selected_item: Some(0),
                ..Default::default()
            },
        );
        lbl(&page, "Log File:", 238, 76, 62);
        let log_path = edit(&page, 305, 73, 505, 22, (gui::Horz::None, gui::Vert::None));
        let btn_log_browse = btn(&page, "Browse...", 820, 72, 85, 24, (gui::Horz::None, gui::Vert::None));

        lbl(&page, "/JOB:name:", 10, 114, 75);
        let job_load = edit(&page, 90, 111, 240, 22, (gui::Horz::None, gui::Vert::None));
        lbl(&page, "/SAVE:name:", 350, 114, 85);
        let job_save = edit(&page, 440, 111, 240, 22, (gui::Horz::None, gui::Vert::None));

        let quit_flag = chk(&page, "/QUIT", 90, 142);
        let nosd_flag = chk(&page, "/NOSD", 165, 142);
        let nodd_flag = chk(&page, "/NODD", 245, 142);

        lbl(&page, "Extra Raw Args:", 10, 180, 110);
        let extra_args = edit(&page, 125, 177, 780, 22, (gui::Horz::None, gui::Vert::None));

        {
            let log_path = log_path.clone();
            let btn_log_browse = btn_log_browse.clone();
            let extra_args = extra_args.clone();
            page.on().wm_size(move |p| {
                if p.request == co::SIZE_R::MINIMIZED || p.client_area.cx <= 0 || p.client_area.cy <= 0 {
                    return Ok(());
                }
                let w = p.client_area.cx;
                let pad = gui::dpi_x(10);
                let gap = gui::dpi_x(8);
                let bw = gui::dpi_x(85);
                let bx = (w - pad - bw).max(gui::dpi_x(450));
                move_ctrl(
                    &log_path,
                    gui::dpi_x(305),
                    gui::dpi_y(73),
                    (bx - gap - gui::dpi_x(305)).max(gui::dpi_x(120)),
                    gui::dpi_y(22),
                );
                move_ctrl(&btn_log_browse, bx, gui::dpi_y(72), bw, gui::dpi_y(24));
                move_ctrl(
                    &extra_args,
                    gui::dpi_x(125),
                    gui::dpi_y(177),
                    (w - gui::dpi_x(125) - pad).max(gui::dpi_x(120)),
                    gui::dpi_y(22),
                );
                Ok(())
            });
        }

        Self {
            page,
            l_list_only,
            x_extra,
            v_verbose,
            ts_stamps,
            fp_full,
            bytes_flag,
            unicode_out,
            ns_nosize,
            nc_noclass,
            nfl_nofile,
            ndl_nodir,
            np_noprog,
            eta_flag,
            njh_flag,
            njs_flag,
            tee_flag,
            log_mode,
            log_path,
            btn_log_browse,
            job_load,
            job_save,
            quit_flag,
            nosd_flag,
            nodd_flag,
            extra_args,
        }
    }
}

#[derive(Clone)]
pub(super) struct ConsolePage {
    pub(super) page: gui::TabPage,
    pub(super) progress: gui::ProgressBar,
    pub(super) summary_lbl: gui::Label,
    pub(super) filter_combo: gui::ComboBox,
    pub(super) btn_copy_log: gui::Button,
    pub(super) btn_export_html: gui::Button,
    pub(super) btn_export_all: gui::Button,
    pub(super) actions_list: gui::ListView,
    pub(super) raw_log_edit: gui::Edit,
}

impl ConsolePage {
    pub(super) fn new(parent: &(impl GuiParent + 'static)) -> Self {
        let page = tab_page(parent);

        let progress = gui::ProgressBar::new(
            &page,
            gui::ProgressBarOpts {
                position: gui::dpi(10, 10),
                size: gui::dpi(210, 22),
                ..Default::default()
            },
        );
        let summary_lbl = lbl(
            &page,
            "Idle — run Dry-Run (/L) or Execute Job to see live output.",
            230,
            12,
            410,
        );
        let filter_combo = gui::ComboBox::new(
            &page,
            gui::ComboBoxOpts {
                position: gui::dpi(645, 9),
                width: gui::dpi_x(105),
                items: &["All", "Copied/New", "Extras", "Skipped", "Errors"],
                selected_item: Some(0),
                resize_behavior: (gui::Horz::None, gui::Vert::None),
                ..Default::default()
            },
        );
        let btn_copy_log = btn(&page, "Copy Log", 756, 8, 72, 24, (gui::Horz::None, gui::Vert::None));
        let btn_export_html = btn(&page, "HTML...", 832, 8, 62, 24, (gui::Horz::None, gui::Vert::None));
        let btn_export_all = btn(&page, "All...", 898, 8, 52, 24, (gui::Horz::None, gui::Vert::None));

        let actions_list = gui::ListView::new(
            &page,
            gui::ListViewOpts {
                position: gui::dpi(10, 40),
                size: gui::dpi(940, 220),
                columns: &[
                    ("Class", gui::dpi_x(100)),
                    ("Size", gui::dpi_x(95)),
                    ("Timestamp", gui::dpi_x(145)),
                    ("Path", gui::dpi_x(585)),
                ],
                resize_behavior: (gui::Horz::None, gui::Vert::None),
                ..Default::default()
            },
        );

        let raw_log_edit = gui::Edit::new(
            &page,
            gui::EditOpts {
                position: gui::dpi(10, 268),
                width: gui::dpi_x(940),
                height: gui::dpi_y(215),
                control_style: co::ES::MULTILINE | co::ES::READONLY | co::ES::AUTOVSCROLL | co::ES::AUTOHSCROLL,
                window_style: co::WS::CHILD | co::WS::TABSTOP | co::WS::VISIBLE | co::WS::VSCROLL | co::WS::HSCROLL,
                resize_behavior: (gui::Horz::None, gui::Vert::None),
                ..Default::default()
            },
        );

        {
            let summary_lbl = summary_lbl.clone();
            let filter_combo = filter_combo.clone();
            let btn_copy_log = btn_copy_log.clone();
            let btn_export_html = btn_export_html.clone();
            let btn_export_all = btn_export_all.clone();
            let actions_list = actions_list.clone();
            let raw_log_edit = raw_log_edit.clone();
            page.on().wm_size(move |p| {
                if p.request == co::SIZE_R::MINIMIZED || p.client_area.cx <= 0 || p.client_area.cy <= 0 {
                    return Ok(());
                }
                let w = p.client_area.cx;
                let h = p.client_area.cy;
                let pad = gui::dpi_x(10);
                let gap = gui::dpi_x(8);
                let sp = gui::dpi_x(4);
                let w_all = gui::dpi_x(54);
                let x_all = (w - pad - w_all).max(gui::dpi_x(720));
                let w_html = gui::dpi_x(64);
                let x_html = x_all - sp - w_html;
                let w_copy = gui::dpi_x(74);
                let x_copy = x_html - sp - w_copy;
                let w_flt = gui::dpi_x(105);
                let x_flt = x_copy - gui::dpi_x(6) - w_flt;

                move_ctrl(&btn_export_all, x_all, gui::dpi_y(8), w_all, gui::dpi_y(24));
                move_ctrl(&btn_export_html, x_html, gui::dpi_y(8), w_html, gui::dpi_y(24));
                move_ctrl(&btn_copy_log, x_copy, gui::dpi_y(8), w_copy, gui::dpi_y(24));
                repos_ctrl(&filter_combo, x_flt, gui::dpi_y(9));
                move_ctrl(
                    &summary_lbl,
                    gui::dpi_x(230),
                    gui::dpi_y(12),
                    (x_flt - gap - gui::dpi_x(230)).max(gui::dpi_x(100)),
                    gui::dpi_y(18),
                );

                let top_y = gui::dpi_y(40);
                let avail_h = (h - top_y - gui::dpi_y(18)).max(gui::dpi_y(160));
                let act_h = (avail_h / 2).max(gui::dpi_y(120));
                let full_w = (w - 2 * pad).max(gui::dpi_x(200));
                move_ctrl(&actions_list, pad, top_y, full_w, act_h);
                let raw_y = top_y + act_h + gui::dpi_y(8);
                move_ctrl(
                    &raw_log_edit,
                    pad,
                    raw_y,
                    full_w,
                    (h - raw_y - gui::dpi_y(10)).max(gui::dpi_y(80)),
                );
                Ok(())
            });
        }

        Self {
            page,
            progress,
            summary_lbl,
            filter_combo,
            btn_copy_log,
            btn_export_html,
            btn_export_all,
            actions_list,
            raw_log_edit,
        }
    }
}

#[derive(Clone)]
pub(super) struct BatchHistoryPage {
    pub(super) page: gui::TabPage,
    pub(super) btn_add: gui::Button,
    pub(super) btn_dry_queue: gui::Button,
    pub(super) btn_run_queue: gui::Button,
    pub(super) btn_move_up: gui::Button,
    pub(super) btn_move_down: gui::Button,
    pub(super) btn_duplicate: gui::Button,
    pub(super) btn_load_designer: gui::Button,
    pub(super) btn_remove: gui::Button,
    pub(super) btn_clear_queue: gui::Button,
    pub(super) chk_stop_err: gui::CheckBox,
    pub(super) batch_list: gui::ListView,
    pub(super) btn_reload_hist: gui::Button,
    pub(super) btn_clear_hist: gui::Button,
    pub(super) hist_list: gui::ListView,
    pub(super) code_edit: gui::Edit,
    pub(super) btn_decode: gui::Button,
    pub(super) decode_lbl: gui::Label,
}

impl BatchHistoryPage {
    pub(super) fn new(parent: &(impl GuiParent + 'static)) -> Self {
        let page = tab_page(parent);

        let btn_add = btn(&page, "Add Current", 10, 8, 88, 24, (gui::Horz::None, gui::Vert::None));
        let btn_dry_queue = btn(
            &page,
            "Dry-Run Queue",
            102,
            8,
            98,
            24,
            (gui::Horz::None, gui::Vert::None),
        );
        let btn_run_queue = btn(&page, "Run Queue", 204, 8, 82, 24, (gui::Horz::None, gui::Vert::None));
        let btn_move_up = btn(&page, "Up", 292, 8, 40, 24, (gui::Horz::None, gui::Vert::None));
        let btn_move_down = btn(&page, "Down", 336, 8, 50, 24, (gui::Horz::None, gui::Vert::None));
        let btn_duplicate = btn(&page, "Duplicate", 390, 8, 72, 24, (gui::Horz::None, gui::Vert::None));
        let btn_load_designer = btn(
            &page,
            "Load to Designer",
            466,
            8,
            116,
            24,
            (gui::Horz::None, gui::Vert::None),
        );
        let btn_remove = btn(&page, "Remove", 586, 8, 68, 24, (gui::Horz::None, gui::Vert::None));
        let btn_clear_queue = btn(&page, "Clear", 658, 8, 56, 24, (gui::Horz::None, gui::Vert::None));
        let chk_stop_err = chk(&page, "Stop on Error (exit >= 8)", 722, 11);

        let batch_list = gui::ListView::new(
            &page,
            gui::ListViewOpts {
                position: gui::dpi(10, 38),
                size: gui::dpi(940, 170),
                columns: &[
                    ("#", gui::dpi_x(40)),
                    ("Job Name", gui::dpi_x(170)),
                    ("Source", gui::dpi_x(240)),
                    ("Destination", gui::dpi_x(240)),
                    ("Status", gui::dpi_x(105)),
                    ("Notes", gui::dpi_x(135)),
                ],
                resize_behavior: (gui::Horz::None, gui::Vert::None),
                ..Default::default()
            },
        );

        lbl(&page, "Run History:", 10, 218, 90);
        let btn_reload_hist = btn(
            &page,
            "Reload Command",
            105,
            214,
            115,
            24,
            (gui::Horz::None, gui::Vert::None),
        );
        let btn_clear_hist = btn(
            &page,
            "Clear History",
            226,
            214,
            95,
            24,
            (gui::Horz::None, gui::Vert::None),
        );

        lbl(&page, "Exit Code (0-16):", 355, 218, 105);
        let code_edit = edit(&page, 462, 215, 45, 22, (gui::Horz::None, gui::Vert::None));
        let btn_decode = btn(&page, "Decode", 512, 214, 65, 24, (gui::Horz::None, gui::Vert::None));
        let decode_lbl = lbl(&page, "1 -> Files Copied (success)", 585, 218, 360);

        let hist_list = gui::ListView::new(
            &page,
            gui::ListViewOpts {
                position: gui::dpi(10, 244),
                size: gui::dpi(940, 240),
                columns: &[
                    ("Timestamp", gui::dpi_x(155)),
                    ("Job", gui::dpi_x(150)),
                    ("Mode", gui::dpi_x(70)),
                    ("Exit", gui::dpi_x(120)),
                    ("Files / Fails", gui::dpi_x(95)),
                    ("Paths", gui::dpi_x(340)),
                ],
                resize_behavior: (gui::Horz::None, gui::Vert::None),
                ..Default::default()
            },
        );

        {
            let batch_list = batch_list.clone();
            let decode_lbl = decode_lbl.clone();
            let hist_list = hist_list.clone();
            page.on().wm_size(move |p| {
                if p.request == co::SIZE_R::MINIMIZED || p.client_area.cx <= 0 || p.client_area.cy <= 0 {
                    return Ok(());
                }
                let w = p.client_area.cx;
                let h = p.client_area.cy;
                let pad = gui::dpi_x(10);
                let full_w = (w - 2 * pad).max(gui::dpi_x(200));
                move_ctrl(&batch_list, pad, gui::dpi_y(38), full_w, gui::dpi_y(170));
                move_ctrl(
                    &decode_lbl,
                    gui::dpi_x(585),
                    gui::dpi_y(218),
                    (w - gui::dpi_x(585) - pad).max(gui::dpi_x(120)),
                    gui::dpi_y(18),
                );
                move_ctrl(
                    &hist_list,
                    pad,
                    gui::dpi_y(244),
                    full_w,
                    (h - gui::dpi_y(244) - gui::dpi_y(10)).max(gui::dpi_y(80)),
                );
                Ok(())
            });
        }

        Self {
            page,
            btn_add,
            btn_dry_queue,
            btn_run_queue,
            btn_move_up,
            btn_move_down,
            btn_duplicate,
            btn_load_designer,
            btn_remove,
            btn_clear_queue,
            chk_stop_err,
            batch_list,
            btn_reload_hist,
            btn_clear_hist,
            hist_list,
            code_edit,
            btn_decode,
            decode_lbl,
        }
    }
}
