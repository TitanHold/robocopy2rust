# `robocopy2rust` — Pure-Rust Native Win32 & Cross-Platform Iced GUI Wrapper, CLI & MCP Server for Microsoft Robocopy

Part of the **GUAP** Ecosystem (`guap.ca`) • [**Project Hub & Web Documentation: https://guap.ca/robocopy2rust/**](https://guap.ca/robocopy2rust/) • [**Project Wiki**](https://github.com/TitanHold/robocopy2rust/wiki)

[![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-blue.svg)](LICENSE)
[![CI](https://github.com/TitanHold/robocopy2rust/actions/workflows/ci.yml/badge.svg)](https://github.com/TitanHold/robocopy2rust/actions/workflows/ci.yml)
[![Rust: 2024](https://img.shields.io/badge/Rust-2024%20(1.92%2B)-orange.svg)](Cargo.toml)
[![Architecture: 7 Crates](https://img.shields.io/badge/Workspace-7%20Crates-emerald.svg)](Cargo.toml)
[![GUI: WinSafe Win32 + Iced 0.14](https://img.shields.io/badge/GUI-WinSafe%20Win32%20%2B%20Iced%200.14-cyan.svg)](crates/robocopy2rust-win32)
[![MCP: stdio JSON-RPC](https://img.shields.io/badge/MCP-stdio%20JSON--RPC%202.0%20(9%20Tools)-purple.svg)](crates/robocopy2rust-mcp)

> [!WARNING]
> **Status: Alpha — Active Development, Not Ready for Public Use** — Build from source during Alpha; prebuilt Beta builds are planned for Q1 2027. Draft **WinGet** & **Linux Homebrew** manifests live in [`packaging/`](packaging/README.md).

> **Platform Support:** Windows (`x86_64`) and Linux (`x86_64`). macOS is currently not supported for the time being.

<!-- GUAP-ALPHA-START -->
## v1 Alpha Pre-Release & Screenshots

- **Initial v1 Alpha Release (`2026.12.20-6f99`)**: [Robocopy2Rust v1 Alpha (2026.12.20-6f99)](https://github.com/TitanHold/robocopy2rust/releases/tag/2026.12.20-6f99) *(Windows `x86_64` static CRT + Linux `x86_64`; clean-OS Windows Sandbox verified in `gate-20261215092540`)*.

| Native Win32 (`robocopy2rust-win32.exe`) | Cross-Platform Iced 0.14 (`robocopy2rust-iced`) |
| :---: | :---: |
| ![robocopy2rust Win32 GUI](docs/screenshots/robocopy2rust-win32.png) | ![robocopy2rust Iced GUI](docs/screenshots/robocopy2rust-iced.png) |
<!-- GUAP-ALPHA-END -->

**`robocopy2rust`** is a 100% pure-Rust desktop GUI wrapper, bidirectional command/job orchestrator, live telemetry runner, offline audit reporter, CLI, and **Model Context Protocol (MCP)** server for Microsoft's **Robocopy** (`robocopy.exe`). It provides **two specialized pure-Rust GUIs** sharing the same core engine:
1. **`robocopy2rust-win32`** (**WinSafe `0.0.29`**) — Zero-GPU authentic native Win32 Common Controls GUI (ComCtl v6, Per-Monitor DPI v2, Vista+ COM dialogs), built for Windows Desktops, elevated Administrator sessions, Hyper-V/VMware VMs, and **Windows Server over RDP**.
2. **`robocopy2rust-iced`** (**Iced `0.14`**) — Consistent cross-platform retained-mode GUI (`tiny-skia` pure-Rust CPU renderer) targeting **Windows** (`x86_64`) and **Linux** (`x86_64`) (`robocopy2rust gui --iced`).

Zero Electron, zero WebView2, zero Node.js, and zero `.NET` runtime overhead.

---

## Comparison: `robocopy2rust` vs. Legacy Workflows

| Capability | `robocopy2rust` (WinSafe + Iced) | Raw `robocopy.exe` | Legacy GUIs (RoboGUI / ChoEazyCopy) | Ad-hoc PowerShell Scripts |
| :--- | :--- | :--- | :--- | :--- |
| **Windows Native & RDP Stability** | **Authentic Win32 (`winsafe`) — zero GPU/OpenGL crash risk over RDP/VMs** | Console only | .NET Framework / WinForms | None |
| **Cross-Platform Parity** | **Unified Iced 0.14 UI on Windows and Linux (with `tiny-skia` CPU fallback)** | Windows only | Windows only | PowerShell only |
| **Windows 10/11 Switches** | **Full coverage (`/IoMaxSize`, `/IoRate`, `/LFSM`, `/COMPRESS`, `/NOCLONE`, `/SPARSE`)** | Manual flag recall | Partial / dated switches | Manual string concatenation |
| **Quoting & Trailing `\` Safety** | **Automatic path normalization + `CommandLineToArgvW` backslash doubling** | Easy to break `"C:\dir\"` | Basic quoting | Error-prone string escaping |
| **Bidirectional `.rcj` & CLI Parser** | **Paste any command or import UTF-8/UTF-16 `.rcj` back into GUI** | Separate `/JOB:` syntax | Export only or partial | None |
| **Destructive Safety Guards** | **Mandatory Dry-Run (`/L`) workflow & explicit `/MIR` / `/PURGE` / `/MOVE` guard** | Immediate execution | Basic prompt | Manual `-WhatIf` |
| **Live Telemetry & Reports** | **Real-time `\r` progress, parsed file diff table, air-gapped HTML/JSON/MD** | Plain text scroll | Raw text box | Plain log file |
| **AI Agent Integration** | **Native `stdio` MCP Server (`robocopy2rust-mcp`, 9 tools)** | None | None | None |

---

## Workspace Architecture

```text
robocopy2rust/
├── Cargo.toml                         # Workspace root manifest (7 modular crates)
├── mcp.json                           # Standard MCP server client configuration
├── crates/
│   ├── robocopy2rust-core/            # Job schema, Windows path quoting, CLI & .rcj parser, validator, 0-16 bitmask decoder, presets, profile store
│   ├── robocopy2rust-runner/          # Environment detector, CREATE_NO_WINDOW streaming executor, \r progress & summary parser, SHA-256 log hash
│   ├── robocopy2rust-report/          # Self-contained offline HTML, JSON, and Markdown audit reports + legacy Robocopy log importer
│   ├── robocopy2rust-mcp/             # Model Context Protocol (MCP) JSON-RPC 2.0 stdio server & standalone `robocopy2rust-mcp` binary
│   ├── robocopy2rust-cli/             # Unified CLI (`robocopy2rust`): presets, build, parse, decode, dry-run, run, profile, report, env, mcp, gui
│   ├── robocopy2rust-win32/           # Native zero-GPU Win32 desktop console on WinSafe 0.0.29 (`robocopy2rust-win32`)
│   └── robocopy2rust-iced/            # Cross-platform Iced 0.14 desktop console (`robocopy2rust-iced`: Linux, Windows)
└── .github/workflows/                 # Cross-platform CI (`fmt`, `clippy`, `test`, `release`) and GitHub Release packaging
```

---

## Dual Desktop Consoles (`robocopy2rust-win32` & `robocopy2rust-iced`)

- **Default Launch**: Running `robocopy2rust` with no arguments (or `robocopy2rust gui`) launches **`robocopy2rust-win32.exe`** on Windows and **`robocopy2rust-iced`** on Linux.
- **Cross-Platform Iced on Windows**: Run `robocopy2rust-iced.exe` directly or invoke `robocopy2rust gui --iced` to launch the matching Iced UI on Windows (uses the pure-Rust `tiny-skia` CPU renderer).

Both GUIs provide full feature parity across:

- **Designer & Diagnostics**: Job identity, 8 built-in presets (preserving active Source & Destination paths), bidirectional command-line importer, persistent `%APPDATA%\robocopy2rust\profiles.json` profiles, Windows Task Scheduler (`schtasks /Create`) generator, and real-time conflict/hazard diagnostics (`/MT` + `/IPG`, `/MT` + `/EFSRAW`, `/MT` + `/LFSM`, destination-inside-source recursion).
- **Complete Windows 10/11 Switch Coverage**:
  - **Copy & Transfer**: `/S`, `/E`, `/LEV`, `/MIR`, `/PURGE`, `/MOV`, `/MOVE`, `/Z`, `/B`, `/ZB`, `/J`, `/EFSRAW`, `/MT:1..128`, `/COPY:[DATXSOU]`, `/DCOPY:[DATEX]`, `/SECFIX`, `/TIMFIX`, `/A+`, `/A-`, `/CREATE`, `/FAT`, `/256`, `/SJ`, `/SL`, `/NOOFFLOAD`, `/COMPRESS`, `/SPARSE:Y|N`, `/NOCLONE`.
  - **File Selection**: `/XF`, `/XD`, `/XJ`, `/XJD`, `/XJF`, `/XC`, `/XN`, `/XO`, `/XX`, `/XL`, `/IS`, `/IT`, `/IM`, `/A`, `/M`, `/IA`, `/XA`, `/MAX`, `/MIN`, `/MAXAGE`, `/MINAGE`, `/MAXLAD`, `/MINLAD`, `/FFT`, `/DST`.
  - **Throttle & Retry**: `/R:n`, `/W:n`, `/REG`, `/TBD`, `/LFSM[:n[KMG]]`, `/IoMaxSize`, `/IoRate`, `/Threshold`, `/IPG`, `/MON`, `/MOT`, `/RH`, `/PF`.
  - **Logging & Jobs**: `/L`, `/X`, `/V`, `/TS`, `/FP`, `/BYTES`, `/NS`, `/NC`, `/NFL`, `/NDL`, `/NP`, `/ETA`, `/LOG`, `/LOG+`, `/UNILOG`, `/UNILOG+`, `/TEE`, `/NJH`, `/NJS`, `/UNICODE`, `/JOB`, `/SAVE`, `/QUIT`, `/NOSD`, `/NODD`.
- **Live Console & Diff**: Streaming `%` progress bar, live `Dirs`/`Files`/`Bytes`/Speed counters, filterable File Action Diff (`New File`, `Newer`, `*EXTRA File`, `FAILED`), raw console log, and one-click offline HTML/JSON/Markdown audit report export.
- **Batch Queue & History**: Ordered multi-job execution queue with `Stop on Error (exit >= 8)` and persistent run history.
- **Script & Job Exports**: Export `.rcj` job files, `.bat` batch wrappers, and `.ps1` PowerShell scripts.

---

## Command-Line Interface (`robocopy2rust`)

```powershell
# Launch the platform default Desktop GUI (WinSafe Win32 on Windows, Iced on Linux)
robocopy2rust

# Launch the cross-platform Iced GUI explicitly on Windows
robocopy2rust gui --iced

# List all 8 built-in presets
robocopy2rust presets

# Build and validate a command, plus export .rcj / .bat / .ps1 / schtasks
robocopy2rust build --source "C:\Data Src" --dest "D:\Backup" --preset safe-backup --threads 16 --export-ps1 backup.ps1 --export-schtasks

# Parse any raw Robocopy command or .rcj job file into structured JSON
robocopy2rust parse 'robocopy "C:\Data Src" "D:\Backup" *.docx /MIR /MT:16 /R:3 /W:5 /XD .git /XF *.tmp' --json
robocopy2rust parse job.rcj --rcj --json

# Decode any Robocopy exit code (0..=16)
robocopy2rust decode 3

# Run a safe /L Dry-Run simulation and write an air-gapped HTML report
robocopy2rust dry-run --source "C:\Src" --dest "D:\Dst" --report preview.html

# Execute a destructive mirror job (requires explicit --yes)
robocopy2rust run --source "C:\Src" --dest "D:\Dst" --mirror --yes --report audit.html

# Convert an existing Robocopy log file into HTML, JSON, and Markdown reports
robocopy2rust report --log-file nightly.log --output ./audit_bundle --format all

# Start the stdio MCP server
robocopy2rust mcp
```

---

## Model Context Protocol (`robocopy2rust-mcp`)

Add `mcp.json` to your MCP-compatible client (`command: "robocopy2rust"`, `args: ["mcp"]`) to expose 9 structured tools (`6` read-only + `3` mutating; exact tool count unchanged) and advertise `capabilities.experimental.guapRollback = true`:

1. `robocopy2rust_environment` — Host OS & `robocopy.exe` probe
2. `robocopy2rust_presets` — Built-in templates
3. `robocopy2rust_build_command` — Validated command (including `command`, `days`, `file_specs`, `dry_run`), `.rcj`, `.bat`, `.ps1`, and `schtasks` generator
4. `robocopy2rust_parse_command` — Command-line / `.rcj` parser + validation diagnostics
5. `robocopy2rust_decode_exit_code` — Bitmask `0–16` decoder
6. `robocopy2rust_profiles` — Persistent profile CRUD (`list`, `get`, `save`, `delete`) with `RollbackSnapshot` emission
7. `robocopy2rust_dry_run` — Safe non-destructive `/L` simulation (accepts `job`, `command`, `preset`, `source`, `destination`, `file_specs`, `dry_run`)
8. `robocopy2rust_run` — Live execution with strict `-32003` policy enforcement (`ReadOnlyOnly` default / `DryRunOnly` / `AllowMutating` + `confirm_destructive: true`) and explicit `RollbackSnapshot::non_restorable` emission
9. `robocopy2rust_report` — Offline HTML / JSON / Markdown audit generator (accepts `log_path` or `job`/`command`/`preset`/`source`/`destination`/`file_specs`) with `RollbackSnapshot` emission

### Pre-Execution Validation & `guap/rollback`

- **Policy-First Schema Validation:** `tools/call` enforces `PolicyGate` (`-32003` `SAFETY REFUSAL`) **before** `guap_mcp::validate_against_schema` (`-32602` `Invalid params`).
- **Compensating Rollback (`guap/rollback`):** Reversible mutations (`robocopy2rust_profiles` `save`/`delete` and `robocopy2rust_report` single-file or `all` bundle outputs up to `4 MiB` inline prior-file backup) emit a `RollbackSnapshot` restored by `guap/rollback` (with `dry_run` preview and policy gating). Inherently irreversible `robocopy2rust_run` transfers emit `RollbackSnapshot::non_restorable` (`restorable: false`), which `guap/rollback` rejects with `-32602`.

---

## Robocopy Exit Code Bitmask (`0–16`)

Unlike traditional tools where `1` means failure, Robocopy returns a **bitmask** where **exit codes `0` through `7` indicate success** and **`8` or higher indicate failure**:

| Exit Code | Bitmask | Outcome | Meaning |
| :---: | :--- | :--- | :--- |
| **`0`** | `0x00` | Success | No files copied, no failures, source and destination already synchronized. |
| **`1`** | `0x01` | Success | One or more files were copied successfully. |
| **`2`** | `0x02` | Success | Extra files or directories were detected in the destination. |
| **`3`** | `0x01 \| 0x02` | Success | Files were copied and extra files/directories were detected. |
| **`4`** | `0x04` | Success | Mismatched files or directories were detected. |
| **`5–7`** | `0x01..0x04` | Success | Combinations of copied, extra, and mismatched files. |
| **`8`** | `0x08` | **Error** | One or more files or directories failed to copy after retries (`/R:n`). |
| **`16`** | `0x10` | **Fatal** | Serious/fatal error (invalid parameters, missing path, or access denied). |

---

## Building from Source

Requires Rust `1.92+` (2024 edition).

```powershell
git clone https://github.com/TitanHold/robocopy2rust.git
cd robocopy2rust
cargo test --workspace
cargo build --workspace --release
```

Compiled binaries are emitted to `target\release\`:
- `robocopy2rust.exe` (Unified CLI & GUI launcher)
- `robocopy2rust-win32.exe` (Native zero-GPU Win32 Desktop Console via WinSafe)
- `robocopy2rust-iced.exe` (Cross-platform Iced 0.14 Desktop Console)
- `robocopy2rust-mcp.exe` (Standalone `stdio` MCP server)

## Security Hardening & Supply Chain

- **`#![forbid(unsafe_code)]` Core & Tooling**: Compiled with `#![forbid(unsafe_code)]` across `core`, `runner`, `report`, `mcp`, `cli`, and `iced` (`unsafe` isolated strictly to native Win32 windowing calls in `robocopy2rust-win32`).
- **Standards & Hardening**: See [Security & Stability Considerations](https://github.com/TitanHold/robocopy2rust/wiki/Security-and-Stability) and [`guap-kit/docs/RUST_HARDENING_STANDARDS.md`](https://github.com/TitanHold/guap-kit/blob/main/docs/RUST_HARDENING_STANDARDS.md) (`[workspace.lints]`, `nextest`/Miri verification, `cargo deny`, and UI consolidation roadmap).
- **Air-Gapped HTML Report CSP**: Generated HTML audit reports enforce `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none';` with zero external requests.
- **MSVC Binary Mitigations & SBOM**: Windows `x86_64` MSVC release builds combine `/STACK:16777216`, Control Flow Guard (`-C control-flow-guard=on`), and CET Shadow Stack (`/CETCOMPAT`), and all release archives ship `SBOM-crates.txt` (`cargo tree --workspace --locked`).

## Wiki Documentation

Explore the full [**`robocopy2rust` Project Wiki**](https://github.com/TitanHold/robocopy2rust/wiki):
- [CLI & `.rcj` Reference](https://github.com/TitanHold/robocopy2rust/wiki/CLI-Reference)
- [MCP Server Guide (`robocopy2rust-mcp`)](https://github.com/TitanHold/robocopy2rust/wiki/MCP-Server-Guide)
- [Security & Stability Considerations](https://github.com/TitanHold/robocopy2rust/wiki/Security-and-Stability)
- [Validation Rules & Exit Code Decoder](https://github.com/TitanHold/robocopy2rust/wiki/Validation-Rules-and-Exit-Codes)

## License

Licensed under the [Apache License, Version 2.0](LICENSE) (see also [NOTICE](NOTICE)).
