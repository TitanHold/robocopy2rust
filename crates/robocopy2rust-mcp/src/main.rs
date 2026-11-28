#![forbid(unsafe_code)]

use robocopy2rust_mcp::{PolicyMode, SERVER_NAME, SERVER_VERSION, get_tools_manifest, run_stdio_server_with_policy};
use std::process;

fn main() {
    let mut show_tools = false;
    let mut dry_run_only = false;
    let mut allow_mutating = false;
    let mut log_level = "warn".to_string();
    let mut args = std::env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--tools" => show_tools = true,
            "--dry-run-only" => dry_run_only = true,
            "--allow-mutating" => allow_mutating = true,
            "--log-level" => {
                if let Some(lvl) = args.next() {
                    log_level = lvl;
                }
            }
            "--help" | "-h" => {
                println!(
                    "{SERVER_NAME} {SERVER_VERSION}\n\
                     Model Context Protocol (MCP) JSON-RPC 2.0 stdio server for robocopy2rust\n\n\
                     USAGE:\n\
                       {SERVER_NAME} [OPTIONS]\n\n\
                     OPTIONS:\n\
                       --tools              Print available MCP tools in JSON schema format and exit\n\
                       --dry-run-only       Permit dry-run previews on mutating tools (requires dry_run=true per call; never applies changes)\n\
                       --allow-mutating     Permit mutating tools (run, report, profiles save/delete) with confirm_destructive=true [default: ReadOnlyOnly]\n\
                       --log-level <LEVEL>  Log level filter sent to stderr [default: warn]\n\
                       -h, --help           Print help\n\
                       -V, --version        Print version"
                );
                process::exit(0);
            }
            "--version" | "-V" => {
                println!("{SERVER_NAME} {SERVER_VERSION}");
                process::exit(0);
            }
            _ => {}
        }
    }

    if show_tools {
        let manifest = get_tools_manifest();
        println!("{}", serde_json::to_string_pretty(&manifest).unwrap_or_default());
        process::exit(0);
    }

    if allow_mutating && dry_run_only {
        eprintln!("{SERVER_NAME}: --dry-run-only and --allow-mutating cannot be used together");
        process::exit(2);
    }

    let policy = if allow_mutating {
        PolicyMode::AllowMutating
    } else if dry_run_only {
        PolicyMode::DryRunOnly
    } else {
        PolicyMode::ReadOnlyOnly
    };
    let _ = robocopy2rust_core::logging::init_logging(&log_level, None);
    if let Err(e) = run_stdio_server_with_policy(policy) {
        eprintln!("robocopy2rust-mcp fatal error: {e}");
        process::exit(1);
    }
}
