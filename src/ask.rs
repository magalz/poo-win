//! "Ask your agent": a brief with everything poo knows about an item, project, bucket or
//! plan, handed to a coding agent (terminal launchers) or an AI app (deep links), so the
//! agent can dig into what poo's static analysis cannot know.

use crate::catalog::{Catalog, Launcher};
use crate::config::{state_dir, Config};
use crate::model::{Item, Report};
use crate::util::{bytes, home, tilde};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Brief {
    pub title: String,
    pub prompt: String,
    /// Folder an agent should start in.
    pub cwd: String,
}

const RULES: &str = "Ground rules: don't delete or move anything yourself. Inspect with read-only commands (git status, git log, git branch -vv, gh pr list --head <branch>, ls, du). If cleaning is right, tell me what and why, then use `poo clean <id> --dry-run` and only after I agree `poo clean <id>`; poo re-checks every item and backs up what removal would lose. If the poo skill isn't loaded, run `poo --skill` first.";

fn item_facts(i: &Item, cat: &Catalog) -> String {
    let rule = cat.rule(&i.rule);
    let mut s = String::new();
    s.push_str(&format!("- Path: {}\n", i.path));
    s.push_str(&format!("- What poo thinks it is: {} (rule `{}`){}\n", rule.map(|r| r.name.as_str()).unwrap_or(&i.group), i.rule, rule.map(|r| format!(": {}", r.description)).unwrap_or_default()));
    s.push_str(&format!("- Size: {}{} in {} files\n", bytes(i.bytes), if i.total_bytes > i.bytes { format!(" ({} with build output inside)", bytes(i.total_bytes)) } else { String::new() }, i.files));
    s.push_str(&format!("- Status: {} ({})\n", i.tier.label(), i.tier.describe()));
    if let Some(t) = i.last_used {
        s.push_str(&format!("- Last used: {}\n", crate::util::age(t)));
    }
    if !i.reasons.is_empty() {
        s.push_str(&format!("- Why: {}\n", i.reasons.join("; ")));
    }
    for r in &i.risks {
        s.push_str(&format!("- Note: {}\n", r.message));
    }
    if let Some(p) = &i.project {
        s.push_str(&format!("- Checkout: {}\n", p));
    }
    if let Some(r) = &i.repo {
        s.push_str(&format!("- Repository: {}\n", r));
    }
    if let Some(a) = &i.agent {
        s.push_str(&format!("- Created by agent: {}\n", a));
    }
    for (k, v) in &i.meta {
        if ["branch", "merged", "dirty", "default_branch", "workspace"].contains(&k.as_str()) {
            s.push_str(&format!("- {}: {}\n", k, v));
        }
    }
    for g in &i.safeguards {
        s.push_str(&format!("- If cleaned: {}\n", g));
    }
    s.push_str(&format!("- poo id: {} (poo show {})\n", i.id, i.id));
    s
}

pub fn for_item(i: &Item, cat: &Catalog) -> Brief {
    let what = if i.action.kind == crate::model::ActionKind::WorktreeRemove { "git worktree" } else { "folder" };
    let prompt = format!(
        "poo, my disk-space tool, found this {what} and I'm not sure what it is or whether I still need it. Help me understand it and decide.\n\nWhat poo found:\n{facts}\nPlease:\n1. Work out what this {what} is for: which project, branch or task, who created it, and when it was last really used.\n2. Check for anything unique in it that a rebuild or a fresh checkout would not bring back (uncommitted or unpushed work, untracked files, local data, config).\n3. Tell me plainly whether to keep it, clean its build output, or remove it, and what I'd lose.\n\n{RULES}",
        facts = item_facts(i, cat),
    );
    let cwd = if i.path.contains("://") {
        home().to_string_lossy().to_string()
    } else if Path::new(&i.path).is_dir() {
        i.project.clone().unwrap_or_else(|| i.path.clone())
    } else {
        Path::new(&i.path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()
    };
    Brief { title: format!("Ask about {}", i.name), prompt, cwd }
}

pub fn for_project(r: &Report, path: &str, cat: &Catalog) -> Option<Brief> {
    let p = r.projects.iter().find(|p| p.path == path)?;
    let items: Vec<&Item> = r.items.iter().filter(|i| i.project.as_deref() == Some(path)).collect();
    let mut facts = format!(
        "- Path: {}\n- Kind: {}{}\n- Stacks: {}\n- Last activity: {}\n- Build output and dependencies: {} in {}\n- Status: {}, policy {:?}\n",
        p.path,
        p.kind,
        p.branch.as_ref().map(|b| format!(", branch {}", b)).unwrap_or_default(),
        p.stacks.join(", "),
        p.last_activity.map(crate::util::age).unwrap_or_else(|| "unknown".into()),
        bytes(p.artifact_bytes),
        crate::util::plural(p.item_count as u64, "item"),
        p.status,
        p.policy
    );
    if let Some(repo) = &p.repo {
        facts.push_str(&format!("- Repository: {}\n", repo));
    }
    if !p.active.is_empty() {
        facts.push_str(&format!("- Running there now: {}\n", p.active.join(", ")));
    }
    facts.push_str("\nItems poo found inside:\n");
    for i in items.iter().take(15) {
        facts.push_str(&format!("- {} {} [{}] {} (poo id {})\n", bytes(i.total_bytes), i.name, i.tier.label(), i.reasons.join("; "), i.id));
    }
    let _ = cat;
    let prompt = format!(
        "poo, my disk-space tool, summarized this project. Help me decide how to handle its disk use.\n\n{facts}\nPlease:\n1. Tell me what this project or checkout is and whether I'm still working on it (recent commits, open PRs, uncommitted work).\n2. Suggest which of these items are safe to clean now, and whether I should mark the project active, stale or protected in poo (`poo projects set <path> active|stale|protected`).\n\n{RULES}"
    );
    Some(Brief { title: format!("Ask about {}", p.name), prompt, cwd: p.path.clone() })
}

pub fn for_bucket(r: &Report, bucket: &str) -> Option<Brief> {
    let b = r.buckets.iter().find(|b| b.id == bucket)?;
    let mut facts = format!("Bucket \"{}\": {} in {}. By status: {}\n\nBiggest items:\n", b.name, bytes(b.bytes), crate::util::plural(b.count as u64, "item"), b.tiers.iter().map(|(k, v)| format!("{} {}", k, bytes(*v))).collect::<Vec<_>>().join(", "));
    for i in r.items.iter().filter(|i| i.bucket == bucket).take(20) {
        facts.push_str(&format!("- {} {} [{}] {} (poo id {})\n", bytes(i.total_bytes), i.name, i.tier.label(), i.reasons.join("; "), i.id));
    }
    let prompt = format!(
        "poo, my disk-space tool, grouped these under \"{name}\". Help me review them.\n\n{facts}\nPlease look at the biggest ones, tell me what each really is and which I can clean, and point out anything poo may have misjudged.\n\n{RULES}",
        name = b.name
    );
    Some(Brief { title: format!("Ask about {}", b.name), prompt, cwd: home().to_string_lossy().to_string() })
}

pub fn for_overview(r: &Report) -> Brief {
    let mut facts = format!("Disk: {} free of {}. poo found {} of dev-related data.\nPlans: {}\n\nBiggest items:\n", bytes(r.disk.free), bytes(r.disk.total), bytes(r.total_bytes), r.plans.iter().map(|p| format!("{} {}", p.id, bytes(p.bytes))).collect::<Vec<_>>().join(", "));
    for i in r.items.iter().take(25) {
        facts.push_str(&format!("- {} {} [{}] {} (poo id {})\n", bytes(i.total_bytes), i.name, i.tier.label(), i.reasons.join("; "), i.id));
    }
    let prompt = format!(
        "Help me get my disk under control with poo, my disk-space tool.\n\n{facts}\nPlease review this with what you know about my projects and workflows, run `poo` and `poo worktrees` for more, and propose what to clean now, what to keep, and any poo settings or schedules that would keep my disk healthy. Ask me what you can't infer.\n\n{RULES}"
    );
    Brief { title: "Ask about my disk".into(), prompt, cwd: home().to_string_lossy().to_string() }
}

fn item_line(i: &Item) -> String {
    format!(
        "- {} {} [{}] {}{} (poo id {})\n",
        bytes(i.total_bytes),
        i.path,
        i.tier.label(),
        i.reasons.join("; "),
        i.risks.iter().filter(|r| r.level > crate::model::RiskLevel::Standard).map(|r| format!("; note: {}", r.message)).collect::<String>(),
        i.id
    )
}

/// A group of items the user is looking at or selected.
pub fn for_items(r: &Report, ids: &[&str]) -> Option<Brief> {
    let items: Vec<&Item> = ids.iter().filter_map(|id| r.items.iter().find(|i| i.id == *id)).collect();
    if items.is_empty() {
        return None;
    }
    let total: u64 = items.iter().map(|i| i.total_bytes).sum();
    let mut facts = format!("{}, {} in total:\n", crate::util::plural(items.len() as u64, "item"), bytes(total));
    for i in &items {
        facts.push_str(&item_line(i));
    }
    let prompt = format!(
        "poo, my disk-space tool, listed these and I want a second opinion before cleaning. Go through all of them together, not one question at a time.\n\n{facts}\nPlease:\n1. Group them by what they really are (which project, worktree, tool or task) and check the ones poo can't judge from the filesystem: git state, open PRs, whether I still work there, anything unique inside.\n2. Give me one table: item, what it is, keep / clean build output / remove, and why.\n3. Point out anything poo may have misjudged and suggest poo settings (project policies, rules) that would get it right next time.\n\n{RULES}"
    );
    Some(Brief { title: format!("Ask about {}", crate::util::plural(items.len() as u64, "item")), prompt, cwd: home().to_string_lossy().to_string() })
}

pub fn for_worktrees(r: &Report) -> Brief {
    let mut facts = String::from("Linked git worktrees poo found (size includes build output inside):\n");
    for i in r.items.iter().filter(|i| i.action.kind == crate::model::ActionKind::WorktreeRemove) {
        let branch = i.meta.get("branch").and_then(|v| v.as_str()).unwrap_or("detached");
        facts.push_str(&format!(
            "- {} {} (repo {}, branch {}, agent {}) [{}] {} (poo id {})\n",
            bytes(i.total_bytes),
            i.path,
            i.repo.as_deref().unwrap_or("?"),
            branch,
            i.agent.as_deref().unwrap_or("-"),
            i.tier.label(),
            i.reasons.join("; "),
            i.id
        ));
    }
    let prompt = format!(
        "I lose track of my git worktrees; coding agents create many of them. poo, my disk-space tool, found these. Help me sort them out in one pass.\n\n{facts}\nPlease check each one's branch, recent commits, uncommitted work and PR status (gh pr list --head <branch> --state all), work out which task it was for, and give me one table: worktree, what it was for, status (merged / open PR / abandoned / active), and keep, clean build output, or remove. Run `poo worktrees` for more detail.\n\n{RULES}"
    );
    Brief { title: "Ask about my worktrees".into(), prompt, cwd: home().to_string_lossy().to_string() }
}

pub fn for_projects(r: &Report) -> Brief {
    let mut facts = String::from("Projects and checkouts poo found, by build output and dependency size:\n");
    for p in r.projects.iter().filter(|p| p.artifact_bytes > 0).take(40) {
        facts.push_str(&format!(
            "- {} {} [{}{}] stacks {}, last activity {}, status {}, policy {:?}\n",
            bytes(p.artifact_bytes),
            p.path,
            p.kind,
            p.branch.as_ref().map(|b| format!(", branch {}", b)).unwrap_or_default(),
            p.stacks.join(","),
            p.last_activity.map(crate::util::age).unwrap_or_else(|| "?".into()),
            p.status,
            p.policy
        ));
    }
    let prompt = format!(
        "poo, my disk-space tool, lists these projects. Help me tell poo which ones I actively work on, which are parked, and which hold anything precious, so its cleanups match how I work.\n\n{facts}\nUse what you know about me and the repos (recent commits, open PRs). Propose `poo projects set <path> active|stale|protected` commands for each, and ask me only about the unclear ones.\n\n{RULES}"
    );
    Brief { title: "Ask about my projects".into(), prompt, cwd: home().to_string_lossy().to_string() }
}

/// Resolves `overview`, `worktrees`, `projects`, `items:<ids>`, `bucket:<id>`,
/// `project:<path>`, an item id or a path.
pub fn brief(r: &Report, cat: &Catalog, target: &str) -> Result<Brief> {
    if target == "overview" || target.is_empty() {
        return Ok(for_overview(r));
    }
    if target == "worktrees" {
        return Ok(for_worktrees(r));
    }
    if target == "projects" {
        return Ok(for_projects(r));
    }
    if let Some(list) = target.strip_prefix("items:") {
        let ids: Vec<&str> = list.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        return for_items(r, &ids).ok_or_else(|| anyhow!("none of those ids are in the last scan"));
    }
    if let Some(b) = target.strip_prefix("bucket:") {
        return for_bucket(r, b).ok_or_else(|| anyhow!("no bucket `{}` in the last scan", b));
    }
    let raw = target.strip_prefix("project:").unwrap_or(target);
    let expanded = crate::util::expand(raw);
    let canon = std::fs::canonicalize(&expanded).unwrap_or(expanded).to_string_lossy().to_string();
    if let Some(i) = crate::ops::find_item(r, raw) {
        return Ok(for_item(i, cat));
    }
    if let Some(b) = for_project(r, &canon, cat) {
        return Ok(b);
    }
    bail!("`{}` is not an item id, project path, bucket:<id> or overview", target)
}

pub fn launchers(cat: &Catalog) -> Vec<(Launcher, bool)> {
    cat.launchers.iter().map(|l| (l.clone(), l.available())).collect()
}

#[cfg(unix)]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(unix)]
fn launch_script(dir: &Path, l: &Launcher, b: &Brief) -> Result<PathBuf> {
    let script = dir.join(format!("{}-{}.command", l.id, crate::util::now()));
    let args: Vec<String> = l.command.iter().map(|a| shell_quote(&a.replace("{prompt}", &b.prompt).replace("{cwd}", &b.cwd))).collect();
    let text = format!(
        "#!/bin/zsh -il\n# Started by poo: {}\ncd {} || exit 1\nclear\nexec {}\n",
        b.title.replace('\n', " "),
        shell_quote(&b.cwd),
        args.join(" ")
    );
    std::fs::write(&script, text)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    Ok(script)
}

/// Quotes a literal for a PowerShell single-quoted string.
#[cfg(windows)]
pub fn powershell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(windows)]
fn ps_arg_expr(raw: &str) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut lit = String::new();
    let mut rest = raw;
    while !rest.is_empty() {
        if rest.starts_with("{prompt}") {
            if !lit.is_empty() {
                tokens.push(powershell_quote(&lit));
                lit.clear();
            }
            tokens.push("$pooPrompt".into());
            rest = &rest["{prompt}".len()..];
        } else if rest.starts_with("{cwd}") {
            if !lit.is_empty() {
                tokens.push(powershell_quote(&lit));
                lit.clear();
            }
            tokens.push("$pooCwd".into());
            rest = &rest["{cwd}".len()..];
        } else {
            let c = rest.chars().next().unwrap();
            lit.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    if !lit.is_empty() {
        tokens.push(powershell_quote(&lit));
    }
    if tokens.is_empty() {
        return "''".into();
    }
    if tokens.len() == 1 {
        return tokens.remove(0);
    }
    format!("({})", tokens.join(" + "))
}

/// A Windows terminal launcher script. PowerShell scripts run `.exe` launchers and carry
/// the prompt as a single-quoted literal; batch scripts run `.cmd`/`.bat` shims with the
/// prompt flattened to one line and `%` doubled for the batch parser.
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowsLauncherScript {
    PowerShell(String),
    Batch(String),
}

/// Builds the launcher script for `launcher`, whose first command word resolved to
/// `program`, starting in `cwd` with `prompt`. Every prompt value is quoted for the target
/// shell; values the target cannot quote safely return an error.
#[cfg(windows)]
pub fn windows_launcher_script(l: &Launcher, program: &Path, cwd: &str, prompt: &str) -> std::result::Result<WindowsLauncherScript, String> {
    if program.as_os_str().is_empty() {
        return Err("launcher has no command".into());
    }
    let ext = program.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
    if ext.as_deref() == Some("ps1") {
        return Err(format!(
            "{} is a PowerShell script; poo does not run .ps1 scripts through a shell",
            program.display()
        ));
    }
    let args = l.command.get(1..).unwrap_or(&[]);
    let program_s = program.to_string_lossy();
    let program_s = program_s.as_ref();
    if crate::util::is_batch_shim(program) {
        let flat_prompt = prompt.replace("\r\n", " ").replace(['\r', '\n'], " ");
        let token_cwd = crate::util::windows_batch_script_arg(cwd)?;
        let token_prog = crate::util::windows_batch_script_arg(program_s)?;
        let mut text = String::from("@echo off\r\nchcp 65001 >nul\r\n");
        text.push_str(&format!("cd /d {} || exit /b 1\r\n", token_cwd));
        text.push_str(&token_prog);
        for arg in args {
            let replaced = arg.replace("{prompt}", &flat_prompt).replace("{cwd}", cwd);
            text.push(' ');
            text.push_str(&crate::util::windows_batch_script_arg(&replaced)?);
        }
        text.push_str("\r\n");
        return Ok(WindowsLauncherScript::Batch(text));
    }
    if prompt.contains('\0') || cwd.contains('\0') {
        return Err("launcher argument contains a NUL byte".into());
    }
    let mut text = String::from("$ErrorActionPreference = 'Stop'\r\n");
    text.push_str(&format!("$pooCwd = {}\r\n", powershell_quote(cwd)));
    text.push_str(&format!("$pooPrompt = {}\r\n", powershell_quote(prompt)));
    text.push_str("Set-Location -LiteralPath $pooCwd\r\n");
    text.push_str(&format!("& {}", powershell_quote(program_s)));
    for arg in args {
        text.push(' ');
        text.push_str(&ps_arg_expr(arg));
    }
    text.push_str("\r\n");
    Ok(WindowsLauncherScript::PowerShell(text))
}

#[cfg(windows)]
fn powershell_program(app: &str) -> Option<PathBuf> {
    let want_pwsh = matches!(app.trim().to_ascii_lowercase().as_str(), "pwsh" | "pwsh.exe");
    if want_pwsh {
        if let Some(p) = crate::util::which("pwsh") {
            return Some(p);
        }
    }
    if let Some(p) = crate::util::which("powershell") {
        return Some(p);
    }
    if let Some(p) = crate::util::which("pwsh") {
        return Some(p);
    }
    let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("WINDIR")).unwrap_or_else(|| "C:\\Windows".into());
    let p = PathBuf::from(root).join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe");
    p.is_file().then_some(p)
}

#[cfg(windows)]
fn cmd_program() -> PathBuf {
    if let Some(p) = std::env::var_os("COMSPEC").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return p;
        }
    }
    crate::util::which("cmd").unwrap_or_else(|| PathBuf::from("cmd.exe"))
}

#[cfg(windows)]
fn prefer_wt(app: &str) -> bool {
    let a = app.trim().to_ascii_lowercase();
    !matches!(a.as_str(), "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe" | "cmd" | "cmd.exe" | "command prompt")
}

#[cfg(windows)]
fn open_url_windows(url: &str) -> std::io::Result<bool> {
    let ok = std::process::Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        Ok(true)
    } else {
        crate::platform::open_url(url)
    }
}

#[cfg(windows)]
fn launch_terminal_windows(cfg: &Config, l: &Launcher, b: &Brief, dir: &Path) -> Result<String> {
    use std::os::windows::process::CommandExt;
    let first = l.command.first().filter(|c| !c.is_empty()).ok_or_else(|| anyhow!("launcher {} has no command", l.id))?;
    let program = match crate::util::which(first) {
        Some(p) => p,
        None => {
            if let Some(reason) = crate::util::unsupported_tool_reason(first) {
                bail!("{}", reason);
            }
            bail!("launcher {}: `{}` is not installed (not found on PATH)", l.id, first);
        }
    };
    let script = windows_launcher_script(l, &program, &b.cwd, &b.prompt).map_err(|e| anyhow!("{}", e))?;
    let ext = match &script {
        WindowsLauncherScript::PowerShell(_) => "ps1",
        WindowsLauncherScript::Batch(_) => "cmd",
    };
    let path = dir.join(format!("{}-{}.{}", l.id, crate::util::now(), ext));
    let bytes: Vec<u8> = match &script {
        WindowsLauncherScript::PowerShell(text) => {
            let mut v = Vec::with_capacity(text.len() + 3);
            v.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            v.extend_from_slice(text.as_bytes());
            v
        }
        WindowsLauncherScript::Batch(text) => text.as_bytes().to_vec(),
    };
    std::fs::write(&path, bytes)?;

    let app = cfg.agents.terminal_app.trim();
    let wt = if prefer_wt(app) { crate::util::which("wt") } else { None };
    if let Some(wt) = wt {
        let mut cmd = std::process::Command::new(wt);
        cmd.arg("-d").arg(&b.cwd);
        let started = match &script {
            WindowsLauncherScript::PowerShell(_) => match powershell_program(app) {
                Some(ps) => {
                    cmd.arg(&ps).args(["-NoProfile", "-NoExit", "-ExecutionPolicy", "Bypass", "-File"]).arg(&path);
                    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
                    cmd.spawn().is_ok()
                }
                None => false,
            },
            WindowsLauncherScript::Batch(_) => {
                cmd.arg(cmd_program()).args(["/d", "/v:off", "/k"]).arg(&path);
                cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
                cmd.spawn().is_ok()
            }
        };
        if started {
            let shown = if app.is_empty() { "Windows Terminal" } else { app };
            return Ok(format!("opened {} in {} at {}", l.name, shown, tilde(Path::new(&b.cwd))));
        }
    }
    let mut cmd = match &script {
        WindowsLauncherScript::PowerShell(_) => {
            let ps = powershell_program(app).ok_or_else(|| anyhow!("PowerShell was not found on PATH (set agents.terminal_app)"))?;
            let mut c = std::process::Command::new(ps);
            c.args(["-NoProfile", "-NoExit", "-ExecutionPolicy", "Bypass", "-File"]).arg(&path);
            c
        }
        WindowsLauncherScript::Batch(_) => {
            let mut c = std::process::Command::new(cmd_program());
            c.raw_arg(format!("/d /v:off /s /k \"{}\"", crate::util::windows_cmd_arg(&path.to_string_lossy()).map_err(|e| anyhow!(e))?));
            c
        }
    };
    cmd.creation_flags(0x0000_0010);
    cmd.spawn().map_err(|e| anyhow!("could not start the terminal: {}", e))?;
    let shown = if app.is_empty() { "PowerShell" } else { app };
    Ok(format!("opened {} in {} at {}", l.name, shown, tilde(Path::new(&b.cwd))))
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Opens the brief with a launcher. Terminal launchers get a script file; URL launchers
/// get a deep link.
pub fn launch(cfg: &Config, l: &Launcher, b: &Brief) -> Result<String> {
    match l.kind.as_str() {
        "terminal" => {
            let dir = state_dir().join("launch");
            std::fs::create_dir_all(&dir)?;
            // Keep only recent launch scripts.
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    if crate::fsutil::mtime(&e.path()).map_or(false, |t| crate::util::now() - t > 86400) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
            #[cfg(windows)]
            {
                launch_terminal_windows(cfg, l, b, &dir)
            }
            #[cfg(unix)]
            {
            let script = launch_script(&dir, l, b)?;
            if !crate::platform::open_with(&cfg.agents.terminal_app, &script)? {
                bail!("could not open {} (set agents.terminal_app)", cfg.agents.terminal_app);
            }
            Ok(format!("opened {} in {} at {}", l.name, cfg.agents.terminal_app, tilde(Path::new(&b.cwd))))
            }
        }
        "url" => {
            let tpl = l.url.clone().ok_or_else(|| anyhow!("launcher {} has no url", l.id))?;
            let url = tpl.replace("{prompt}", &percent_encode(&b.prompt)).replace("{cwd}", &percent_encode(&b.cwd));
            #[cfg(windows)]
            let opened = open_url_windows(&url)?;
            #[cfg(unix)]
            let opened = crate::platform::open_url(&url)?;
            if !opened {
                bail!("could not open {}", l.name);
            }
            Ok(format!("opened {}", l.name))
        }
        k => bail!("unknown launcher kind `{}`", k),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn launcher(command: &[&str]) -> Launcher {
        Launcher {
            id: "test".into(),
            name: "Test".into(),
            kind: "terminal".into(),
            command: command.iter().map(|s| s.to_string()).collect(),
            url: None,
            detect: vec![],
            detect_app: vec![],
            order: 0,
            source: "test".into(),
        }
    }

    #[test]
    fn powershell_script_quotes_prompt_and_paths_with_spaces() {
        let l = launcher(&["claude", "--flag", "{prompt}"]);
        let prompt = "line1\nit's \"quoted\" & 100%";
        let script = windows_launcher_script(&l, Path::new(r"C:\Program Files\Agent\claude.exe"), r"C:\Users\me\My Projects", prompt).unwrap();
        let WindowsLauncherScript::PowerShell(text) = script else { panic!("expected PowerShell script") };
        assert!(text.contains(r"$pooCwd = 'C:\Users\me\My Projects'"), "{text}");
        assert!(text.contains("$pooPrompt = 'line1\nit''s \"quoted\" & 100%'"), "{text}");
        assert!(text.contains(r"Set-Location -LiteralPath $pooCwd"), "{text}");
        assert!(text.contains(r"& 'C:\Program Files\Agent\claude.exe' '--flag' $pooPrompt"), "{text}");
        let l = launcher(&["claude", "--prompt={prompt}", "{cwd}"]);
        let text = match windows_launcher_script(&l, Path::new(r"C:\agent.exe"), r"C:\work dir", "hi").unwrap() {
            WindowsLauncherScript::PowerShell(t) => t,
            _ => panic!(),
        };
        assert!(text.contains(r"('--prompt=' + $pooPrompt) $pooCwd"), "{text}");
        assert!(windows_launcher_script(&launcher(&["bad.ps1", "{prompt}"]), Path::new(r"C:\bad.ps1"), r"C:\work", "x").is_err());
        assert_eq!(powershell_quote("a'b"), "'a''b'");
    }

    #[test]
    fn batch_script_quotes_args_safely_and_refuses_quotes() {
        let l = launcher(&["gemini", "-i", "{prompt}"]);
        let program = Path::new(r"C:\Users\me\AppData\Roaming\npm\gemini.cmd");
        let prompt = "line1\nline2 %PATH% & (x) !bang!";
        let script = windows_launcher_script(&l, program, r"C:\Users\me\My Projects", prompt).unwrap();
        let WindowsLauncherScript::Batch(text) = script else { panic!("expected batch script") };
        assert!(text.starts_with("@echo off\r\n"), "{text}");
        assert!(text.contains("cd /d \"C:\\Users\\me\\My Projects\" || exit /b 1"), "{text}");
        assert!(text.contains(r#""C:\Users\me\AppData\Roaming\npm\gemini.cmd" "-i" "line1 line2 %%PATH%% & (x) !bang!""#), "{text}");
        let err = windows_launcher_script(&l, program, r"C:\work", "say \"hi\"").unwrap_err();
        assert!(err.contains("batch script"), "{err}");
        assert!(prefer_wt("Windows Terminal"));
        assert!(prefer_wt(""));
        assert!(!prefer_wt("PowerShell"));
        assert!(!prefer_wt("cmd"));
    }
}
