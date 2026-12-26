use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use guap_mcp::{JsonRpcError, PolicyGate, PolicyMode, RollbackSnapshot};
use robocopy2rust_core::{ProfileStore, SavedProfile, encode_hex_lower};
use robocopy2rust_report::ReportFormat;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tracing::error;

use crate::manifest::tool_is_known;

pub(crate) const MAX_ROLLBACK_FILE_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_ROLLBACK_RECEIPT_BYTES: usize = 10 * 1024 * 1024;
const ROLLBACK_FILE_SUFFIX: &str = ".rollback.json";
const MAX_SNAPSHOT_ID_LEN: usize = 128;

static ROLLBACK_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn unissued_snapshot_error(snapshot_id: &str) -> JsonRpcError {
    JsonRpcError::policy_denied(format!(
        "SAFETY REFUSAL: rollback snapshot '{snapshot_id}' was not issued by this server or was modified"
    ))
}

fn validate_snapshot_id(snapshot_id: &str) -> Result<(), String> {
    if snapshot_id.is_empty() || snapshot_id.len() > MAX_SNAPSHOT_ID_LEN {
        return Err(format!("rollback snapshot_id must be 1..={MAX_SNAPSHOT_ID_LEN} bytes"));
    }
    if snapshot_id.starts_with('.')
        || snapshot_id.contains("..")
        || !snapshot_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!(
            "invalid rollback snapshot_id '{snapshot_id}': only ASCII [A-Za-z0-9._-] without leading '.' or '..' is permitted"
        ));
    }
    Ok(())
}

fn check_existing_rollback_dir(dir: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("rollback directory '{}' must not be a symlink", dir.display()),
        ));
    }
    if !meta.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("rollback directory '{}' is not a directory", dir.display()),
        ));
    }
    Ok(())
}

fn ensure_rollback_dir(dir: &Path) -> io::Result<()> {
    if dir.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "rollback directory path must not be empty",
        ));
    }
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("rollback directory '{}' must not be a symlink", dir.display()),
                ));
            }
            if !meta.file_type().is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("rollback directory '{}' is not a directory", dir.display()),
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(dir)?;
            check_existing_rollback_dir(dir)?;
        }
        Err(e) => return Err(e),
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn write_snapshot_atomic(dir: &Path, snapshot_id: &str, bytes: &[u8]) -> io::Result<()> {
    check_existing_rollback_dir(dir)?;
    let dst = dir.join(format!("{snapshot_id}{ROLLBACK_FILE_SUFFIX}"));
    let seq = ROLLBACK_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(".{snapshot_id}.{}.{seq}.tmp", std::process::id()));

    let write_res = (|| -> io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, &dst) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

fn read_snapshot_file_bounded(path: &Path, snapshot_id: &str) -> Result<RollbackSnapshot, JsonRpcError> {
    let meta = fs::symlink_metadata(path).map_err(|_| unissued_snapshot_error(snapshot_id))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(unissued_snapshot_error(snapshot_id));
    }
    if meta.len() > MAX_ROLLBACK_RECEIPT_BYTES as u64 {
        return Err(unissued_snapshot_error(snapshot_id));
    }
    let file = fs::File::open(path).map_err(|_| unissued_snapshot_error(snapshot_id))?;
    let file_meta = file.metadata().map_err(|_| unissued_snapshot_error(snapshot_id))?;
    if !file_meta.file_type().is_file() || file_meta.len() > MAX_ROLLBACK_RECEIPT_BYTES as u64 {
        return Err(unissued_snapshot_error(snapshot_id));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != file_meta.dev() || meta.ino() != file_meta.ino() {
            return Err(unissued_snapshot_error(snapshot_id));
        }
    }
    let mut bytes = Vec::new();
    file.take((MAX_ROLLBACK_RECEIPT_BYTES as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unissued_snapshot_error(snapshot_id))?;
    if bytes.len() > MAX_ROLLBACK_RECEIPT_BYTES {
        return Err(unissued_snapshot_error(snapshot_id));
    }
    serde_json::from_slice(&bytes).map_err(|_| unissued_snapshot_error(snapshot_id))
}

/// Tracks server-issued [`RollbackSnapshot`] receipts for live `guap/rollback`
/// authentication and single-use replay protection.
#[derive(Debug, Default)]
pub struct IssuedSnapshotRegistry {
    snapshots: Mutex<BTreeMap<String, RollbackSnapshot>>,
    storage_dir: Option<PathBuf>,
}

impl IssuedSnapshotRegistry {
    /// Creates a persistent registry backed by `dir`, creating it with `0o700`
    /// permissions on Unix and rejecting symlinked or non-directory paths.
    pub fn with_dir(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        ensure_rollback_dir(&dir)?;
        Ok(Self {
            snapshots: Mutex::new(BTreeMap::new()),
            storage_dir: Some(dir),
        })
    }

    pub fn storage_dir(&self) -> Option<&Path> {
        self.storage_dir.as_deref()
    }

    pub fn register(&self, snapshot: RollbackSnapshot) {
        if let Err(err) = self.try_register(snapshot) {
            error!(error = %err, "Failed persisting issued rollback snapshot");
        }
    }

    pub(crate) fn try_register(&self, snapshot: RollbackSnapshot) -> Result<(), String> {
        if !snapshot.restorable || snapshot.snapshot_id.trim().is_empty() {
            return Ok(());
        }
        validate_snapshot_id(&snapshot.snapshot_id)?;
        let mut guard = self.snapshots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(ref dir) = self.storage_dir {
            let bytes = serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())?;
            if bytes.len() > MAX_ROLLBACK_RECEIPT_BYTES {
                return Err(format!(
                    "rollback snapshot '{}' exceeds {} byte limit",
                    snapshot.snapshot_id, MAX_ROLLBACK_RECEIPT_BYTES
                ));
            }
            write_snapshot_atomic(dir, &snapshot.snapshot_id, &bytes)
                .map_err(|e| format!("failed persisting rollback snapshot '{}': {e}", snapshot.snapshot_id))?;
        }
        guard.insert(snapshot.snapshot_id.clone(), snapshot);
        Ok(())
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

    pub fn verify_and_consume(&self, snapshot: &RollbackSnapshot) -> Result<(), JsonRpcError> {
        validate_snapshot_id(&snapshot.snapshot_id).map_err(|_| unissued_snapshot_error(&snapshot.snapshot_id))?;
        let mut guard = self.snapshots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(ref dir) = self.storage_dir {
            check_existing_rollback_dir(dir).map_err(|_| unissued_snapshot_error(&snapshot.snapshot_id))?;
            let path = dir.join(format!("{}{ROLLBACK_FILE_SUFFIX}", snapshot.snapshot_id));
            let recorded = read_snapshot_file_bounded(&path, &snapshot.snapshot_id)?;
            if !recorded.restorable || recorded.snapshot_id != snapshot.snapshot_id || recorded != *snapshot {
                return Err(unissued_snapshot_error(&snapshot.snapshot_id));
            }
            // Atomically unlink the on-disk receipt so cross-process or repeated live
            // rollback calls can never replay it.
            return match fs::remove_file(&path) {
                Ok(()) => {
                    guard.remove(&snapshot.snapshot_id);
                    Ok(())
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => Err(unissued_snapshot_error(&snapshot.snapshot_id)),
                Err(e) => Err(JsonRpcError::policy_denied(format!(
                    "SAFETY REFUSAL: failed consuming rollback snapshot '{}': {e}",
                    snapshot.snapshot_id
                ))),
            };
        }
        let verified = guard
            .get(&snapshot.snapshot_id)
            .is_some_and(|recorded| recorded.snapshot_id == snapshot.snapshot_id && recorded == snapshot);
        if !verified {
            return Err(unissued_snapshot_error(&snapshot.snapshot_id));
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
            let parent_dir = match path.parent() {
                Some(p) if !p.as_os_str().is_empty() => p,
                _ => Path::new("."),
            };
            if let Ok(pmeta) = fs::symlink_metadata(parent_dir) {
                if pmeta.file_type().is_symlink() || !pmeta.file_type().is_dir() {
                    return Err(JsonRpcError::internal_error(format!(
                        "refusing to restore report file under non-directory or symlink parent '{}'",
                        parent_dir.display()
                    )));
                }
            } else {
                fs::create_dir_all(parent_dir).map_err(|e| {
                    JsonRpcError::internal_error(format!("failed creating parent '{}': {e}", parent_dir.display()))
                })?;
            }
            if let Ok(meta) = fs::symlink_metadata(&path)
                && (meta.file_type().is_symlink() || !meta.file_type().is_file())
            {
                return Err(JsonRpcError::internal_error(format!(
                    "refusing to overwrite symlink or non-regular file during rollback: '{}'",
                    path.display()
                )));
            }
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("report");
            let seq = ROLLBACK_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp_path = parent_dir.join(format!(".{file_name}.restore.{}.{seq}.tmp", std::process::id()));
            let write_res = (|| -> io::Result<()> {
                let mut opts = OpenOptions::new();
                opts.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                let mut file = opts.open(&tmp_path)?;
                file.write_all(&bytes)?;
                file.sync_all()?;
                Ok(())
            })();
            if let Err(e) = write_res {
                let _ = fs::remove_file(&tmp_path);
                return Err(JsonRpcError::internal_error(format!(
                    "failed staging restore temp file '{}': {e}",
                    tmp_path.display()
                )));
            }
            if let Ok(meta) = fs::symlink_metadata(&path)
                && (meta.file_type().is_symlink() || !meta.file_type().is_file())
            {
                let _ = fs::remove_file(&tmp_path);
                return Err(JsonRpcError::internal_error(format!(
                    "refusing to overwrite symlink or non-regular file during rollback: '{}'",
                    path.display()
                )));
            }
            if let Err(e) = fs::rename(&tmp_path, &path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(JsonRpcError::internal_error(format!(
                    "failed restoring '{}': {e}",
                    path.display()
                )));
            }
            restored_count += 1;
        } else if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() {
                return Err(JsonRpcError::internal_error(format!(
                    "refusing to follow or delete symlink during rollback: '{}'",
                    path.display()
                )));
            }
            if meta.file_type().is_file() {
                fs::remove_file(&path)
                    .map_err(|e| JsonRpcError::internal_error(format!("failed deleting '{}': {e}", path.display())))?;
                deleted_count += 1;
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_snapshot_id_rejects_traversal_and_control_chars() {
        assert!(validate_snapshot_id("rb-1795894159000-42-0001").is_ok());
        assert!(validate_snapshot_id("snap_1.0-alpha").is_ok());

        let too_long = "a".repeat(MAX_SNAPSHOT_ID_LEN + 1);
        for bad in [
            "",
            ".",
            "..",
            ".hidden",
            "../escape",
            "a/b",
            "a\\b",
            "foo..bar",
            "a\0b",
            "a\nb",
            "bad id",
            "café",
            too_long.as_str(),
        ] {
            assert!(validate_snapshot_id(bad).is_err(), "expected rejection for {bad:?}");
        }
    }

    #[test]
    fn with_dir_rejects_file_and_symlink_and_verifies_file_integrity() {
        let tmp = tempfile::TempDir::new().unwrap();
        let file_path = tmp.path().join("not_a_dir");
        fs::write(&file_path, b"x").unwrap();
        assert!(IssuedSnapshotRegistry::with_dir(&file_path).is_err());

        let rb_dir = tmp.path().join("rollback");
        let reg = IssuedSnapshotRegistry::with_dir(&rb_dir).unwrap();
        assert_eq!(reg.storage_dir(), Some(rb_dir.as_path()));

        // Invalid snapshot_id is rejected without writing any file
        let bad_snap = RollbackSnapshot::new("robocopy2rust_profiles", "job", json!({}), "hint", true)
            .with_snapshot_id("../escape");
        assert!(reg.try_register(bad_snap.clone()).is_err());
        assert!(reg.verify_and_consume(&bad_snap).is_err());
        assert_eq!(fs::read_dir(&rb_dir).unwrap().count(), 0);

        // Non-restorable snapshot is not persisted
        let non_rest = RollbackSnapshot::non_restorable("robocopy2rust_profiles", "job", json!({}), "hint");
        reg.try_register(non_rest).unwrap();
        assert_eq!(fs::read_dir(&rb_dir).unwrap().count(), 0);

        // Mismatched snapshot_id inside on-disk JSON fails with -32003
        let spoofed = RollbackSnapshot::new("robocopy2rust_profiles", "job", json!({}), "hint", true)
            .with_snapshot_id("rb-actual-id");
        let expected = spoofed.clone().with_snapshot_id("rb-expected-id");
        fs::write(
            rb_dir.join("rb-expected-id.rollback.json"),
            serde_json::to_vec_pretty(&spoofed).unwrap(),
        )
        .unwrap();
        assert_eq!(reg.verify_and_consume(&expected).unwrap_err().code, -32003);

        // Oversized snapshot file fails with -32003
        let big = RollbackSnapshot::new("robocopy2rust_profiles", "job", json!({}), "hint", true)
            .with_snapshot_id("rb-oversized");
        let big_path = rb_dir.join("rb-oversized.rollback.json");
        let f = fs::File::create(&big_path).unwrap();
        f.set_len((MAX_ROLLBACK_RECEIPT_BYTES as u64) + 1).unwrap();
        drop(f);
        assert_eq!(reg.verify_and_consume(&big).unwrap_err().code, -32003);

        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};

            let dir_mode = fs::metadata(&rb_dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);

            let link_dir = tmp.path().join("rollback_link");
            symlink(&rb_dir, &link_dir).unwrap();
            assert!(IssuedSnapshotRegistry::with_dir(&link_dir).is_err());

            let real_snap = RollbackSnapshot::new("robocopy2rust_profiles", "job", json!({}), "hint", true)
                .with_snapshot_id("rb-real-target");
            let outside_file = tmp.path().join("outside.rollback.json");
            fs::write(&outside_file, serde_json::to_vec_pretty(&real_snap).unwrap()).unwrap();
            let link_file = rb_dir.join("rb-real-target.rollback.json");
            symlink(&outside_file, &link_file).unwrap();
            assert_eq!(reg.verify_and_consume(&real_snap).unwrap_err().code, -32003);
            assert!(outside_file.is_file());
        }
    }

    #[cfg(unix)]
    #[test]
    fn execute_report_rollback_refuses_symlinks() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::TempDir::new().unwrap();
        let victim = tmp.path().join("victim.txt");
        fs::write(&victim, b"untouched").unwrap();
        let report_path = tmp.path().join("report.html");
        fs::write(&report_path, b"old").unwrap();
        let (_, snap) = build_report_snapshot(ReportFormat::Html, "html", &report_path, false).unwrap();
        // Replace target with symlink before rollback.
        fs::remove_file(&report_path).unwrap();
        symlink(&victim, &report_path).unwrap();

        let state: ReportRollbackState = serde_json::from_value(snap.previous_state.clone()).unwrap();
        let res = execute_report_rollback(&snap, state, false);
        assert!(res.is_err());
        assert_eq!(fs::read(&victim).unwrap(), b"untouched");
    }
}
