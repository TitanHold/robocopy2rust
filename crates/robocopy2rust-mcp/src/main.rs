#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process;

use robocopy2rust_mcp::{PolicyMode, SERVER_NAME, SERVER_VERSION, get_tools_manifest, serve_stdio_with_rollback_dir};

#[derive(Debug, PartialEq, Eq)]
enum ParsedArgs {
    Help,
    Version,
    Tools,
    Serve {
        policy: PolicyMode,
        rollback_dir: Option<PathBuf>,
        log_level: String,
    },
}

fn parse_args<I, S>(args: I) -> Result<ParsedArgs, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut show_tools = false;
    let mut dry_run_only = false;
    let mut allow_mutating = false;
    let mut rollback_dir: Option<PathBuf> = None;
    let mut log_level = "warn".to_string();
    let mut iter = args.into_iter().map(Into::into);

    while let Some(arg) = iter.next() {
        if let Some(val) = arg.strip_prefix("--rollback-dir=") {
            if val.trim().is_empty() {
                return Err("--rollback-dir requires a non-empty directory path".to_string());
            }
            rollback_dir = Some(PathBuf::from(val));
            continue;
        }
        match arg.as_str() {
            "--tools" => show_tools = true,
            "--dry-run-only" => dry_run_only = true,
            "--allow-mutating" => allow_mutating = true,
            "--rollback-dir" => match iter.next() {
                Some(val) if !val.trim().is_empty() => rollback_dir = Some(PathBuf::from(val)),
                _ => return Err("--rollback-dir requires a non-empty directory path".to_string()),
            },
            "--log-level" => {
                if let Some(lvl) = iter.next() {
                    log_level = lvl;
                }
            }
            "--help" | "-h" => return Ok(ParsedArgs::Help),
            "--version" | "-V" => return Ok(ParsedArgs::Version),
            _ => {}
        }
    }

    if show_tools {
        return Ok(ParsedArgs::Tools);
    }

    if allow_mutating && dry_run_only {
        return Err("--dry-run-only and --allow-mutating cannot be used together".to_string());
    }

    Ok(ParsedArgs::Serve {
        policy: PolicyMode::from_flags(allow_mutating, dry_run_only),
        rollback_dir,
        log_level,
    })
}

fn main() {
    match parse_args(std::env::args().skip(1)) {
        Ok(ParsedArgs::Help) => {
            println!(
                "{SERVER_NAME} {SERVER_VERSION}\n\
                 Model Context Protocol (MCP) JSON-RPC 2.0 stdio server for robocopy2rust\n\n\
                 USAGE:\n\
                   {SERVER_NAME} [OPTIONS]\n\n\
                 OPTIONS:\n\
                   --tools                  Print available MCP tools in JSON schema format and exit\n\
                   --dry-run-only           Permit dry-run previews on mutating tools (requires dry_run=true per call; never applies changes)\n\
                   --allow-mutating         Permit mutating tools (run, report, profiles save/delete) with confirm_destructive=true [default: ReadOnlyOnly]\n\
                   --rollback-dir <PATH>    Persist issued rollback receipts across MCP server processes (0700 dir, 0600 files)\n\
                   --log-level <LEVEL>      Log level filter sent to stderr [default: warn]\n\
                   -h, --help               Print help\n\
                   -V, --version            Print version"
            );
            process::exit(0);
        }
        Ok(ParsedArgs::Version) => {
            println!("{SERVER_NAME} {SERVER_VERSION}");
            process::exit(0);
        }
        Ok(ParsedArgs::Tools) => {
            let manifest = get_tools_manifest();
            println!("{}", serde_json::to_string_pretty(&manifest).unwrap_or_default());
            process::exit(0);
        }
        Ok(ParsedArgs::Serve {
            policy,
            rollback_dir,
            log_level,
        }) => {
            let _ = robocopy2rust_core::logging::init_logging(&log_level, None);
            if let Err(e) = serve_stdio_with_rollback_dir(policy, rollback_dir.as_deref()) {
                eprintln!("robocopy2rust-mcp fatal error: {e}");
                process::exit(1);
            }
        }
        Err(msg) => {
            eprintln!("{SERVER_NAME}: {msg}");
            process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_args_supports_rollback_dir_and_rejects_invalid_combinations() {
        assert_eq!(
            parse_args(Vec::<&str>::new()),
            Ok(ParsedArgs::Serve {
                policy: PolicyMode::ReadOnlyOnly,
                rollback_dir: None,
                log_level: "warn".to_string(),
            })
        );

        assert_eq!(
            parse_args([
                "--allow-mutating",
                "--rollback-dir",
                "/tmp/rb-dir",
                "--log-level",
                "info"
            ]),
            Ok(ParsedArgs::Serve {
                policy: PolicyMode::AllowMutating,
                rollback_dir: Some(PathBuf::from("/tmp/rb-dir")),
                log_level: "info".to_string(),
            })
        );

        assert_eq!(
            parse_args(["--dry-run-only", "--rollback-dir=/tmp/rb-eq"]),
            Ok(ParsedArgs::Serve {
                policy: PolicyMode::DryRunOnly,
                rollback_dir: Some(PathBuf::from("/tmp/rb-eq")),
                log_level: "warn".to_string(),
            })
        );

        assert!(parse_args(["--rollback-dir"]).is_err());
        assert!(parse_args(["--rollback-dir="]).is_err());
        assert!(parse_args(["--rollback-dir", "   "]).is_err());
        assert!(parse_args(["--dry-run-only", "--allow-mutating"]).is_err());
    }
}
