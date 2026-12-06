#![forbid(unsafe_code)]

pub use guap_mcp::PolicyMode;
use guap_mcp::{JsonRpcError, PolicyGate, RollbackSnapshot, validate_against_schema};
use robocopy2rust_core::{
    ProfileStore, RobocopyJob, SavedProfile, ScheduleCadence, ScheduleSpec, ValidationSeverity, build_args,
    build_batch_script, build_powershell_script, builtin_presets, decode_exit_code, encode_hex_lower, find_preset,
    format_command_line, parse_command_line, parse_rcj, serialize_rcj, try_build_schtasks_command, validate_job,
};
use robocopy2rust_report::{ReportFormat, parse_log_file_to_run_result, write_report};
use robocopy2rust_runner::{CancelToken, detect_environment, run_job_blocking};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use tracing::{debug, error, info};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SERVER_NAME: &str = "robocopy2rust-mcp";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_ROLLBACK_FILE_BYTES: usize = 4 * 1024 * 1024;

pub fn get_tools_manifest() -> Value {
    json!([
        {
            "name": "robocopy2rust_environment",
            "description": "Detect host OS, Robocopy executable availability, and configuration directory.",
            "annotations": { "readOnlyHint": true, "destructiveHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "robocopy2rust_presets",
            "description": "List all built-in Robocopy presets (safe backup, mirror, dry-run, NVMe, WAN, enterprise, move, LFSM).",
            "annotations": { "readOnlyHint": true, "destructiveHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "robocopy2rust_build_command",
            "description": "Build a validated Robocopy command line plus optional .rcj, .bat, .ps1, and Windows Task Scheduler schtasks commands.",
            "annotations": { "readOnlyHint": true, "destructiveHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job": { "type": "object", "description": "Optional full RobocopyJob JSON object" },
                    "command": { "type": "string", "description": "Optional raw robocopy command-line string" },
                    "preset": { "type": "string", "description": "Optional built-in preset ID or name" },
                    "source": { "type": "string", "description": "Source directory path" },
                    "destination": { "type": "string", "description": "Destination directory path" },
                    "file_specs": { "type": "array", "items": { "type": "string" } },
                    "dry_run": { "type": "boolean", "description": "Enable /L list-only mode" },
                    "include_scripts": { "type": "boolean", "description": "Include .rcj, .bat, and .ps1 outputs" },
                    "task_name": { "type": "string", "description": "Optional Task Scheduler task name to generate schtasks command" },
                    "cadence": { "type": "string", "description": "Schedule cadence: daily, weekly, hourly, onstart, onlogon" },
                    "start_time": { "type": "string", "description": "HH:MM start time (default 02:00)" },
                    "days": { "type": "string", "description": "Optional weekly schedule days (* or MON..SUN)" }
                }
            }
        },
        {
            "name": "robocopy2rust_parse_command",
            "description": "Parse a raw Robocopy command line or an .rcj job file path into a structured RobocopyJob and validation diagnostics.",
            "annotations": { "readOnlyHint": true, "destructiveHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "Raw robocopy command-line string" },
                    "rcj_path": { "type": "string", "description": "Path to a .rcj Robocopy job file" }
                }
            }
        },
        {
            "name": "robocopy2rust_decode_exit_code",
            "description": "Decode a Robocopy bitmask exit code (0-16) into severity, success boolean, and bit descriptions.",
            "annotations": { "readOnlyHint": true, "destructiveHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "code": { "type": "integer", "description": "Robocopy exit code (0..=16)" }
                },
                "required": ["code"]
            }
        },
        {
            "name": "robocopy2rust_profiles",
            "description": "Manage saved persistent Robocopy job profiles (list, get, save, delete). Mutating actions (save, delete) require AllowMutating policy and confirm_destructive=true.",
            "annotations": { "readOnlyHint": false, "destructiveHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "save", "delete"] },
                    "name": { "type": "string", "description": "Profile name or ID" },
                    "description": { "type": "string", "description": "Profile description for save" },
                    "job": { "type": "object", "description": "RobocopyJob JSON object for save" },
                    "store_dir": { "type": "string", "description": "Optional custom profile storage directory" },
                    "dry_run": { "type": "boolean", "description": "Preview save/delete without modifying disk" },
                    "confirm_destructive": { "type": "boolean", "description": "Must be true for save/delete under AllowMutating policy" }
                },
                "required": ["action"]
            }
        },
        {
            "name": "robocopy2rust_dry_run",
            "description": "Run a safe non-destructive /L list-only Robocopy simulation and return parsed summary counts and file actions.",
            "annotations": { "readOnlyHint": true, "destructiveHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job": { "type": "object" },
                    "command": { "type": "string" },
                    "source": { "type": "string" },
                    "destination": { "type": "string" },
                    "preset": { "type": "string" },
                    "file_specs": { "type": "array", "items": { "type": "string" } },
                    "dry_run": { "type": "boolean", "description": "Optional dry-run flag (always executes with /L)" }
                }
            }
        },
        {
            "name": "robocopy2rust_run",
            "description": "Execute a Robocopy job on the host OS. Mutating tool: requires AllowMutating policy and confirm_destructive=true (or dry_run=true preview).",
            "annotations": { "readOnlyHint": false, "destructiveHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job": { "type": "object" },
                    "command": { "type": "string" },
                    "source": { "type": "string" },
                    "destination": { "type": "string" },
                    "preset": { "type": "string" },
                    "file_specs": { "type": "array", "items": { "type": "string" } },
                    "dry_run": { "type": "boolean", "description": "Run /L list-only preview instead of live execution" },
                    "confirm_destructive": { "type": "boolean", "description": "Explicitly confirm live/destructive execution under AllowMutating policy" }
                }
            }
        },
        {
            "name": "robocopy2rust_report",
            "description": "Generate an air-gapped offline HTML, JSON, or Markdown audit report on disk from a Robocopy log file or dry-run job. Requires AllowMutating policy and confirm_destructive=true.",
            "annotations": { "readOnlyHint": false, "destructiveHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "log_path": { "type": "string", "description": "Path to existing Robocopy log file" },
                    "output": { "type": "string", "description": "Output file path or directory when format is 'all'" },
                    "format": { "type": "string", "description": "html, json, markdown, or all" },
                    "job": { "type": "object", "description": "Optional job to dry-run if log_path is omitted" },
                    "command": { "type": "string", "description": "Optional raw robocopy command-line string" },
                    "preset": { "type": "string", "description": "Optional built-in preset ID or name" },
                    "source": { "type": "string" },
                    "destination": { "type": "string" },
                    "file_specs": { "type": "array", "items": { "type": "string" } },
                    "dry_run": { "type": "boolean", "description": "Preview report plan without writing files" },
                    "confirm_destructive": { "type": "boolean", "description": "Must be true to write report files under AllowMutating policy" }
                },
                "required": ["output"]
            }
        }
    ])
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProfileRollbackState {
    operation: String,
    store_dir: String,
    profiles_path: String,
    name: String,
    existed: bool,
    #[serde(default = "default_true")]
    profiles_file_existed: bool,
    #[serde(default = "default_true")]
    store_dir_existed: bool,
    previous_profile: Option<SavedProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReportFileSnapshot {
    path: String,
    existed_before: bool,
    prior_bytes_hex: Option<String>,
    #[serde(default)]
    oversized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReportRollbackState {
    format: String,
    output: String,
    bundle_dir: Option<String>,
    #[serde(default = "default_true")]
    bundle_dir_existed: bool,
    files: Vec<ReportFileSnapshot>,
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
    let bytes = hex.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err("invalid hex string length".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let (chunks, _) = bytes.as_chunks::<2>();
    for pair in chunks {
        let hi = match pair[0] {
            b'0'..=b'9' => pair[0] - b'0',
            b'a'..=b'f' => pair[0] - b'a' + 10,
            b'A'..=b'F' => pair[0] - b'A' + 10,
            _ => return Err("invalid hex character".to_string()),
        };
        let lo = match pair[1] {
            b'0'..=b'9' => pair[1] - b'0',
            b'a'..=b'f' => pair[1] - b'a' + 10,
            b'A'..=b'F' => pair[1] - b'A' + 10,
            _ => return Err("invalid hex character".to_string()),
        };
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn profile_store_from_args(args: &Value) -> ProfileStore {
    match args["store_dir"].as_str() {
        Some(dir) if !dir.trim().is_empty() => ProfileStore::with_dir(dir),
        _ => ProfileStore::default_store(),
    }
}

fn build_profiles_snapshot(store: &ProfileStore, operation: &str, name: &str) -> Result<RollbackSnapshot, String> {
    let prior = store.find_profile(name).map_err(|e| e.to_string())?;
    let existed = prior.is_some();
    let profiles_file_existed = store.profiles_path().is_file();
    let store_dir_existed = store.root_dir().is_dir();
    let restorable = match operation {
        "save" => true,
        "delete" => existed,
        _ => false,
    };
    let restore_hint = match (operation, existed) {
        ("save", true) => format!("Restore overwritten profile '{name}' to its previous definition"),
        ("save", false) => format!("Remove newly created profile '{name}'"),
        ("delete", true) => format!("Restore deleted profile '{name}'"),
        ("delete", false) => format!("Profile '{name}' did not exist; no state changed"),
        _ => format!("Unsupported profile operation '{operation}'"),
    };
    let state = ProfileRollbackState {
        operation: operation.to_string(),
        store_dir: store.root_dir().display().to_string(),
        profiles_path: store.profiles_path().display().to_string(),
        name: name.to_string(),
        existed,
        profiles_file_existed,
        store_dir_existed,
        previous_profile: prior,
    };
    let before_state = serde_json::to_value(state).map_err(|e| e.to_string())?;
    Ok(RollbackSnapshot::new(
        "robocopy2rust_profiles",
        name,
        before_state,
        restore_hint,
        restorable,
    ))
}

fn planned_report_paths(format: ReportFormat, output: &Path) -> (Vec<PathBuf>, Option<PathBuf>) {
    match format {
        ReportFormat::Html | ReportFormat::Json | ReportFormat::Markdown | ReportFormat::Csv | ReportFormat::Tsv => {
            (vec![output.to_path_buf()], None)
        }
        ReportFormat::All => {
            let dir = if output.extension().is_some() {
                output.parent().unwrap_or_else(|| Path::new("."))
            } else {
                output
            };
            let dir = if dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                dir
            };
            let stem = output
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|_| output.extension().is_some())
                .unwrap_or("robocopy2rust_report");

            let files = vec![
                dir.join(format!("{stem}.html")),
                dir.join(format!("{stem}.json")),
                dir.join(format!("{stem}.md")),
                dir.join(format!("{stem}.custody.json")),
            ];
            (files, Some(dir.to_path_buf()))
        }
    }
}

fn build_report_snapshot(
    format: ReportFormat,
    fmt_str: &str,
    output: &Path,
) -> Result<(Vec<String>, RollbackSnapshot), String> {
    let (planned_paths, bundle_dir) = planned_report_paths(format, output);
    let bundle_dir_existed = bundle_dir.as_ref().is_none_or(|d| d.exists());
    let mut files = Vec::with_capacity(planned_paths.len());
    let mut planned_strings = Vec::with_capacity(planned_paths.len());
    let mut restorable = true;
    let mut oversized_paths = Vec::new();

    for path in &planned_paths {
        let p_str = path.display().to_string();
        planned_strings.push(p_str.clone());
        if path.is_file() {
            let meta = std::fs::metadata(path).map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
            if meta.len() > MAX_ROLLBACK_FILE_BYTES as u64 {
                restorable = false;
                oversized_paths.push(p_str.clone());
                files.push(ReportFileSnapshot {
                    path: p_str,
                    existed_before: true,
                    prior_bytes_hex: None,
                    oversized: true,
                });
            } else {
                let bytes = std::fs::read(path).map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
                files.push(ReportFileSnapshot {
                    path: p_str,
                    existed_before: true,
                    prior_bytes_hex: Some(encode_hex_lower(&bytes)),
                    oversized: false,
                });
            }
        } else if path.exists() {
            restorable = false;
            oversized_paths.push(p_str.clone());
            files.push(ReportFileSnapshot {
                path: p_str,
                existed_before: true,
                prior_bytes_hex: None,
                oversized: false,
            });
        } else {
            files.push(ReportFileSnapshot {
                path: p_str,
                existed_before: false,
                prior_bytes_hex: None,
                oversized: false,
            });
        }
    }

    let restore_hint = if restorable {
        format!(
            "Delete newly created report artifacts or restore {} overwritten file(s)",
            files.iter().filter(|f| f.existed_before).count()
        )
    } else {
        format!(
            "One or more existing target files exceed 4 MiB or are non-regular files: {}",
            oversized_paths.join(", ")
        )
    };

    let state = ReportRollbackState {
        format: fmt_str.to_string(),
        output: output.display().to_string(),
        bundle_dir: bundle_dir.map(|d| d.display().to_string()),
        bundle_dir_existed,
        files,
    };
    let before_state = serde_json::to_value(state).map_err(|e| e.to_string())?;
    let snapshot = RollbackSnapshot::new(
        "robocopy2rust_report",
        output.display().to_string(),
        before_state,
        restore_hint,
        restorable,
    );
    Ok((planned_strings, snapshot))
}

fn tool_input_schema(tool_name: &str) -> Option<Value> {
    let manifest = get_tools_manifest();
    manifest
        .as_array()?
        .iter()
        .find(|t| t.get("name").and_then(Value::as_str) == Some(tool_name))
        .and_then(|t| t.get("inputSchema").cloned())
}

fn tool_is_known(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "robocopy2rust_environment"
            | "robocopy2rust_presets"
            | "robocopy2rust_build_command"
            | "robocopy2rust_parse_command"
            | "robocopy2rust_decode_exit_code"
            | "robocopy2rust_profiles"
            | "robocopy2rust_dry_run"
            | "robocopy2rust_run"
            | "robocopy2rust_report"
    )
}

fn collect_rollback_write_paths(snapshot: &RollbackSnapshot) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if !snapshot.target.trim().is_empty() {
        paths.push(PathBuf::from(&snapshot.target));
    }
    fn walk(val: &Value, out: &mut Vec<PathBuf>) {
        match val {
            Value::Object(map) => {
                for (k, v) in map {
                    if matches!(
                        k.as_str(),
                        "store_dir" | "profiles_path" | "output" | "bundle_dir" | "path"
                    ) && let Some(s) = v.as_str()
                        && !s.trim().is_empty()
                    {
                        out.push(PathBuf::from(s));
                    } else {
                        walk(v, out);
                    }
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    walk(item, out);
                }
            }
            _ => {}
        }
    }
    walk(&snapshot.before_state, &mut paths);
    paths
}

fn parse_optional_bool_param(obj: &Value, key: &str) -> Result<bool, JsonRpcError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(JsonRpcError::invalid_params(format!("'{key}' must be a boolean"))),
    }
}

fn execute_profiles_rollback(snapshot: &RollbackSnapshot, dry_run: bool) -> Result<Value, JsonRpcError> {
    let state: ProfileRollbackState = serde_json::from_value(snapshot.before_state.clone())
        .map_err(|e| JsonRpcError::invalid_params(format!("invalid profiles rollback state: {e}")))?;
    if state.store_dir.trim().is_empty() || state.name.trim().is_empty() {
        return Err(JsonRpcError::invalid_params(
            "profiles rollback state requires non-empty 'store_dir' and 'name'",
        ));
    }
    if !matches!(state.operation.as_str(), "save" | "delete") {
        return Err(JsonRpcError::invalid_params(format!(
            "unsupported profiles rollback operation '{}'",
            state.operation
        )));
    }
    if (state.operation == "delete" || state.existed) && state.previous_profile.is_none() {
        return Err(JsonRpcError::invalid_params(
            "profiles rollback state missing 'previous_profile'",
        ));
    }

    if dry_run {
        return Ok(json!({
            "rolled_back": false,
            "dry_run": true,
            "snapshot_id": snapshot.snapshot_id,
            "action": snapshot.action,
            "target": snapshot.target,
            "operation": state.operation,
            "existed_before": state.existed,
            "profiles_path": state.profiles_path,
        }));
    }

    let store = ProfileStore::with_dir(&state.store_dir);
    match state.operation.as_str() {
        "save" => {
            if state.existed {
                let prev = state.previous_profile.expect("checked above");
                let mut list = store
                    .load_profiles()
                    .map_err(|e| JsonRpcError::internal_error(e.to_string()))?;
                list.retain(|p| !p.id.eq_ignore_ascii_case(&prev.id) && !p.name.eq_ignore_ascii_case(&prev.name));
                list.push(prev);
                list.sort_by_key(|a| a.name.to_ascii_lowercase());
                store
                    .save_profiles(&list)
                    .map_err(|e| JsonRpcError::internal_error(e.to_string()))?;
            } else {
                let (_, remaining) = store
                    .delete_profile(&state.name)
                    .map_err(|e| JsonRpcError::internal_error(e.to_string()))?;
                if remaining.is_empty() && !state.profiles_file_existed && store.profiles_path().is_file() {
                    std::fs::remove_file(store.profiles_path())
                        .map_err(|e| JsonRpcError::internal_error(e.to_string()))?;
                }
                if !state.store_dir_existed && store.root_dir().is_dir() {
                    let _ = std::fs::remove_dir(store.root_dir());
                }
            }
        }
        "delete" => {
            let prev = state.previous_profile.expect("checked above");
            let mut list = store
                .load_profiles()
                .map_err(|e| JsonRpcError::internal_error(e.to_string()))?;
            list.retain(|p| !p.id.eq_ignore_ascii_case(&prev.id) && !p.name.eq_ignore_ascii_case(&prev.name));
            list.push(prev);
            list.sort_by_key(|a| a.name.to_ascii_lowercase());
            store
                .save_profiles(&list)
                .map_err(|e| JsonRpcError::internal_error(e.to_string()))?;
        }
        _ => unreachable!(),
    }

    Ok(json!({
        "rolled_back": true,
        "dry_run": false,
        "snapshot_id": snapshot.snapshot_id,
        "action": snapshot.action,
        "target": snapshot.target,
        "operation": state.operation,
    }))
}

fn execute_report_rollback(snapshot: &RollbackSnapshot, dry_run: bool) -> Result<Value, JsonRpcError> {
    let state: ReportRollbackState = serde_json::from_value(snapshot.before_state.clone())
        .map_err(|e| JsonRpcError::invalid_params(format!("invalid report rollback state: {e}")))?;

    let mut decoded_entries: Vec<(PathBuf, bool, Option<Vec<u8>>)> = Vec::with_capacity(state.files.len());
    for entry in &state.files {
        if entry.path.trim().is_empty() {
            return Err(JsonRpcError::invalid_params(
                "report rollback file entry has empty 'path'",
            ));
        }
        if entry.oversized {
            return Err(JsonRpcError::invalid_params(format!(
                "report file '{}' exceeded 4 MiB snapshot cap and is not restorable",
                entry.path
            )));
        }
        let prior_bytes = if entry.existed_before {
            let hex = entry.prior_bytes_hex.as_deref().ok_or_else(|| {
                JsonRpcError::invalid_params(format!(
                    "report rollback missing 'prior_bytes_hex' for existing file '{}'",
                    entry.path
                ))
            })?;
            Some(decode_hex(hex).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid 'prior_bytes_hex' for '{}': {e}", entry.path))
            })?)
        } else {
            None
        };
        decoded_entries.push((PathBuf::from(&entry.path), entry.existed_before, prior_bytes));
    }

    if dry_run {
        return Ok(json!({
            "rolled_back": false,
            "dry_run": true,
            "snapshot_id": snapshot.snapshot_id,
            "action": snapshot.action,
            "target": snapshot.target,
            "format": state.format,
            "file_count": decoded_entries.len(),
            "files": state.files.iter().map(|f| json!({
                "path": f.path,
                "action": if f.existed_before { "restore" } else { "delete" }
            })).collect::<Vec<_>>(),
        }));
    }

    let mut restored_count = 0usize;
    let mut deleted_count = 0usize;
    for (path, existed_before, prior_bytes) in decoded_entries {
        if existed_before {
            let bytes = prior_bytes.expect("validated above");
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent).map_err(|e| {
                    JsonRpcError::internal_error(format!("failed creating parent '{}': {e}", parent.display()))
                })?;
            }
            std::fs::write(&path, bytes)
                .map_err(|e| JsonRpcError::internal_error(format!("failed restoring '{}': {e}", path.display())))?;
            restored_count += 1;
        } else if path.is_file() {
            std::fs::remove_file(&path)
                .map_err(|e| JsonRpcError::internal_error(format!("failed deleting '{}': {e}", path.display())))?;
            deleted_count += 1;
        }
    }

    if let Some(ref bundle_dir) = state.bundle_dir
        && !state.bundle_dir_existed
    {
        let _ = std::fs::remove_dir(bundle_dir);
    }

    Ok(json!({
        "rolled_back": true,
        "dry_run": false,
        "snapshot_id": snapshot.snapshot_id,
        "action": snapshot.action,
        "target": snapshot.target,
        "restored_count": restored_count,
        "deleted_count": deleted_count,
    }))
}

fn resolve_raw_job_from_args(args: &Value) -> Result<RobocopyJob, String> {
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
                let meta = std::fs::metadata(rcj_path).map_err(|e| format!("Failed reading .rcj '{rcj_path}': {e}"))?;
                if meta.len() > 4 * 1024 * 1024 {
                    return Err(format!(".rcj file '{rcj_path}' exceeds maximum allowed size (4 MiB)"));
                }
                let bytes = std::fs::read(rcj_path).map_err(|e| format!("Failed reading .rcj '{rcj_path}': {e}"))?;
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
            let code = args["code"].as_i64().ok_or("Missing required integer 'code'")? as i32;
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

            let (_, snapshot) = build_report_snapshot(format, fmt_str, Path::new(out_str))?;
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

fn build_mutating_preview(tool_name: &str, exec_args: &Value) -> Result<Value, String> {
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
            let (planned_files, snapshot) = build_report_snapshot(format, fmt_str, Path::new(out_str))?;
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

fn enforce_policy_with_gate(tool_name: &str, args: &Value, gate: &PolicyGate) -> Result<(), JsonRpcError> {
    let is_mutating_call = match tool_name {
        "robocopy2rust_run" | "robocopy2rust_report" => true,
        "robocopy2rust_profiles" => matches!(args["action"].as_str(), Some("save" | "delete")),
        _ => false,
    };
    if !is_mutating_call {
        return Ok(());
    }
    if gate.is_forensic_locked() || gate.mode() == PolicyMode::ReadOnlyOnly {
        return Err(JsonRpcError::policy_denied(format!(
            "SAFETY REFUSAL: tool '{tool_name}' is mutating and blocked under ReadOnlyOnly policy"
        )));
    }
    let dry_run = args.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    match gate.mode() {
        PolicyMode::ReadOnlyOnly => Err(JsonRpcError::policy_denied(format!(
            "SAFETY REFUSAL: tool '{tool_name}' is mutating and blocked under ReadOnlyOnly policy"
        ))),
        PolicyMode::DryRunOnly => {
            if dry_run {
                Ok(())
            } else {
                Err(JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: tool '{tool_name}' requires dry_run=true under DryRunOnly policy"
                )))
            }
        }
        PolicyMode::AllowMutating => {
            if dry_run {
                return Ok(());
            }
            if args
                .get("confirm_destructive")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                Ok(())
            } else {
                Err(JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: tool '{tool_name}' requires confirm_destructive=true under AllowMutating policy"
                )))
            }
        }
    }
}

fn enforce_rollback_policy(action: &str, params: &Value, dry_run: bool, gate: &PolicyGate) -> Result<(), JsonRpcError> {
    if gate.is_forensic_locked() || gate.mode() == PolicyMode::ReadOnlyOnly {
        return Err(JsonRpcError::policy_denied(
            "SAFETY REFUSAL: guap/rollback is blocked under ReadOnlyOnly/forensic_lock policy",
        ));
    }
    match gate.mode() {
        PolicyMode::ReadOnlyOnly => Err(JsonRpcError::policy_denied(
            "SAFETY REFUSAL: guap/rollback is blocked under ReadOnlyOnly policy",
        )),
        PolicyMode::DryRunOnly => {
            if dry_run {
                Ok(())
            } else {
                Err(JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: guap/rollback for '{action}' requires dry_run=true under DryRunOnly policy"
                )))
            }
        }
        PolicyMode::AllowMutating => {
            if dry_run {
                return Ok(());
            }
            let confirmed = parse_optional_bool_param(params, "confirm_destructive")?;
            if confirmed {
                Ok(())
            } else {
                Err(JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: guap/rollback for '{action}' requires confirm_destructive=true under AllowMutating policy"
                )))
            }
        }
    }
}

fn dispatch_rollback(params: &Value, gate: &PolicyGate) -> Result<Value, JsonRpcError> {
    if gate.is_forensic_locked() || gate.mode() == PolicyMode::ReadOnlyOnly {
        return Err(JsonRpcError::policy_denied(
            "SAFETY REFUSAL: guap/rollback is blocked under ReadOnlyOnly/forensic_lock policy",
        ));
    }
    if gate.mode() == PolicyMode::DryRunOnly && params.get("dry_run").and_then(Value::as_bool) != Some(true) {
        return Err(JsonRpcError::policy_denied(
            "SAFETY REFUSAL: guap/rollback requires dry_run=true under DryRunOnly policy",
        ));
    }
    let Some(params_obj) = params.as_object() else {
        return Err(JsonRpcError::invalid_params("guap/rollback requires a 'params' object"));
    };
    let Some(snapshot_val) = params_obj.get("snapshot") else {
        return Err(JsonRpcError::invalid_params("guap/rollback requires 'params.snapshot'"));
    };
    let snapshot: RollbackSnapshot = serde_json::from_value(snapshot_val.clone())
        .map_err(|e| JsonRpcError::invalid_params(format!("invalid rollback snapshot: {e}")))?;
    if snapshot.action.trim().is_empty() {
        return Err(JsonRpcError::invalid_params(
            "rollback snapshot 'action' must not be empty",
        ));
    }
    if !snapshot.restorable {
        return Err(JsonRpcError::invalid_params(format!(
            "rollback snapshot '{}' for action '{}' is marked non-restorable",
            snapshot.snapshot_id, snapshot.action
        )));
    }
    let dry_run = parse_optional_bool_param(params, "dry_run")?;
    enforce_rollback_policy(&snapshot.action, params, dry_run, gate)?;

    if !gate.protected_roots().is_empty() {
        let write_paths = collect_rollback_write_paths(&snapshot);
        gate.validate_write_paths(&write_paths)?;
    }

    match snapshot.action.as_str() {
        "robocopy2rust_profiles" => execute_profiles_rollback(&snapshot, dry_run),
        "robocopy2rust_report" => execute_report_rollback(&snapshot, dry_run),
        action if tool_is_known(action) => Err(JsonRpcError::internal_error(format!(
            "action '{action}' does not implement automated rollback"
        ))),
        unknown => Err(JsonRpcError::method_not_found(format!(
            "unknown rollback action '{unknown}'"
        ))),
    }
}

pub fn handle_jsonrpc_request(req: &Value) -> Option<Value> {
    handle_jsonrpc_request_with_policy(req, PolicyMode::ReadOnlyOnly)
}

pub fn handle_jsonrpc_request_with_policy(req: &Value, policy: PolicyMode) -> Option<Value> {
    let gate = PolicyGate::new(policy);
    handle_jsonrpc_request_with_gate(req, &gate)
}

pub fn handle_jsonrpc_request_with_gate(req: &Value, gate: &PolicyGate) -> Option<Value> {
    let has_id = req.as_object().is_some_and(|o| o.contains_key("id"));
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    debug!(method, "Received MCP JSON-RPC request");

    match method {
        m if m.starts_with("notifications/") => None,
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        })),
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {},
                    "experimental": {
                        "guapRollback": true
                    }
                },
                "serverInfo": {
                    "name": SERVER_NAME,
                    "version": SERVER_VERSION
                }
            }
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": get_tools_manifest()
            }
        })),
        "tools/call" => {
            let params = &req["params"];
            let Some(tool_name) = params.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32602,
                        "message": "Invalid params: missing string 'name'"
                    }
                }));
            };
            let raw_args = params.get("arguments");
            if let Some(v) = raw_args
                && !v.is_object()
                && !v.is_null()
            {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32602,
                        "message": "Invalid params: 'arguments' must be a JSON object"
                    }
                }));
            }
            if !tool_is_known(tool_name) {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32601,
                        "message": format!("Unknown tool: {tool_name}")
                    }
                }));
            }
            let default_obj = json!({});
            let args = raw_args.filter(|v| v.is_object()).unwrap_or(&default_obj);
            if let Err(rpc_err) = enforce_policy_with_gate(tool_name, args, gate) {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": rpc_err
                }));
            }
            if let Some(schema) = tool_input_schema(tool_name)
                && let Err(err) = validate_against_schema(&schema, args)
            {
                let rpc_err = JsonRpcError::from(err);
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": rpc_err
                }));
            }
            let dry_run = args.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
            let mut exec_args = args.clone();
            if dry_run && let Some(obj) = exec_args.as_object_mut() {
                obj.remove("confirm_destructive");
            }
            let is_mutating_preview = dry_run
                && (tool_name == "robocopy2rust_report"
                    || (tool_name == "robocopy2rust_profiles"
                        && matches!(exec_args["action"].as_str(), Some("save" | "delete"))));
            let call_res = if is_mutating_preview {
                build_mutating_preview(tool_name, &exec_args)
            } else {
                call_tool(tool_name, &exec_args)
            };
            let (text, is_err) = match call_res {
                Ok(val) => (serde_json::to_string_pretty(&val).unwrap_or_default(), false),
                Err(msg) => (msg, true),
            };
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": text }],
                    "isError": is_err
                }
            }))
        }
        "guap/rollback" => {
            if !has_id {
                return None;
            }
            let params = req.get("params").unwrap_or(&Value::Null);
            match dispatch_rollback(params, gate) {
                Ok(val) => {
                    let text = serde_json::to_string_pretty(&val).unwrap_or_default();
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "structuredContent": val,
                            "isError": false
                        }
                    }))
                }
                Err(rpc_err) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": rpc_err
                })),
            }
        }
        _ => id.filter(|v| !v.is_null()).map(|req_id| {
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {method}")
                }
            })
        }),
    }
}

pub fn handle_line(line: &str) -> Option<Value> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(req) => handle_jsonrpc_request(&req),
        Err(e) => Some(json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": { "code": -32700, "message": format!("Parse error: {e}") }
        })),
    }
}

pub fn run_stdio_server() -> Result<(), Box<dyn std::error::Error>> {
    run_stdio_server_with_policy(PolicyMode::ReadOnlyOnly)
}

pub fn run_stdio_server_with_policy(policy: PolicyMode) -> Result<(), Box<dyn std::error::Error>> {
    info!(
        server = SERVER_NAME,
        version = SERVER_VERSION,
        ?policy,
        "Starting robocopy2rust MCP stdio server"
    );
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(e) => {
                error!(error = %e, "Failed reading MCP stdin line");
                break;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => {
                if let Some(resp) = handle_jsonrpc_request_with_policy(&req, policy) {
                    let out = serde_json::to_string(&resp)?;
                    writeln!(stdout, "{out}")?;
                    stdout.flush()?;
                }
            }
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                writeln!(stdout, "{}", serde_json::to_string(&err_resp)?)?;
                stdout.flush()?;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use tempfile::TempDir;

    #[test]
    fn mcp_initialize_and_tools_list_return_nine_tools() {
        let init_resp = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize"
        }))
        .unwrap();
        assert_eq!(init_resp["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

        let list_resp = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }))
        .unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 9);
        let ro_count = tools
            .iter()
            .filter(|t| {
                t.get("annotations")
                    .and_then(|a| a.get("readOnlyHint"))
                    .and_then(Value::as_bool)
                    == Some(true)
            })
            .count();
        assert_eq!(ro_count, 6);
        for t in tools {
            let ann = t.get("annotations").and_then(Value::as_object).unwrap();
            assert!(ann.get("readOnlyHint").and_then(Value::as_bool).is_some());
            assert!(ann.get("destructiveHint").and_then(Value::as_bool).is_some());
        }
        let run_tool = tools.iter().find(|t| t["name"] == "robocopy2rust_run").unwrap();
        assert_eq!(run_tool["annotations"]["destructiveHint"], json!(true));
        assert_eq!(run_tool["annotations"]["readOnlyHint"], json!(false));

        let bad_args_resp = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 98,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_presets",
                "arguments": "not-an-object"
            }
        }))
        .unwrap();
        assert_eq!(bad_args_resp["error"]["code"], json!(-32602));

        let unknown_tool_resp = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_nonexistent",
                "arguments": {}
            }
        }))
        .unwrap();
        assert_eq!(unknown_tool_resp["error"]["code"], json!(-32601));
    }

    #[test]
    fn mcp_blocks_destructive_run_without_explicit_confirmation() {
        // Default ReadOnlyOnly blocks robocopy2rust_run, report, and profiles save/delete with -32003
        let ro_resp = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 30,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_run",
                "arguments": {
                    "preset": "exact-mirror",
                    "source": "C:\\Src",
                    "destination": "D:\\Dst",
                    "confirm_destructive": true
                }
            }
        }))
        .unwrap();
        assert_eq!(ro_resp["error"]["code"], json!(-32003));

        let ro_save = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_profiles",
                "arguments": { "action": "save", "name": "test" }
            }
        }))
        .unwrap();
        assert_eq!(ro_save["error"]["code"], json!(-32003));

        let ro_report = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 32,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_report",
                "arguments": { "output": "report.html" }
            }
        }))
        .unwrap();
        assert_eq!(ro_report["error"]["code"], json!(-32003));

        // AllowMutating without confirm_destructive also blocks with -32003
        let resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "preset": "exact-mirror",
                        "source": "C:\\Src",
                        "destination": "D:\\Dst"
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(resp["error"]["code"], json!(-32003));
        let msg = resp["error"]["message"].as_str().unwrap();
        assert!(msg.contains("confirm_destructive=true"));
    }

    #[test]
    fn mcp_policy_modes_dry_run_and_validation_work_end_to_end() {
        let tmp = tempfile::TempDir::new().unwrap();
        let profile_dir = tmp.path().join("profiles");
        let report_html = tmp.path().join("audit.html");

        // ReadOnlyOnly blocks profiles delete, report, and run even when dry_run=true
        for (id, tool, args) in [
            (
                40,
                "robocopy2rust_profiles",
                json!({ "action": "delete", "name": "p1", "store_dir": profile_dir.display().to_string(), "confirm_destructive": true }),
            ),
            (
                41,
                "robocopy2rust_report",
                json!({ "output": report_html.display().to_string(), "dry_run": true }),
            ),
            (
                42,
                "robocopy2rust_run",
                json!({ "source": "C:\\Src", "destination": "D:\\Dst", "dry_run": true }),
            ),
        ] {
            let resp = handle_jsonrpc_request(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": tool, "arguments": args }
            }))
            .unwrap();
            assert_eq!(resp["error"]["code"], json!(-32003));
        }

        // ReadOnlyOnly allows profiles list
        let list_resp = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 43,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_profiles",
                "arguments": { "action": "list", "store_dir": profile_dir.display().to_string() }
            }
        }))
        .unwrap();
        assert_eq!(list_resp["result"]["isError"], false);

        // DryRunOnly blocks non-dry-run report with -32003, allows dry_run=true without touching disk
        let dry_denied = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 44,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": { "output": report_html.display().to_string() }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(dry_denied["error"]["code"], json!(-32003));

        let dry_ok = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 45,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "preview_job",
                        "store_dir": profile_dir.display().to_string(),
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(dry_ok["result"]["isError"], false);
        assert!(!profile_dir.exists(), "dry_run save must not write to disk");

        // AllowMutating + confirm_destructive=true allows profiles save + delete
        let save_ok = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 46,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "real_job",
                        "store_dir": profile_dir.display().to_string(),
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(save_ok["result"]["isError"], false);

        // AllowMutating + confirm_destructive=true still refuses src-inside-dst with /MIR validation Error
        let nested_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 47,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "preset": "exact-mirror",
                        "source": "C:\\Root\\Sub",
                        "destination": "C:\\Root",
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(nested_err["result"]["isError"], true);
        let err_txt = nested_err["result"]["content"][0]["text"].as_str().unwrap();
        assert!(err_txt.contains("DESTRUCTIVE_SRC_IN_DST"), "got: {err_txt}");
    }

    #[test]
    fn mcp_dry_run_blocks_positional_switch_injection_and_dash_switches_under_readonly() {
        let cases = [
            (
                101,
                json!({ "source": "/LOG:C:\\target", "destination": "D:\\Dst" }),
                "SWITCH_IN_PATH",
            ),
            (
                102,
                json!({ "source": "C:\\Src", "destination": "/REG" }),
                "SWITCH_IN_PATH",
            ),
            (
                103,
                json!({ "source": "/JOB:evil", "destination": "D:\\Dst" }),
                "SWITCH_IN_PATH",
            ),
            (
                104,
                json!({ "source": "/MON:1", "destination": "D:\\Dst" }),
                "SWITCH_IN_PATH",
            ),
            (
                105,
                json!({ "command": "robocopy -LOG:C:\\evil C:\\Src D:\\Dst" }),
                "MISSING_SOURCE",
            ),
            (
                106,
                json!({
                    "source": "/MIR",
                    "destination": "C:\\Root\\Sub",
                    "file_specs": ["C:\\Root"]
                }),
                "SWITCH_IN_PATH",
            ),
            (
                107,
                json!({ "source": "-REG", "destination": "D:\\Dst" }),
                "SWITCH_IN_PATH",
            ),
        ];

        for (id, arguments, expected_code) in cases {
            let resp = handle_jsonrpc_request(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_dry_run",
                    "arguments": arguments
                }
            }))
            .unwrap();
            assert_eq!(
                resp["result"]["isError"], true,
                "case {id} must fail validation before spawning robocopy"
            );
            let txt = resp["result"]["content"][0]["text"].as_str().unwrap();
            assert!(
                txt.contains("Job validation errors prevented dry-run") && txt.contains(expected_code),
                "case {id} expected validation refusal containing {expected_code}, got: {txt}"
            );
        }

        // Also ensure DryRunOnly mode rejects switch injection in robocopy2rust_run dry_run=true
        let dry_run_injected = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 108,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "source": "/LOG:C:\\target",
                        "destination": "D:\\Dst",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(dry_run_injected["result"]["isError"], true);
        let txt = dry_run_injected["result"]["content"][0]["text"].as_str().unwrap();
        assert!(txt.contains("SWITCH_IN_PATH"), "got: {txt}");
    }

    #[cfg(windows)]
    #[test]
    fn mcp_dry_run_executes_real_robocopy_safely() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();
        std::fs::write(src.path().join("doc.txt"), b"hello mcp").unwrap();

        let resp = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_dry_run",
                "arguments": {
                    "source": src.path().display().to_string(),
                    "destination": dst.path().display().to_string()
                }
            }
        }))
        .unwrap();
        assert_eq!(resp["result"]["isError"], false);
        assert!(!dst.path().join("doc.txt").exists());
    }

    fn parse_result_json(resp: &Value) -> Value {
        assert_eq!(
            resp["result"]["isError"],
            json!(false),
            "unexpected error response: {resp}"
        );
        serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    fn sample_robocopy_log(dir: &Path) -> PathBuf {
        let log_path = dir.join("sample_run.log");
        let log_content = "\
-------------------------------------------------------------------------------
   ROBOCOPY     ::     Robust File Copy for Windows
-------------------------------------------------------------------------------

  Started : Thursday, November 19, 2026 1:00:00 AM
   Source : C:\\Data\\Src\\
     Dest : D:\\Data\\Dst\\

    Files : *.*

  Options : *.* /L /E /BYTES /R:3 /W:5

------------------------------------------------------------------------------

\t                   1\tC:\\Data\\Src\\
\t    New File  \t\t     4096\tC:\\Data\\Src\\report.pdf

------------------------------------------------------------------------------

               Total    Copied   Skipped  Mismatch    FAILED    Extras
    Dirs :         1         0         1         0         0         0
   Files :         1         1         0         0         0         0
   Bytes :      4096      4096         0         0         0         0
   Speed :            40,960 Bytes/sec.
   Ended : Thursday, November 19, 2026 1:00:01 AM
";
        std::fs::write(&log_path, log_content).unwrap();
        log_path
    }

    #[test]
    fn phase1c_initialize_guap_rollback_capability_and_schema_precedence() {
        let init = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 200,
            "method": "initialize"
        }))
        .unwrap();
        assert_eq!(
            init["result"]["capabilities"]["experimental"]["guapRollback"],
            json!(true)
        );

        let list = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 201,
            "method": "tools/list"
        }))
        .unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 9);

        // Verify Phase 1C schema declarations on _build_command, _dry_run, _run, _report
        let build_cmd = tools
            .iter()
            .find(|t| t["name"] == "robocopy2rust_build_command")
            .unwrap();
        assert!(build_cmd["inputSchema"]["properties"]["command"].is_object());
        assert!(build_cmd["inputSchema"]["properties"]["days"].is_object());
        let dry_run_tool = tools.iter().find(|t| t["name"] == "robocopy2rust_dry_run").unwrap();
        assert!(dry_run_tool["inputSchema"]["properties"]["file_specs"].is_object());
        let run_tool = tools.iter().find(|t| t["name"] == "robocopy2rust_run").unwrap();
        assert!(run_tool["inputSchema"]["properties"]["file_specs"].is_object());
        let report_tool = tools.iter().find(|t| t["name"] == "robocopy2rust_report").unwrap();
        assert!(report_tool["inputSchema"]["properties"]["command"].is_object());
        assert!(report_tool["inputSchema"]["properties"]["preset"].is_object());
        assert!(report_tool["inputSchema"]["properties"]["file_specs"].is_object());

        // -32003 (POLICY_DENIED) must fire BEFORE -32602 (INVALID_PARAMS)
        let ro_missing_output = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 202,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_report",
                "arguments": {}
            }
        }))
        .unwrap();
        assert_eq!(ro_missing_output["error"]["code"], json!(-32003));

        let dry_missing_flag = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 203,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {}
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(dry_missing_flag["error"]["code"], json!(-32003));

        let allow_unconfirmed = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 204,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {}
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(allow_unconfirmed["error"]["code"], json!(-32003));

        // dry_run=true with missing required 'output' MUST fail schema validation (-32602) before preview short-circuit
        let dry_invalid = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 205,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": { "dry_run": true }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(dry_invalid["error"]["code"], json!(-32602));

        // Invalid param types on RO and Mut tools -> -32602
        for (idx, policy, tool, args) in [
            (
                206,
                PolicyMode::ReadOnlyOnly,
                "robocopy2rust_build_command",
                json!({ "command": 123, "days": "MON" }),
            ),
            (
                207,
                PolicyMode::ReadOnlyOnly,
                "robocopy2rust_build_command",
                json!({ "file_specs": [42] }),
            ),
            (
                208,
                PolicyMode::ReadOnlyOnly,
                "robocopy2rust_decode_exit_code",
                json!({ "code": "not_an_int" }),
            ),
            (
                209,
                PolicyMode::AllowMutating,
                "robocopy2rust_profiles",
                json!({ "action": "bogus" }),
            ),
        ] {
            let err = handle_jsonrpc_request_with_policy(
                &json!({
                    "jsonrpc": "2.0",
                    "id": idx,
                    "method": "tools/call",
                    "params": { "name": tool, "arguments": args }
                }),
                policy,
            )
            .unwrap();
            assert_eq!(err["error"]["code"], json!(-32602), "case {idx}: {err}");
        }

        // Valid Phase 1C new fields pass schema validation
        let build_ok = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 210,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_build_command",
                "arguments": {
                    "command": "robocopy C:\\Src D:\\Dst *.txt /E",
                    "task_name": "NightlyBackup",
                    "cadence": "weekly",
                    "days": "MON,WED,FRI"
                }
            }
        }))
        .unwrap();
        let build_payload = parse_result_json(&build_ok);
        assert!(build_payload["schtasks"].as_str().unwrap().contains("MON,WED,FRI"));
    }

    #[test]
    fn phase2d_guap_rollback_policy_matrix_and_non_restorable_run() {
        let restorable_snap = RollbackSnapshot::new(
            "robocopy2rust_profiles",
            "job1",
            json!({
                "operation": "save",
                "store_dir": "C:\\tmp\\profiles",
                "profiles_path": "C:\\tmp\\profiles\\profiles.json",
                "name": "job1",
                "existed": false,
                "profiles_file_existed": false,
                "store_dir_existed": false,
                "previous_profile": null
            }),
            "Remove newly created profile",
            true,
        );

        // 1. ReadOnlyOnly blocks guap/rollback with -32003 before checking params
        let ro_denied = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 300,
            "method": "guap/rollback",
            "params": { "snapshot": "malformed", "dry_run": "bad" }
        }))
        .unwrap();
        assert_eq!(ro_denied["error"]["code"], json!(-32003));

        // forensic_lock also blocks guap/rollback with -32003
        let locked_gate = PolicyGate::new_forensic_locked(vec![PathBuf::from("C:\\Evidence")]);
        let lock_denied = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 301,
                "method": "guap/rollback",
                "params": { "snapshot": restorable_snap, "dry_run": true }
            }),
            &locked_gate,
        )
        .unwrap();
        assert_eq!(lock_denied["error"]["code"], json!(-32003));

        // 2. DryRunOnly: missing dry_run=true -> -32003; missing snapshot with dry_run=true -> -32602; non-restorable -> -32602; live -> -32003; dry_run -> ok
        let missing_dry_run = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 302,
                "method": "guap/rollback",
                "params": {}
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(missing_dry_run["error"]["code"], json!(-32003));

        let missing_snap = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 302,
                "method": "guap/rollback",
                "params": { "dry_run": true }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(missing_snap["error"]["code"], json!(-32602));

        let non_restorable = RollbackSnapshot::non_restorable(
            "robocopy2rust_run",
            "D:\\Dst",
            json!({ "source": "C:\\Src", "destination": "D:\\Dst" }),
            "irreversible",
        );
        let non_rest_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 303,
                "method": "guap/rollback",
                "params": { "snapshot": non_restorable, "dry_run": true }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(non_rest_err["error"]["code"], json!(-32602));

        let dry_only_live_denied = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 304,
                "method": "guap/rollback",
                "params": { "snapshot": restorable_snap, "dry_run": false }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(dry_only_live_denied["error"]["code"], json!(-32003));

        let dry_only_ok = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 305,
                "method": "guap/rollback",
                "params": { "snapshot": restorable_snap, "dry_run": true }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(dry_only_ok["result"]["isError"], json!(false));
        assert_eq!(dry_only_ok["result"]["structuredContent"]["dry_run"], json!(true));
        assert_eq!(dry_only_ok["result"]["structuredContent"]["rolled_back"], json!(false));
        let text_val: Value =
            serde_json::from_str(dry_only_ok["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text_val, dry_only_ok["result"]["structuredContent"]);

        // 3. AllowMutating requires confirm_destructive=true unless dry_run=true
        let unconfirmed = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 306,
                "method": "guap/rollback",
                "params": { "snapshot": restorable_snap }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(unconfirmed["error"]["code"], json!(-32003));

        let bad_confirm = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 307,
                "method": "guap/rollback",
                "params": { "snapshot": restorable_snap, "confirm_destructive": "yes" }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(bad_confirm["error"]["code"], json!(-32602));

        // Unknown action -> -32601
        let unknown_snap = RollbackSnapshot::new("robocopy2rust_unknown", "x", json!({}), "hint", true);
        let unknown_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 308,
                "method": "guap/rollback",
                "params": { "snapshot": unknown_snap, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(unknown_err["error"]["code"], json!(-32601));

        // Known non-restorable tool (robocopy2rust_run) with forged restorable=true -> -32603
        let forged_run_snap = RollbackSnapshot::new("robocopy2rust_run", "D:\\Dst", json!({}), "hint", true);
        let run_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 309,
                "method": "guap/rollback",
                "params": { "snapshot": forged_run_snap, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(run_err["error"]["code"], json!(-32603));

        // Notification without "id" returns None
        assert!(
            handle_jsonrpc_request_with_policy(
                &json!({
                    "jsonrpc": "2.0",
                    "method": "guap/rollback",
                    "params": { "snapshot": restorable_snap, "dry_run": true }
                }),
                PolicyMode::DryRunOnly,
            )
            .is_none()
        );
    }

    #[cfg(windows)]
    #[test]
    fn phase2d_robocopy_run_emits_non_restorable_snapshot() {
        let src = tempfile::TempDir::new().unwrap();
        let dst = tempfile::TempDir::new().unwrap();
        std::fs::write(src.path().join("doc.txt"), b"hello").unwrap();

        let resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 310,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "source": src.path().display().to_string(),
                        "destination": dst.path().display().to_string(),
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        let payload = parse_result_json(&resp);
        let snap: RollbackSnapshot = serde_json::from_value(payload["rollback_snapshot"].clone()).unwrap();
        assert_eq!(snap.action, "robocopy2rust_run");
        assert!(!snap.restorable);

        let rb_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 311,
                "method": "guap/rollback",
                "params": { "snapshot": snap, "dry_run": true }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(rb_err["error"]["code"], json!(-32602));
    }

    #[test]
    fn phase2d_profiles_save_new_overwrite_and_delete_rollback_roundtrip() {
        let tmp = tempfile::TempDir::new().unwrap();
        let store_dir = tmp.path().join("profiles");
        let store_str = store_dir.display().to_string();

        // 0. Dry-run preview emits restorable rollback_snapshot without writing disk
        let dry_preview = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 400,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "Nightly Docs",
                        "description": "v1",
                        "store_dir": store_str,
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        let preview_payload = parse_result_json(&dry_preview);
        assert_eq!(preview_payload["rollback_snapshot"]["restorable"], json!(true));
        assert!(!store_dir.exists());

        // 1. Save new profile -> rollback(dry_run=true) -> rollback(dry_run=false) removes it completely
        let save1 = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 401,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "Nightly Docs",
                        "description": "v1",
                        "job": { "source": "C:\\SrcA", "destination": "D:\\DstA" },
                        "store_dir": store_str,
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let save1_payload = parse_result_json(&save1);
        assert_eq!(save1_payload["profiles"].as_array().unwrap().len(), 1);
        let snap_save_new: RollbackSnapshot =
            serde_json::from_value(save1_payload["rollback_snapshot"].clone()).unwrap();
        assert!(snap_save_new.restorable);

        let rb_new_dry = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 402,
                "method": "guap/rollback",
                "params": { "snapshot": snap_save_new, "dry_run": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(rb_new_dry["result"]["structuredContent"]["rolled_back"], json!(false));
        assert!(ProfileStore::with_dir(&store_dir).profiles_path().is_file());

        let rb_new_live = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 403,
                "method": "guap/rollback",
                "params": { "snapshot": snap_save_new, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(rb_new_live["result"]["structuredContent"]["rolled_back"], json!(true));
        assert!(ProfileStore::with_dir(&store_dir).load_profiles().unwrap().is_empty());
        assert!(!ProfileStore::with_dir(&store_dir).profiles_path().exists());

        // 2. Save profile, then overwrite it, then rollback overwrite -> exact original SavedProfile restored
        handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 404,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "Nightly Docs",
                        "description": "original-desc",
                        "job": { "source": "C:\\Orig", "destination": "D:\\Orig" },
                        "store_dir": store_str,
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let original = ProfileStore::with_dir(&store_dir)
            .find_profile("Nightly Docs")
            .unwrap()
            .unwrap();

        let overwrite = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 405,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "Nightly Docs",
                        "description": "overwritten-desc",
                        "job": { "source": "C:\\New", "destination": "D:\\New" },
                        "store_dir": store_str,
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let overwrite_payload = parse_result_json(&overwrite);
        let snap_overwrite: RollbackSnapshot =
            serde_json::from_value(overwrite_payload["rollback_snapshot"].clone()).unwrap();
        assert!(snap_overwrite.restorable);

        let rb_overwrite_live = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 406,
                "method": "guap/rollback",
                "params": { "snapshot": snap_overwrite, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(
            rb_overwrite_live["result"]["structuredContent"]["rolled_back"],
            json!(true)
        );
        let restored = ProfileStore::with_dir(&store_dir)
            .find_profile("Nightly Docs")
            .unwrap()
            .unwrap();
        assert_eq!(restored, original);

        // 3. Delete existing profile -> rollback(dry_run=true) -> rollback(dry_run=false) restores exact profile
        let del_resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 407,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "delete",
                        "name": "Nightly Docs",
                        "store_dir": store_str,
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let del_payload = parse_result_json(&del_resp);
        assert_eq!(del_payload["removed"], json!(true));
        let snap_del: RollbackSnapshot = serde_json::from_value(del_payload["rollback_snapshot"].clone()).unwrap();
        assert!(snap_del.restorable);
        assert!(ProfileStore::with_dir(&store_dir).load_profiles().unwrap().is_empty());

        let rb_del_dry = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 408,
                "method": "guap/rollback",
                "params": { "snapshot": snap_del, "dry_run": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(rb_del_dry["result"]["structuredContent"]["rolled_back"], json!(false));
        assert!(ProfileStore::with_dir(&store_dir).load_profiles().unwrap().is_empty());

        let rb_del_live = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 409,
                "method": "guap/rollback",
                "params": { "snapshot": snap_del, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(rb_del_live["result"]["structuredContent"]["rolled_back"], json!(true));
        let restored_after_del = ProfileStore::with_dir(&store_dir)
            .find_profile("Nightly Docs")
            .unwrap()
            .unwrap();
        assert_eq!(restored_after_del, original);

        // 4. Delete missing profile emits non-restorable snapshot
        let del_missing = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 410,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "delete",
                        "name": "DoesNotExist",
                        "store_dir": store_str,
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let missing_payload = parse_result_json(&del_missing);
        assert_eq!(missing_payload["removed"], json!(false));
        assert_eq!(missing_payload["rollback_snapshot"]["restorable"], json!(false));
    }

    #[test]
    fn phase2d_report_single_and_all_bundle_with_custody_rollback_roundtrip() {
        let tmp = tempfile::TempDir::new().unwrap();
        let log_path = sample_robocopy_log(tmp.path());
        let log_str = log_path.display().to_string();

        // 1. Single HTML file: overwrite existing file -> rollback(dry_run=true) -> rollback(dry_run=false) restores exact prior bytes
        let single_out = tmp.path().join("single.html");
        std::fs::write(&single_out, b"<html>prior content</html>").unwrap();

        let dry_preview = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 500,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_str,
                        "output": single_out.display().to_string(),
                        "format": "html",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        let preview_payload = parse_result_json(&dry_preview);
        assert_eq!(preview_payload["rollback_snapshot"]["restorable"], json!(true));
        assert_eq!(std::fs::read(&single_out).unwrap(), b"<html>prior content</html>");

        let single_live = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 501,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_str,
                        "output": single_out.display().to_string(),
                        "format": "html",
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let single_payload = parse_result_json(&single_live);
        assert_ne!(std::fs::read(&single_out).unwrap(), b"<html>prior content</html>");
        let snap_single: RollbackSnapshot =
            serde_json::from_value(single_payload["rollback_snapshot"].clone()).unwrap();

        let rb_single_dry = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 502,
                "method": "guap/rollback",
                "params": { "snapshot": snap_single, "dry_run": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(
            rb_single_dry["result"]["structuredContent"]["rolled_back"],
            json!(false)
        );
        assert_ne!(std::fs::read(&single_out).unwrap(), b"<html>prior content</html>");

        let rb_single_live = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 503,
                "method": "guap/rollback",
                "params": { "snapshot": snap_single, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(
            rb_single_live["result"]["structuredContent"]["rolled_back"],
            json!(true)
        );
        assert_eq!(std::fs::read(&single_out).unwrap(), b"<html>prior content</html>");

        // 2. Format "all" bundle: creates html, json, md, AND .custody.json; rollback deletes all 4 files (including .custody.json)
        let bundle_dir = tmp.path().join("bundle");
        let all_live = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 504,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_str,
                        "output": bundle_dir.display().to_string(),
                        "format": "all",
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let all_payload = parse_result_json(&all_live);
        let html_file = bundle_dir.join("robocopy2rust_report.html");
        let json_file = bundle_dir.join("robocopy2rust_report.json");
        let md_file = bundle_dir.join("robocopy2rust_report.md");
        let custody_file = bundle_dir.join("robocopy2rust_report.custody.json");
        assert!(html_file.is_file());
        assert!(json_file.is_file());
        assert!(md_file.is_file());
        assert!(custody_file.is_file());

        let snap_all: RollbackSnapshot = serde_json::from_value(all_payload["rollback_snapshot"].clone()).unwrap();
        assert!(snap_all.restorable);

        let rb_all_dry = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 505,
                "method": "guap/rollback",
                "params": { "snapshot": snap_all, "dry_run": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(rb_all_dry["result"]["structuredContent"]["rolled_back"], json!(false));
        assert_eq!(rb_all_dry["result"]["structuredContent"]["file_count"], json!(4));
        assert!(custody_file.is_file());

        let rb_all_live = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 506,
                "method": "guap/rollback",
                "params": { "snapshot": snap_all, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(rb_all_live["result"]["structuredContent"]["rolled_back"], json!(true));
        assert_eq!(rb_all_live["result"]["structuredContent"]["deleted_count"], json!(4));
        assert!(!html_file.exists());
        assert!(!json_file.exists());
        assert!(!md_file.exists());
        assert!(!custody_file.exists());
        assert!(!bundle_dir.exists());

        // 3. Oversized (> 4 MiB) existing target file marks snapshot non-restorable
        let huge_out = tmp.path().join("huge.html");
        let f = std::fs::File::create(&huge_out).unwrap();
        f.set_len((MAX_ROLLBACK_FILE_BYTES as u64) + 1).unwrap();
        drop(f);
        let huge_preview = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 507,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_str,
                        "output": huge_out.display().to_string(),
                        "format": "html",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        let huge_payload = parse_result_json(&huge_preview);
        assert_eq!(huge_payload["rollback_snapshot"]["restorable"], json!(false));
    }
}
