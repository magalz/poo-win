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
