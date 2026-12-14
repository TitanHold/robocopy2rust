use serde::{Deserialize, Serialize};

/// File data/metadata copy flags for `/COPY:<copyflags>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyFlags {
    /// D - Data
    pub data: bool,
    /// A - Attributes
    pub attributes: bool,
    /// T - Timestamps
    pub timestamps: bool,
    /// X - Skip alt data streams (ignored if /B or /ZB)
    pub skip_alt_data_streams: bool,
    /// S - Security (NTFS ACLs)
    pub security: bool,
    /// O - Owner info
    pub owner: bool,
    /// U - Auditing info
    pub auditing: bool,
}

impl Default for CopyFlags {
    fn default() -> Self {
        Self {
            data: true,
            attributes: true,
            timestamps: true,
            skip_alt_data_streams: false,
            security: false,
            owner: false,
            auditing: false,
        }
    }
}

impl CopyFlags {
    pub fn none() -> Self {
        Self {
            data: false,
            attributes: false,
            timestamps: false,
            skip_alt_data_streams: false,
            security: false,
            owner: false,
            auditing: false,
        }
    }

    pub fn copy_all() -> Self {
        Self {
            data: true,
            attributes: true,
            timestamps: true,
            skip_alt_data_streams: false,
            security: true,
            owner: true,
            auditing: true,
        }
    }

    pub fn sec() -> Self {
        Self {
            data: true,
            attributes: true,
            timestamps: true,
            skip_alt_data_streams: false,
            security: true,
            owner: false,
            auditing: false,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn is_all(&self) -> bool {
        *self == Self::copy_all()
    }

    pub fn is_sec(&self) -> bool {
        *self == Self::sec()
    }

    pub fn is_empty(&self) -> bool {
        !self.data
            && !self.attributes
            && !self.timestamps
            && !self.skip_alt_data_streams
            && !self.security
            && !self.owner
            && !self.auditing
    }

    pub fn to_flag_string(&self) -> String {
        let mut s = String::new();
        if self.data {
            s.push('D');
        }
        if self.attributes {
            s.push('A');
        }
        if self.timestamps {
            s.push('T');
        }
        if self.security {
            s.push('S');
        }
        if self.owner {
            s.push('O');
        }
        if self.auditing {
            s.push('U');
        }
        if self.skip_alt_data_streams {
            s.push('X');
        }
        s
    }

    pub fn from_flag_string(raw: &str) -> Result<Self, String> {
        let mut flags = Self::none();
        for ch in raw.trim().chars() {
            match ch.to_ascii_uppercase() {
                'D' => flags.data = true,
                'A' => flags.attributes = true,
                'T' => flags.timestamps = true,
                'X' => flags.skip_alt_data_streams = true,
                'S' => flags.security = true,
                'O' => flags.owner = true,
                'U' => flags.auditing = true,
                other => return Err(format!("Unknown /COPY flag character '{other}'")),
            }
        }
        Ok(flags)
    }
}

/// Directory info copy flags for `/DCOPY:<copyflags>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DirCopyFlags {
    /// D - Data
    pub data: bool,
    /// A - Attributes
    pub attributes: bool,
    /// T - Timestamps
    pub timestamps: bool,
    /// E - Extended Attributes (not included in /COPYALL)
    pub extended_attributes: bool,
    /// X - Skip alt data streams
    pub skip_alt_data_streams: bool,
}

impl Default for DirCopyFlags {
    fn default() -> Self {
        Self {
            data: true,
            attributes: true,
            timestamps: false,
            extended_attributes: false,
            skip_alt_data_streams: false,
        }
    }
}

impl DirCopyFlags {
    pub fn none() -> Self {
        Self {
            data: false,
            attributes: false,
            timestamps: false,
            extended_attributes: false,
            skip_alt_data_streams: false,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn is_empty(&self) -> bool {
        !self.data && !self.attributes && !self.timestamps && !self.extended_attributes && !self.skip_alt_data_streams
    }

    pub fn to_flag_string(&self) -> String {
        let mut s = String::new();
        if self.data {
            s.push('D');
        }
        if self.attributes {
            s.push('A');
        }
        if self.timestamps {
            s.push('T');
        }
        if self.extended_attributes {
            s.push('E');
        }
        if self.skip_alt_data_streams {
            s.push('X');
        }
        s
    }

    pub fn from_flag_string(raw: &str) -> Result<Self, String> {
        let mut flags = Self::none();
        for ch in raw.trim().chars() {
            match ch.to_ascii_uppercase() {
                'D' => flags.data = true,
                'A' => flags.attributes = true,
                'T' => flags.timestamps = true,
                'E' => flags.extended_attributes = true,
                'X' => flags.skip_alt_data_streams = true,
                other => return Err(format!("Unknown /DCOPY flag character '{other}'")),
            }
        }
        Ok(flags)
    }
}

/// NTFS/DOS file attributes `[RASHCNETO]` for `/A+`, `/A-`, `/IA`, and `/XA`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileAttrFlags {
    pub read_only: bool,   // R
    pub archive: bool,     // A
    pub system: bool,      // S
    pub hidden: bool,      // H
    pub compressed: bool,  // C
    pub not_indexed: bool, // N
    pub encrypted: bool,   // E
    pub temporary: bool,   // T
    pub offline: bool,     // O
}

impl FileAttrFlags {
    pub fn is_empty(&self) -> bool {
        !self.read_only
            && !self.archive
            && !self.system
            && !self.hidden
            && !self.compressed
            && !self.not_indexed
            && !self.encrypted
            && !self.temporary
            && !self.offline
    }

    pub fn to_flag_string(&self) -> String {
        let mut s = String::new();
        if self.read_only {
            s.push('R');
        }
        if self.archive {
            s.push('A');
        }
        if self.system {
            s.push('S');
        }
        if self.hidden {
            s.push('H');
        }
        if self.compressed {
            s.push('C');
        }
        if self.not_indexed {
            s.push('N');
        }
        if self.encrypted {
            s.push('E');
        }
        if self.temporary {
            s.push('T');
        }
        if self.offline {
            s.push('O');
        }
        s
    }

    pub fn from_flag_string(raw: &str) -> Result<Self, String> {
        let mut flags = Self::default();
        for ch in raw.trim().chars() {
            match ch.to_ascii_uppercase() {
                'R' => flags.read_only = true,
                'A' => flags.archive = true,
                'S' => flags.system = true,
                'H' => flags.hidden = true,
                'C' => flags.compressed = true,
                'N' => flags.not_indexed = true,
                'E' => flags.encrypted = true,
                'T' => flags.temporary = true,
                'O' => flags.offline = true,
                other => return Err(format!("Unknown attribute flag character '{other}'")),
            }
        }
        Ok(flags)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SparseMode {
    #[default]
    Default,
    Enable,  // /SPARSE:Y
    Disable, // /SPARSE:N
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyOptions {
    pub subdirectories_non_empty: bool,       // /S
    pub subdirectories_including_empty: bool, // /E
    pub max_levels: Option<u32>,              // /LEV:n
    pub restartable: bool,                    // /Z
    pub backup_mode: bool,                    // /B
    pub restartable_or_backup: bool,          // /ZB
    pub unbuffered_io: bool,                  // /J
    pub efs_raw: bool,                        // /EFSRAW
    pub copy_flags: CopyFlags,                // /COPY:
    pub no_copy: bool,                        // /NOCOPY
    pub sec_fix: bool,                        // /SECFIX
    pub tim_fix: bool,                        // /TIMFIX
    pub purge: bool,                          // /PURGE
    pub mirror: bool,                         // /MIR
    pub move_files: bool,                     // /MOV
    pub move_files_and_dirs: bool,            // /MOVE
    pub add_attributes: FileAttrFlags,        // /A+:
    pub remove_attributes: FileAttrFlags,     // /A-:
    pub create_tree_only: bool,               // /CREATE
    pub fat_names: bool,                      // /FAT
    pub disable_long_paths: bool,             // /256
    pub monitor_changes: Option<u32>,         // /MON:n
    pub monitor_minutes: Option<u32>,         // /MOT:m
    pub run_hours: Option<String>,            // /RH:hhmm-hhmm
    pub per_file_run_hours: bool,             // /PF
    pub inter_packet_gap_ms: Option<u32>,     // /IPG:n
    pub copy_junctions: bool,                 // /SJ
    pub copy_symlinks: bool,                  // /SL
    pub multithreaded: Option<u16>,           // /MT[:n] (1..=128)
    pub dir_copy_flags: DirCopyFlags,         // /DCOPY:
    pub no_dir_copy: bool,                    // /NODCOPY
    pub no_offload: bool,                     // /NOOFFLOAD
    pub network_compress: bool,               // /COMPRESS
    pub sparse_mode: SparseMode,              // /SPARSE[:Y/N]
    pub no_clone: bool,                       // /NOCLONE
}

impl Default for CopyOptions {
    fn default() -> Self {
        Self {
            subdirectories_non_empty: false,
            subdirectories_including_empty: true,
            max_levels: None,
            restartable: false,
            backup_mode: false,
            restartable_or_backup: false,
            unbuffered_io: false,
            efs_raw: false,
            copy_flags: CopyFlags::default(),
            no_copy: false,
            sec_fix: false,
            tim_fix: false,
            purge: false,
            mirror: false,
            move_files: false,
            move_files_and_dirs: false,
            add_attributes: FileAttrFlags::default(),
            remove_attributes: FileAttrFlags::default(),
            create_tree_only: false,
            fat_names: false,
            disable_long_paths: false,
            monitor_changes: None,
            monitor_minutes: None,
            run_hours: None,
            per_file_run_hours: false,
            inter_packet_gap_ms: None,
            copy_junctions: false,
            copy_symlinks: false,
            multithreaded: Some(8),
            dir_copy_flags: DirCopyFlags::default(),
            no_dir_copy: false,
            no_offload: false,
            network_compress: false,
            sparse_mode: SparseMode::Default,
            no_clone: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThrottleOptions {
    pub io_max_size: Option<String>, // /IoMaxSize:n[KMG]
    pub io_rate: Option<String>,     // /IoRate:n[KMG]
    pub threshold: Option<String>,   // /Threshold:n[KMG]
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileSelectionOptions {
    pub archive_only: bool,              // /A
    pub archive_and_reset: bool,         // /M
    pub include_attrs: FileAttrFlags,    // /IA:
    pub exclude_attrs: FileAttrFlags,    // /XA:
    pub exclude_files: Vec<String>,      // /XF
    pub exclude_dirs: Vec<String>,       // /XD
    pub exclude_changed: bool,           // /XC
    pub exclude_newer: bool,             // /XN
    pub exclude_older: bool,             // /XO
    pub exclude_extra: bool,             // /XX
    pub exclude_lonely: bool,            // /XL
    pub include_same: bool,              // /IS
    pub include_tweaked: bool,           // /IT
    pub include_modified: bool,          // /IM
    pub max_size_bytes: Option<u64>,     // /MAX:n
    pub min_size_bytes: Option<u64>,     // /MIN:n
    pub max_age: Option<String>,         // /MAXAGE:n
    pub min_age: Option<String>,         // /MINAGE:n
    pub max_last_access: Option<String>, // /MAXLAD:n
    pub min_last_access: Option<String>, // /MINLAD:n
    pub fat_file_times: bool,            // /FFT
    pub compensate_dst: bool,            // /DST
    pub exclude_junctions: bool,         // /XJ
    pub exclude_dir_junctions: bool,     // /XJD
    pub exclude_file_symlinks: bool,     // /XJF
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetryOptions {
    pub retries: Option<u32>,                 // /R:n (sensible default: 3 vs Robocopy's 1M)
    pub wait_seconds: Option<u32>,            // /W:n (sensible default: 5 vs Robocopy's 30s)
    pub save_defaults_to_registry: bool,      // /REG
    pub wait_for_sharenames: bool,            // /TBD
    pub low_free_space_mode: bool,            // /LFSM
    pub low_free_space_floor: Option<String>, // /LFSM:n[KMG]
}

impl Default for RetryOptions {
    fn default() -> Self {
        Self {
            retries: Some(3),
            wait_seconds: Some(5),
            save_defaults_to_registry: false,
            wait_for_sharenames: false,
            low_free_space_mode: false,
            low_free_space_floor: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogFileMode {
    #[default]
    None,
    Overwrite,        // /LOG:
    Append,           // /LOG+:
    UnicodeOverwrite, // /UNILOG:
    UnicodeAppend,    // /UNILOG+:
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingOptions {
    pub list_only: bool,          // /L
    pub report_extra: bool,       // /X
    pub verbose: bool,            // /V
    pub include_timestamps: bool, // /TS
    pub full_paths: bool,         // /FP
    pub sizes_in_bytes: bool,     // /BYTES
    pub no_sizes: bool,           // /NS
    pub no_classes: bool,         // /NC
    pub no_file_list: bool,       // /NFL
    pub no_dir_list: bool,        // /NDL
    pub no_progress: bool,        // /NP
    pub show_eta: bool,           // /ETA
    pub log_mode: LogFileMode,    // /LOG, /LOG+, /UNILOG, /UNILOG+
    pub log_path: Option<String>, // file path for log_mode
    pub tee: bool,                // /TEE
    pub no_job_header: bool,      // /NJH
    pub no_job_summary: bool,     // /NJS
    pub unicode_output: bool,     // /UNICODE
}

impl Default for LoggingOptions {
    fn default() -> Self {
        Self {
            list_only: false,
            report_extra: false,
            verbose: false,
            include_timestamps: false,
            full_paths: false,
            sizes_in_bytes: false,
            no_sizes: false,
            no_classes: false,
            no_file_list: false,
            no_dir_list: false,
            no_progress: false,
            show_eta: true,
            log_mode: LogFileMode::None,
            log_path: None,
            tee: false,
            no_job_header: false,
            no_job_summary: false,
            unicode_output: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobFileOptions {
    pub load_job: Option<String>, // /JOB:jobname
    pub save_job: Option<String>, // /SAVE:jobname
    pub quit_after_parse: bool,   // /QUIT
    pub no_source_dir: bool,      // /NOSD
    pub no_dest_dir: bool,        // /NODD
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RobocopyJob {
    pub name: String,
    pub description: String,
    pub source: String,
    pub destination: String,
    pub file_specs: Vec<String>,
    pub copy: CopyOptions,
    pub selection: FileSelectionOptions,
    pub throttle: ThrottleOptions,
    pub retry: RetryOptions,
    pub logging: LoggingOptions,
    pub job_files: JobFileOptions,
    pub extra_args: Vec<String>,
}

impl Default for RobocopyJob {
    fn default() -> Self {
        Self {
            name: "Custom Robocopy Job".to_string(),
            description: "Incremental directory copy with safe retry defaults".to_string(),
            source: String::new(),
            destination: String::new(),
            file_specs: Vec::new(),
            copy: CopyOptions::default(),
            selection: FileSelectionOptions::default(),
            throttle: ThrottleOptions::default(),
            retry: RetryOptions::default(),
            logging: LoggingOptions::default(),
            job_files: JobFileOptions::default(),
            extra_args: Vec::new(),
        }
    }
}

pub(crate) fn is_known_robocopy_switch_key(key_upper: &str) -> bool {
    matches!(
        key_upper,
        "S" | "E"
            | "LEV"
            | "Z"
            | "B"
            | "ZB"
            | "J"
            | "EFSRAW"
            | "COPY"
            | "SEC"
            | "COPYALL"
            | "NOCOPY"
            | "SECFIX"
            | "TIMFIX"
            | "PURGE"
            | "MIR"
            | "MOV"
            | "MOVE"
            | "A+"
            | "A-"
            | "CREATE"
            | "FAT"
            | "256"
            | "MON"
            | "MOT"
            | "RH"
            | "PF"
            | "IPG"
            | "SJ"
            | "SL"
            | "MT"
            | "DCOPY"
            | "NODCOPY"
            | "NOOFFLOAD"
            | "COMPRESS"
            | "SPARSE"
            | "NOCLONE"
            | "IOMAXSIZE"
            | "IORATE"
            | "THRESHOLD"
            | "A"
            | "M"
            | "IA"
            | "XA"
            | "XF"
            | "XD"
            | "IF"
            | "XC"
            | "XN"
            | "XO"
            | "XX"
            | "XL"
            | "IS"
            | "IT"
            | "IM"
            | "MAX"
            | "MIN"
            | "MAXAGE"
            | "MINAGE"
            | "MAXLAD"
            | "MINLAD"
            | "FFT"
            | "DST"
            | "XJ"
            | "XJD"
            | "XJF"
            | "R"
            | "W"
            | "REG"
            | "TBD"
            | "LFSM"
            | "L"
            | "X"
            | "V"
            | "TS"
            | "FP"
            | "BYTES"
            | "NS"
            | "NC"
            | "NFL"
            | "NDL"
            | "NP"
            | "ETA"
            | "LOG"
            | "LOG+"
            | "UNILOG"
            | "UNILOG+"
            | "TEE"
            | "NJH"
            | "NJS"
            | "UNICODE"
            | "JOB"
            | "SAVE"
            | "QUIT"
            | "NOSD"
            | "NODD"
            | "SD"
            | "DD"
            | "?"
            | "HELP"
            | "DEBUG"
            | "DEBUG2"
    )
}

fn looks_like_robocopy_switch_raw(raw: &str) -> bool {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty()
        || trimmed == "/"
        || trimmed == "\\"
        || trimmed.starts_with("//")
        || trimmed.starts_with(r"\\")
    {
        return false;
    }
    let (is_slash, rest) = if let Some(r) = trimmed.strip_prefix('/') {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix('-') {
        (false, r)
    } else {
        return false;
    };
    if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') {
        return false;
    }
    if let Some((key, _val)) = rest.split_once(':') {
        if key.is_empty() || key.contains('/') || key.contains('\\') {
            return false;
        }
        let key_upper = key.to_ascii_uppercase();
        return is_known_robocopy_switch_key(&key_upper)
            || key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'_' | b'?'));
    }
    if rest.contains('/') || rest.contains('\\') {
        return false;
    }
    let key_upper = rest.to_ascii_uppercase();
    if is_known_robocopy_switch_key(&key_upper) {
        return true;
    }
    if is_slash {
        true
    } else {
        rest.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'_' | b'?'))
    }
}

/// Returns `true` if `raw` matches Robocopy switch syntax (`/` or `-` prefix, e.g. `/MIR`,
/// `-LOG:C:\out.log`, `/REG`, `/JOB:evil`, `/MON:1`, or a single-segment `/token` with no
/// second path separator), while permitting valid Windows paths (`C:\Src`, `\\server\share\dir`,
/// `.\rel`) and valid POSIX paths (`/`, `/tmp/robocopy_test/src`, `/var/data/dst`).
pub fn looks_like_robocopy_switch(raw: &str) -> bool {
    if looks_like_robocopy_switch_raw(raw) {
        return true;
    }
    let norm = crate::command::normalize_robocopy_path(raw);
    if norm == raw {
        return false;
    }
    looks_like_robocopy_switch_raw(&norm)
}

fn switch_key_from_single_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    let rest = trimmed.strip_prefix('/').or_else(|| trimmed.strip_prefix('-'))?;
    if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') {
        return None;
    }
    let key = rest.split_once(':').map_or(rest, |(k, _)| k);
    let key = key.trim_end_matches(['/', '\\']);
    if key.is_empty() || key.contains('/') || key.contains('\\') {
        return None;
    }
    Some(key.to_ascii_uppercase())
}

fn destructive_switch_for_single(tok: &str) -> Option<&'static str> {
    match switch_key_from_single_token(tok)?.as_str() {
        "MIR" => Some("/MIR"),
        "PURGE" => Some("/PURGE"),
        "MOVE" => Some("/MOVE"),
        "MOV" => Some("/MOV"),
        "JOB" => Some("/JOB"),
        _ => None,
    }
}

fn collect_destructive_switches_raw(raw: &str, out: &mut Vec<&'static str>) {
    let mut push_unique = |flag: &'static str| {
        if !out.contains(&flag) {
            out.push(flag);
        }
    };
    if let Some(flag) = destructive_switch_for_single(raw) {
        push_unique(flag);
    }
    for tok in crate::parser::tokenize_windows_cmdline(raw) {
        if let Some(flag) = destructive_switch_for_single(&tok) {
            push_unique(flag);
        }
        if tok.chars().any(char::is_whitespace) {
            for sub in crate::parser::tokenize_windows_cmdline(&tok) {
                if let Some(flag) = destructive_switch_for_single(&sub) {
                    push_unique(flag);
                }
            }
        }
    }
}

fn destructive_switches_for_token(arg: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    collect_destructive_switches_raw(arg, &mut out);
    let norm = crate::command::normalize_robocopy_path(arg);
    if norm != arg {
        collect_destructive_switches_raw(&norm, &mut out);
    }
    out
}

fn is_side_effect_switch_single(tok: &str) -> bool {
    matches!(
        switch_key_from_single_token(tok).as_deref(),
        Some(
            "REG"
                | "JOB"
                | "SAVE"
                | "LOG"
                | "LOG+"
                | "UNILOG"
                | "UNILOG+"
                | "MON"
                | "MOT"
                | "MIR"
                | "PURGE"
                | "MOVE"
                | "MOV"
        )
    )
}

fn is_side_effect_switch_raw(raw: &str) -> bool {
    if is_side_effect_switch_single(raw) {
        return true;
    }
    for tok in crate::parser::tokenize_windows_cmdline(raw) {
        if is_side_effect_switch_single(&tok) {
            return true;
        }
        if tok.chars().any(char::is_whitespace)
            && crate::parser::tokenize_windows_cmdline(&tok)
                .iter()
                .any(|sub| is_side_effect_switch_single(sub))
        {
            return true;
        }
    }
    false
}

pub fn is_side_effect_switch_token(arg: &str) -> bool {
    if is_side_effect_switch_raw(arg) {
        return true;
    }
    let norm = crate::command::normalize_robocopy_path(arg);
    is_side_effect_switch_raw(&norm)
}

impl RobocopyJob {
    /// Returns an unopinionated baseline matching Microsoft Robocopy's native CLI defaults
    /// (used by the command-line and `.rcj` parsers so only explicit switches appear).
    pub fn empty_cli_defaults() -> Self {
        Self {
            name: "Imported Robocopy Job".to_string(),
            description: String::new(),
            source: String::new(),
            destination: String::new(),
            file_specs: Vec::new(),
            copy: CopyOptions {
                subdirectories_including_empty: false,
                multithreaded: None,
                ..CopyOptions::default()
            },
            selection: FileSelectionOptions::default(),
            throttle: ThrottleOptions::default(),
            retry: RetryOptions {
                retries: None,
                wait_seconds: None,
                ..RetryOptions::default()
            },
            logging: LoggingOptions {
                show_eta: false,
                ..LoggingOptions::default()
            },
            job_files: JobFileOptions::default(),
            extra_args: Vec::new(),
        }
    }

    fn raw_token_streams(&self) -> impl Iterator<Item = &str> {
        [self.source.as_str(), self.destination.as_str()]
            .into_iter()
            .chain(self.extra_args.iter().map(String::as_str))
            .chain(self.file_specs.iter().map(String::as_str))
            .chain(self.selection.exclude_files.iter().map(String::as_str))
            .chain(self.selection.exclude_dirs.iter().map(String::as_str))
    }

    /// True if executing this job can delete or remove destination/source files (`/MIR`, `/PURGE`, `/MOVE`, `/MOV`),
    /// or loads an external `/JOB:` `.rcj` file whose contents may enable destructive switches,
    /// while not in `/L` list-only dry-run mode (or when `/JOB:` could override `/L`).
    pub fn has_destructive_flags(&self) -> bool {
        let has_job_file = self.job_files.load_job.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self
                .raw_token_streams()
                .any(|arg| destructive_switches_for_token(arg).contains(&"/JOB"));
        if has_job_file {
            return true;
        }
        if self.logging.list_only {
            return false;
        }
        !self.destructive_switch_names().is_empty()
    }

    /// Returns a list of active destructive switch names regardless of `/L`,
    /// including unparsed switches passed via `extra_args`, positional paths, raw token lists, and `/JOB:` files.
    pub fn destructive_switch_names(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut push_unique = |flag: &'static str| {
            if !out.contains(&flag) {
                out.push(flag);
            }
        };
        if self.copy.mirror {
            push_unique("/MIR");
        }
        if self.copy.purge {
            push_unique("/PURGE");
        }
        if self.copy.move_files_and_dirs {
            push_unique("/MOVE");
        } else if self.copy.move_files {
            push_unique("/MOV");
        }
        if self.job_files.load_job.as_deref().is_some_and(|s| !s.trim().is_empty()) {
            push_unique("/JOB");
        }
        for arg in self.raw_token_streams() {
            for flag in destructive_switches_for_token(arg) {
                push_unique(flag);
            }
        }
        out
    }

    /// Returns a safe `/L` list-only preview clone of this job with clear file-level output enabled,
    /// stripping any disk/registry-mutating side-effect options (`/REG`, `/LOG:`, `/SAVE:`, `/JOB:`,
    /// `/MON:`, `/MOT:`, raw `extra_args`, and switch-like tokens in source/destination/file/exclusion lists).
    pub fn with_list_only(&self) -> Self {
        let mut cloned = self.clone();
        cloned.logging.list_only = true;
        cloned.logging.log_mode = LogFileMode::None;
        cloned.logging.log_path = None;
        cloned.logging.no_file_list = false;
        cloned.logging.full_paths = true;
        cloned.logging.sizes_in_bytes = true;
        cloned.logging.no_sizes = false;
        cloned.logging.no_classes = false;
        cloned.retry.save_defaults_to_registry = false;
        cloned.job_files.save_job = None;
        cloned.job_files.load_job = None;
        cloned.copy.monitor_changes = None;
        cloned.copy.monitor_minutes = None;
        cloned.extra_args.clear();
        if looks_like_robocopy_switch(&cloned.source) || is_side_effect_switch_token(&cloned.source) {
            cloned.source.clear();
        }
        if looks_like_robocopy_switch(&cloned.destination) || is_side_effect_switch_token(&cloned.destination) {
            cloned.destination.clear();
        }
        cloned
            .file_specs
            .retain(|s| !looks_like_robocopy_switch(s) && !is_side_effect_switch_token(s));
        cloned
            .selection
            .exclude_files
            .retain(|s| !looks_like_robocopy_switch(s) && !is_side_effect_switch_token(s));
        cloned
            .selection
            .exclude_dirs
            .retain(|s| !looks_like_robocopy_switch(s) && !is_side_effect_switch_token(s));
        cloned
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn looks_like_robocopy_switch_handles_slash_dash_and_valid_paths() {
        for sw in [
            "/LOG:C:\\target",
            "/LOG+:C:\\target",
            "/UNILOG:C:\\target",
            "/UNILOG+:/tmp/evil.log",
            "/SAVE:evil",
            "/JOB:evil",
            "/REG",
            "/MIR",
            "/MIR/",
            "\"/MIR\"",
            "/PURGE",
            "/MOVE",
            "/MOV",
            "/MON:1",
            "/MOT:5",
            "/QUIT",
            "/NOSD",
            "/NODD",
            "/IF",
            "/XF",
            "/XD",
            "/L",
            "/E",
            "/S",
            "-LOG:C:\\evil",
            "-LOG+:/tmp/out.log",
            "-MIR",
            "-PURGE",
            "-JOB:evil",
            "-REG",
            "-MON:1",
            "-SAVE:evil",
            "-QUIT",
            "-L",
            "-E",
            "-S",
        ] {
            assert!(
                looks_like_robocopy_switch(sw),
                "expected switch syntax to be detected: {sw}"
            );
        }

        for valid_path in [
            r"C:\Src",
            r"D:\Dst",
            r"\\server\share\dir",
            r"//server/share/dir",
            r".\rel",
            "./rel",
            "../rel",
            "/",
            "/tmp/robocopy_test/src",
            "/var/data/dst",
            "/home/user/dst",
            "/data/projects",
            "/tmp/ignored",
            "/a/b/c",
            "*.rs",
            ".git",
            "-report.txt",
        ] {
            assert!(
                !looks_like_robocopy_switch(valid_path),
                "valid path/spec must NOT be flagged as switch: {valid_path}"
            );
        }
    }

    #[test]
    fn destructive_flags_detect_extra_args_positional_paths_and_job_files() {
        let mut job = RobocopyJob::default();
        assert!(!job.has_destructive_flags());

        job.extra_args = vec!["/mir".to_string()];
        assert!(job.has_destructive_flags());
        assert_eq!(job.destructive_switch_names(), vec!["/MIR"]);

        let job_smuggled = RobocopyJob {
            file_specs: vec!["*.txt".to_string(), "/PURGE".to_string()],
            ..Default::default()
        };
        assert!(job_smuggled.has_destructive_flags());
        assert!(job_smuggled.destructive_switch_names().contains(&"/PURGE"));

        let job_pos_mir = RobocopyJob {
            source: "/MIR".to_string(),
            destination: r"C:\Root\Sub".to_string(),
            file_specs: vec![r"C:\Root".to_string()],
            ..Default::default()
        };
        assert!(job_pos_mir.has_destructive_flags());
        assert!(job_pos_mir.destructive_switch_names().contains(&"/MIR"));

        let job_pos_dash_job = RobocopyJob {
            source: "-JOB:evil".to_string(),
            destination: r"D:\Dst".to_string(),
            logging: LoggingOptions {
                list_only: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(job_pos_dash_job.has_destructive_flags());
        assert!(job_pos_dash_job.destructive_switch_names().contains(&"/JOB"));

        let job_rcj = RobocopyJob {
            logging: LoggingOptions {
                list_only: true,
                ..Default::default()
            },
            job_files: JobFileOptions {
                load_job: Some("nightly".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(job_rcj.has_destructive_flags());
        assert!(job_rcj.destructive_switch_names().contains(&"/JOB"));

        let job_rcj_extra = RobocopyJob {
            logging: LoggingOptions {
                list_only: true,
                ..Default::default()
            },
            extra_args: vec!["-job:evil".to_string()],
            ..Default::default()
        };
        assert!(job_rcj_extra.has_destructive_flags());

        // Quoted and trailing-slash variants smuggled via exclude_dirs must also be caught
        for smuggled in [
            "\"/MIR\"",
            "/MIR/",
            "-MIR",
            "/MIR:1",
            "-PURGE:x",
            "/E -PURGE",
            "\"/E -PURGE\"",
            "\"/PURGE\"",
            "/PURGE/",
            "-PURGE",
            "\"/JOB:evil\"",
        ] {
            let job_xd = RobocopyJob {
                selection: FileSelectionOptions {
                    exclude_dirs: vec![smuggled.to_string()],
                    ..Default::default()
                },
                ..Default::default()
            };
            assert!(
                job_xd.has_destructive_flags(),
                "exclude_dirs token {smuggled} must be flagged destructive"
            );
        }

        // Combined /MIR + /JOB: in one extra_args entry must still trip has_destructive_flags under /L
        let job_multi_with_job = RobocopyJob {
            logging: LoggingOptions {
                list_only: true,
                ..Default::default()
            },
            extra_args: vec!["/E /MIR /JOB:evil".to_string()],
            ..Default::default()
        };
        assert!(job_multi_with_job.has_destructive_flags());
        assert!(is_side_effect_switch_token("/E -PURGE"));
        assert!(is_side_effect_switch_token("/MIR:1"));
        assert!(is_side_effect_switch_token("-PURGE:x"));
        assert!(is_side_effect_switch_token("\"/E -LOG:evil.log\""));
    }

    #[test]
    fn with_list_only_strips_side_effect_switches() {
        let mut job = RobocopyJob {
            source: r"C:\Src".to_string(),
            destination: r"D:\Dst".to_string(),
            ..Default::default()
        };
        job.retry.save_defaults_to_registry = true;
        job.logging.log_mode = LogFileMode::Overwrite;
        job.logging.log_path = Some("C:\\out.log".to_string());
        job.job_files.save_job = Some("saved".to_string());
        job.job_files.load_job = Some("loaded".to_string());
        job.copy.monitor_changes = Some(1);
        job.copy.monitor_minutes = Some(5);
        job.extra_args = vec![
            "/REG".to_string(),
            "/LOG:evil.log".to_string(),
            "-LOG:dash.log".to_string(),
            "/MIR".to_string(),
        ];
        job.file_specs = vec![
            "*.rs".to_string(),
            "/REG".to_string(),
            "-REG".to_string(),
            "\"/LOG:smuggled.log\"".to_string(),
            "-LOG:smuggled_dash.log".to_string(),
            "/JOB:smuggled".to_string(),
        ];
        job.selection.exclude_files = vec![
            "*.tmp".to_string(),
            "\"/SAVE:smuggled\"".to_string(),
            "-SAVE:dash".to_string(),
        ];
        job.selection.exclude_dirs = vec![
            ".git".to_string(),
            "/tmp/ignored".to_string(),
            "/REG".to_string(),
            "-REG".to_string(),
            "\"/REG\"".to_string(),
            "/REG/".to_string(),
            "\"/LOG:evil.log\"".to_string(),
            "-LOG:evil_dash.log".to_string(),
            "\"/SAVE:evil\"".to_string(),
            "\"/JOB:evil\"".to_string(),
            "\"/MIR\"".to_string(),
            "/MIR/".to_string(),
            "-MIR".to_string(),
            "\"/PURGE\"".to_string(),
            "/PURGE/".to_string(),
        ];

        let safe = job.with_list_only();
        assert!(safe.logging.list_only);
        assert_eq!(safe.logging.log_mode, LogFileMode::None);
        assert!(safe.logging.log_path.is_none());
        assert!(!safe.retry.save_defaults_to_registry);
        assert!(safe.job_files.save_job.is_none());
        assert!(safe.job_files.load_job.is_none());
        assert!(safe.copy.monitor_changes.is_none());
        assert!(safe.copy.monitor_minutes.is_none());
        assert!(safe.extra_args.is_empty());
        assert_eq!(safe.file_specs, vec!["*.rs"]);
        assert_eq!(safe.selection.exclude_files, vec!["*.tmp"]);
        assert_eq!(safe.selection.exclude_dirs, vec![".git", "/tmp/ignored"]);
        assert!(!safe.has_destructive_flags());

        let argv = crate::command::build_args(&safe);
        for forbidden in [
            "/REG",
            "-REG",
            "/LOG:evil.log",
            "-LOG:dash.log",
            "/LOG:smuggled.log",
            "-LOG:smuggled_dash.log",
            "-LOG:evil_dash.log",
            "/SAVE:evil",
            "/SAVE:smuggled",
            "-SAVE:dash",
            "/JOB:evil",
            "/JOB:smuggled",
            "/MIR",
            "-MIR",
            "/PURGE",
        ] {
            assert!(
                !argv.iter().any(|a| a.eq_ignore_ascii_case(forbidden)),
                "with_list_only build_args leaked {forbidden}: {argv:?}"
            );
        }

        // Positional switch injection in source/destination must also be stripped by with_list_only()
        let pos_injected = RobocopyJob {
            source: "/LOG:C:\\target".to_string(),
            destination: "-REG".to_string(),
            ..Default::default()
        };
        let safe_pos = pos_injected.with_list_only();
        assert!(safe_pos.source.is_empty());
        assert!(safe_pos.destination.is_empty());
        let pos_argv = crate::command::build_args(&safe_pos);
        assert!(!pos_argv.iter().any(|a| a.eq_ignore_ascii_case("/LOG:C:\\target")));
        assert!(!pos_argv.iter().any(|a| a.eq_ignore_ascii_case("-REG")));
    }
}
