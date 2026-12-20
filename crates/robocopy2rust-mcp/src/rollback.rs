use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use guap_mcp::{JsonRpcError, PolicyGate, PolicyMode, RollbackSnapshot};
use robocopy2rust_core::{ProfileStore, SavedProfile, encode_hex_lower};
use robocopy2rust_report::ReportFormat;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::manifest::tool_is_known;

pub(crate) const MAX_ROLLBACK_FILE_BYTES: usize = 4 * 1024 * 1024;

/// Tracks server-issued [`RollbackSnapshot`] receipts for live `guap/rollback`
/// authentication and single-use replay protection.
#[derive(Debug, Default)]
pub(crate) struct IssuedSnapshotRegistry {
    snapshots: Mutex<BTreeMap<String, RollbackSnapshot>>,
}

impl IssuedSnapshotRegistry {
    pub(crate) fn register(&self, snapshot: RollbackSnapshot) {
        if snapshot.restorable && !snapshot.snapshot_id.trim().is_empty() {
            let mut guard = self.snapshots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.insert(snapshot.snapshot_id.clone(), snapshot);
        }
    }

    pub(crate) fn capture_from_result(&self, result: &Value) {
        let candidate = result
            .get("rollback_snapshot")
            .or_else(|| result.pointer("/structuredContent/rollback_snapshot"));
        if let Some(val) = candidate
            && let Ok(snap) = serde_json::from_value::<RollbackSnapshot>(val.clone())
        {
            self.register(snap);
        }
    }

    pub(crate) fn verify_and_consume(&self, snapshot: &RollbackSnapshot) -> Result<(), JsonRpcError> {
        let mut guard = self.snapshots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let verified = guard
            .get(&snapshot.snapshot_id)
            .is_some_and(|recorded| recorded == snapshot);
        if !verified {
            return Err(JsonRpcError::policy_denied(format!(
                "SAFETY REFUSAL: rollback snapshot '{}' was not issued by this server or was modified",
                snapshot.snapshot_id
            )));
        }
        // Atomically consume the server-issued snapshot before releasing the lock so
        // concurrent or repeated live rollback requests can never replay it.
        guard.remove(&snapshot.snapshot_id);
        Ok(())
    }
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

pub(crate) fn profile_store_from_args(args: &Value) -> ProfileStore {
    match args["store_dir"].as_str() {
        Some(dir) if !dir.trim().is_empty() => ProfileStore::with_dir(dir),
        _ => ProfileStore::default_store(),
    }
}

pub(crate) fn build_profiles_snapshot(
    store: &ProfileStore,
    operation: &str,
    name: &str,
) -> Result<RollbackSnapshot, String> {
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

pub(crate) fn build_report_snapshot(
    format: ReportFormat,
    fmt_str: &str,
    output: &Path,
    dry_run_preview: bool,
) -> Result<(Vec<String>, RollbackSnapshot), String> {
    let (planned_paths, bundle_dir) = planned_report_paths(format, output);
    let bundle_dir_existed = bundle_dir.as_ref().is_none_or(|d| d.exists());
    let mut files = Vec::with_capacity(planned_paths.len());
    let mut planned_strings = Vec::with_capacity(planned_paths.len());
    let mut restorable = true;
    let mut non_restorable_paths = Vec::new();

    for path in &planned_paths {
        let p_str = path.display().to_string();
        planned_strings.push(p_str.clone());
        if path.is_file() {
            if dry_run_preview {
                restorable = false;
                non_restorable_paths.push(p_str.clone());
                files.push(ReportFileSnapshot {
                    path: p_str,
                    existed_before: true,
                    prior_bytes_hex: None,
                    oversized: false,
                });
            } else {
                let meta =
                    std::fs::metadata(path).map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
                if meta.len() > MAX_ROLLBACK_FILE_BYTES as u64 {
                    restorable = false;
                    non_restorable_paths.push(p_str.clone());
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
            }
        } else if path.exists() {
            restorable = false;
            non_restorable_paths.push(p_str.clone());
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
    } else if dry_run_preview {
        format!(
            "Dry-run preview omitted prior file contents for pre-existing target(s): {}",
            non_restorable_paths.join(", ")
        )
    } else {
        format!(
            "One or more existing target files exceed 4 MiB or are non-regular files: {}",
            non_restorable_paths.join(", ")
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

pub(crate) fn dispatch_rollback(
    params: &Value,
    gate: &PolicyGate,
    registry: &IssuedSnapshotRegistry,
) -> Result<Value, JsonRpcError> {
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
        "robocopy2rust_profiles" => {
            if !dry_run {
                registry.verify_and_consume(&snapshot)?;
            }
            execute_profiles_rollback(&snapshot, dry_run)
        }
        "robocopy2rust_report" => {
            if !dry_run {
                registry.verify_and_consume(&snapshot)?;
            }
            execute_report_rollback(&snapshot, dry_run)
        }
        action if tool_is_known(action) => Err(JsonRpcError::internal_error(format!(
            "action '{action}' does not implement automated rollback"
        ))),
        unknown => Err(JsonRpcError::method_not_found(format!(
            "unknown rollback action '{unknown}'"
        ))),
    }
}
