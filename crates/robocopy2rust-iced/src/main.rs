#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod app;
mod message;
mod views;

use app::App;
use guap_gui_iced::run_iced_cockpit;
use guap_table::GuapShellMode;
use robocopy2rust_core::init_logging;
use robocopy2rust_report::RobocopyWorkbenchHost;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchArgs {
    pub source: Option<String>,
    pub dest: Option<String>,
    pub rcj: Option<PathBuf>,
    pub profile: Option<String>,
    pub cockpit: bool,
}

pub fn parse_launch_args_from<I>(args: I) -> LaunchArgs
where
    I: IntoIterator<Item = String>,
{
    let mut out = LaunchArgs::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--source" => {
                if let Some(s) = iter.next() {
                    out.source = Some(s);
                }
            }
            "--dest" => {
                if let Some(d) = iter.next() {
                    out.dest = Some(d);
                }
            }
            "--rcj" => {
                if let Some(r) = iter.next() {
                    out.rcj = Some(PathBuf::from(r));
                }
            }
            "--profile" => {
                if let Some(p) = iter.next() {
                    out.profile = Some(p);
                }
            }
            "--cockpit" => out.cockpit = true,
            "--help" | "-h" => {
                println!(
                    "robocopy2rust-iced [--source DIR] [--dest DIR] [--rcj FILE] [--profile NAME] [--cockpit]\n\
                     Launch the cross-platform Iced desktop console for robocopy2rust (Linux, macOS, Windows)."
                );
                std::process::exit(0);
            }
            "--version" | "-V" => {
                println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            other if !other.starts_with('-') && other.to_ascii_lowercase().ends_with(".rcj") && out.rcj.is_none() => {
                out.rcj = Some(PathBuf::from(other));
            }
            _ => {}
        }
    }
    out
}

const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/icon_32x32.rgba");

fn main() -> iced::Result {
    let _ = init_logging("warn", None);
    let launch = parse_launch_args_from(std::env::args().skip(1));
    if launch.cockpit {
        return run_iced_cockpit(
            RobocopyWorkbenchHost::default(),
            GuapShellMode::StandaloneSuite,
            "robocopy2rust — Robocopy Dual-GUI & Audit Suite",
        );
    }
    let icon = iced::window::icon::from_rgba(APP_ICON_RGBA.to_vec(), 32, 32).ok();

    iced::application(move || App::new(launch.clone()), App::update, App::view)
        .title(App::title)
        .theme(App::theme)
        .subscription(App::subscription)
        .window(iced::window::Settings {
            size: iced::Size::new(1360.0, 840.0),
            position: iced::window::Position::Centered,
            icon,
            ..Default::default()
        })
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use guap_gui_iced::IcedCockpitApp;
    use guap_table::UiPolicyPosture;

    #[test]
    fn parses_launch_args_with_cockpit_flag() {
        let parsed = parse_launch_args_from(
            ["--source", "C:\\src", "--dest", "D:\\dst", "--cockpit"]
                .into_iter()
                .map(str::to_string),
        );
        assert!(parsed.cockpit);
        assert_eq!(parsed.source.as_deref(), Some("C:\\src"));
        assert_eq!(parsed.dest.as_deref(), Some("D:\\dst"));
    }

    #[test]
    fn standalone_cockpit_initializes_robocopy_host_with_dry_run_posture() {
        let app = IcedCockpitApp::new(RobocopyWorkbenchHost::default(), GuapShellMode::StandaloneSuite);
        assert!(!app.state().ai_drawer_open);
        assert_eq!(app.state().selected_suite, "robocopy2rust");
        assert_eq!(app.state().selected_tool, "robocopy2rust.diagnostics");
        assert_eq!(app.state().effective_policy(), UiPolicyPosture::DryRunOnly);
    }
}
