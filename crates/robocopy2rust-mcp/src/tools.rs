use std::path::Path;

use guap_mcp::RollbackSnapshot;
use robocopy2rust_core::{
    ProfileStore, RobocopyJob, ScheduleCadence, ScheduleSpec, ValidationSeverity, build_args, build_batch_script,
    build_powershell_script, builtin_presets, decode_exit_code, find_preset, format_command_line, parse_command_line,
    parse_rcj, serialize_rcj, try_build_schtasks_command, validate_job,
};
use robocopy2rust_report::{ReportFormat, parse_log_file_to_run_result, write_report};
use robocopy2rust_runner::{CancelToken, detect_environment, run_job_blocking};
use serde_json::{Value, json};

use crate::rollback::{build_profiles_snapshot, build_report_snapshot, profile_store_from_args};

pub(crate) fn resolve_raw_job_from_args(args: &Value) -> Result<RobocopyJob, String> {
    let mut job = if args.get("job").is_some_and(Value::is_object) {
        serde_json::from_value::<RobocopyJob>(args["job"].clone()).map_err(|e| format!("Invalid job JSON: {e}"))?
    } else if let Some(cmd) = args["command"].as_str() {
        parse_command_line(cmd).job
    } else if let Some(preset_name) = args["preset"].as_str() {
        find_preset(preset_name)
            .ok_or_else(|| format!("Unknown preset: {preset_name}"))?
            .job
    } else {
        RobocopyJob::default()
    };

    if let Some(src) = args["source"].as_str()
        && !src.trim().is_empty()
    {
        job.source = src.trim().to_string();
    }
    if let Some(dst) = args["destination"].as_str()
        && !dst.trim().is_empty()
    {
        job.destination = dst.trim().to_string();
    }
    if let Some(arr) = args["file_specs"].as_array() {
        let specs: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(str::trim))
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if !specs.is_empty() {
            job.file_specs = specs;
        }
    }
    Ok(job)
}

fn validate_no_errors(job: &RobocopyJob, context: &str) -> Result<(), String> {
    let errors: Vec<_> = validate_job(job)
        .into_iter()
        .filter(|f| f.severity == ValidationSeverity::Error)
        .collect();
    if !errors.is_empty() {
        return Err(format!(
            "Job validation errors prevented {context}: {}",
            serde_json::to_string(&errors).unwrap_or_default()
        ));
    }
    Ok(())
}

pub fn call_tool(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "robocopy2rust_environment" => {
            let env = detect_environment();
            serde_json::to_value(env).map_err(|e| e.to_string())
        }
        "robocopy2rust_presets" => {
            let presets = builtin_presets();
            serde_json::to_value(presets).map_err(|e| e.to_string())
        }
        "robocopy2rust_build_command" => {
            let mut job = resolve_raw_job_from_args(args)?;
            if args["dry_run"].as_bool() == Some(true) {
                job = job.with_list_only();
            }
            let findings = validate_job(&job);
            let cmd = format_command_line(&job);
            let argv = build_args(&job);
            let include_scripts = args["include_scripts"].as_bool().unwrap_or(false);
            let rcj = if include_scripts {
                Some(serialize_rcj(&job))
            } else {
                None
            };
            let bat = if include_scripts {
                Some(build_batch_script(&job))
            } else {
                None
            };
            let ps1 = if include_scripts {
                Some(build_powershell_script(&job))
            } else {
                None
            };
            let schtasks = match args["task_name"].as_str() {
                Some(tn) => {
                    let cadence = match args["cadence"]
                        .as_str()
                        .unwrap_or("daily")
                        .to_ascii_lowercase()
                        .as_str()
                    {
                        "weekly" => ScheduleCadence::Weekly,
                        "hourly" => ScheduleCadence::Hourly,
                        "onstart" => ScheduleCadence::OnStart,
                        "onlogon" => ScheduleCadence::OnLogon,
                        _ => ScheduleCadence::Daily,
                    };
                    let spec = ScheduleSpec {
                        cadence,
                        start_time: args["start_time"].as_str().unwrap_or("02:00").to_string(),
                        days: args["days"].as_str().map(str::to_string),
                        run_highest: true,
                    };
                    Some(try_build_schtasks_command(tn, &cmd, &spec)?)
                }
                None => None,
            };

            Ok(json!({
                "command_line": cmd,
                "args": argv,
                "destructive": job.has_destructive_flags(),
                "findings": findings,
                "job": job,
                "rcj": rcj,
                "batch_script": bat,
                "powershell_script": ps1,
                "schtasks": schtasks,
            }))
        }
        "robocopy2rust_parse_command" => {
            if let Some(rcj_path) = args["rcj_path"].as_str() {
                use std::io::Read;
                const MAX_RCJ_BYTES: u64 = 4 * 1024 * 1024;
                let meta = std::fs::metadata(rcj_path).map_err(|e| format!("Failed reading .rcj '{rcj_path}': {e}"))?;
                if !meta.file_type().is_file() {
                    return Err(format!(".rcj path '{rcj_path}' is not a regular file"));
                }
                if meta.len() > MAX_RCJ_BYTES {
                    return Err(format!(".rcj file '{rcj_path}' exceeds maximum allowed size (4 MiB)"));
                }
                let file =
                    std::fs::File::open(rcj_path).map_err(|e| format!("Failed reading .rcj '{rcj_path}': {e}"))?;
                let mut bytes = Vec::with_capacity(meta.len().min(MAX_RCJ_BYTES) as usize);
                file.take(MAX_RCJ_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| format!("Failed reading .rcj '{rcj_path}': {e}"))?;
                if (bytes.len() as u64) > MAX_RCJ_BYTES {
                    return Err(format!(".rcj file '{rcj_path}' exceeds maximum allowed size (4 MiB)"));
                }
                let (job, warnings) = parse_rcj(&bytes).map_err(|e| e.to_string())?;
                let findings = validate_job(&job);
                return Ok(json!({
                    "command_line": format_command_line(&job),
                    "warnings": warnings,
                    "findings": findings,
                    "job": job,
                }));
            }
            let raw = args["command"]
                .as_str()
                .ok_or("Provide either 'command' or 'rcj_path'")?;
            let parsed = parse_command_line(raw);
            let findings = validate_job(&parsed.job);
            Ok(json!({
                "command_line": format_command_line(&parsed.job),
                "warnings": parsed.warnings,
                "findings": findings,
                "job": parsed.job,
            }))
        }
        "robocopy2rust_decode_exit_code" => {
            let raw_code = args["code"].as_i64().ok_or("Missing required integer 'code'")?;
            let code = i32::try_from(raw_code).map_err(|_| format!("Exit code {raw_code} is out of i32 range"))?;
            let info = decode_exit_code(code);
            serde_json::to_value(info).map_err(|e| e.to_string())
        }
        "robocopy2rust_profiles" => {
            let action = args["action"].as_str().ok_or("Missing required string 'action'")?;
            let store = match args["store_dir"].as_str() {
                Some(dir) if !dir.trim().is_empty() => ProfileStore::with_dir(dir),
                _ => ProfileStore::default_store(),
            };
            match action {
                "list" => {
                    let profiles = store.load_profiles().map_err(|e| e.to_string())?;
                    serde_json::to_value(profiles).map_err(|e| e.to_string())
                }
                "get" => {
                    let name = args["name"].as_str().ok_or("Missing 'name' for get")?;
                    let profile = store
                        .find_profile(name)
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| format!("Profile not found: {name}"))?;
                    serde_json::to_value(profile).map_err(|e| e.to_string())
                }
                "save" => {
                    let name = args["name"].as_str().ok_or("Missing 'name' for save")?;
                    let desc = args["description"].as_str().unwrap_or("");
                    let job = if args.get("job").is_some_and(Value::is_object) {
                        serde_json::from_value::<RobocopyJob>(args["job"].clone())
                            .map_err(|e| format!("Invalid job JSON: {e}"))?
                    } else {
                        RobocopyJob::default()
                    };
                    let snapshot = build_profiles_snapshot(&store, "save", name)?;
                    let profiles = store.upsert_profile(name, desc, job).map_err(|e| e.to_string())?;
                    Ok(json!({
                        "profiles": profiles,
                        "rollback_snapshot": snapshot,
                    }))
                }
                "delete" => {
                    let name = args["name"].as_str().ok_or("Missing 'name' for delete")?;
                    let snapshot = build_profiles_snapshot(&store, "delete", name)?;
                    let (removed, profiles) = store.delete_profile(name).map_err(|e| e.to_string())?;
                    Ok(json!({
                        "removed": removed,
                        "profiles": profiles,
                        "rollback_snapshot": snapshot,
                    }))
                }
                other => Err(format!("Unsupported profiles action: {other}")),
            }
        }
        "robocopy2rust_dry_run" => {
            let raw_job = resolve_raw_job_from_args(args)?;
            validate_no_errors(&raw_job, "dry-run")?;
            let job = raw_job.with_list_only();
            validate_no_errors(&job, "dry-run")?;
            let res = run_job_blocking(&job, None, &CancelToken::new()).map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "robocopy2rust_run" => {
            let raw_job = resolve_raw_job_from_args(args)?;
            validate_no_errors(&raw_job, "execution")?;
            let dry_run = args["dry_run"].as_bool().unwrap_or(false);
            let job = if dry_run {
                let safe = raw_job.with_list_only();
                validate_no_errors(&safe, "execution")?;
                safe
            } else {
                raw_job
            };
            let confirm_destructive = args["confirm_destructive"].as_bool().unwrap_or(false);
            if job.has_destructive_flags() && !confirm_destructive {
                let flags = job.destructive_switch_names().join(", ");
                return Err(format!(
                    "SAFETY REFUSAL: Job includes destructive flag(s) ({flags}). Re-run with robocopy2rust_dry_run first or set confirm_destructive=true."
                ));
            }
            let command_line = format_command_line(&job);
            let res = run_job_blocking(&job, None, &CancelToken::new()).map_err(|e| e.to_string())?;
            let snapshot = RollbackSnapshot::non_restorable(
                "robocopy2rust_run",
                &job.destination,
                json!({
                    "source": job.source,
                    "destination": job.destination,
                    "dry_run": dry_run,
                    "command_line": command_line,
                }),
                "Live robocopy file transfers are not automatically reversible",
            );
            let mut val = serde_json::to_value(res).map_err(|e| e.to_string())?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "rollback_snapshot".to_string(),
                    serde_json::to_value(snapshot).map_err(|e| e.to_string())?,
                );
            }
            Ok(val)
        }
        "robocopy2rust_report" => {
            let out_str = args["output"].as_str().ok_or("Missing required string 'output'")?;
            let fmt_str = args["format"].as_str().unwrap_or("html");
            let format = ReportFormat::parse(fmt_str).map_err(|e| e.to_string())?;

            let result = if let Some(log_path) = args["log_path"].as_str() {
                parse_log_file_to_run_result(Path::new(log_path)).map_err(|e| e.to_string())?
            } else {
                let raw_job = resolve_raw_job_from_args(args)?;
                validate_no_errors(&raw_job, "report dry-run")?;
                let job = raw_job.with_list_only();
                validate_no_errors(&job, "report dry-run")?;
                run_job_blocking(&job, None, &CancelToken::new()).map_err(|e| e.to_string())?
            };

            let (_, snapshot) = build_report_snapshot(format, fmt_str, Path::new(out_str), false)?;
            let written = write_report(&result, format, Path::new(out_str)).map_err(|e| e.to_string())?;
            Ok(json!({
                "status": "success",
                "files_written": written,
                "exit_code": result.exit_code,
                "log_sha256": result.log_sha256,
                "rollback_snapshot": snapshot,
            }))
        }
        other => Err(format!("Unknown robocopy2rust MCP tool: {other}")),
    }
}

pub(crate) fn build_mutating_preview(tool_name: &str, exec_args: &Value) -> Result<Value, String> {
    match tool_name {
        "robocopy2rust_profiles" => {
            let action = exec_args["action"].as_str().unwrap_or("");
            let store = profile_store_from_args(exec_args);
            let snapshot = if let Some(name) = exec_args["name"].as_str().filter(|s| !s.trim().is_empty()) {
                build_profiles_snapshot(&store, action, name)?
            } else {
                RollbackSnapshot::non_restorable(
                    "robocopy2rust_profiles",
                    "",
                    json!({ "operation": action }),
                    "Missing profile 'name'",
                )
            };
            Ok(json!({
                "dry_run": true,
                "tool": tool_name,
                "applied": false,
                "arguments": exec_args,
                "rollback_snapshot": snapshot,
            }))
        }
        "robocopy2rust_report" => {
            let out_str = exec_args["output"].as_str().ok_or("Missing required string 'output'")?;
            let fmt_str = exec_args["format"].as_str().unwrap_or("html");
            let format = ReportFormat::parse(fmt_str).map_err(|e| e.to_string())?;
            let (planned_files, snapshot) = build_report_snapshot(format, fmt_str, Path::new(out_str), true)?;
            Ok(json!({
                "dry_run": true,
                "tool": tool_name,
                "applied": false,
                "arguments": exec_args,
                "planned_files": planned_files,
                "rollback_snapshot": snapshot,
            }))
        }
        _ => Ok(json!({
            "dry_run": true,
            "tool": tool_name,
            "applied": false,
            "arguments": exec_args,
        })),
    }
}
