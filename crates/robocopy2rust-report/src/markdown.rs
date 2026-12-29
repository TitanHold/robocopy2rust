use robocopy2rust_core::format::{format_bytes, format_duration};
use robocopy2rust_runner::RunResult;

fn single_line(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\r' | '\n' => ' ',
            other => other,
        })
        .collect()
}

fn max_backtick_run(s: &str) -> usize {
    let mut best = 0usize;
    let mut cur = 0usize;
    for b in s.bytes() {
        if b == b'`' {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

fn md_code_span(s: &str, escape_pipe: bool) -> String {
    let clean = single_line(s);
    let escaped = if escape_pipe { clean.replace('|', r"\|") } else { clean };
    let ticks = "`".repeat(max_backtick_run(&escaped) + 1);
    let pad = if escaped.starts_with('`') || escaped.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{escaped}{pad}{ticks}")
}

fn md_fenced_block(lang: &str, body: &str) -> String {
    let clean = single_line(body);
    let fence = "`".repeat(max_backtick_run(&clean).max(2) + 1);
    format!("{fence}{lang}\n{clean}\n{fence}\n\n")
}

pub fn render_markdown(result: &RunResult) -> String {
    let mut out = String::new();
    let mode = if result.dry_run {
        "Dry-Run (/L)"
    } else {
        "Live Execution"
    };
    let status = if result.cancelled {
        "Cancelled"
    } else if result.exit_info.is_success {
        "Success"
    } else {
        "Failed"
    };

    out.push_str(&format!(
        "# Robocopy2Rust Audit Report: {}\n\n",
        single_line(&result.job_name)
    ));
    out.push_str(&format!(
        "- **Status**: {status} ({})\n",
        md_code_span(&result.exit_info.short_label, false)
    ));
    out.push_str(&format!("- **Mode**: {mode}\n"));
    out.push_str(&format!("- **Source**: {}\n", md_code_span(&result.source, false)));
    out.push_str(&format!(
        "- **Destination**: {}\n",
        md_code_span(&result.destination, false)
    ));
    out.push_str(&format!("- **Started**: {}\n", md_code_span(&result.started_at, false)));
    out.push_str(&format!("- **Ended**: {}\n", md_code_span(&result.ended_at, false)));
    out.push_str(&format!(
        "- **Duration**: `{}`\n",
        format_duration(result.duration_secs)
    ));
    out.push_str(&format!(
        "- **Log SHA-256**: {}\n\n",
        md_code_span(&result.log_sha256, false)
    ));

    out.push_str("## Command Line\n\n");
    out.push_str(&md_fenced_block("bat", &result.command_line));

    out.push_str("## Exit Code Breakdown\n\n");
    for bit in &result.exit_info.bit_descriptions {
        out.push_str(&format!("- {}\n", single_line(bit)));
    }
    out.push('\n');

    out.push_str("## Summary Matrix\n\n");
    out.push_str("| Category | Total | Copied | Skipped | Mismatch | FAILED | Extras |\n");
    out.push_str("| :--- | ---: | ---: | ---: | ---: | ---: | ---: |\n");
    let d = &result.summary.dirs;
    out.push_str(&format!(
        "| Dirs | {} | {} | {} | {} | {} | {} |\n",
        d.total, d.copied, d.skipped, d.mismatch, d.failed, d.extras
    ));
    let f = &result.summary.files;
    out.push_str(&format!(
        "| Files | {} | {} | {} | {} | {} | {} |\n",
        f.total, f.copied, f.skipped, f.mismatch, f.failed, f.extras
    ));
    let b = &result.summary.bytes;
    out.push_str(&format!(
        "| Bytes | {} | {} | {} | {} | {} | {} |\n\n",
        format_bytes(b.total),
        format_bytes(b.copied),
        format_bytes(b.skipped),
        format_bytes(b.mismatch),
        format_bytes(b.failed),
        format_bytes(b.extras),
    ));

    if !result.errors.is_empty() {
        out.push_str("## Errors\n\n");
        for err in &result.errors {
            out.push_str(&format!("- {}\n", md_code_span(err, false)));
        }
        out.push('\n');
    }

    if !result.file_actions.is_empty() {
        out.push_str("## File & Directory Actions\n\n");
        out.push_str("| Class | Size | Timestamp | Path |\n");
        out.push_str("| :--- | ---: | :--- | :--- |\n");
        for rec in &result.file_actions {
            let sz = rec.size_bytes.map(format_bytes).unwrap_or_else(|| "-".to_string());
            let ts = single_line(rec.timestamp.as_deref().unwrap_or("-")).replace('|', r"\|");
            out.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                rec.kind.label(),
                sz,
                ts,
                md_code_span(&rec.path, true)
            ));
        }
        out.push('\n');
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use robocopy2rust_core::decode_exit_code;
    use robocopy2rust_runner::{FileActionKind, FileActionRecord, RunSummary};

    #[test]
    fn escapes_markdown_pipes_backticks_and_newlines() {
        let res = RunResult {
            job_name: "Nightly\n# Injected Heading".to_string(),
            source: r"C:\Src".to_string(),
            destination: r"D:\Dst".to_string(),
            dry_run: true,
            command_line: "robocopy C:\\Src D:\\Dst\n```\nmalicious".to_string(),
            args: Vec::new(),
            started_at: "2026-12-29T00:00:00Z".to_string(),
            ended_at: "2026-12-29T00:00:01Z".to_string(),
            duration_secs: 1.0,
            exit_code: 1,
            exit_info: decode_exit_code(1),
            cancelled: false,
            summary: RunSummary::default(),
            file_actions: vec![FileActionRecord {
                kind: FileActionKind::NewFile,
                size_bytes: Some(12),
                timestamp: Some("2026/12/29 00:00:00".to_string()),
                path: "weird|name`with\nnewline.txt".to_string(),
                raw_line: String::new(),
            }],
            errors: vec!["bad `err`\n# h".to_string()],
            log_lines: Vec::new(),
            log_sha256: "abc".to_string(),
            log_lines_truncated: 0,
            file_actions_truncated: 0,
            errors_truncated: 0,
            truncated: false,
        };

        let md = render_markdown(&res);
        assert!(md.contains("# Robocopy2Rust Audit Report: Nightly # Injected Heading\n"));
        assert!(md.contains("````bat\nrobocopy C:\\Src D:\\Dst ``` malicious\n````\n"));
        assert!(md.contains(r"| New File | 12 B | 2026/12/29 00:00:00 | ``weird\|name`with newline.txt`` |"));
        assert!(md.contains("- ``bad `err` # h``\n"));
    }
}
