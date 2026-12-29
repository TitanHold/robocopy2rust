use serde_json::{Value, json};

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
                    "format": { "type": "string", "description": "html, json, markdown, csv, tsv, or all" },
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

pub(crate) fn tool_input_schema(tool_name: &str) -> Option<Value> {
    let manifest = get_tools_manifest();
    manifest
        .as_array()?
        .iter()
        .find(|t| t.get("name").and_then(Value::as_str) == Some(tool_name))
        .and_then(|t| t.get("inputSchema").cloned())
}

pub(crate) fn tool_is_known(tool_name: &str) -> bool {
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
