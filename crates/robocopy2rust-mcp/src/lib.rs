#![forbid(unsafe_code)]

mod manifest;
mod rollback;
mod tools;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use guap_mcp::PolicyMode;
use guap_mcp::{JsonRpcError, MAX_JSONRPC_LINE_BYTES, PolicyGate, RollbackSnapshot, validate_against_schema};
pub use manifest::get_tools_manifest;
use manifest::{tool_input_schema, tool_is_known};
use robocopy2rust_core::{RobocopyJob, parse_command_line, parse_rcj};
pub use rollback::IssuedSnapshotRegistry;
use rollback::{dispatch_rollback, profile_store_from_args};
use serde_json::{Value, json};
pub use tools::call_tool;
use tools::{build_mutating_preview, resolve_raw_job_from_args};
use tracing::{debug, error, info};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SERVER_NAME: &str = "robocopy2rust-mcp";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

fn default_issued_snapshots() -> &'static IssuedSnapshotRegistry {
    static REGISTRY: OnceLock<IssuedSnapshotRegistry> = OnceLock::new();
    REGISTRY.get_or_init(IssuedSnapshotRegistry::default)
}

/// Registers a trusted server-side [`RollbackSnapshot`] (for example, reloaded from a
/// verified [`guap_mcp::RollbackStore`]) so live `guap/rollback` calls via the stateless
/// `handle_jsonrpc_request*` entrypoints may authenticate it.
pub fn register_issued_snapshot(snapshot: RollbackSnapshot) {
    default_issued_snapshots().register(snapshot);
}

const MAX_RCJ_POLICY_BYTES: u64 = 4 * 1024 * 1024;
const MAX_RCJ_JOB_DEPTH: usize = 4;

fn push_nonempty_path(out: &mut Vec<PathBuf>, raw: &str) {
    let t = raw.trim();
    if !t.is_empty() {
        out.push(PathBuf::from(t));
    }
}

fn collect_job_write_paths(
    job: &RobocopyJob,
    args_source: Option<&str>,
    depth: usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), JsonRpcError> {
    if depth > MAX_RCJ_JOB_DEPTH {
        return Err(JsonRpcError::policy_denied(
            "SAFETY REFUSAL: /JOB: nesting depth exceeded while validating protected roots",
        ));
    }
    if job.extra_args.iter().any(|s| !s.trim().is_empty()) {
        return Err(JsonRpcError::policy_denied(
            "SAFETY REFUSAL: raw 'extra_args' are disallowed when protected roots are configured",
        ));
    }

    push_nonempty_path(out, &job.destination);
    if job.copy.move_files || job.copy.move_files_and_dirs || job.selection.archive_and_reset {
        push_nonempty_path(out, &job.source);
        if let Some(src) = args_source {
            push_nonempty_path(out, src);
        }
    }
    if let Some(ref log_path) = job.logging.log_path {
        push_nonempty_path(out, log_path);
    }
    if let Some(ref save_job) = job.job_files.save_job {
        push_nonempty_path(out, save_job);
    }
    if let Some(ref load_job) = job.job_files.load_job {
        let trimmed = load_job.trim();
        if !trimmed.is_empty() {
            let job_path = Path::new(trimmed);
            let meta = std::fs::symlink_metadata(job_path).map_err(|e| {
                JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: unable to inspect /JOB: file '{trimmed}' for protected-root validation: {e}"
                ))
            })?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: /JOB: path '{trimmed}' must be a regular non-symlink file"
                )));
            }
            if meta.len() > MAX_RCJ_POLICY_BYTES {
                return Err(JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: /JOB: file '{trimmed}' exceeds maximum size ({MAX_RCJ_POLICY_BYTES} bytes)"
                )));
            }
            let bytes = std::fs::read(job_path).map_err(|e| {
                JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: unable to read /JOB: file '{trimmed}' for protected-root validation: {e}"
                ))
            })?;
            let (rcj_job, _) = parse_rcj(&bytes).map_err(|e| {
                JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: unable to parse /JOB: file '{trimmed}' for protected-root validation: {e}"
                ))
            })?;
            collect_job_write_paths(&rcj_job, args_source, depth + 1, out)?;
        }
    }
    Ok(())
}

fn collect_tool_write_paths(tool_name: &str, args: &Value) -> Result<Vec<PathBuf>, JsonRpcError> {
    let mut paths = Vec::new();
    match tool_name {
        "robocopy2rust_report" => {
            if let Some(out) = args["output"].as_str() {
                push_nonempty_path(&mut paths, out);
            }
        }
        "robocopy2rust_profiles" => {
            if matches!(args["action"].as_str(), Some("save" | "delete")) {
                let store = profile_store_from_args(args);
                paths.push(store.root_dir().to_path_buf());
                paths.push(store.profiles_path());
            }
        }
        "robocopy2rust_run" => {
            if let Some(dst) = args["destination"].as_str() {
                push_nonempty_path(&mut paths, dst);
            }
            let args_source = args["source"].as_str();
            if let Ok(resolved) = resolve_raw_job_from_args(args) {
                collect_job_write_paths(&resolved, args_source, 0, &mut paths)?;
            } else {
                if let Some(cmd) = args["command"].as_str() {
                    let parsed = parse_command_line(cmd).job;
                    collect_job_write_paths(&parsed, args_source, 0, &mut paths)?;
                }
                if let Some(job_obj) = args.get("job").filter(|v| v.is_object())
                    && let Ok(job) = serde_json::from_value::<RobocopyJob>(job_obj.clone())
                {
                    collect_job_write_paths(&job, args_source, 0, &mut paths)?;
                }
            }
        }
        _ => {}
    }
    Ok(paths)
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

pub fn handle_jsonrpc_request(req: &Value) -> Option<Value> {
    handle_jsonrpc_request_with_policy(req, PolicyMode::ReadOnlyOnly)
}

pub fn handle_jsonrpc_request_with_policy(req: &Value, policy: PolicyMode) -> Option<Value> {
    handle_jsonrpc_request_with_policy_and_registry(req, policy, default_issued_snapshots())
}

pub fn handle_jsonrpc_request_with_policy_and_registry(
    req: &Value,
    policy: PolicyMode,
    registry: &IssuedSnapshotRegistry,
) -> Option<Value> {
    let gate = PolicyGate::new(policy);
    handle_jsonrpc_request_with_gate_and_registry(req, &gate, registry)
}

pub fn handle_jsonrpc_request_with_gate(req: &Value, gate: &PolicyGate) -> Option<Value> {
    handle_jsonrpc_request_with_gate_and_registry(req, gate, default_issued_snapshots())
}

fn handle_jsonrpc_request_with_gate_and_registry(
    req: &Value,
    gate: &PolicyGate,
    registry: &IssuedSnapshotRegistry,
) -> Option<Value> {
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
            if !gate.protected_roots().is_empty() {
                let write_paths = match collect_tool_write_paths(tool_name, args) {
                    Ok(p) => p,
                    Err(rpc_err) => {
                        return Some(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": rpc_err
                        }));
                    }
                };
                if let Err(rpc_err) = gate.validate_write_paths(&write_paths) {
                    return Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": rpc_err
                    }));
                }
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
                Ok(val) => {
                    if !dry_run {
                        registry.capture_from_result(&val);
                    }
                    (serde_json::to_string_pretty(&val).unwrap_or_default(), false)
                }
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
            match dispatch_rollback(params, gate, registry) {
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

enum BoundedLine {
    Eof,
    TooLong,
    Line(String),
}

fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> std::io::Result<BoundedLine> {
    let mut buf = Vec::new();
    let mut exceeded = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if buf.is_empty() && !exceeded {
                return Ok(BoundedLine::Eof);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let chunk = &available[..pos];
            if !exceeded {
                if buf.len() + chunk.len() > max_bytes {
                    exceeded = true;
                } else {
                    buf.extend_from_slice(chunk);
                }
            }
            reader.consume(pos + 1);
            break;
        } else {
            let len = available.len();
            if !exceeded {
                if buf.len() + len > max_bytes {
                    exceeded = true;
                } else {
                    buf.extend_from_slice(available);
                }
            }
            reader.consume(len);
        }
    }
    if exceeded {
        return Ok(BoundedLine::TooLong);
    }
    if buf.ends_with(b"\r") {
        buf.pop();
    }
    let line = String::from_utf8(buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(BoundedLine::Line(line))
}

fn serve_reader_writer_with_limit<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    gate: &PolicyGate,
    registry: &IssuedSnapshotRegistry,
    max_line_bytes: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    loop {
        let line = match read_bounded_line(&mut reader, max_line_bytes) {
            Ok(BoundedLine::Eof) => break,
            Ok(BoundedLine::TooLong) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": JsonRpcError::invalid_request(format!(
                        "JSON-RPC request line exceeds maximum allowed length of {max_line_bytes} bytes"
                    ))
                });
                writeln!(writer, "{}", serde_json::to_string(&err_resp)?)?;
                writer.flush()?;
                continue;
            }
            Ok(BoundedLine::Line(l)) => l,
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
                if let Some(resp) = handle_jsonrpc_request_with_gate_and_registry(&req, gate, registry) {
                    let out = serde_json::to_string(&resp)?;
                    writeln!(writer, "{out}")?;
                    writer.flush()?;
                }
            }
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                writeln!(writer, "{}", serde_json::to_string(&err_resp)?)?;
                writer.flush()?;
            }
        }
    }
    Ok(())
}

pub fn handle_line(line: &str) -> Option<Value> {
    if line.len() > MAX_JSONRPC_LINE_BYTES {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": JsonRpcError::invalid_request(format!(
                "JSON-RPC request line exceeds maximum allowed length of {MAX_JSONRPC_LINE_BYTES} bytes"
            ))
        }));
    }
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
    serve_stdio_with_rollback_dir(policy, None)
}

pub fn serve_stdio_with_rollback_dir(
    policy: PolicyMode,
    rollback_dir: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let registry = match rollback_dir {
        Some(dir) => IssuedSnapshotRegistry::with_dir(dir)?,
        None => IssuedSnapshotRegistry::default(),
    };
    info!(
        server = SERVER_NAME,
        version = SERVER_VERSION,
        ?policy,
        has_rollback_dir = rollback_dir.is_some(),
        "Starting robocopy2rust MCP stdio server"
    );
    let gate = PolicyGate::new(policy);
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve_reader_writer_with_limit(stdin.lock(), stdout.lock(), &gate, &registry, MAX_JSONRPC_LINE_BYTES)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use guap_mcp::RollbackSnapshot;
    use robocopy2rust_core::ProfileStore;
    #[cfg(windows)]
    use tempfile::TempDir;

    use super::*;
    use crate::rollback::MAX_ROLLBACK_FILE_BYTES;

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
        assert_eq!(preview_payload["rollback_snapshot"]["restorable"], json!(false));
        assert_eq!(
            preview_payload["rollback_snapshot"]["before_state"]["files"][0]["existed_before"],
            json!(true)
        );
        assert!(preview_payload["rollback_snapshot"]["before_state"]["files"][0]["prior_bytes_hex"].is_null());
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
        assert!(huge_payload["rollback_snapshot"]["before_state"]["files"][0]["prior_bytes_hex"].is_null());
    }

    #[test]
    fn dry_run_report_preview_never_reads_existing_target_file_bytes() {
        let tmp = tempfile::TempDir::new().unwrap();
        let log_path = sample_robocopy_log(tmp.path());
        let log_str = log_path.display().to_string();

        let secret = b"ROBOCOPY_SECRET_REPORT_BYTES_1234";
        let secret_hex = robocopy2rust_core::encode_hex_lower(secret);
        let existing_out = tmp.path().join("existing.html");
        std::fs::write(&existing_out, secret).unwrap();

        let single_resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 801,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_str,
                        "output": existing_out.display().to_string(),
                        "format": "html",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(single_resp["result"]["isError"], json!(false));
        let single_text = single_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!single_text.contains(&secret_hex));
        assert!(!single_text.contains("ROBOCOPY_SECRET_REPORT_BYTES_1234"));
        let single_payload: Value = serde_json::from_str(single_text).unwrap();
        assert_eq!(single_payload["rollback_snapshot"]["restorable"], json!(false));
        assert_eq!(
            single_payload["rollback_snapshot"]["before_state"]["files"][0]["existed_before"],
            json!(true)
        );
        assert!(single_payload["rollback_snapshot"]["before_state"]["files"][0]["prior_bytes_hex"].is_null());

        let bundle_dir = tmp.path().join("bundle");
        std::fs::create_dir_all(&bundle_dir).unwrap();
        let bundle_secret = b"ROBOCOPY_SECRET_BUNDLE_5678";
        let bundle_secret_hex = robocopy2rust_core::encode_hex_lower(bundle_secret);
        let existing_json = bundle_dir.join("case.json");
        std::fs::write(&existing_json, bundle_secret).unwrap();

        let all_resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 802,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_str,
                        "output": bundle_dir.join("case.html").display().to_string(),
                        "format": "all",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        assert_eq!(all_resp["result"]["isError"], json!(false));
        let all_text = all_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!all_text.contains(&bundle_secret_hex));
        let all_payload: Value = serde_json::from_str(all_text).unwrap();
        assert_eq!(all_payload["rollback_snapshot"]["restorable"], json!(false));
        let files = all_payload["rollback_snapshot"]["before_state"]["files"]
            .as_array()
            .unwrap();
        assert_eq!(files.len(), 4);
        for f in files {
            assert!(f["prior_bytes_hex"].is_null());
            let is_existing = f["path"].as_str() == Some(&existing_json.display().to_string());
            assert_eq!(f["existed_before"], json!(is_existing));
        }

        // Non-existent target stays restorable=true
        let fresh_out = tmp.path().join("fresh.html");
        let fresh_resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 803,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_str,
                        "output": fresh_out.display().to_string(),
                        "format": "html",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
        )
        .unwrap();
        let fresh_payload = parse_result_json(&fresh_resp);
        assert_eq!(fresh_payload["rollback_snapshot"]["restorable"], json!(true));
        assert_eq!(
            fresh_payload["rollback_snapshot"]["before_state"]["files"][0]["existed_before"],
            json!(false)
        );
        assert!(fresh_payload["rollback_snapshot"]["before_state"]["files"][0]["prior_bytes_hex"].is_null());
    }

    #[test]
    fn rollback_rejects_forged_tampered_dry_run_and_replayed_snapshots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let victim = tmp.path().join("victim.txt");
        std::fs::write(&victim, b"original-secret").unwrap();
        let forged_target = tmp.path().join("arbitrary_write.txt");

        // 1. Forged snapshot attempting arbitrary file write must be rejected with -32003
        let forged_write = RollbackSnapshot::new(
            "robocopy2rust_report",
            forged_target.display().to_string(),
            json!({
                "format": "html",
                "output": forged_target.display().to_string(),
                "bundle_dir": null,
                "bundle_dir_existed": true,
                "files": [{
                    "path": forged_target.display().to_string(),
                    "existed_before": true,
                    "prior_bytes_hex": "70776e6564",
                    "oversized": false
                }]
            }),
            "forged write",
            true,
        );
        let write_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 600,
                "method": "guap/rollback",
                "params": { "snapshot": forged_write, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(write_err["error"]["code"], json!(-32003));
        assert!(!forged_target.exists(), "forged rollback must not write arbitrary file");

        // 2. Forged snapshot attempting arbitrary file deletion must be rejected with -32003
        let forged_delete = RollbackSnapshot::new(
            "robocopy2rust_report",
            victim.display().to_string(),
            json!({
                "format": "html",
                "output": victim.display().to_string(),
                "bundle_dir": null,
                "bundle_dir_existed": true,
                "files": [{
                    "path": victim.display().to_string(),
                    "existed_before": false,
                    "prior_bytes_hex": null,
                    "oversized": false
                }]
            }),
            "forged delete",
            true,
        );
        let del_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 601,
                "method": "guap/rollback",
                "params": { "snapshot": forged_delete, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(del_err["error"]["code"], json!(-32003));
        assert_eq!(std::fs::read(&victim).unwrap(), b"original-secret");

        // 3. Dry-run preview snapshot must NOT be accepted for live rollback
        let log_path = sample_robocopy_log(tmp.path());
        let dry_resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 602,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_path.display().to_string(),
                        "output": victim.display().to_string(),
                        "format": "html",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let dry_snap: RollbackSnapshot =
            serde_json::from_value(parse_result_json(&dry_resp)["rollback_snapshot"].clone()).unwrap();
        assert!(!dry_snap.restorable);
        let dry_replay = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 603,
                "method": "guap/rollback",
                "params": { "snapshot": dry_snap, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(dry_replay["error"]["code"], json!(-32602));

        // 3b. Even a dry-run preview marked restorable (new non-existent target) is NOT server-issued (-32003)
        let new_target = tmp.path().join("dry_run_new.html");
        let dry_new_resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 6031,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_path.display().to_string(),
                        "output": new_target.display().to_string(),
                        "format": "html",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let dry_new_snap: RollbackSnapshot =
            serde_json::from_value(parse_result_json(&dry_new_resp)["rollback_snapshot"].clone()).unwrap();
        assert!(dry_new_snap.restorable);
        let dry_new_replay = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 6032,
                "method": "guap/rollback",
                "params": { "snapshot": dry_new_snap, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(dry_new_replay["error"]["code"], json!(-32003));

        // 4. Live snapshot: tampered version rejected (-32003), genuine version succeeds once, replay rejected (-32003)
        let report_file = tmp.path().join("legit.html");
        std::fs::write(&report_file, b"v1").unwrap();
        let live_resp = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 604,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_path.display().to_string(),
                        "output": report_file.display().to_string(),
                        "format": "html",
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        let live_snap: RollbackSnapshot =
            serde_json::from_value(parse_result_json(&live_resp)["rollback_snapshot"].clone()).unwrap();

        let mut tampered = live_snap.clone();
        tampered.before_state["files"][0]["prior_bytes_hex"] = json!("deadbeef");
        let tampered_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 605,
                "method": "guap/rollback",
                "params": { "snapshot": tampered, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(tampered_err["error"]["code"], json!(-32003));
        assert_ne!(std::fs::read(&report_file).unwrap(), b"\xde\xad\xbe\xef");

        let legit_rb = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 606,
                "method": "guap/rollback",
                "params": { "snapshot": live_snap, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(legit_rb["result"]["structuredContent"]["rolled_back"], json!(true));
        assert_eq!(std::fs::read(&report_file).unwrap(), b"v1");

        // Replaying the consumed snapshot must fail with -32003
        std::fs::write(&report_file, b"v2").unwrap();
        let replay_err = handle_jsonrpc_request_with_policy(
            &json!({
                "jsonrpc": "2.0",
                "id": 607,
                "method": "guap/rollback",
                "params": { "snapshot": live_snap, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
        )
        .unwrap();
        assert_eq!(replay_err["error"]["code"], json!(-32003));
        assert_eq!(std::fs::read(&report_file).unwrap(), b"v2");
    }

    #[test]
    fn tools_call_enforces_protected_roots_bounded_lines_and_exit_code_range() {
        let tmp = tempfile::TempDir::new().unwrap();
        let evidence = tmp.path().join("evidence");
        std::fs::create_dir_all(&evidence).unwrap();
        let gate = PolicyGate::new(PolicyMode::AllowMutating).with_protected_roots(vec![evidence.clone()]);

        // Mutating tools/call writing inside protected evidence root must be denied with -32003
        let report_in_evidence = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 700,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "output": evidence.join("out.html").display().to_string(),
                        "confirm_destructive": true
                    }
                }
            }),
            &gate,
        )
        .unwrap();
        assert_eq!(report_in_evidence["error"]["code"], json!(-32003));

        let profile_in_evidence = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 701,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "ev_job",
                        "store_dir": evidence.display().to_string(),
                        "confirm_destructive": true
                    }
                }
            }),
            &gate,
        )
        .unwrap();
        assert_eq!(profile_in_evidence["error"]["code"], json!(-32003));

        let run_in_evidence = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 702,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "source": tmp.path().display().to_string(),
                        "destination": evidence.join("dest").display().to_string(),
                        "confirm_destructive": true
                    }
                }
            }),
            &gate,
        )
        .unwrap();
        assert_eq!(run_in_evidence["error"]["code"], json!(-32003));

        // Move command with source overridden to a protected evidence root must also be denied with -32003
        let move_from_evidence = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 704,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "command": "robocopy C:\\Placeholder D:\\Out /MOV",
                        "source": evidence.display().to_string(),
                        "destination": tmp.path().join("out").display().to_string(),
                        "confirm_destructive": true
                    }
                }
            }),
            &gate,
        )
        .unwrap();
        assert_eq!(move_from_evidence["error"]["code"], json!(-32003));

        // /M (archive_and_reset) mutates source attributes -> denied when source is protected
        let archive_reset_evidence = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 705,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "command": "robocopy C:\\Placeholder D:\\Out /M",
                        "source": evidence.display().to_string(),
                        "destination": tmp.path().join("out").display().to_string(),
                        "confirm_destructive": true
                    }
                }
            }),
            &gate,
        )
        .unwrap();
        assert_eq!(archive_reset_evidence["error"]["code"], json!(-32003));

        // extra_args are rejected when protected_roots are configured
        let extra_args_bypass = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 706,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "job": {
                            "source": evidence.display().to_string(),
                            "destination": tmp.path().join("out").display().to_string(),
                            "extra_args": ["/MOVE"]
                        },
                        "confirm_destructive": true
                    }
                }
            }),
            &gate,
        )
        .unwrap();
        assert_eq!(extra_args_bypass["error"]["code"], json!(-32003));

        // /JOB: pointing to an .rcj targeting a protected root is denied
        let rcj_path = tmp.path().join("evil.rcj");
        let rcj_body = format!(
            "/SD:{}\r\n/DD:{}\r\n/MIR\r\n",
            tmp.path().join("src").display(),
            evidence.join("nested").display()
        );
        std::fs::write(&rcj_path, rcj_body).unwrap();
        let job_bypass = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 707,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "command": format!("robocopy /JOB:\"{}\"", rcj_path.display()),
                        "confirm_destructive": true
                    }
                }
            }),
            &gate,
        )
        .unwrap();
        assert_eq!(job_bypass["error"]["code"], json!(-32003));

        // Unreadable /JOB: fails closed when protected_roots are configured
        let missing_rcj = tmp.path().join("does-not-exist.rcj");
        let missing_job_bypass = handle_jsonrpc_request_with_gate(
            &json!({
                "jsonrpc": "2.0",
                "id": 708,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_run",
                    "arguments": {
                        "command": format!("robocopy /JOB:\"{}\"", missing_rcj.display()),
                        "confirm_destructive": true
                    }
                }
            }),
            &gate,
        )
        .unwrap();
        assert_eq!(missing_job_bypass["error"]["code"], json!(-32003));

        // Oversized JSON-RPC line is rejected with -32600 while next line still succeeds
        let input = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{}\"}}\n{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}}\n",
            "x".repeat(256)
        );
        let mut out_buf = Vec::new();
        let registry = IssuedSnapshotRegistry::default();
        serve_reader_writer_with_limit(
            std::io::Cursor::new(input.as_bytes()),
            &mut out_buf,
            &PolicyGate::new(PolicyMode::ReadOnlyOnly),
            &registry,
            128,
        )
        .unwrap();
        let out_str = String::from_utf8(out_buf).unwrap();
        let lines: Vec<Value> = out_str.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["error"]["code"], json!(-32600));
        assert_eq!(lines[1]["id"], json!(2));
        assert_eq!(lines[1]["result"], json!({}));

        // Out-of-i32-range exit code must return an error instead of truncating 2^32 -> 0 (Success)
        let overflow = handle_jsonrpc_request(&json!({
            "jsonrpc": "2.0",
            "id": 703,
            "method": "tools/call",
            "params": {
                "name": "robocopy2rust_decode_exit_code",
                "arguments": { "code": 4_294_967_296_i64 }
            }
        }))
        .unwrap();
        assert_eq!(overflow["result"]["isError"], json!(true));
        assert!(
            overflow["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("out of i32 range")
        );
    }

    #[test]
    fn persistent_rollback_dir_cross_instance_consume_replay_and_tamper() {
        let tmp = tempfile::TempDir::new().unwrap();
        let rollback_dir = tmp.path().join("rollback");
        let store_dir = tmp.path().join("profiles");
        let store_str = store_dir.display().to_string();

        // Registry A saves a profile and persists the issued rollback receipt to disk.
        let reg_a = IssuedSnapshotRegistry::with_dir(&rollback_dir).unwrap();
        let save_resp = handle_jsonrpc_request_with_policy_and_registry(
            &json!({
                "jsonrpc": "2.0",
                "id": 900,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "CrossProc",
                        "description": "v1",
                        "job": { "source": "C:\\Src", "destination": "D:\\Dst" },
                        "store_dir": store_str,
                        "confirm_destructive": true
                    }
                }
            }),
            PolicyMode::AllowMutating,
            &reg_a,
        )
        .unwrap();
        let save_payload = parse_result_json(&save_resp);
        let snap: RollbackSnapshot = serde_json::from_value(save_payload["rollback_snapshot"].clone()).unwrap();
        assert!(snap.restorable);

        let receipt_path = rollback_dir.join(format!("{}.rollback.json", snap.snapshot_id));
        assert!(receipt_path.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&rollback_dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(&receipt_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        // Fresh Registry B pointing at the same rollback_dir handles verification & consumption.
        let reg_b = IssuedSnapshotRegistry::with_dir(&rollback_dir).unwrap();

        // Tampered snapshot on B fails with -32003 and leaves the valid receipt intact.
        let mut tampered = snap.clone();
        tampered.before_state["name"] = json!("Tampered");
        let tampered_err = handle_jsonrpc_request_with_policy_and_registry(
            &json!({
                "jsonrpc": "2.0",
                "id": 901,
                "method": "guap/rollback",
                "params": { "snapshot": tampered, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
            &reg_b,
        )
        .unwrap();
        assert_eq!(tampered_err["error"]["code"], json!(-32003));
        assert!(receipt_path.is_file());
        assert!(
            ProfileStore::with_dir(&store_dir)
                .find_profile("CrossProc")
                .unwrap()
                .is_some()
        );

        // Legitimate snapshot on B succeeds and deletes both the receipt file and saved profile.
        let rb_ok = handle_jsonrpc_request_with_policy_and_registry(
            &json!({
                "jsonrpc": "2.0",
                "id": 902,
                "method": "guap/rollback",
                "params": { "snapshot": snap, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
            &reg_b,
        )
        .unwrap();
        assert_eq!(rb_ok["result"]["structuredContent"]["rolled_back"], json!(true));
        assert!(!receipt_path.exists());
        assert!(
            ProfileStore::with_dir(&store_dir)
                .find_profile("CrossProc")
                .unwrap()
                .is_none()
        );

        // Second live replay on B fails with -32003.
        let replay_b = handle_jsonrpc_request_with_policy_and_registry(
            &json!({
                "jsonrpc": "2.0",
                "id": 903,
                "method": "guap/rollback",
                "params": { "snapshot": snap, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
            &reg_b,
        )
        .unwrap();
        assert_eq!(replay_b["error"]["code"], json!(-32003));

        // Registry A also cannot replay after B unlinked the on-disk receipt.
        let replay_a = handle_jsonrpc_request_with_policy_and_registry(
            &json!({
                "jsonrpc": "2.0",
                "id": 904,
                "method": "guap/rollback",
                "params": { "snapshot": snap, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
            &reg_a,
        )
        .unwrap();
        assert_eq!(replay_a["error"]["code"], json!(-32003));
    }

    #[test]
    fn dry_run_preview_does_not_write_to_rollback_dir() {
        let tmp = tempfile::TempDir::new().unwrap();
        let rollback_dir = tmp.path().join("rollback");
        let store_dir = tmp.path().join("profiles");
        let log_path = sample_robocopy_log(tmp.path());
        let reg = IssuedSnapshotRegistry::with_dir(&rollback_dir).unwrap();

        let prof_preview = handle_jsonrpc_request_with_policy_and_registry(
            &json!({
                "jsonrpc": "2.0",
                "id": 910,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_profiles",
                    "arguments": {
                        "action": "save",
                        "name": "DryRunOnly",
                        "store_dir": store_dir.display().to_string(),
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
            &reg,
        )
        .unwrap();
        let prof_payload = parse_result_json(&prof_preview);
        assert_eq!(prof_payload["rollback_snapshot"]["restorable"], json!(true));
        assert_eq!(std::fs::read_dir(&rollback_dir).unwrap().count(), 0);
        assert!(!store_dir.exists());

        let fresh_out = tmp.path().join("fresh.html");
        let report_preview = handle_jsonrpc_request_with_policy_and_registry(
            &json!({
                "jsonrpc": "2.0",
                "id": 911,
                "method": "tools/call",
                "params": {
                    "name": "robocopy2rust_report",
                    "arguments": {
                        "log_path": log_path.display().to_string(),
                        "output": fresh_out.display().to_string(),
                        "format": "html",
                        "dry_run": true
                    }
                }
            }),
            PolicyMode::DryRunOnly,
            &reg,
        )
        .unwrap();
        let report_payload = parse_result_json(&report_preview);
        let dry_snap: RollbackSnapshot = serde_json::from_value(report_payload["rollback_snapshot"].clone()).unwrap();
        assert!(dry_snap.restorable);
        assert_eq!(std::fs::read_dir(&rollback_dir).unwrap().count(), 0);

        let reg_fresh = IssuedSnapshotRegistry::with_dir(&rollback_dir).unwrap();
        let replay_err = handle_jsonrpc_request_with_policy_and_registry(
            &json!({
                "jsonrpc": "2.0",
                "id": 912,
                "method": "guap/rollback",
                "params": { "snapshot": dry_snap, "dry_run": false, "confirm_destructive": true }
            }),
            PolicyMode::AllowMutating,
            &reg_fresh,
        )
        .unwrap();
        assert_eq!(replay_err["error"]["code"], json!(-32003));
    }
}
