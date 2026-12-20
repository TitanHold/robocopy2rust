//! `SuiteWorkbenchHost` bridge exposing `robocopy2rust` validation diagnostics,
//! file action logs, bidirectional `CommandLineToArgvW` CLI parsing, and `/MIR`
//! Approval Card gating to `guap-gui-win32` and `guap-gui-iced`.

use guap_table::{
    ApprovalCardViewModel, ApprovalStatus, CellValue, ColumnDef, ColumnType, DomainCategoryNode, DomainToolEntry,
    GuapQuery, RollbackContract, Row, SuiteWorkbenchHost, TableData, TableSchema, TableSnapshot, TargetEnvironment,
    UiPolicyPosture, apply_query,
};
use robocopy2rust_core::{
    RobocopyJob, ValidationSeverity, find_preset, format_command_line, parse_command_line, validate_job,
};
use robocopy2rust_runner::RunResult;

use crate::file_actions_table;

/// `SuiteWorkbenchHost` implementation for `robocopy2rust` (`StandaloneSuite`).
#[derive(Debug, Clone, Default)]
pub struct RobocopyWorkbenchHost {
    pub job: RobocopyJob,
    pub last_result: Option<RunResult>,
}

impl RobocopyWorkbenchHost {
    /// Creates a new `RobocopyWorkbenchHost` initialized with default safe retry options.
    pub fn new(job: RobocopyJob) -> Self {
        Self { job, last_result: None }
    }

    /// Attaches a completed `RunResult` for `robocopy2rust.file_actions` table inspection.
    pub fn with_result(mut self, result: RunResult) -> Self {
        self.last_result = Some(result);
        self
    }

    fn diagnostics_table(&self) -> TableData {
        let schema = TableSchema::new(
            "robocopy2rust.diagnostics",
            "Robocopy Pre-Flight Validation & Diagnostics",
            vec![
                ColumnDef::new("code", "Code", ColumnType::Text).with_width_hint(160),
                ColumnDef::new("severity", "Severity", ColumnType::Text).with_width_hint(100),
                ColumnDef::new("message", "Diagnostic", ColumnType::Text).with_width_hint(380),
                ColumnDef::new("suggestion", "Remediation", ColumnType::Text).with_width_hint(260),
            ],
        );
        let findings = validate_job(&self.job);
        let rows: Vec<Row> = findings
            .iter()
            .enumerate()
            .map(|(idx, f)| {
                let sev = match f.severity {
                    ValidationSeverity::Error => "Error",
                    ValidationSeverity::Warning => "Warning",
                    ValidationSeverity::Info => "Info",
                };
                Row::new(
                    (idx + 1) as u64,
                    vec![
                        CellValue::Text(f.code.clone()),
                        CellValue::Text(sev.to_string()),
                        CellValue::Text(f.message.clone()),
                        f.suggestion
                            .as_ref()
                            .map(|s| CellValue::Text(s.clone()))
                            .unwrap_or(CellValue::Null),
                    ],
                )
            })
            .collect();
        apply_query(&schema, &rows, &guap_table::TableQuery::default()).unwrap_or(TableData {
            schema,
            rows: Vec::new(),
            total_rows: 0,
        })
    }
}

impl SuiteWorkbenchHost for RobocopyWorkbenchHost {
    fn suite_id(&self) -> &'static str {
        "robocopy2rust"
    }

    fn display_title(&self) -> &'static str {
        "robocopy2rust — Robocopy Dual-GUI & Audit Suite"
    }

    fn default_posture(&self) -> UiPolicyPosture {
        UiPolicyPosture::DryRunOnly
    }

    fn domain_tree(&self) -> Vec<DomainCategoryNode> {
        vec![
            DomainCategoryNode {
                category_id: "audit".to_string(),
                label: "Audit & Telemetry".to_string(),
                tools: vec![
                    DomainToolEntry {
                        tool_id: "robocopy2rust.diagnostics".to_string(),
                        label: "Pre-Flight Validation".to_string(),
                        is_mutating: false,
                        target_mode_label: "Live-Host".to_string(),
                    },
                    DomainToolEntry {
                        tool_id: "robocopy2rust.file_actions".to_string(),
                        label: "File Actions Log".to_string(),
                        is_mutating: false,
                        target_mode_label: "Dual".to_string(),
                    },
                ],
            },
            DomainCategoryNode {
                category_id: "actions".to_string(),
                label: "Transfer Actions".to_string(),
                tools: vec![DomainToolEntry {
                    tool_id: "robocopy2rust.run_mirror".to_string(),
                    label: "Execute Transfer Job".to_string(),
                    is_mutating: true,
                    target_mode_label: "Live-Host".to_string(),
                }],
            },
        ]
    }

    fn execute_readonly_table(
        &self,
        tool_id: &str,
        query: &GuapQuery,
        target: &TargetEnvironment,
    ) -> Result<TableSnapshot, String> {
        let raw_table = match tool_id {
            "robocopy2rust.diagnostics" => self.diagnostics_table(),
            "robocopy2rust.file_actions" => match &self.last_result {
                Some(res) => file_actions_table(res),
                None => TableData {
                    schema: TableSchema::new("robocopy2rust.file_actions", "Robocopy File Actions", Vec::new()),
                    rows: Vec::new(),
                    total_rows: 0,
                },
            },
            other => return Err(format!("unknown robocopy2rust table tool '{other}'")),
        };
        let data = query.execute(&raw_table).map_err(|e| e.to_string())?;
        Ok(TableSnapshot {
            tool_id: tool_id.to_string(),
            data,
            cli_preview: self.build_cli_preview(tool_id, query, target),
            custody_root_sha256: None,
        })
    }

    fn build_cli_preview(&self, _tool_id: &str, _query: &GuapQuery, _target: &TargetEnvironment) -> String {
        format_command_line(&self.job)
    }

    fn parse_cli_into_state(&mut self, raw_cli: &str) -> Result<(String, GuapQuery, Vec<String>), String> {
        let parsed = parse_command_line(raw_cli);
        self.job = parsed.job;
        let mut warnings = parsed.warnings;
        for f in validate_job(&self.job) {
            warnings.push(format!("{}: {}", f.code, f.message));
        }
        Ok(("robocopy2rust.diagnostics".to_string(), GuapQuery::new(), warnings))
    }

    fn stage_mutating_action(&self, tool_id: &str, args_json: &str) -> Result<ApprovalCardViewModel, String> {
        let destructive = !self.job.destructive_switch_names().is_empty() || args_json_has_destructive_flags(args_json);

        let rollback = if destructive {
            RollbackContract::IrreversibleConfirmToken {
                required_token: "MIRROR".to_string(),
            }
        } else {
            RollbackContract::ReversibleSnapshot {
                snapshot_manifest_path: "custody/robocopy_preview.json".to_string(),
            }
        };

        let warnings = validate_job(&self.job)
            .into_iter()
            .map(|f| format!("{}: {}", f.code, f.message))
            .collect();

        Ok(ApprovalCardViewModel {
            card_id: "robocopy-card-1".to_string(),
            suite: "robocopy2rust".to_string(),
            tool_name: tool_id.to_string(),
            cli_preview: format_command_line(&self.job),
            json_rpc_args: args_json.to_string(),
            dry_run_diff_summary: vec!["Simulated Robocopy /L preview ready".to_string()],
            validation_warnings: warnings,
            rollback,
            status: ApprovalStatus::Pending,
        })
    }
}

fn string_has_destructive_switch(raw: &str) -> bool {
    let parsed = parse_command_line(raw).job;
    if !parsed.destructive_switch_names().is_empty() {
        return true;
    }
    let probe = RobocopyJob {
        extra_args: vec![raw.to_string()],
        ..RobocopyJob::default()
    };
    !probe.destructive_switch_names().is_empty()
}

fn args_json_has_destructive_flags(args_json: &str) -> bool {
    fn walk_value(val: &serde_json::Value) -> bool {
        match val {
            serde_json::Value::String(s) => string_has_destructive_switch(s),
            serde_json::Value::Array(arr) => arr.iter().any(walk_value),
            serde_json::Value::Object(map) => {
                if let Some(preset_name) = map.get("preset").and_then(serde_json::Value::as_str)
                    && find_preset(preset_name)
                        .is_some_and(|p| p.destructive || !p.job.destructive_switch_names().is_empty())
                {
                    return true;
                }
                if let Some(job_val) = map.get("job")
                    && let Ok(job) = serde_json::from_value::<RobocopyJob>(job_val.clone())
                    && !job.destructive_switch_names().is_empty()
                {
                    return true;
                }
                if map
                    .get("mirror")
                    .or_else(|| map.get("purge"))
                    .or_else(|| map.get("move_files"))
                    .or_else(|| map.get("move_files_and_dirs"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
                {
                    return true;
                }
                map.values().any(walk_value)
            }
            _ => false,
        }
    }

    if let Ok(val) = serde_json::from_str::<serde_json::Value>(args_json)
        && walk_value(&val)
    {
        return true;
    }
    string_has_destructive_switch(args_json)
}

#[cfg(test)]
mod tests {
    use guap_table::{ForensicCaseLock, GuapShellAction, GuapShellMode, GuapShellState};

    use super::*;

    #[test]
    fn robocopy_workbench_parses_cli_flags_and_enforces_mirror_token_and_readonly_lock() {
        let mut host = RobocopyWorkbenchHost::default();
        let (tool_id, query, _warnings) = host
            .parse_cli_into_state(r#"robocopy "C:\Data Src\\" "D:\Backup Dst\\" /MIR /L"#)
            .expect("parsed");
        assert_eq!(tool_id, "robocopy2rust.diagnostics");
        assert!(host.job.copy.mirror);
        assert!(host.job.logging.list_only);

        let (_tool_id2, _q2, live_warnings) = host
            .parse_cli_into_state(r#"robocopy "C:\Data Src\\" "D:\Backup Dst\\" /MIR"#)
            .expect("parsed live");
        assert!(!live_warnings.is_empty());

        let snap = host
            .execute_readonly_table(&tool_id, &query, &TargetEnvironment::LiveHost)
            .expect("diagnostics snapshot");
        assert!(!snap.data.rows.is_empty());

        let card = host
            .stage_mutating_action("robocopy2rust.run_mirror", "{}")
            .expect("staged");
        assert!(matches!(
            card.rollback,
            RollbackContract::IrreversibleConfirmToken { ref required_token } if required_token == "MIRROR"
        ));

        let mut shell = GuapShellState::new(GuapShellMode::StandaloneSuite, host.suite_id(), host.default_posture());
        shell.approval_cards.push(card);

        // Forensic Case Locker forces -32003 refusal
        shell.dispatch(GuapShellAction::ToggleForensicCaseLock(Some(ForensicCaseLock {
            enabled: true,
            case_id: "INC-204".to_string(),
            evidence_id: "EV-01".to_string(),
            examiner: "analyst".to_string(),
            bates_prefix: None,
        })));
        shell.dispatch(GuapShellAction::ApproveCard {
            card_id: "robocopy-card-1".to_string(),
            typed_confirmation: Some("MIRROR".to_string()),
        });
        assert_eq!(shell.approval_cards[0].status, ApprovalStatus::RefusedReadOnlyLock);

        // Release lock + arm mutating + confirm MIRROR token
        shell.dispatch(GuapShellAction::ToggleForensicCaseLock(None));
        shell.dispatch(GuapShellAction::SetPolicyPosture(UiPolicyPosture::AllowMutating));
        shell.dispatch(GuapShellAction::ApproveCard {
            card_id: "robocopy-card-1".to_string(),
            typed_confirmation: Some("MIRROR".to_string()),
        });
        assert!(matches!(
            shell.approval_cards[0].status,
            ApprovalStatus::Executed { can_undo: false, .. }
        ));
    }

    #[test]
    fn stage_mutating_action_catches_case_insensitive_dash_and_smuggled_destructive_flags() {
        // Destructive switch in extra_args on the host job must require MIRROR token
        let mut host = RobocopyWorkbenchHost::default();
        host.job.extra_args.push("-purge".to_string());
        let card = host
            .stage_mutating_action("robocopy2rust.run_mirror", "{}")
            .expect("staged");
        assert!(matches!(
            card.rollback,
            RollbackContract::IrreversibleConfirmToken { ref required_token } if required_token == "MIRROR"
        ));

        // Lowercase /mir, -purge, /mov, /job:, and destructive preset in args_json must also require MIRROR token
        let clean_host = RobocopyWorkbenchHost::default();
        for payload in [
            r#"{"command": "robocopy C:\\Src D:\\Dst /mir"}"#,
            r#"{"command": "robocopy C:\\Src D:\\Dst -purge"}"#,
            r#"{"command": "robocopy C:\\Src D:\\Dst /mov"}"#,
            r#"{"command": "robocopy C:\\Src D:\\Dst /job:nightly"}"#,
            r#"{"preset": "exact-mirror"}"#,
            r#"{"job": {"copy": {"purge": true}}}"#,
        ] {
            let staged = clean_host
                .stage_mutating_action("robocopy2rust.run_mirror", payload)
                .expect("staged");
            assert!(
                matches!(
                    staged.rollback,
                    RollbackContract::IrreversibleConfirmToken { ref required_token } if required_token == "MIRROR"
                ),
                "payload {payload} must require IrreversibleConfirmToken(MIRROR), got: {:?}",
                staged.rollback
            );
        }
    }
}
