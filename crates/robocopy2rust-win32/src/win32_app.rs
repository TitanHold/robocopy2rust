mod events;
mod pages;
mod sync_and_runner;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use pages::{
    BatchHistoryPage, ConsolePage, CopyPage, DesignerPage, LoggingPage, PerfRetryPage, SelectionPage, btn, edit, lbl,
};
use winsafe::{self as w, co, gui};

use crate::LaunchArgs;
use crate::win32_state::Win32State;

// Menu command IDs
const IDM_IMPORT_RCJ: u16 = 4001;
const IDM_EXPORT_RCJ: u16 = 4002;
const IDM_EXPORT_BAT: u16 = 4003;
const IDM_EXPORT_PS1: u16 = 4004;
const IDM_REPORT_HTML: u16 = 4005;
const IDM_REPORT_JSON: u16 = 4006;
const IDM_REPORT_MD: u16 = 4007;
const IDM_REPORT_ALL: u16 = 4008;
const IDM_EXIT: u16 = 4009;

const IDM_RESET_JOB: u16 = 4010;
const IDM_SWAP_PATHS: u16 = 4011;
const IDM_COPY_CMD: u16 = 4012;
const IDM_SAVE_PROFILE: u16 = 4013;
const IDM_QUEUE_ADD: u16 = 4014;

const IDM_DRY_RUN: u16 = 4020;
const IDM_RUN_JOB: u16 = 4021;
const IDM_STOP_JOB: u16 = 4022;

const IDM_ABOUT: u16 = 4030;

#[derive(Clone)]
struct Win32App {
    wnd: gui::WindowMain,
    src_edit: gui::Edit,
    btn_src_browse: gui::Button,
    btn_swap: gui::Button,
    dst_edit: gui::Edit,
    btn_dst_browse: gui::Button,
    files_edit: gui::Edit,

    preset_combo: gui::ComboBox,
    btn_apply_preset: gui::Button,
    profile_combo: gui::ComboBox,
    btn_load_prof: gui::Button,
    btn_save_prof: gui::Button,
    btn_del_prof: gui::Button,
    btn_dry_run: gui::Button,
    btn_run_job: gui::Button,
    btn_queue_add: gui::Button,
    btn_stop_job: gui::Button,

    tab: gui::Tab,
    tab_pages: Vec<gui::TabPage>,
    designer: DesignerPage,
    copy_pg: CopyPage,
    sel_pg: SelectionPage,
    perf_pg: PerfRetryPage,
    log_pg: LoggingPage,
    console_pg: ConsolePage,
    batch_pg: BatchHistoryPage,

    cmd_edit: gui::Edit,
    btn_copy_cmd: gui::Button,
    btn_exp_rcj: gui::Button,
    btn_exp_bat: gui::Button,
    btn_exp_ps1: gui::Button,
    status_bar: gui::StatusBar,

    state: Arc<Mutex<Win32State>>,
    suppress_sync: Arc<AtomicBool>,
}

impl Win32App {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, Win32State> {
        self.state.lock().unwrap_or_else(|poisoned| {
            tracing::warn!("recovering poisoned Win32State mutex");
            poisoned.into_inner()
        })
    }
}

fn build_main_menu() -> w::SysResult<w::HMENU> {
    let menu = w::HMENU::CreateMenu()?;
    let file_m = w::HMENU::CreatePopupMenu()?;
    file_m.append_item(&[
        w::MenuItem::Entry {
            cmd_id: IDM_IMPORT_RCJ,
            text: "Import .rcj Job File...",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_EXPORT_RCJ,
            text: "Export .rcj Job File...",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_EXPORT_BAT,
            text: "Export .bat Script...",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_EXPORT_PS1,
            text: "Export .ps1 PowerShell Script...",
        },
        w::MenuItem::Separator,
        w::MenuItem::Entry {
            cmd_id: IDM_REPORT_HTML,
            text: "Export Last Run HTML Report...",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_REPORT_JSON,
            text: "Export Last Run JSON Report...",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_REPORT_MD,
            text: "Export Last Run Markdown Report...",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_REPORT_ALL,
            text: "Export Last Run Bundle (All)...",
        },
        w::MenuItem::Separator,
        w::MenuItem::Entry {
            cmd_id: IDM_EXIT,
            text: "Exit",
        },
    ])?;

    let job_m = w::HMENU::CreatePopupMenu()?;
    job_m.append_item(&[
        w::MenuItem::Entry {
            cmd_id: IDM_RESET_JOB,
            text: "Reset Default Job",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_SWAP_PATHS,
            text: "Swap Source <-> Destination",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_COPY_CMD,
            text: "Copy Command Line",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_SAVE_PROFILE,
            text: "Save Profile",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_QUEUE_ADD,
            text: "Add Current Job to Batch Queue",
        },
    ])?;

    let exec_m = w::HMENU::CreatePopupMenu()?;
    exec_m.append_item(&[
        w::MenuItem::Entry {
            cmd_id: IDM_DRY_RUN,
            text: "Dry-Run Preview (/L)",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_RUN_JOB,
            text: "Execute Job",
        },
        w::MenuItem::Entry {
            cmd_id: IDM_STOP_JOB,
            text: "Stop Active Job",
        },
    ])?;

    let help_m = w::HMENU::CreatePopupMenu()?;
    help_m.append_item(&[w::MenuItem::Entry {
        cmd_id: IDM_ABOUT,
        text: "About Robocopy2Rust Win32...",
    }])?;

    menu.append_item(&[
        w::MenuItem::Submenu {
            submenu: &file_m,
            text: "&File",
        },
        w::MenuItem::Submenu {
            submenu: &job_m,
            text: "&Job",
        },
        w::MenuItem::Submenu {
            submenu: &exec_m,
            text: "&Execution",
        },
        w::MenuItem::Submenu {
            submenu: &help_m,
            text: "&Help",
        },
    ])?;
    Ok(menu)
}

pub fn run(launch: LaunchArgs) -> anyhow::Result<()> {
    let hmenu = build_main_menu().map_err(|e| anyhow::anyhow!("Menu creation failed: {e}"))?;
    let state = Arc::new(Mutex::new(Win32State::new(&launch)));

    let wnd = gui::WindowMain::new(gui::WindowMainOpts {
        title: "Robocopy2Rust Management Console (Native Win32)",
        size: gui::dpi(1020, 660),
        style: co::WS::CAPTION
            | co::WS::SYSMENU
            | co::WS::CLIPCHILDREN
            | co::WS::BORDER
            | co::WS::VISIBLE
            | co::WS::SIZEBOX
            | co::WS::MINIMIZEBOX
            | co::WS::MAXIMIZEBOX,
        class_icon: gui::Icon::Id(101),
        class_bg_brush: gui::Brush::Color(co::COLOR::BTNFACE),
        menu: hmenu,
        ..Default::default()
    });

    // Row 1: Target paths
    lbl(&wnd, "Source:", 10, 12, 48);
    let src_edit = edit(&wnd, 60, 9, 310, 22, (gui::Horz::None, gui::Vert::None));
    let btn_src_browse = btn(&wnd, "...", 374, 8, 32, 24, (gui::Horz::None, gui::Vert::None));
    let btn_swap = btn(&wnd, "<->", 410, 8, 34, 24, (gui::Horz::None, gui::Vert::None));
    lbl(&wnd, "Dest:", 452, 12, 36);
    let dst_edit = edit(&wnd, 490, 9, 310, 22, (gui::Horz::None, gui::Vert::None));
    let btn_dst_browse = btn(&wnd, "...", 804, 8, 32, 24, (gui::Horz::None, gui::Vert::None));
    lbl(&wnd, "Files:", 844, 12, 36);
    let files_edit = edit(&wnd, 882, 9, 128, 22, (gui::Horz::Resize, gui::Vert::None));

    // Row 2: Presets, Profiles, Execution
    lbl(&wnd, "Preset:", 10, 40, 48);
    let preset_combo = gui::ComboBox::new(
        &wnd,
        gui::ComboBoxOpts {
            position: gui::dpi(60, 37),
            width: gui::dpi_x(190),
            ..Default::default()
        },
    );
    let btn_apply_preset = btn(&wnd, "Apply", 254, 36, 52, 24, (gui::Horz::None, gui::Vert::None));
    lbl(&wnd, "Profile:", 314, 40, 46);
    let profile_combo = gui::ComboBox::new(
        &wnd,
        gui::ComboBoxOpts {
            position: gui::dpi(362, 37),
            width: gui::dpi_x(150),
            ..Default::default()
        },
    );
    let btn_load_prof = btn(&wnd, "Load", 516, 36, 46, 24, (gui::Horz::None, gui::Vert::None));
    let btn_save_prof = btn(&wnd, "Save", 566, 36, 46, 24, (gui::Horz::None, gui::Vert::None));
    let btn_del_prof = btn(&wnd, "Del", 616, 36, 38, 24, (gui::Horz::None, gui::Vert::None));

    let btn_dry_run = btn(
        &wnd,
        "Dry-Run (/L)",
        710,
        36,
        90,
        24,
        (gui::Horz::Repos, gui::Vert::None),
    );
    let btn_run_job = btn(&wnd, "Run Job", 804, 36, 76, 24, (gui::Horz::Repos, gui::Vert::None));
    let btn_queue_add = btn(&wnd, "Queue +", 884, 36, 66, 24, (gui::Horz::Repos, gui::Vert::None));
    let btn_stop_job = btn(&wnd, "Stop", 954, 36, 56, 24, (gui::Horz::Repos, gui::Vert::None));

    // Center Tab Control
    let designer = DesignerPage::new(&wnd);
    let copy_pg = CopyPage::new(&wnd);
    let sel_pg = SelectionPage::new(&wnd);
    let perf_pg = PerfRetryPage::new(&wnd);
    let log_pg = LoggingPage::new(&wnd);
    let console_pg = ConsolePage::new(&wnd);
    let batch_pg = BatchHistoryPage::new(&wnd);

    let tab_pages = vec![
        designer.page.clone(),
        copy_pg.page.clone(),
        sel_pg.page.clone(),
        perf_pg.page.clone(),
        log_pg.page.clone(),
        console_pg.page.clone(),
        batch_pg.page.clone(),
    ];

    let tab = gui::Tab::new(
        &wnd,
        gui::TabOpts {
            position: gui::dpi(10, 66),
            size: gui::dpi(1000, 534),
            resize_behavior: (gui::Horz::Resize, gui::Vert::Resize),
            pages: &[
                ("Designer && Diagnostics", designer.page.clone()),
                ("Copy && Transfer", copy_pg.page.clone()),
                ("File Selection", sel_pg.page.clone()),
                ("Throttle && Retry", perf_pg.page.clone()),
                ("Logging && Jobs", log_pg.page.clone()),
                ("Live Console && Diff", console_pg.page.clone()),
                ("Batch && History", batch_pg.page.clone()),
            ],
            ..Default::default()
        },
    );

    // Bottom Command Bar
    let _ = gui::Label::new(
        &wnd,
        gui::LabelOpts {
            text: "CMD:",
            position: gui::dpi(10, 610),
            size: gui::dpi(38, 18),
            resize_behavior: (gui::Horz::None, gui::Vert::Repos),
            ..Default::default()
        },
    );
    let cmd_edit = gui::Edit::new(
        &wnd,
        gui::EditOpts {
            position: gui::dpi(50, 607),
            width: gui::dpi_x(742),
            height: gui::dpi_y(22),
            control_style: co::ES::AUTOHSCROLL | co::ES::READONLY,
            resize_behavior: (gui::Horz::Resize, gui::Vert::Repos),
            ..Default::default()
        },
    );
    let btn_copy_cmd = btn(&wnd, "Copy", 798, 606, 56, 24, (gui::Horz::Repos, gui::Vert::Repos));
    let btn_exp_rcj = btn(&wnd, ".rcj", 858, 606, 48, 24, (gui::Horz::Repos, gui::Vert::Repos));
    let btn_exp_bat = btn(&wnd, ".bat", 910, 606, 48, 24, (gui::Horz::Repos, gui::Vert::Repos));
    let btn_exp_ps1 = btn(&wnd, ".ps1", 962, 606, 48, 24, (gui::Horz::Repos, gui::Vert::Repos));

    // Bottom StatusBar
    let status_bar = gui::StatusBar::new(
        &wnd,
        &[
            gui::SbPart::Proportional(2),
            gui::SbPart::Fixed(gui::dpi_x(185)),
            gui::SbPart::Fixed(gui::dpi_x(180)),
            gui::SbPart::Fixed(gui::dpi_x(210)),
        ],
    );

    let app = Win32App {
        wnd,
        src_edit,
        btn_src_browse,
        btn_swap,
        dst_edit,
        btn_dst_browse,
        files_edit,
        preset_combo,
        btn_apply_preset,
        profile_combo,
        btn_load_prof,
        btn_save_prof,
        btn_del_prof,
        btn_dry_run,
        btn_run_job,
        btn_queue_add,
        btn_stop_job,
        tab,
        tab_pages,
        designer,
        copy_pg,
        sel_pg,
        perf_pg,
        log_pg,
        console_pg,
        batch_pg,
        cmd_edit,
        btn_copy_cmd,
        btn_exp_rcj,
        btn_exp_bat,
        btn_exp_ps1,
        status_bar,
        state,
        suppress_sync: Arc::new(AtomicBool::new(false)),
    };

    app.register_events();
    app.wnd
        .run_main(None)
        .map_err(|e| anyhow::anyhow!("Win32 message loop error: {e}"))?;
    Ok(())
}
