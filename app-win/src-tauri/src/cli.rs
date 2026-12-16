//! Typed CLI command builders, binary discovery and the stderr protocol.
//!
//! Every filesystem mutation stays in `poo.exe`; the app constructs argv itself from typed
//! requests, spawns the binary directly (never a shell) and turns its stderr JSON lines into
//! structured failures.

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// Plans the app may preview and clean.
pub const KNOWN_PLANS: &[&str] = &["quick", "stale", "deep", "emergency"];

const MAX_PLAN_LEN: usize = 64;
const MAX_ID_LEN: usize = 256;
const MAX_CLEAN_IDS: usize = 1000;
const MAX_PLAIN_LINES: usize = 6;
const MAX_RUN_ID_LEN: usize = 64;

/// The clean mode selected by the user in the confirmation dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CleanMode {
    Safe,
    InUse,
    Dangerous,
}

impl CleanMode {
    pub fn flag(self) -> Option<&'static str> {
        match self {
            CleanMode::Safe => None,
            CleanMode::InUse => Some("--include-in-use"),
            CleanMode::Dangerous => Some("--dangerously-include-protected"),
        }
    }
}

/// A failure in the shape of the CLI's stderr `{"error": {...}}` object (and of the Swift app's
/// `PooCLI.Failure`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PooError {
    pub kind: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Stdout printed before a failure, e.g. a `clean` result when some items failed ("partial").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

impl PooError {
    pub fn new(kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self { kind: kind.into(), message: message.into(), hint: None, output: None }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_output(mut self, output: String) -> Self {
        if !output.is_empty() {
            self.output = Some(output);
        }
        self
    }
}

/// Result of a successful `poo` invocation.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PooOutput {
    pub run_id: String,
    pub code: i32,
    pub stdout: String,
    /// Parsed stdout JSON when the caller asked for JSON and stdout was valid JSON.
    pub parsed: Option<serde_json::Value>,
}

fn safe_token(token: &str, max_len: usize) -> bool {
    !token.is_empty()
        && token.len() <= max_len
        && !token.starts_with('-')
        && token.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// Validates a plan id against the known plans and the safe-token grammar.
pub fn validate_plan(plan: &str) -> Result<(), PooError> {
    if !safe_token(plan, MAX_PLAN_LEN) {
        return Err(PooError::new("usage", "Invalid cleanup plan."));
    }
    if !KNOWN_PLANS.contains(&plan) {
        return Err(PooError::new("usage", format!("`{plan}` is not a plan the app can clean.")));
    }
    Ok(())
}

/// Validates an item id against the safe-token grammar and length bounds.
pub fn validate_item_id(id: &str) -> Result<(), PooError> {
    if !safe_token(id, MAX_ID_LEN) {
        return Err(PooError::new("usage", "Invalid item id."));
    }
    Ok(())
}

/// Validates a caller-supplied run id before it is used in events or cancel-file names.
pub fn validate_run_id(run_id: &str) -> Result<(), PooError> {
    if is_valid_run_id(run_id) {
        Ok(())
    } else {
        Err(PooError::new("usage", "Invalid run id."))
    }
}

/// `poo scan --progress --json [--full]`.
pub fn scan_args(full: bool) -> Vec<String> {
    let mut args = vec!["scan".to_string(), "--progress".to_string()];
    if full {
        args.push("--full".to_string());
    }
    args.push("--json".to_string());
    args
}

/// `poo plan <plan> [mode flag] --json`.
pub fn plan_preview_args(plan: &str, mode: CleanMode) -> Result<Vec<String>, PooError> {
    validate_plan(plan)?;
    let mut args = vec!["plan".to_string(), plan.to_string()];
    if let Some(flag) = mode.flag() {
        args.push(flag.to_string());
    }
    args.push("--json".to_string());
    Ok(args)
}

/// Builds a `clean` invocation. `--yes` is added only for real cleans and mode flags only come
/// from the typed mode; ids are validated safe tokens, never flags.
pub fn clean_args(
    plan: Option<&str>,
    ids: &[String],
    mode: CleanMode,
    dry_run: bool,
    trash: bool,
) -> Result<Vec<String>, PooError> {
    let mut args = vec!["clean".to_string()];
    match (plan, ids.is_empty()) {
        (Some(_), false) => {
            return Err(PooError::new("usage", "Pass either a plan or item ids, not both."));
        }
        (None, true) => {
            return Err(PooError::new("usage", "Pass a plan or item ids to clean."));
        }
        (Some(plan), true) => {
            validate_plan(plan)?;
            args.push("--plan".to_string());
            args.push(plan.to_string());
        }
        (None, false) => {
            if ids.len() > MAX_CLEAN_IDS {
                return Err(PooError::new("usage", "Too many items for one clean."));
            }
            let mut seen = HashSet::new();
            for id in ids {
                validate_item_id(id)?;
                if !seen.insert(id.as_str()) {
                    return Err(PooError::new("usage", "Duplicate item id."));
                }
                args.push(id.clone());
            }
        }
    }
    if let Some(flag) = mode.flag() {
        args.push(flag.to_string());
    }
    if trash {
        args.push("--trash".to_string());
    }
    args.push("--progress".to_string());
    args.push("--json".to_string());
    if dry_run {
        args.push("--dry-run".to_string());
    } else {
        args.push("--yes".to_string());
    }
    Ok(args)
}

const MAX_PATH_LEN: usize = 1024;
const MAX_NOTE_LEN: usize = 500;
const MAX_ENTRY_LEN: usize = 512;
const MAX_TOKEN_LEN: usize = 128;

/// A project policy the CLI accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Auto,
    Active,
    Stale,
    Protected,
}

impl Policy {
    pub fn as_str(self) -> &'static str {
        match self {
            Policy::Auto => "auto",
            Policy::Active => "active",
            Policy::Stale => "stale",
            Policy::Protected => "protected",
        }
    }
}

/// Schedule presets exposed by the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SchedulePreset {
    Nightly,
    Quick,
    Guard,
    Weekly,
}

impl SchedulePreset {
    pub fn as_str(self) -> &'static str {
        match self {
            SchedulePreset::Nightly => "nightly",
            SchedulePreset::Quick => "quick",
            SchedulePreset::Guard => "guard",
            SchedulePreset::Weekly => "weekly",
        }
    }
}

/// Hook targets the CLI knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookAgent {
    Claude,
    Codex,
    Antigravity,
    All,
}

impl HookAgent {
    pub fn as_str(self) -> &'static str {
        match self {
            HookAgent::Claude => "claude",
            HookAgent::Codex => "codex",
            HookAgent::Antigravity => "antigravity",
            HookAgent::All => "all",
        }
    }
}

/// Integration targets the CLI knows. `All` is valid only for installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IntegrationAgent {
    Claude,
    Codex,
    Antigravity,
    Cursor,
    Opencode,
    Gemini,
    Windsurf,
    ClaudeDesktop,
    Agents,
    All,
}

impl IntegrationAgent {
    pub fn as_str(self) -> &'static str {
        match self {
            IntegrationAgent::Claude => "claude",
            IntegrationAgent::Codex => "codex",
            IntegrationAgent::Antigravity => "antigravity",
            IntegrationAgent::Cursor => "cursor",
            IntegrationAgent::Opencode => "opencode",
            IntegrationAgent::Gemini => "gemini",
            IntegrationAgent::Windsurf => "windsurf",
            IntegrationAgent::ClaudeDesktop => "claude-desktop",
            IntegrationAgent::Agents => "agents",
            IntegrationAgent::All => "all",
        }
    }
}

/// One of the three user safety lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyList {
    Keep,
    CheckFirst,
    Disposable,
}

impl SafetyList {
    pub fn key(self) -> &'static str {
        match self {
            SafetyList::Keep => "safety.keep",
            SafetyList::CheckFirst => "safety.check_first",
            SafetyList::Disposable => "safety.disposable",
        }
    }
}

/// Every config key the renderer may change. Values are validated per key in Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingKey {
    #[serde(rename = "safety.auto_max_tier")]
    SafetyAutoMaxTier,
    #[serde(rename = "agents.auto_clean_max_tier")]
    AgentsAutoCleanMaxTier,
    #[serde(rename = "scan.pace")]
    ScanPace,
    #[serde(rename = "scan.hot_minutes")]
    ScanHotMinutes,
    #[serde(rename = "scan.warm_days")]
    ScanWarmDays,
    #[serde(rename = "scan.idle_days")]
    ScanIdleDays,
    #[serde(rename = "scan.idle_hours")]
    ScanIdleHours,
    #[serde(rename = "scan.keep_recent_checkouts")]
    ScanKeepRecentCheckouts,
    #[serde(rename = "scan.landed_idle_hours")]
    ScanLandedIdleHours,
    #[serde(rename = "scan.worktree_idle_hours")]
    ScanWorktreeIdleHours,
    #[serde(rename = "scan.pr_lookup")]
    ScanPrLookup,
    #[serde(rename = "updates.check")]
    UpdatesCheck,
    #[serde(rename = "updates.auto")]
    UpdatesAuto,
    #[serde(rename = "telemetry.enabled")]
    TelemetryEnabled,
    #[serde(rename = "hints.enabled")]
    HintsEnabled,
    #[serde(rename = "hooks.on_agent_done")]
    HooksOnAgentDone,
    #[serde(rename = "hooks.remove_landed_worktrees")]
    HooksRemoveLandedWorktrees,
    #[serde(rename = "hooks.notify")]
    HooksNotify,
    #[serde(rename = "backup.config_files")]
    BackupConfigFiles,
    #[serde(rename = "backup.ignored_data")]
    BackupIgnoredData,
    #[serde(rename = "backup.stash_dirty")]
    BackupStashDirty,
    #[serde(rename = "backup.rescue_branches")]
    BackupRescueBranches,
    #[serde(rename = "backup.use_trash")]
    BackupUseTrash,
    #[serde(rename = "backup.auto_prune_git")]
    BackupAutoPruneGit,
    #[serde(rename = "backup.max_file_bytes")]
    BackupMaxFileBytes,
    #[serde(rename = "backup.max_backup_bytes")]
    BackupMaxBackupBytes,
    #[serde(rename = "backup.auto_prune_days")]
    BackupAutoPruneDays,
}

impl SettingKey {
    pub fn key(self) -> &'static str {
        match self {
            SettingKey::SafetyAutoMaxTier => "safety.auto_max_tier",
            SettingKey::AgentsAutoCleanMaxTier => "agents.auto_clean_max_tier",
            SettingKey::ScanPace => "scan.pace",
            SettingKey::ScanHotMinutes => "scan.hot_minutes",
            SettingKey::ScanWarmDays => "scan.warm_days",
            SettingKey::ScanIdleDays => "scan.idle_days",
            SettingKey::ScanIdleHours => "scan.idle_hours",
            SettingKey::ScanKeepRecentCheckouts => "scan.keep_recent_checkouts",
            SettingKey::ScanLandedIdleHours => "scan.landed_idle_hours",
            SettingKey::ScanWorktreeIdleHours => "scan.worktree_idle_hours",
            SettingKey::ScanPrLookup => "scan.pr_lookup",
            SettingKey::UpdatesCheck => "updates.check",
            SettingKey::UpdatesAuto => "updates.auto",
            SettingKey::TelemetryEnabled => "telemetry.enabled",
            SettingKey::HintsEnabled => "hints.enabled",
            SettingKey::HooksOnAgentDone => "hooks.on_agent_done",
            SettingKey::HooksRemoveLandedWorktrees => "hooks.remove_landed_worktrees",
            SettingKey::HooksNotify => "hooks.notify",
            SettingKey::BackupConfigFiles => "backup.config_files",
            SettingKey::BackupIgnoredData => "backup.ignored_data",
            SettingKey::BackupStashDirty => "backup.stash_dirty",
            SettingKey::BackupRescueBranches => "backup.rescue_branches",
            SettingKey::BackupUseTrash => "backup.use_trash",
            SettingKey::BackupAutoPruneGit => "backup.auto_prune_git",
            SettingKey::BackupMaxFileBytes => "backup.max_file_bytes",
            SettingKey::BackupMaxBackupBytes => "backup.max_backup_bytes",
            SettingKey::BackupAutoPruneDays => "backup.auto_prune_days",
        }
    }
}

fn invalid_arg(message: impl Into<String>) -> PooError {
    PooError::new("invalid", message)
}

fn validate_token_arg(kind: &str, value: &str) -> Result<String, PooError> {
    let trimmed = value.trim();
    if !safe_token(trimmed, MAX_TOKEN_LEN) {
        return Err(invalid_arg(format!("Invalid {kind}.")));
    }
    Ok(trimmed.to_string())
}

fn path_chars_ok(value: &str) -> bool {
    value.len() <= MAX_PATH_LEN
        && !value.is_empty()
        && !value.starts_with('-')
        && !value.chars().any(|c| {
            c.is_control() || matches!(c, '"' | '*' | '?' | '<' | '>' | '|')
        })
}

/// A user-supplied folder path: local drive absolute (`C:\...`) normalized by the same rules as
/// the shell-open path validator, or a `~/...` path stored by config (`poo roots ls`). No
/// traversal, UNC or device paths.
pub fn validate_folder_arg(raw: &str) -> Result<String, PooError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PATH_LEN || !path_chars_ok(trimmed) {
        return Err(invalid_arg("Enter a folder path like C:\\Users\\you\\dev."));
    }
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        let mut parts: Vec<&str> = Vec::new();
        for part in rest.split(['\\', '/']) {
            if part.is_empty() || part == "." {
                continue;
            }
            if part == ".." || part.contains(':') {
                return Err(invalid_arg("That path is not a local folder."));
            }
            parts.push(part);
        }
        if parts.is_empty() {
            return Err(invalid_arg("Enter a folder path like C:\\Users\\you\\dev."));
        }
        return Ok(format!("~/{}", parts.join("/")));
    }
    let normalized = crate::commands::validate_open_path(trimmed)
        .map_err(|_| invalid_arg("Enter a folder path like C:\\Users\\you\\dev."))?;
    let out = normalized.display().to_string();
    path_chars_ok(&out).then_some(out).ok_or_else(|| invalid_arg("That path is not a local folder."))
}

/// A note attached to a project policy: optional, trimmed, bounded, no control characters.
pub fn validate_note_arg(note: Option<String>) -> Result<Option<String>, PooError> {
    let Some(note) = note else {
        return Ok(None);
    };
    let trimmed = note.trim();
    if trimmed.is_empty() {
        return Ok(Some(String::new()));
    }
    if trimmed.chars().count() > MAX_NOTE_LEN || trimmed.chars().any(|c| c.is_control()) {
        return Err(invalid_arg("A note must be at most 500 characters on one line."));
    }
    Ok(Some(trimmed.to_string()))
}

/// A safety-list entry: `bucket:<id>`, `rule:<id>`, `tag:<name>`, or a folder/glob path.
/// The CLI validates that referenced buckets, rules and tags exist.
pub fn validate_safety_entry(raw: &str) -> Result<String, PooError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ENTRY_LEN
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_control() || c == '"')
    {
        return Err(invalid_arg("Enter a folder, glob, bucket:<id>, rule:<id> or tag:<name>."));
    }
    for (prefix, kind) in [("bucket:", "bucket"), ("rule:", "rule"), ("tag:", "tag")] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            if !safe_token(rest.trim(), MAX_TOKEN_LEN) {
                return Err(invalid_arg(format!("Invalid {kind} in that entry.")));
            }
            return Ok(trimmed.to_string());
        }
    }
    if trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with("~\\") || trimmed.starts_with("**") {
        if trimmed.split(['\\', '/']).any(|p| p == "..") {
            return Err(invalid_arg("That entry cannot contain `..`."));
        }
        return Ok(trimmed.to_string());
    }
    if let Ok(path) = crate::commands::validate_open_path(trimmed) {
        return Ok(path.display().to_string());
    }
    Err(invalid_arg("Enter a folder, glob, bucket:<id>, rule:<id> or tag:<name>."))
}

fn parse_bool(value: &str) -> Option<&'static str> {
    match value.trim() {
        "true" => Some("true"),
        "false" => Some("false"),
        _ => None,
    }
}

fn parse_int_in(value: &str, min: u32, max: u32) -> Option<String> {
    let n: u32 = value.trim().parse().ok()?;
    (min..=max).contains(&n).then(|| n.to_string())
}

/// Validates a setting value and returns its canonical string form.
pub fn validate_setting_value(key: SettingKey, value: &str) -> Result<String, PooError> {
    let bad = || invalid_arg("That value is not valid for this setting.");
    let out = match key {
        SettingKey::SafetyAutoMaxTier | SettingKey::AgentsAutoCleanMaxTier => match value.trim() {
            v @ ("junk" | "cold" | "idle" | "warm") => v.to_string(),
            _ => return Err(bad()),
        },
        SettingKey::ScanPace => match value.trim() {
            v @ ("relaxed" | "default" | "eager") => v.to_string(),
            _ => return Err(bad()),
        },
        SettingKey::ScanHotMinutes => {
            parse_int_in(value, 5, 720).ok_or_else(bad)?
        }
        SettingKey::ScanWarmDays => parse_int_in(value, 1, 365).ok_or_else(bad)?,
        SettingKey::ScanIdleDays => parse_int_in(value, 1, 90).ok_or_else(bad)?,
        SettingKey::ScanIdleHours
        | SettingKey::ScanLandedIdleHours
        | SettingKey::ScanWorktreeIdleHours => parse_int_in(value, 1, 168).ok_or_else(bad)?,
        SettingKey::ScanKeepRecentCheckouts => parse_int_in(value, 0, 20).ok_or_else(bad)?,
        SettingKey::ScanPrLookup
        | SettingKey::UpdatesCheck
        | SettingKey::UpdatesAuto
        | SettingKey::TelemetryEnabled
        | SettingKey::HintsEnabled
        | SettingKey::HooksRemoveLandedWorktrees
        | SettingKey::HooksNotify
        | SettingKey::BackupConfigFiles
        | SettingKey::BackupIgnoredData
        | SettingKey::BackupStashDirty
        | SettingKey::BackupRescueBranches
        | SettingKey::BackupUseTrash
        | SettingKey::BackupAutoPruneGit => parse_bool(value).ok_or_else(bad)?.to_string(),
        SettingKey::HooksOnAgentDone => match value.trim() {
            v @ ("landed" | "always" | "off") => v.to_string(),
            _ => return Err(bad()),
        },
        SettingKey::BackupMaxFileBytes => match value.trim().parse::<u64>() {
            Ok(v @ (1_000_000 | 5_000_000 | 10_000_000)) => v.to_string(),
            _ => return Err(bad()),
        },
        SettingKey::BackupMaxBackupBytes => match value.trim().parse::<u64>() {
            Ok(v @ (500_000_000 | 2_000_000_000 | 10_000_000_000)) => v.to_string(),
            _ => return Err(bad()),
        },
        SettingKey::BackupAutoPruneDays => match value.trim().parse::<u32>() {
            Ok(v @ (0 | 30 | 90 | 180)) => v.to_string(),
            _ => return Err(bad()),
        },
    };
    Ok(out)
}

pub fn projects_ls_args() -> Vec<String> {
    args(&["projects", "ls", "--json"])
}

pub fn project_set_args(
    path: &str,
    policy: Policy,
    note: Option<String>,
) -> Result<Vec<String>, PooError> {
    let path = validate_folder_arg(path)?;
    let note = validate_note_arg(note)?;
    let mut argv = args(&["projects", "set", &path, policy.as_str(), "--yes", "--json"]);
    if let Some(note) = note {
        argv.insert(4, format!("--note={note}"));
    }
    Ok(argv)
}

pub fn worktrees_args() -> Vec<String> {
    args(&["worktrees", "--json"])
}

pub fn roots_ls_args() -> Vec<String> {
    args(&["roots", "ls", "--json"])
}

pub fn roots_add_args(path: &str) -> Result<Vec<String>, PooError> {
    let path = validate_folder_arg(path)?;
    Ok(args(&["roots", "add", &path, "--yes", "--json"]))
}

pub fn roots_rm_args(path: &str) -> Result<Vec<String>, PooError> {
    let path = validate_folder_arg(path)?;
    Ok(args(&["roots", "rm", &path, "--json"]))
}

pub fn config_show_args() -> Vec<String> {
    args(&["config", "show", "--json"])
}

pub fn config_set_args(key: SettingKey, value: &str) -> Result<Vec<String>, PooError> {
    let value = validate_setting_value(key, value)?;
    Ok(args(&["config", "set", key.key(), &value, "--yes", "--json"]))
}

/// Validates every setting before any argv is returned, so a batch cannot write a prefix
/// of invalid or partially validated changes.
pub fn config_set_batch_args(updates: &[(SettingKey, String)]) -> Result<Vec<Vec<String>>, PooError> {
    if updates.is_empty() {
        return Err(PooError::new("usage", "No settings to save."));
    }
    updates.iter().map(|(key, value)| config_set_args(*key, value)).collect()
}

pub fn config_list_args(list: SafetyList, entry: &str, add: bool) -> Result<Vec<String>, PooError> {
    let entry = validate_safety_entry(entry)?;
    let op = if add { "add" } else { "rm" };
    Ok(args(&["config", op, list.key(), &entry, "--yes", "--json"]))
}

pub fn history_args(rebuilt: bool, limit: u32) -> Result<Vec<String>, PooError> {
    if !(1..=500).contains(&limit) {
        return Err(invalid_arg("History limit must be between 1 and 500."));
    }
    let mut argv = args(&["history", "-n", &limit.to_string()]);
    if rebuilt {
        argv.push("--rebuilt".to_string());
    }
    argv.push("--json".to_string());
    Ok(argv)
}

pub fn setup_done_args() -> Vec<String> {
    args(&["setup", "--done", "--by", "Poo for Windows", "--json"])
}

pub fn backups_ls_args() -> Vec<String> {
    args(&["backups", "ls", "--json"])
}

/// `poo backups prune <ids...> | --older-than Nd | --all [--dry-run] [--yes] --json`.
/// `--yes` is added only for real prunes; the builder requires exactly one selection kind.
pub fn backups_prune_args(
    ids: &[String],
    older_than_days: Option<u32>,
    all: bool,
    dry_run: bool,
) -> Result<Vec<String>, PooError> {
    let kinds = usize::from(!ids.is_empty()) + usize::from(older_than_days.is_some()) + usize::from(all);
    if kinds != 1 {
        return Err(PooError::new("usage", "Choose backup ids, an age, or all backups."));
    }
    let mut argv = args(&["backups", "prune"]);
    if !ids.is_empty() {
        if ids.len() > 500 {
            return Err(PooError::new("usage", "Too many backups for one prune."));
        }
        let mut seen = HashSet::new();
        for id in ids {
            let id = validate_token_arg("backup id", id)?;
            if !seen.insert(id.clone()) {
                return Err(PooError::new("usage", "Duplicate backup id."));
            }
            argv.push(id);
        }
    }
    if let Some(days) = older_than_days {
        if !(1..=3650).contains(&days) {
            return Err(invalid_arg("Backup age must be between 1 and 3650 days."));
        }
        argv.push("--older-than".to_string());
        argv.push(format!("{days}d"));
    }
    if all {
        argv.push("--all".to_string());
    }
    if dry_run {
        argv.push("--dry-run".to_string());
    } else {
        argv.push("--yes".to_string());
    }
    argv.push("--json".to_string());
    Ok(argv)
}

pub fn backups_restore_args(id: &str, to: Option<&str>) -> Result<Vec<String>, PooError> {
    let id = validate_token_arg("backup id", id)?;
    let mut argv = args(&["backups", "restore", &id]);
    if let Some(dir) = to {
        let dir = validate_folder_arg(dir)?;
        argv.push("--to".to_string());
        argv.push(dir);
    }
    argv.push("--yes".to_string());
    argv.push("--json".to_string());
    Ok(argv)
}

pub fn schedule_ls_args() -> Vec<String> {
    args(&["schedule", "ls", "--json"])
}

pub fn schedule_presets_args() -> Vec<String> {
    args(&["schedule", "presets", "--json"])
}

pub fn schedule_add_preset_args(preset: SchedulePreset) -> Vec<String> {
    args(&["schedule", "add", preset.as_str(), "--preset", preset.as_str(), "--yes", "--json"])
}

pub fn schedule_add_guard_args(below: &str, target: &str) -> Result<Vec<String>, PooError> {
    let below = match below.trim() {
        v @ ("5G" | "10G" | "20G" | "30G") => v,
        _ => return Err(invalid_arg("Choose a free-space threshold like 5G, 10G, 20G or 30G.")),
    };
    let target = match target.trim() {
        v @ ("10G" | "20G" | "30G" | "50G" | "100G") => v,
        _ => return Err(invalid_arg("Choose a target like 10G, 20G, 30G, 50G or 100G.")),
    };
    Ok(args(&[
        "schedule", "add", "guard", "--preset", "guard", "--when-free-below", below, "--target-free",
        target, "--yes", "--json",
    ]))
}

fn validate_schedule_id(id: &str) -> Result<String, PooError> {
    validate_token_arg("schedule id", id)
}

pub fn schedule_rm_args(id: &str) -> Result<Vec<String>, PooError> {
    let id = validate_schedule_id(id)?;
    Ok(args(&["schedule", "rm", &id, "--json"]))
}

pub fn schedule_enable_args(id: &str) -> Result<Vec<String>, PooError> {
    let id = validate_schedule_id(id)?;
    Ok(args(&["schedule", "enable", &id, "--yes", "--json"]))
}

pub fn schedule_disable_args(id: &str) -> Result<Vec<String>, PooError> {
    let id = validate_schedule_id(id)?;
    Ok(args(&["schedule", "disable", &id, "--json"]))
}

pub fn schedule_run_args(id: &str, dry_run: bool) -> Result<Vec<String>, PooError> {
    let id = validate_schedule_id(id)?;
    let mut argv = args(&["schedule", "run", &id]);
    if dry_run {
        argv.push("--dry-run".to_string());
    }
    argv.push("--json".to_string());
    Ok(argv)
}

pub fn schedule_install_args() -> Vec<String> {
    args(&["schedule", "install", "--json"])
}

pub fn schedule_uninstall_args() -> Vec<String> {
    args(&["schedule", "uninstall", "--json"])
}

pub fn schedule_log_args(limit: u32) -> Result<Vec<String>, PooError> {
    if !(1..=200).contains(&limit) {
        return Err(invalid_arg("Log limit must be between 1 and 200."));
    }
    Ok(args(&["schedule", "log", "-n", &limit.to_string(), "--json"]))
}

pub fn hooks_status_args() -> Vec<String> {
    args(&["hooks", "status", "--json"])
}

pub fn hooks_install_args(agent: HookAgent) -> Vec<String> {
    args(&["hooks", "install", agent.as_str(), "--yes", "--json"])
}

pub fn hooks_uninstall_args(agent: HookAgent) -> Vec<String> {
    args(&["hooks", "uninstall", agent.as_str(), "--json"])
}

pub fn hooks_log_args(limit: u32) -> Result<Vec<String>, PooError> {
    if !(1..=200).contains(&limit) {
        return Err(invalid_arg("Log limit must be between 1 and 200."));
    }
    Ok(args(&["hooks", "log", "-n", &limit.to_string(), "--json"]))
}

pub fn integration_status_args() -> Vec<String> {
    args(&["integration", "status", "--json"])
}

pub fn integration_install_args(agent: IntegrationAgent) -> Vec<String> {
    args(&["integration", "install", agent.as_str(), "--yes", "--json"])
}

pub fn integration_uninstall_args(agent: IntegrationAgent) -> Result<Vec<String>, PooError> {
    if agent == IntegrationAgent::All {
        return Err(PooError::new("usage", "Choose one agent to uninstall."));
    }
    Ok(args(&["integration", "uninstall", agent.as_str(), "--json"]))
}

pub fn rules_ls_args() -> Vec<String> {
    args(&["rules", "ls", "--json"])
}

pub fn rule_toggle_args(id: &str, enable: bool) -> Result<Vec<String>, PooError> {
    let id = validate_token_arg("rule id", id)?;
    if enable {
        Ok(args(&["rules", "enable", &id, "--yes", "--json"]))
    } else {
        Ok(args(&["rules", "disable", &id, "--json"]))
    }
}

pub fn update_check_args() -> Vec<String> {
    args(&["update", "--check", "--json"])
}

/// Whether a run id is safe to use in a cancel-file name.
pub fn is_valid_run_id(run_id: &str) -> bool {
    !run_id.is_empty()
        && run_id.len() <= MAX_RUN_ID_LEN
        && run_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A parsed stderr line carrying the CLI's structured error, if it is one.
pub fn parse_error_line(line: &str) -> Option<PooError> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let error = value.get("error")?;
    if let Some(obj) = error.as_object() {
        let kind = obj.get("kind").and_then(|v| v.as_str()).unwrap_or("error").to_string();
        let message =
            obj.get("message").and_then(|v| v.as_str()).unwrap_or(trimmed).to_string();
        let hint = obj
            .get("hint")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Some(PooError { kind, message, hint, output: None })
    } else {
        error.as_str().map(|message| PooError::new("error", message))
    }
}

/// Collects stderr chunks, forwards lines to the UI and remembers the last structured error
/// (with the last few plain lines for argument errors). Mirrors `StderrCollector` in the
/// Swift app.
#[derive(Debug, Default)]
pub struct StderrCollector {
    pending: Vec<u8>,
    last_error: Option<PooError>,
    plain: Vec<String>,
}

impl StderrCollector {
    /// Feeds a chunk and returns the complete lines to forward. A line carrying an `error`
    /// object is kept as the failure and not forwarded; progress JSON and plain lines are.
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(bytes);
        let mut lines = Vec::new();
        while let Some(pos) = self.pending.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = self.pending.drain(..=pos).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            self.consume(line, &mut lines);
        }
        lines
    }

    /// Flushes a trailing line that had no newline.
    pub fn finish(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.pending.is_empty() {
            let raw = std::mem::take(&mut self.pending);
            let line = String::from_utf8_lossy(&raw).trim_end_matches('\r').to_string();
            self.consume(line, &mut lines);
        }
        lines
    }

    fn consume(&mut self, line: String, lines: &mut Vec<String>) {
        if let Some(err) = parse_error_line(&line) {
            self.last_error = Some(err);
            return;
        }
        if !line.starts_with('{') && !line.trim().is_empty() {
            self.plain.push(line.clone());
            if self.plain.len() > MAX_PLAIN_LINES {
                self.plain.remove(0);
            }
        }
        lines.push(line);
    }

    pub fn last_error(&self) -> Option<&PooError> {
        self.last_error.as_ref()
    }

    /// The failure to report for a non-zero exit: the CLI's own JSON error when it printed one,
    /// else the `error:` line, else the last plain line, else the exit status.
    pub fn failure(&self, status: i32) -> PooError {
        if let Some(err) = &self.last_error {
            return err.clone();
        }
        let text = self.plain.iter().find(|l| l.starts_with("error:")).or_else(|| self.plain.last());
        let message = text.cloned().unwrap_or_else(|| format!("poo exited with status {status}"));
        let usage = message.contains("unexpected argument")
            || message.contains("unrecognized subcommand")
            || message.contains("invalid subcommand")
            || message.contains("invalid value");
        PooError::new(if usage { "usage" } else { "error" }, message)
    }
}

/// Where the app looks for `poo.exe`, in priority order.
#[derive(Debug, Clone, Default)]
pub struct CliSearch {
    /// `POO_BIN`: explicit override for development, tests and power users.
    pub poo_bin: Option<PathBuf>,
    /// Tauri's resource directory (bundled `bin/poo.exe` lives here).
    pub resource_dir: Option<PathBuf>,
    /// Directory of the running `poo-app.exe` (install root in a release, target/debug in dev).
    pub exe_dir: Option<PathBuf>,
    /// Current working directory (the repository root under `cargo run`, `app-win` under
    /// `pnpm tauri dev`).
    pub cwd: Option<PathBuf>,
    /// `PATH` as one `OsString`, to look for a CLI installed separately.
    pub path_env: Option<OsString>,
}

/// Removes `.` and resolves `..` lexically so candidates compare and display cleanly without
/// touching the filesystem.
fn clean_path(path: PathBuf) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(component.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The ordered candidate paths, deduplicated.
pub fn cli_candidates(search: &CliSearch) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        let p = clean_path(p);
        if !p.as_os_str().is_empty() && !out.contains(&p) {
            out.push(p);
        }
    };

    if let Some(p) = &search.poo_bin {
        push(p.clone());
    }
    if let Some(dir) = &search.resource_dir {
        push(dir.join("bin").join("poo.exe"));
        push(dir.join("bin").join("poo"));
    }
    if let Some(dir) = &search.exe_dir {
        push(dir.join("poo.exe"));
        push(dir.join("bin").join("poo.exe"));
        push(dir.join("poo"));
        push(dir.join("bin").join("poo"));
        // `app-win/src-tauri/target/<profile>` -> repository root `target/<profile>`.
        let root = dir.join("..").join("..").join("..").join("..");
        push(root.join("target").join("debug").join("poo.exe"));
        push(root.join("target").join("release").join("poo.exe"));
    }
    if let Some(cwd) = &search.cwd {
        push(cwd.join("target").join("debug").join("poo.exe"));
        push(cwd.join("target").join("release").join("poo.exe"));
        push(cwd.join("..").join("target").join("debug").join("poo.exe"));
        push(cwd.join("..").join("target").join("release").join("poo.exe"));
    }
    if let Some(path_env) = &search.path_env {
        for dir in std::env::split_paths(path_env) {
            push(dir.join("poo.exe"));
            push(dir.join("poo"));
        }
    }
    out
}

/// Finds the first candidate that exists. `exists` is injected so the preference order is
/// testable without touching the filesystem.
pub fn find_cli(search: &CliSearch, exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    cli_candidates(search).into_iter().find(|p| exists(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn scan_args_always_include_progress_and_json() {
        assert_eq!(scan_args(false), args(&["scan", "--progress", "--json"]));
        assert_eq!(scan_args(true), args(&["scan", "--progress", "--full", "--json"]));
    }

    #[test]
    fn plan_preview_args_accept_known_plans_and_typed_modes() {
        assert_eq!(plan_preview_args("stale", CleanMode::Safe).unwrap(), args(&["plan", "stale", "--json"]));
        assert_eq!(
            plan_preview_args("deep", CleanMode::InUse).unwrap(),
            args(&["plan", "deep", "--include-in-use", "--json"])
        );
        assert_eq!(
            plan_preview_args("stale", CleanMode::Dangerous).unwrap(),
            args(&["plan", "stale", "--dangerously-include-protected", "--json"])
        );
    }

    #[test]
    fn plan_preview_args_reject_unknown_or_unsafe_plans() {
        let long = "a".repeat(65);
        for bad in [
            "",
            "stale --root C:\\",
            "--root",
            "update",
            "mod-plan",
            "quick\n",
            long.as_str(),
            "Stale",
            "../stale",
            "stale;clean",
        ] {
            let err = plan_preview_args(bad, CleanMode::Safe).unwrap_err();
            assert_eq!(err.kind, "usage", "plan {bad:?}");
        }
    }

    #[test]
    fn clean_args_plan_adds_yes_only_for_real_cleans() {
        assert_eq!(
            clean_args(Some("stale"), &[], CleanMode::Safe, false, false).unwrap(),
            args(&["clean", "--plan", "stale", "--progress", "--json", "--yes"])
        );
        assert_eq!(
            clean_args(Some("deep"), &[], CleanMode::InUse, true, false).unwrap(),
            args(&["clean", "--plan", "deep", "--include-in-use", "--progress", "--json", "--dry-run"])
        );
        assert_eq!(
            clean_args(Some("stale"), &[], CleanMode::Dangerous, false, true).unwrap(),
            args(&[
                "clean",
                "--plan",
                "stale",
                "--dangerously-include-protected",
                "--trash",
                "--progress",
                "--json",
                "--yes"
            ])
        );
    }

    #[test]
    fn clean_args_ids_are_validated_tokens_and_never_flags() {
        let ids = args(&["build:target:atlas-api", "caches:cargo:registry"]);
        assert_eq!(
            clean_args(None, &ids, CleanMode::InUse, false, false).unwrap(),
            args(&[
                "clean",
                "build:target:atlas-api",
                "caches:cargo:registry",
                "--include-in-use",
                "--progress",
                "--json",
                "--yes"
            ])
        );
        let long = "x".repeat(257);
        for bad in [
            "--yes",
            "-x",
            "--root",
            "C:\\",
            "a b",
            "a\"b",
            "a/b",
            "a\nb",
            "a\0b",
            "",
            long.as_str(),
        ] {
            let err = clean_args(None, &[bad.to_string()], CleanMode::Safe, false, false).unwrap_err();
            assert_eq!(err.kind, "usage", "id {bad:?}");
        }
        let too_many: Vec<String> = (0..1001).map(|i| format!("item-{i}")).collect();
        assert_eq!(
            clean_args(None, &too_many, CleanMode::Safe, false, false).unwrap_err().kind,
            "usage"
        );
        let dup = args(&["a", "a"]);
        assert_eq!(clean_args(None, &dup, CleanMode::Safe, false, false).unwrap_err().kind, "usage");
    }

    #[test]
    fn clean_args_require_exactly_one_target() {
        assert_eq!(clean_args(None, &[], CleanMode::Safe, false, false).unwrap_err().kind, "usage");
        let ids = args(&["a"]);
        assert_eq!(
            clean_args(Some("stale"), &ids, CleanMode::Safe, false, false).unwrap_err().kind,
            "usage"
        );
        assert_eq!(
            clean_args(Some("not-a-plan"), &[], CleanMode::Safe, false, false).unwrap_err().kind,
            "usage"
        );
    }

    #[test]
    fn run_ids_are_restricted_to_safe_file_name_characters() {
        assert!(is_valid_run_id("3f2a9c1e-8b7d-4c2a-9f11-2b3c4d5e6f70"));
        assert!(is_valid_run_id("run_1"));
        assert!(validate_run_id("run_1").is_ok());
        assert!(!is_valid_run_id(""));
        assert!(!is_valid_run_id("../escape"));
        assert!(!is_valid_run_id("a b"));
        assert!(!is_valid_run_id(&"x".repeat(65)));
        assert_eq!(validate_run_id("../escape").unwrap_err().kind, "usage");
    }

    #[test]
    fn parses_cli_error_json_from_stderr() {
        let line = r#"{"error":{"hint":"ids come from `poo ls`","kind":"not_found","message":"no item `nope`"}}"#;
        let err = parse_error_line(line).unwrap();
        assert_eq!(err.kind, "not_found");
        assert_eq!(err.message, "no item `nope`");
        assert_eq!(err.hint.as_deref(), Some("ids come from `poo ls`"));
        assert!(parse_error_line(r#"{"event":"progress","progress":{}}"#).is_none());
        assert!(parse_error_line("error: unrecognized subcommand 'bogus'").is_none());
    }

    #[test]
    fn collector_forwards_progress_and_keeps_the_last_error() {
        let mut c = StderrCollector::default();
        let mut lines = c.push_bytes(b"{\"event\":\"progress\",\"phase\":\"scan\"}\n");
        lines.extend(c.push_bytes(b"{\"error\":{\"kind\":\"not_found\",\"message\":\"no item\"}}\nwarning: plain\r\n"));
        lines.extend(c.finish());
        assert_eq!(lines, vec![
            "{\"event\":\"progress\",\"phase\":\"scan\"}".to_string(),
            "warning: plain".to_string()
        ]);
        assert_eq!(c.last_error().unwrap().kind, "not_found");
        let f = c.failure(3);
        assert_eq!(f.kind, "not_found");
        assert_eq!(f.message, "no item");
    }

    #[test]
    fn collector_handles_chunks_split_inside_a_line_and_no_trailing_newline() {
        let mut c = StderrCollector::default();
        assert!(c.push_bytes(b"{\"event\":\"pro").is_empty());
        let lines = c.push_bytes(b"gress\"}\npartial");
        assert_eq!(lines, vec!["{\"event\":\"progress\"}".to_string()]);
        assert_eq!(c.finish(), vec!["partial".to_string()]);
        assert!(c.finish().is_empty());
    }

    #[test]
    fn failure_without_json_error_uses_error_line_or_exit_status() {
        let mut c = StderrCollector::default();
        c.push_bytes(b"first\nsecond\nerror: unrecognized subcommand 'bogus'\nlast\n");
        let f = c.failure(2);
        assert_eq!(f.kind, "usage");
        assert_eq!(f.message, "error: unrecognized subcommand 'bogus'");

        let empty = StderrCollector::default();
        let f = empty.failure(1);
        assert_eq!(f.kind, "error");
        assert_eq!(f.message, "poo exited with status 1");
    }

    #[test]
    fn cli_preference_is_env_then_resource_then_exe_then_cwd_then_path() {
        let root = PathBuf::from("C:\\repo");
        let app = root.join("app-win");
        let exe = app.join("src-tauri").join("target").join("debug");
        let resource = exe.join("resources");
        let path_dir = PathBuf::from("C:\\tools");
        let search = CliSearch {
            poo_bin: Some(PathBuf::from("C:\\custom\\poo.exe")),
            resource_dir: Some(resource.clone()),
            exe_dir: Some(exe.clone()),
            cwd: Some(app.clone()),
            path_env: Some(std::env::join_paths([&path_dir]).unwrap()),
        };
        let resource_cli = resource.join("bin").join("poo.exe");
        let dev_cli = root.join("target").join("debug").join("poo.exe");
        let path_cli = path_dir.join("poo.exe");

        let has = |candidates: &[PathBuf]| {
            let set = candidates.to_vec();
            move |p: &Path| set.iter().any(|c| c == p)
        };
        let env_cli = PathBuf::from("C:\\custom\\poo.exe");
        assert_eq!(
            find_cli(&search, &has(&[env_cli.clone(), resource_cli.clone(), dev_cli.clone()])),
            Some(env_cli.clone())
        );
        let without_env = CliSearch { poo_bin: None, ..search.clone() };
        assert_eq!(find_cli(&without_env, &has(&[resource_cli.clone(), dev_cli.clone()])), Some(resource_cli.clone()));
        assert_eq!(find_cli(&without_env, &has(&[dev_cli.clone()])), Some(dev_cli.clone()));
        assert_eq!(find_cli(&without_env, &has(&[path_cli.clone()])), Some(path_cli.clone()));
        assert_eq!(find_cli(&without_env, &has(&[])), None);

        let cwd_only = CliSearch {
            poo_bin: None,
            resource_dir: None,
            exe_dir: None,
            cwd: Some(app.clone()),
            path_env: Some(std::env::join_paths([&path_dir]).unwrap()),
        };
        assert_eq!(find_cli(&cwd_only, &has(&[path_cli.clone()])), Some(path_cli.clone()));
        assert_eq!(find_cli(&cwd_only, &has(&[dev_cli.clone()])), Some(dev_cli.clone()));
    }

    #[test]
    fn candidates_are_unique_and_keep_order() {
        let dir = PathBuf::from("C:\\poo-target");
        let search = CliSearch { cwd: Some(dir.clone()), exe_dir: Some(dir.clone()), ..Default::default() };
        let c = cli_candidates(&search);
        let mut sorted = c.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), c.len());
        if let Some(first) = c.iter().position(|p| p.ends_with("poo.exe")) {
            assert!(c[first].starts_with(&dir));
        }
    }
}
