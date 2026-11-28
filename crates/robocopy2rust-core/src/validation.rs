use crate::command::normalize_robocopy_path;
use crate::format::is_valid_kmg_spec;
use crate::model::{LogFileMode, RobocopyJob, is_side_effect_switch_token, looks_like_robocopy_switch};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValidationSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationFinding {
    pub code: String,
    pub severity: ValidationSeverity,
    pub message: String,
    pub suggestion: Option<String>,
}

fn is_windows_drive_or_unc(s: &str) -> bool {
    let bytes = s.as_bytes();
    let is_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let is_unc = s.starts_with(r"\\") || s.starts_with("//");
    is_drive || is_unc
}

fn resolve_longest_existing_path(path: &std::path::Path) -> Option<std::path::PathBuf> {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Some(canon);
    }
    let mut missing_suffix: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path;
    while let Some(name) = cur.file_name() {
        missing_suffix.push(name.to_os_string());
        let parent = cur.parent()?;
        let lookup_parent = if parent.as_os_str().is_empty() {
            std::path::Path::new(".")
        } else {
            parent
        };
        if let Ok(mut canon_parent) = std::fs::canonicalize(lookup_parent) {
            for part in missing_suffix.into_iter().rev() {
                canon_parent.push(part);
            }
            return Some(canon_parent);
        }
        if parent.as_os_str().is_empty() {
            return None;
        }
        cur = parent;
    }
    None
}

fn canonical_or_normalized(raw: &str) -> String {
    let norm = normalize_robocopy_path(raw);
    if norm.is_empty() {
        return String::new();
    }
    let trimmed = raw.trim().trim_matches('"').trim();
    let lookup = if trimmed == "/" { "/" } else { norm.as_str() };
    let is_win_path = is_windows_drive_or_unc(lookup);
    let resolved = if !cfg!(windows) && is_win_path {
        lookup.to_string()
    } else {
        let candidate_path: std::path::PathBuf =
            if !is_win_path && !lookup.starts_with('/') && !lookup.starts_with('\\') {
                if let Ok(cwd) = std::env::current_dir() {
                    cwd.join(lookup)
                } else {
                    std::path::PathBuf::from(lookup)
                }
            } else {
                std::path::PathBuf::from(lookup)
            };
        resolve_longest_existing_path(&candidate_path)
            .or_else(|| {
                // If path ended with `..` under a non-existent child, collapse lexically once and retry canonicalization.
                let mut collapsed = std::path::PathBuf::new();
                for comp in candidate_path.components() {
                    match comp {
                        std::path::Component::CurDir => {}
                        std::path::Component::ParentDir => {
                            collapsed.pop();
                        }
                        other => collapsed.push(other.as_os_str()),
                    }
                }
                if collapsed.as_os_str().is_empty() {
                    None
                } else {
                    resolve_longest_existing_path(&collapsed)
                }
            })
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| lookup.to_string())
    };

    let lower_raw = resolved.replace('/', "\\").to_ascii_lowercase();
    let lower = if let Some(unc) = lower_raw
        .strip_prefix(r"\\?\unc\")
        .or_else(|| lower_raw.strip_prefix(r"\\.\unc\"))
    {
        format!(r"\\{unc}")
    } else if let Some(rest) = lower_raw
        .strip_prefix(r"\\?\")
        .or_else(|| lower_raw.strip_prefix(r"\\.\"))
    {
        rest.to_string()
    } else {
        lower_raw
    };

    fn norm_win_comp(s: &str) -> &str {
        if s == "." || s == ".." {
            return s;
        }
        let t = s.trim_end_matches(['.', ' ']);
        if t.is_empty() { s } else { t }
    }

    let (prefix, rest): (String, Vec<&str>) = if let Some(after_unc) = lower.strip_prefix(r"\\") {
        let mut parts = after_unc.split('\\').filter(|s| !s.is_empty());
        match (parts.next(), parts.next()) {
            (Some(server), Some(share)) => (
                format!(r"\\{}\{}", norm_win_comp(server), norm_win_comp(share)),
                parts.collect(),
            ),
            _ => (
                r"\\".to_string(),
                after_unc.split('\\').filter(|s| !s.is_empty()).collect(),
            ),
        }
    } else if lower.len() >= 2 && lower.as_bytes()[0].is_ascii_alphabetic() && lower.as_bytes()[1] == b':' {
        (
            lower[..2].to_string(),
            lower[2..].split('\\').filter(|s| !s.is_empty()).collect(),
        )
    } else if let Some(after_root) = lower.strip_prefix('\\') {
        (
            "\\".to_string(),
            after_root.split('\\').filter(|s| !s.is_empty()).collect(),
        )
    } else {
        (String::new(), lower.split('\\').filter(|s| !s.is_empty()).collect())
    };

    let mut stack: Vec<&str> = Vec::with_capacity(rest.len());
    for seg in rest {
        let trimmed_ws = seg.trim_end_matches(' ');
        if trimmed_ws.is_empty() || trimmed_ws == "." {
            continue;
        }
        if trimmed_ws == ".." {
            if !stack.is_empty() && stack.last() != Some(&"..") {
                stack.pop();
            } else if prefix.is_empty() {
                stack.push("..");
            }
            continue;
        }
        stack.push(norm_win_comp(seg));
    }

    if prefix == "\\" {
        if stack.is_empty() {
            "\\".to_string()
        } else {
            format!("\\{}", stack.join("\\"))
        }
    } else if !prefix.is_empty() {
        if stack.is_empty() {
            prefix
        } else {
            format!("{prefix}\\{}", stack.join("\\"))
        }
    } else {
        stack.join("\\")
    }
}

fn path_nesting(src: &str, dst: &str) -> (bool, bool, bool) {
    let s = canonical_or_normalized(src);
    let d = canonical_or_normalized(dst);
    if s.is_empty() || d.is_empty() {
        return (false, false, false);
    }
    if s == d {
        return (true, false, false);
    }
    let is_unix_child = |p: &str| p.starts_with('\\') && !p.starts_with(r"\\");
    let dst_in_src = if s == "\\" {
        is_unix_child(&d)
    } else {
        d.starts_with(&format!("{s}\\"))
    };
    let src_in_dst = if d == "\\" {
        is_unix_child(&s)
    } else {
        s.starts_with(&format!("{d}\\"))
    };
    (false, dst_in_src, src_in_dst)
}

fn valid_run_hours(raw: &str) -> bool {
    let parts: Vec<&str> = raw.trim().split('-').collect();
    if parts.len() != 2 {
        return false;
    }
    parts.iter().all(|p| {
        if p.len() != 4 || !p.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        let hh: u32 = p[0..2].parse().unwrap_or(99);
        let mm: u32 = p[2..4].parse().unwrap_or(99);
        hh < 24 && mm < 60
    })
}

pub fn validate_job(job: &RobocopyJob) -> Vec<ValidationFinding> {
    let mut findings = Vec::new();
    let has_job_file = job.job_files.load_job.as_deref().is_some_and(|s| !s.trim().is_empty());

    if job.source.trim().is_empty() && !job.job_files.no_source_dir && !has_job_file {
        findings.push(ValidationFinding {
            code: "MISSING_SOURCE".to_string(),
            severity: ValidationSeverity::Error,
            message: "Source directory is empty.".to_string(),
            suggestion: Some("Select a source folder or check /NOSD when loading from a /JOB file.".to_string()),
        });
    }

    if job.destination.trim().is_empty() && !job.job_files.no_dest_dir && !has_job_file {
        findings.push(ValidationFinding {
            code: "MISSING_DEST".to_string(),
            severity: ValidationSeverity::Error,
            message: "Destination directory is empty.".to_string(),
            suggestion: Some("Select a destination folder or check /NODD when using /QUIT.".to_string()),
        });
    }

    if !job.source.trim().is_empty()
        && (looks_like_robocopy_switch(&job.source) || is_side_effect_switch_token(&job.source))
    {
        findings.push(ValidationFinding {
            code: "SWITCH_IN_PATH".to_string(),
            severity: ValidationSeverity::Error,
            message: format!(
                "Source path '{}' looks like a Robocopy switch rather than a directory path.",
                job.source.trim()
            ),
            suggestion: Some(
                "Pass Robocopy options as structured job settings instead of inside the source path.".to_string(),
            ),
        });
    }

    if !job.destination.trim().is_empty()
        && (looks_like_robocopy_switch(&job.destination) || is_side_effect_switch_token(&job.destination))
    {
        findings.push(ValidationFinding {
            code: "SWITCH_IN_PATH".to_string(),
            severity: ValidationSeverity::Error,
            message: format!(
                "Destination path '{}' looks like a Robocopy switch rather than a directory path.",
                job.destination.trim()
            ),
            suggestion: Some(
                "Pass Robocopy options as structured job settings instead of inside the destination path.".to_string(),
            ),
        });
    }

    for (field_name, items) in [
        ("file_specs", &job.file_specs),
        ("exclude_files", &job.selection.exclude_files),
        ("exclude_dirs", &job.selection.exclude_dirs),
    ] {
        for item in items {
            if !item.trim().is_empty() && (looks_like_robocopy_switch(item) || is_side_effect_switch_token(item)) {
                findings.push(ValidationFinding {
                    code: "SWITCH_IN_PATH".to_string(),
                    severity: ValidationSeverity::Error,
                    message: format!(
                        "Entry '{}' in {field_name} looks like a Robocopy switch rather than a path or file pattern.",
                        item.trim()
                    ),
                    suggestion: Some(
                        "Remove Robocopy switch syntax from file/exclusion lists and use dedicated job options."
                            .to_string(),
                    ),
                });
            }
        }
    }

    let (same, dst_in_src, src_in_dst) = path_nesting(&job.source, &job.destination);
    let destructive_names = job.destructive_switch_names();
    let has_mir_or_purge = destructive_names.contains(&"/MIR") || destructive_names.contains(&"/PURGE");
    if same {
        findings.push(ValidationFinding {
            code: "SAME_SRC_DST".to_string(),
            severity: ValidationSeverity::Error,
            message: "Source and Destination resolve to the same directory.".to_string(),
            suggestion: Some("Choose a separate destination directory.".to_string()),
        });
    } else if dst_in_src
        && (job.copy.subdirectories_non_empty || job.copy.subdirectories_including_empty || has_mir_or_purge)
    {
        findings.push(ValidationFinding {
            code: "RECURSIVE_DEST_IN_SRC".to_string(),
            severity: ValidationSeverity::Warning,
            message: "Destination is nested inside Source while recursive directory copying is enabled.".to_string(),
            suggestion: Some("Exclude the destination directory via /XD to avoid infinite recursion.".to_string()),
        });
    } else if src_in_dst && has_mir_or_purge {
        findings.push(ValidationFinding {
            code: "DESTRUCTIVE_SRC_IN_DST".to_string(),
            severity: ValidationSeverity::Error,
            message: "Source is nested inside Destination while /MIR or /PURGE is enabled; mirroring would delete the Source directory.".to_string(),
            suggestion: Some("Choose a destination that is NOT an ancestor of Source, or disable /MIR / /PURGE.".to_string()),
        });
    }

    let has_xj_or_xjd = job.selection.exclude_junctions
        || job.selection.exclude_dir_junctions
        || job.extra_args.iter().any(|arg| {
            matches!(
                arg.trim().to_ascii_uppercase().as_str(),
                "/XJ" | "-XJ" | "/XJD" | "-XJD"
            )
        });
    if has_mir_or_purge && !has_xj_or_xjd {
        findings.push(ValidationFinding {
            code: "MIR_WITHOUT_XJ".to_string(),
            severity: ValidationSeverity::Warning,
            message: "/MIR or /PURGE is enabled without /XJ or /XJD; Robocopy may traverse directory junctions/symlinks and purge target directories.".to_string(),
            suggestion: Some("Enable /XJ (Exclude Junction Points) or /XJD to prevent cross-volume junction deletion.".to_string()),
        });
    }

    if let Some(mt) = job.copy.multithreaded {
        if !(1..=128).contains(&mt) {
            findings.push(ValidationFinding {
                code: "MT_OUT_OF_RANGE".to_string(),
                severity: ValidationSeverity::Error,
                message: format!("/MT:{mt} is outside Robocopy's allowed range (1..=128)."),
                suggestion: Some("Set thread count between 1 and 128.".to_string()),
            });
        }
        if job.copy.inter_packet_gap_ms.is_some() {
            findings.push(ValidationFinding {
                code: "MT_INCOMPATIBLE_IPG".to_string(),
                severity: ValidationSeverity::Error,
                message: "/MT is incompatible with /IPG (Inter-Packet Gap).".to_string(),
                suggestion: Some("Disable /MT or clear /IPG.".to_string()),
            });
        }
        if job.copy.efs_raw {
            findings.push(ValidationFinding {
                code: "MT_INCOMPATIBLE_EFSRAW".to_string(),
                severity: ValidationSeverity::Error,
                message: "/MT is incompatible with /EFSRAW.".to_string(),
                suggestion: Some("Disable /MT when copying encrypted files in raw EFS mode.".to_string()),
            });
        }
        if job.retry.low_free_space_mode || job.retry.low_free_space_floor.is_some() {
            findings.push(ValidationFinding {
                code: "MT_INCOMPATIBLE_LFSM".to_string(),
                severity: ValidationSeverity::Error,
                message: "/MT is incompatible with /LFSM (Low Free Space Mode).".to_string(),
                suggestion: Some("Disable /MT when /LFSM is enabled.".to_string()),
            });
        }
    }

    if (job.retry.low_free_space_mode || job.retry.low_free_space_floor.is_some()) && job.copy.efs_raw {
        findings.push(ValidationFinding {
            code: "LFSM_INCOMPATIBLE_EFSRAW".to_string(),
            severity: ValidationSeverity::Error,
            message: "/LFSM is incompatible with /EFSRAW.".to_string(),
            suggestion: Some("Disable either /LFSM or /EFSRAW.".to_string()),
        });
    }

    if (job.copy.mirror || destructive_names.contains(&"/MIR"))
        && (job.copy.move_files
            || job.copy.move_files_and_dirs
            || destructive_names.contains(&"/MOV")
            || destructive_names.contains(&"/MOVE"))
    {
        findings.push(ValidationFinding {
            code: "MIR_WITH_MOVE".to_string(),
            severity: ValidationSeverity::Warning,
            message: "Combining /MIR with /MOV or /MOVE can delete files from both Source and Destination.".to_string(),
            suggestion: Some("Test thoroughly with Dry-Run (/L) before executing.".to_string()),
        });
    }

    if job.copy.create_tree_only && (job.copy.move_files || job.copy.move_files_and_dirs) {
        findings.push(ValidationFinding {
            code: "CREATE_WITH_MOVE".to_string(),
            severity: ValidationSeverity::Warning,
            message: "/CREATE creates zero-byte placeholder files and should not be combined with /MOV or /MOVE."
                .to_string(),
            suggestion: Some("Disable /MOV / /MOVE when building a /CREATE skeleton tree.".to_string()),
        });
    }

    if let Some(rh) = &job.copy.run_hours
        && !rh.trim().is_empty()
        && !valid_run_hours(rh)
    {
        findings.push(ValidationFinding {
            code: "INVALID_RUN_HOURS".to_string(),
            severity: ValidationSeverity::Error,
            message: format!("/RH:{rh} is invalid. Expected 24-hour HHMM-HHMM format (e.g. 2200-0600)."),
            suggestion: Some("Use four-digit 24h start and end times separated by a hyphen.".to_string()),
        });
    }

    for (flag, value_opt) in [
        ("/IoMaxSize", &job.throttle.io_max_size),
        ("/IoRate", &job.throttle.io_rate),
        ("/Threshold", &job.throttle.threshold),
        ("/LFSM", &job.retry.low_free_space_floor),
    ] {
        if let Some(val) = value_opt
            && !val.trim().is_empty()
            && !is_valid_kmg_spec(val)
        {
            findings.push(ValidationFinding {
                code: "INVALID_SIZE_SPEC".to_string(),
                severity: ValidationSeverity::Error,
                message: format!("{flag}:{val} must be an integer with optional K, M, or G suffix."),
                suggestion: Some("Example values: 64K, 25M, 2G, or plain byte count.".to_string()),
            });
        }
    }

    if (job.copy.backup_mode || job.copy.restartable_or_backup) && job.copy.copy_flags.skip_alt_data_streams {
        findings.push(ValidationFinding {
            code: "BACKUP_IGNORES_X".to_string(),
            severity: ValidationSeverity::Info,
            message: "Copy flag X (Skip Alt Data Streams) is ignored by Robocopy when /B or /ZB is enabled."
                .to_string(),
            suggestion: None,
        });
    }

    if let (Some(min), Some(max)) = (job.selection.min_size_bytes, job.selection.max_size_bytes)
        && min > max
    {
        findings.push(ValidationFinding {
            code: "MIN_GREATER_THAN_MAX".to_string(),
            severity: ValidationSeverity::Error,
            message: format!("/MIN:{min} is greater than /MAX:{max}; no files can match this size range."),
            suggestion: Some("Ensure /MIN is less than or equal to /MAX.".to_string()),
        });
    }

    if job.copy.monitor_changes == Some(0) || job.copy.monitor_minutes == Some(0) {
        findings.push(ValidationFinding {
            code: "INVALID_MONITOR_THRESHOLD".to_string(),
            severity: ValidationSeverity::Error,
            message: "/MON:0 and /MOT:0 are rejected by Robocopy (thresholds must be >= 1).".to_string(),
            suggestion: Some("Set /MON or /MOT to at least 1, or leave blank to disable monitoring.".to_string()),
        });
    }

    if job.logging.log_mode != LogFileMode::None && job.logging.log_path.as_deref().is_none_or(|p| p.trim().is_empty())
    {
        findings.push(ValidationFinding {
            code: "LOG_MODE_WITHOUT_PATH".to_string(),
            severity: ValidationSeverity::Warning,
            message: "A log file mode (/LOG or /UNILOG) is selected, but the log file path is empty.".to_string(),
            suggestion: Some("Specify a log file path or set Log Mode to None.".to_string()),
        });
    }

    if job.copy.per_file_run_hours && job.copy.run_hours.as_deref().is_none_or(|s| s.trim().is_empty()) {
        findings.push(ValidationFinding {
            code: "PF_WITHOUT_RH".to_string(),
            severity: ValidationSeverity::Warning,
            message: "/PF (per-file run hours check) is enabled without a /RH:hhmm-hhmm window.".to_string(),
            suggestion: Some("Specify a /RH:hhmm-hhmm window or uncheck /PF.".to_string()),
        });
    }

    if job.copy.backup_mode || job.copy.restartable_or_backup {
        findings.push(ValidationFinding {
            code: "BACKUP_PRIVILEGE_NOTE".to_string(),
            severity: ValidationSeverity::Info,
            message: "/B and /ZB backup mode may require Administrator / SeBackupPrivilege & SeRestorePrivilege."
                .to_string(),
            suggestion: None,
        });
    }

    if job.has_destructive_flags() {
        let flags = job.destructive_switch_names().join(", ");
        findings.push(ValidationFinding {
            code: "DESTRUCTIVE_FLAGS_ACTIVE".to_string(),
            severity: ValidationSeverity::Warning,
            message: format!("Destructive operation active ({flags}): files may be deleted."),
            suggestion: Some("Run a Dry-Run (/L) preview first to inspect planned deletions.".to_string()),
        });
    }

    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_mt_conflicts_and_destructive_flags() {
        let mut job = RobocopyJob {
            source: r"C:\Src".to_string(),
            destination: r"C:\Src\Sub".to_string(),
            ..Default::default()
        };
        job.copy.mirror = true;
        job.copy.multithreaded = Some(16);
        job.copy.inter_packet_gap_ms = Some(10);
        job.retry.low_free_space_mode = true;
        job.selection.min_size_bytes = Some(2048);
        job.selection.max_size_bytes = Some(1024);
        job.copy.monitor_changes = Some(0);
        job.logging.log_mode = LogFileMode::Overwrite;
        job.copy.per_file_run_hours = true;

        let findings = validate_job(&job);
        let codes: Vec<&str> = findings.iter().map(|f| f.code.as_str()).collect();
        assert!(codes.contains(&"RECURSIVE_DEST_IN_SRC"));
        assert!(codes.contains(&"MT_INCOMPATIBLE_IPG"));
        assert!(codes.contains(&"MT_INCOMPATIBLE_LFSM"));
        assert!(codes.contains(&"MIN_GREATER_THAN_MAX"));
        assert!(codes.contains(&"INVALID_MONITOR_THRESHOLD"));
        assert!(codes.contains(&"LOG_MODE_WITHOUT_PATH"));
        assert!(codes.contains(&"PF_WITHOUT_RH"));
        assert!(codes.contains(&"DESTRUCTIVE_FLAGS_ACTIVE"));
        assert!(codes.contains(&"MIR_WITHOUT_XJ"));

        // Source nested inside Destination with /MIR must be an Error
        let mut src_in_dst = RobocopyJob {
            source: r"C:\Root\Sub".to_string(),
            destination: r"C:\Root".to_string(),
            ..Default::default()
        };
        src_in_dst.copy.mirror = true;
        let sid_findings = validate_job(&src_in_dst);
        assert!(
            sid_findings
                .iter()
                .any(|f| f.code == "DESTRUCTIVE_SRC_IN_DST" && f.severity == ValidationSeverity::Error)
        );

        // Source inside Destination via .. traversal, drive root, unix root, and /PURGE in extra_args
        let mut traversal = RobocopyJob {
            source: r"C:\Root\Other\..\Sub".to_string(),
            destination: r"C:\Root\".to_string(),
            extra_args: vec!["/PURGE".to_string()],
            ..Default::default()
        };
        assert!(
            validate_job(&traversal)
                .iter()
                .any(|f| f.code == "DESTRUCTIVE_SRC_IN_DST" && f.severity == ValidationSeverity::Error)
        );
        traversal.selection.exclude_dir_junctions = true;
        assert!(!validate_job(&traversal).iter().any(|f| f.code == "MIR_WITHOUT_XJ"));

        let mut unix_root = RobocopyJob {
            source: "/data/projects".to_string(),
            destination: "/".to_string(),
            ..Default::default()
        };
        unix_root.copy.mirror = true;
        assert!(
            validate_job(&unix_root)
                .iter()
                .any(|f| f.code == "DESTRUCTIVE_SRC_IN_DST" && f.severity == ValidationSeverity::Error)
        );

        let mut drive_root = RobocopyJob {
            source: r"C:\Users\Data".to_string(),
            destination: r"C:\".to_string(),
            ..Default::default()
        };
        drive_root.copy.purge = true;
        assert!(
            validate_job(&drive_root)
                .iter()
                .any(|f| f.code == "DESTRUCTIVE_SRC_IN_DST" && f.severity == ValidationSeverity::Error)
        );

        // Non-existent relative child inside "." with /MIR must be detected as DESTRUCTIVE_SRC_IN_DST
        let mut rel_in_cwd = RobocopyJob {
            source: "nonexistent_relative_child_12345".to_string(),
            destination: ".".to_string(),
            ..Default::default()
        };
        rel_in_cwd.copy.mirror = true;
        assert!(
            validate_job(&rel_in_cwd)
                .iter()
                .any(|f| f.code == "DESTRUCTIVE_SRC_IN_DST" && f.severity == ValidationSeverity::Error)
        );

        // Quoted or trailing-slash /MIR / /PURGE smuggled in exclude_dirs must trigger DESTRUCTIVE_SRC_IN_DST + MIR_WITHOUT_XJ
        for smuggled in ["\"/MIR\"", "/MIR/", "\"/PURGE\"", "/PURGE/"] {
            let mut smuggled_job = RobocopyJob {
                source: r"C:\Root\Sub".to_string(),
                destination: r"C:\Root".to_string(),
                ..Default::default()
            };
            smuggled_job.selection.exclude_dirs = vec![smuggled.to_string()];
            let f = validate_job(&smuggled_job);
            assert!(
                f.iter()
                    .any(|x| x.code == "DESTRUCTIVE_SRC_IN_DST" && x.severity == ValidationSeverity::Error),
                "smuggled {smuggled} must trigger DESTRUCTIVE_SRC_IN_DST"
            );
            assert!(
                f.iter()
                    .any(|x| x.code == "MIR_WITHOUT_XJ" && x.severity == ValidationSeverity::Warning),
                "smuggled {smuggled} must trigger MIR_WITHOUT_XJ"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn canonicalizes_symlinks_to_detect_same_and_src_in_dst() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().join("root");
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();

        let link_to_sub = tmp.path().join("link_sub");
        symlink(&sub, &link_to_sub).unwrap();

        let mut symlink_src_in_dst = RobocopyJob {
            source: link_to_sub.display().to_string(),
            destination: root.display().to_string(),
            ..Default::default()
        };
        symlink_src_in_dst.copy.mirror = true;
        assert!(
            validate_job(&symlink_src_in_dst)
                .iter()
                .any(|f| f.code == "DESTRUCTIVE_SRC_IN_DST" && f.severity == ValidationSeverity::Error)
        );

        let link_to_root = tmp.path().join("link_root");
        symlink(&root, &link_to_root).unwrap();
        let same_via_link = RobocopyJob {
            source: root.display().to_string(),
            destination: link_to_root.display().to_string(),
            ..Default::default()
        };
        assert!(
            validate_job(&same_via_link)
                .iter()
                .any(|f| f.code == "SAME_SRC_DST" && f.severity == ValidationSeverity::Error)
        );

        // Non-existent nested child under symlinked ancestor resolves back to canonical root
        let mut missing_child_in_link = RobocopyJob {
            source: link_to_root.join("new_sub").display().to_string(),
            destination: root.display().to_string(),
            ..Default::default()
        };
        missing_child_in_link.copy.mirror = true;
        assert!(
            validate_job(&missing_child_in_link)
                .iter()
                .any(|f| f.code == "DESTRUCTIVE_SRC_IN_DST" && f.severity == ValidationSeverity::Error)
        );
    }

    #[test]
    fn rejects_switch_injection_in_positional_paths_and_allows_valid_paths() {
        for (src, dst) in [
            ("/LOG:C:\\target", r"D:\Dst"),
            (r"C:\Src", "/REG"),
            ("/JOB:evil", r"D:\Dst"),
            ("/MON:1", r"D:\Dst"),
            ("-LOG:C:\\evil", r"D:\Dst"),
            (r"C:\Src", "-PURGE"),
            ("/MIR", r"C:\Root\Sub"),
        ] {
            let job = RobocopyJob {
                source: src.to_string(),
                destination: dst.to_string(),
                ..Default::default()
            };
            let findings = validate_job(&job);
            assert!(
                findings
                    .iter()
                    .any(|f| f.code == "SWITCH_IN_PATH" && f.severity == ValidationSeverity::Error),
                "expected SWITCH_IN_PATH error for source={src:?}, destination={dst:?}, got: {findings:?}"
            );
        }

        // Exact P0-A destructive bypass case: source="/MIR", destination="C:\\Root\\Sub", file_specs=["C:\\Root"]
        let bypass_job = RobocopyJob {
            source: "/MIR".to_string(),
            destination: r"C:\Root\Sub".to_string(),
            file_specs: vec![r"C:\Root".to_string()],
            ..Default::default()
        };
        assert!(bypass_job.has_destructive_flags());
        let bypass_findings = validate_job(&bypass_job);
        assert!(
            bypass_findings
                .iter()
                .any(|f| f.code == "SWITCH_IN_PATH" && f.severity == ValidationSeverity::Error)
        );
        assert!(bypass_findings.iter().any(|f| f.code == "DESTRUCTIVE_FLAGS_ACTIVE"));

        // Valid Windows & POSIX paths must produce zero errors
        for (src, dst) in [
            (r"C:\Src", r"D:\Dst"),
            (r"\\server\share\dir", r"D:\Backup"),
            (r".\rel", r".\other_rel"),
            ("/tmp/robocopy_test/src", "/var/data/dst"),
        ] {
            let job = RobocopyJob {
                source: src.to_string(),
                destination: dst.to_string(),
                ..Default::default()
            };
            let errs: Vec<_> = validate_job(&job)
                .into_iter()
                .filter(|f| f.severity == ValidationSeverity::Error)
                .collect();
            assert!(
                errs.is_empty(),
                "valid paths source={src:?}, destination={dst:?} produced unexpected errors: {errs:?}"
            );
        }
    }

    #[test]
    fn normalizes_device_prefixes_mixed_case_unc_and_trailing_dots_spaces() {
        // \\.\ and \\?\Unc\ and trailing dots/spaces must not evade SAME_SRC_DST
        for (src, dst) in [
            (r"\\.\C:\Data\Src", r"C:\Data\Src"),
            (r"\\?\Unc\Server\Share\Dir", r"\\server\share\dir"),
            (r"\\.\UNC\Server\Share\Dir", r"\\server\share\dir"),
            (r"C:\Data.\Src ", r"C:\Data\Src"),
            (r"C:\Data..\Src...", r"C:\Data\Src"),
        ] {
            let job = RobocopyJob {
                source: src.to_string(),
                destination: dst.to_string(),
                ..Default::default()
            };
            assert!(
                validate_job(&job)
                    .iter()
                    .any(|f| f.code == "SAME_SRC_DST" && f.severity == ValidationSeverity::Error),
                "expected SAME_SRC_DST for src={src:?} dst={dst:?}"
            );
        }

        // \\.\ and \\?\Unc\ and trailing dots/spaces must not evade DESTRUCTIVE_SRC_IN_DST
        for (src, dst) in [
            (r"\\.\C:\Root.\Sub ", r"C:\Root"),
            (r"\\?\Unc\Server\Share\Sub", r"\\server\share"),
            (r"C:\Root..\Sub", r"C:\Root."),
        ] {
            let mut job = RobocopyJob {
                source: src.to_string(),
                destination: dst.to_string(),
                ..Default::default()
            };
            job.copy.mirror = true;
            assert!(
                validate_job(&job)
                    .iter()
                    .any(|f| f.code == "DESTRUCTIVE_SRC_IN_DST" && f.severity == ValidationSeverity::Error),
                "expected DESTRUCTIVE_SRC_IN_DST for src={src:?} dst={dst:?}"
            );
        }
    }
}
