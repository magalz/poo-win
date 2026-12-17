//! Windows integration behaviour: tool resolution and batch shims, agent paths, hooks,
//! Windows launchers, skill text, help wording and `doctor`. Every test gets its own
//! temporary profile so the real `%USERPROFILE%` and `%APPDATA%` are never touched.
#![cfg(windows)]

use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let root = std::env::temp_dir().join(format!("poo-win-int-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("profile")).unwrap();
        std::fs::create_dir_all(root.join("appdata")).unwrap();
        std::fs::create_dir_all(root.join("localappdata")).unwrap();
        Sandbox { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("profile")
    }

    fn appdata(&self) -> PathBuf {
        self.root.join("appdata")
    }

    fn poo_home(&self) -> PathBuf {
        self.root.join("poo-home")
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_poo"));
        c.args(args)
            .env("HOME", self.home())
            .env("USERPROFILE", self.home())
            .env("APPDATA", self.appdata())
            .env("LOCALAPPDATA", self.root.join("localappdata"))
            .env("POO_HOME", self.poo_home())
            .env("POO_ISOLATED", "1")
            .env("POO_NO_UPDATE_CHECK", "1")
            .env("POO_NO_TELEMETRY", "1")
            .env("NO_COLOR", "1")
            .env("POO_AGENT", "0");
        for k in [
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "XDG_CONFIG_HOME",
            "XDG_STATE_HOME",
            "VISUAL",
            "EDITOR",
            "POO_READ_ONLY",
            "POO_CONFIG_DIR",
            "POO_STATE_DIR",
            "POO_CANCEL_FILE",
            "POO_CLEAN_ONLY_UNDER",
            "POO_NO_SCHEDULER",
            "POO_NO_LAUNCHD",
            "CLAUDECODE",
            "CODEX_THREAD_ID",
            "CODEX_SANDBOX",
            "ANTIGRAVITY_AGENT",
            "ANTIGRAVITY_CONVERSATION_ID",
            "AI_AGENT",
        ] {
            c.env_remove(k);
        }
        for (k, v) in env {
            c.env(k, v);
        }
        c.output().unwrap()
    }

    fn json(&self, args: &[&str], env: &[(&str, &str)]) -> Value {
        let o = self.run(args, env);
        assert!(o.status.success(), "poo {:?} failed: stdout={} stderr={}", args, String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&o.stdout)))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn env_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<std::ffi::OsString> + 'a {
    move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| std::ffi::OsString::from(*v))
}

#[test]
fn agent_paths_use_windows_locations_and_env_overrides() {
    let get = env_from(&[
        ("USERPROFILE", r"C:\Users\me"),
        ("APPDATA", r"C:\Users\me\AppData\Roaming"),
        ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"),
    ]);
    let p = poo::agent::paths_from(&get);
    assert_eq!(p.claude, PathBuf::from(r"C:\Users\me\.claude"));
    assert_eq!(p.codex, PathBuf::from(r"C:\Users\me\.codex"));
    assert_eq!(p.antigravity_config, PathBuf::from(r"C:\Users\me\.gemini\config"));
    assert_eq!(p.antigravity_config.join("skills").join("poo").join("SKILL.md"), PathBuf::from(r"C:\Users\me\.gemini\config\skills\poo\SKILL.md"));
    assert_eq!(p.cursor, PathBuf::from(r"C:\Users\me\.cursor"));
    assert_eq!(p.opencode, PathBuf::from(r"C:\Users\me\.config\opencode"));
    assert_eq!(p.gemini, PathBuf::from(r"C:\Users\me\.gemini"));
    assert_eq!(p.windsurf, PathBuf::from(r"C:\Users\me\.codeium\windsurf"));
    assert_eq!(p.claude_desktop, PathBuf::from(r"C:\Users\me\AppData\Roaming\Claude"));
    assert_eq!(p.claude_desktop.join("claude_desktop_config.json"), PathBuf::from(r"C:\Users\me\AppData\Roaming\Claude\claude_desktop_config.json"));
    assert_eq!(p.agents, PathBuf::from(r"C:\Users\me\.agents"));
    assert!(p.antigravity_also.contains(&PathBuf::from(r"C:\Users\me\AppData\Local\Programs\Antigravity")));
    assert!(!p.antigravity_also.iter().any(|d| d.to_string_lossy().contains("/Applications")));

    // OpenCode uses its XDG-style folder on Windows; an existing %APPDATA%\opencode wins
    // only when the dot folder is absent.
    let root = std::env::temp_dir().join(format!("poo-win-opencode-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let profile = root.join("profile");
    let appdata = root.join("roaming");
    std::fs::create_dir_all(profile.join(".config").join("opencode")).unwrap();
    std::fs::create_dir_all(appdata.join("opencode")).unwrap();
    let home_s = profile.to_string_lossy().into_owned();
    let appdata_s = appdata.to_string_lossy().into_owned();
    let pairs = [("USERPROFILE", home_s.as_str()), ("APPDATA", appdata_s.as_str())];
    let p = poo::agent::paths_from(&env_from(&pairs));
    assert_eq!(p.opencode, profile.join(".config").join("opencode"));
    std::fs::remove_dir_all(profile.join(".config")).unwrap();
    let p = poo::agent::paths_from(&env_from(&pairs));
    assert_eq!(p.opencode, appdata.join("opencode"));
    std::fs::remove_dir_all(&root).unwrap();

    let get = env_from(&[
        ("USERPROFILE", r"C:\Users\me"),
        ("CLAUDE_CONFIG_DIR", r"D:\claude"),
        ("CODEX_HOME", r"D:\codex"),
        ("XDG_CONFIG_HOME", r"D:\xdg"),
    ]);
    let p = poo::agent::paths_from(&get);
    assert_eq!(p.claude, PathBuf::from(r"D:\claude"));
    assert_eq!(p.codex, PathBuf::from(r"D:\codex"));
    assert_eq!(p.opencode, PathBuf::from(r"D:\xdg\opencode"));
}

#[test]
fn which_and_cmd_quoting_work_from_the_library() {
    let root = std::env::temp_dir().join(format!("poo-win-which-int-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("Claude.CMD"), "@echo off\r\n").unwrap();
    std::fs::write(bin.join("only.ps1"), "Write-Output no\r\n").unwrap();
    let path = std::ffi::OsString::from(bin.as_os_str());
    let found = poo::util::which_windows_in("claude", &path, ".COM;.EXE;.CMD", &[]).expect("claude.cmd");
    assert!(found.is_file());
    assert!(found.file_name().unwrap().to_string_lossy().eq_ignore_ascii_case("claude.cmd"));
    assert_eq!(poo::util::which_windows_in("only", &path, ".COM;.EXE;.CMD", &[]), None);
    assert!(poo::util::ps1_only_windows_in("only", &path, &[]).is_some());
    assert_eq!(poo::util::windows_cmd_arg("a b & c | d (e) !f!").unwrap(), "\"a b & c | d (e) !f!\"");
    assert!(poo::util::windows_cmd_arg("100%").is_err());
    assert!(poo::util::windows_cmd_arg("say \"hi\"").is_err());
    let line = poo::util::windows_batch_cmdline(Path::new(r"C:\Program Files\a b\run.cmd"), &["x y".into()]).unwrap();
    assert_eq!(line, r#"/d /v:off /s /c ""C:\Program Files\a b\run.cmd" "x y"""#);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn skill_text_and_stub_are_windows_aware() {
    let sb = Sandbox::new("skill");
    let o = sb.run(&["--skill"], &[]);
    assert!(o.status.success());
    let skill = String::from_utf8_lossy(&o.stdout);
    assert!(skill.contains("developer Windows PC"), "{}", &skill[..skill.len().min(300)]);
    assert!(!skill.contains("developer Mac"));
    assert!(skill.contains(r"%APPDATA%\poo"));
    assert!(!skill.contains("~/.config/poo"));
    let stub = poo::agent::skill_stub();
    assert!(stub.contains("developer Windows PC"));
    assert!(stub.contains("POO_INTEGRATION_VERSION=2"));
}

#[test]
fn integration_install_and_status_use_windows_paths() {
    let sb = Sandbox::new("integration");
    let claude_dir = sb.root.join("claude-cfg");
    let claude_s = claude_dir.to_string_lossy().into_owned();
    let o = sb.run(&["integration", "install", "claude", "--skill-only", "--yes", "--json"], &[("CLAUDE_CONFIG_DIR", claude_s.as_str())]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let skill = claude_dir.join("skills").join("poo").join("SKILL.md");
    let text = std::fs::read_to_string(&skill).unwrap();
    assert!(text.contains("developer Windows PC"));
    assert!(text.contains("POO_INTEGRATION_VERSION=2"));

    let v = sb.json(&["integration", "status", "--json"], &[("CLAUDE_CONFIG_DIR", claude_s.as_str())]);
    let claude = v["targets"].as_array().unwrap().iter().find(|t| t["id"] == "claude").unwrap();
    assert_eq!(claude["skill_installed"], true);
    assert_eq!(claude["skill_current"], true);
    assert_eq!(Path::new(claude["skill_path"].as_str().unwrap()), skill.as_path());
    let windsurf = v["targets"].as_array().unwrap().iter().find(|t| t["id"] == "windsurf").unwrap();
    assert_eq!(windsurf["mcp_config"], r"~/.codeium\windsurf\mcp_config.json");
    let desktop = v["targets"].as_array().unwrap().iter().find(|t| t["id"] == "claude-desktop").unwrap();
    assert_eq!(Path::new(desktop["mcp_config"].as_str().unwrap()), sb.appdata().join("Claude").join("claude_desktop_config.json").as_path());
    let ag = v["targets"].as_array().unwrap().iter().find(|t| t["id"] == "antigravity").unwrap();
    assert_eq!(ag["mcp_config"], r"~/.gemini\config\mcp_config.json");

    let o = sb.run(&["integration", "uninstall", "claude", "--json"], &[("CLAUDE_CONFIG_DIR", claude_s.as_str())]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(!skill.exists());

    // JSON MCP configs merge without losing another server, and the command is the exe.
    let cfg = sb.home().join(".codeium").join("windsurf").join("mcp_config.json");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(&cfg, r#"{"mcpServers":{"other":{"command":"x","args":[]}}}"#).unwrap();
    let o = sb.run(&["integration", "install", "windsurf", "--mcp-only", "--yes", "--json"], &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let merged: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
    assert!(merged["mcpServers"]["other"]["command"] == "x");
    let command = merged["mcpServers"]["poo"]["command"].as_str().unwrap();
    assert!(Path::new(command).is_file(), "{command}");
    assert!(command.ends_with("poo.exe"), "{command}");
    assert!(!command.starts_with(r"\\?\"), "{command}");
    assert_eq!(merged["mcpServers"]["poo"]["args"], serde_json::json!(["mcp"]));
    let o = sb.run(&["integration", "uninstall", "windsurf", "--json"], &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let merged: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
    assert!(merged["mcpServers"].get("poo").is_none());
    assert_eq!(merged["mcpServers"]["other"]["command"], "x");

    // Codex's TOML entry escapes Windows backslashes and keeps an existing file.
    let codex_dir = sb.root.join("codex-home");
    let codex_s = codex_dir.to_string_lossy().into_owned();
    std::fs::create_dir_all(&codex_dir).unwrap();
    std::fs::write(codex_dir.join("config.toml"), "model = \"x\"\n").unwrap();
    let o = sb.run(&["integration", "install", "codex", "--mcp-only", "--yes", "--json"], &[("CODEX_HOME", codex_s.as_str())]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let toml_text = std::fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    assert!(toml_text.contains("model = \"x\""), "{toml_text}");
    assert!(toml_text.contains("[mcp_servers.poo]"), "{toml_text}");
    assert!(toml_text.lines().any(|l| l.starts_with("command = \"") && l.contains("\\\\")), "{toml_text}");
    assert!(toml_text.contains("args = [\"mcp\"]"), "{toml_text}");
}

#[test]
fn hooks_install_windows_commands_with_quoted_exe() {
    let sb = Sandbox::new("hooks");
    let o = sb.run(&["hooks", "install", "claude", "--yes", "--json"], &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let settings = sb.home().join(".claude").join("settings.json");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    let command = v["hooks"]["SessionEnd"][0]["hooks"][0]["command"].as_str().unwrap();
    assert!(command.contains("-NoProfile -EncodedCommand "), "{command}");
    assert!(!command.contains(" hook agent-done"), "{command}");
    let script = poo::hooks::encoded_command_script(command).expect("decoded hook script");
    assert!(script.starts_with("& '"), "{script}");
    assert!(script.ends_with("' hook agent-done --agent claude"), "{script}");
    let exe = script.split("& '").nth(1).and_then(|s| s.split("' hook agent-done").next()).unwrap();
    assert!(Path::new(exe).is_file(), "{command}");
    assert!(!exe.starts_with(r"\\?\"), "{command}");

    let o = sb.run(&["hooks", "install", "codex", "--yes", "--json"], &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let codex_cfg = std::fs::read_to_string(sb.home().join(".codex").join("config.toml")).unwrap();
    assert!(codex_cfg.contains("hooks = true"), "{codex_cfg}");
    let codex_hooks: Value = serde_json::from_str(&std::fs::read_to_string(sb.home().join(".codex").join("hooks.json")).unwrap()).unwrap();
    let codex_script = poo::hooks::encoded_command_script(codex_hooks["hooks"]["Stop"][0]["hooks"][0]["command"].as_str().unwrap()).unwrap();
    assert!(codex_script.ends_with("' hook agent-done --agent codex"), "{codex_script}");

    let o = sb.run(&["hooks", "install", "antigravity", "--yes", "--json"], &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let ag_file = sb.home().join(".gemini").join("config").join("hooks.json");
    let ag: Value = serde_json::from_str(&std::fs::read_to_string(&ag_file).unwrap()).unwrap();
    let cmd = ag["poo"]["Stop"][0]["command"].as_str().unwrap();
    let ag_script = poo::hooks::encoded_command_script(cmd).unwrap();
    assert!(ag_script.ends_with("' hook agent-done --agent antigravity"), "{ag_script}");
    let status = sb.json(&["hooks", "status", "--json"], &[]);
    let ag_target = status["targets"].as_array().unwrap().iter().find(|t| t["id"] == "antigravity").unwrap();
    assert_eq!(ag_target["installed"], true);
    assert_eq!(ag_target["file"], r"~/.gemini\config\hooks.json");
    let o = sb.run(&["hooks", "uninstall", "antigravity", "--json"], &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let ag: Value = serde_json::from_str(&std::fs::read_to_string(&ag_file).unwrap()).unwrap();
    assert!(ag.get("poo").is_none(), "{ag}");

    let cmd = poo::hooks::command_for(r"C:\Program Files\Poo App\poo.exe", "claude");
    assert!(cmd.contains("-NoProfile -EncodedCommand "), "{cmd}");
    assert_eq!(
        poo::hooks::encoded_command_script(&cmd).unwrap(),
        "& 'C:\\Program Files\\Poo App\\poo.exe' hook agent-done --agent claude"
    );
}

#[test]
fn hook_command_runs_from_cmd_powershell_and_bash_with_spaces_and_apostrophes() {
    let root = std::env::temp_dir().join(format!(
        "poo$(echo PWNED) `tick` %USERNAME% O'Brien & {}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let runner = std::env::temp_dir().join(format!("poo-hook-runner-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runner);
    std::fs::create_dir_all(&runner).unwrap();
    let log = runner.join("args.txt");
    let Some(rustc) = poo::util::which("rustc") else {
        let _ = std::fs::remove_dir_all(&runner);
        let _ = std::fs::remove_dir_all(&root);
        return;
    };
    let source = runner.join("hook_helper.rs");
    std::fs::write(
        &source,
        r#"fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Ok(log) = std::env::var("POO_HOOK_TEST_LOG") {
        let _ = std::fs::write(log, args.join(" "));
    }
}
"#,
    )
    .unwrap();
    let helper = root.join("poo-hook.exe");
    let compiled = Command::new(&rustc)
        .args(["--edition=2021", "-O"])
        .arg(&source)
        .arg("-o")
        .arg(&helper)
        .output()
        .expect("run rustc");
    assert!(compiled.status.success(), "rustc failed: {}", String::from_utf8_lossy(&compiled.stderr));
    let command = poo::hooks::command_for(&helper.to_string_lossy(), "claude");
    assert!(!command.contains(" hook agent-done"), "the marker is encoded: {command}");
    assert!(!command.contains("PWNED"), "{command}");
    assert!(!command.contains("%USERNAME%"), "{command}");
    assert!(!command.contains('`'), "{command}");
    assert!(!command.contains('&'), "{command}");
    assert_eq!(
        poo::hooks::encoded_command_script(&command).unwrap(),
        format!(
            "& '{}' hook agent-done --agent claude",
            helper.to_string_lossy().replace('\'', "''")
        )
    );

    let check = |shell: &str| {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        assert_eq!(text.trim(), "hook agent-done --agent claude", "{shell}: {command}");
        let _ = std::fs::remove_file(&log);
    };

    let cmd_file = runner.join("run.cmd");
    std::fs::write(&cmd_file, format!("{}\r\n", command)).unwrap();
    let mut c = Command::new(poo::util::cmd_exe());
    c.raw_arg(format!("/d /c {}", poo::util::windows_cmd_arg(&cmd_file.to_string_lossy()).unwrap()));
    c.env("POO_HOOK_TEST_LOG", &log);
    let out = c.output().expect("cmd");
    assert!(out.status.success(), "cmd failed: {} {command}", String::from_utf8_lossy(&out.stderr));
    check("cmd");

    let ps_file = runner.join("run.ps1");
    std::fs::write(&ps_file, format!("{}\r\n", command)).unwrap();
    let out = Command::new(poo::util::powershell_exe())
        .args(["-NoProfile", "-File"])
        .arg(&ps_file)
        .env("POO_HOOK_TEST_LOG", &log)
        .output()
        .expect("powershell");
    assert!(out.status.success(), "powershell failed: {} {command}", String::from_utf8_lossy(&out.stderr));
    check("powershell");

    if let Some(bash) = poo::util::which("bash") {
        let out = Command::new(bash).args(["-c", &command]).env("POO_HOOK_TEST_LOG", &log).output().expect("bash");
        assert!(out.status.success(), "bash failed: {} {command}", String::from_utf8_lossy(&out.stderr));
        check("bash");
    }
    let _ = std::fs::remove_dir_all(&runner);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn hooks_uninstall_removes_legacy_and_encoded_commands() {
    let sb = Sandbox::new("hooks-legacy");
    let settings = sb.home().join(".claude").join("settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(
        &settings,
        serde_json::to_string_pretty(&serde_json::json!({
            "hooks": {
                "SessionEnd": [
                    {"hooks": [
                        {"type": "command", "command": "\"/opt/poo\" hook agent-done --agent claude", "timeout": 10},
                        {"type": "command", "command": "echo keep", "timeout": 10}
                    ]}
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let status = sb.json(&["hooks", "status", "--json"], &[]);
    let claude = status["targets"].as_array().unwrap().iter().find(|t| t["id"] == "claude").unwrap();
    assert_eq!(claude["installed"], true, "legacy command counts as installed");
    let o = sb.run(&["hooks", "uninstall", "claude", "--json"], &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    let kept: Vec<&str> = v["hooks"]["SessionEnd"][0]["hooks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["command"].as_str().unwrap())
        .collect();
    assert_eq!(kept, vec!["echo keep"]);
    let status = sb.json(&["hooks", "status", "--json"], &[]);
    let claude = status["targets"].as_array().unwrap().iter().find(|t| t["id"] == "claude").unwrap();
    assert_eq!(claude["installed"], false);
}

#[test]
fn ask_launcher_scripts_quote_paths_with_spaces() {
    let launcher = poo::catalog::Launcher {
        id: "claude-code".into(),
        name: "Claude Code".into(),
        kind: "terminal".into(),
        command: vec!["claude".into(), "{prompt}".into()],
        url: None,
        detect: vec!["claude".into()],
        detect_app: vec![],
        order: 10,
        source: "core".into(),
    };
    let prompt = "review this\nit's \"quoted\" & 100%";
    let script = poo::ask::windows_launcher_script(
        &launcher,
        Path::new(r"C:\Program Files\Agent\claude.exe"),
        r"C:\Users\me\My Projects",
        prompt,
    )
    .unwrap();
    let poo::ask::WindowsLauncherScript::PowerShell(text) = script else { panic!("expected PowerShell") };
    assert!(text.contains(r"$pooCwd = 'C:\Users\me\My Projects'"));
    assert!(text.contains("$pooPrompt = 'review this\nit''s \"quoted\" & 100%'"));
    assert!(text.contains(r"& 'C:\Program Files\Agent\claude.exe' $pooPrompt"), "{text}");
    assert_eq!(poo::ask::powershell_quote("it's"), "'it''s'");

    let shim = Path::new(r"C:\Users\me\AppData\Roaming\npm\gemini.cmd");
    let script = poo::ask::windows_launcher_script(&launcher, shim, r"C:\Users\me\My Projects", "two\nlines & 100%").unwrap();
    let poo::ask::WindowsLauncherScript::Batch(text) = script else { panic!("expected batch") };
    assert!(text.contains("cd /d \"C:\\Users\\me\\My Projects\""));
    assert!(text.contains(r#""C:\Users\me\AppData\Roaming\npm\gemini.cmd" "two lines & 100%%""#), "{text}");
}

#[test]
fn doctor_and_config_defaults_are_windows_aware() {
    let sb = Sandbox::new("doctor");
    let v = sb.json(&["doctor", "--json"], &[]);
    let tools = v["tools"].as_object().unwrap();
    for t in ["git", "docker", "claude", "codex", "agy", "wt", "pwsh", "winget", "scoop"] {
        assert!(tools.contains_key(t), "doctor tools missing {t}: {tools:?}");
    }
    assert!(!tools.contains_key("xcrun") && !tools.contains_key("brew"), "{tools:?}");
    assert_eq!(Path::new(v["config"].as_str().unwrap()), sb.poo_home().join("config").join("config.toml").as_path());
    assert_eq!(Path::new(v["state"].as_str().unwrap()), sb.poo_home().join("state").as_path());
    let targets = v["integrations"].as_array().unwrap();
    let windsurf = targets.iter().find(|t| t["id"] == "windsurf").unwrap();
    assert_eq!(windsurf["mcp_config"], r"~/.codeium\windsurf\mcp_config.json");
    let cfg = sb.json(&["config", "show", "--json"], &[]);
    assert_eq!(cfg["agents"]["terminal_app"], "Windows Terminal");

    let help = sb.run(&["--help"], &[]);
    let h = String::from_utf8_lossy(&help.stdout);
    assert!(h.contains("Task Scheduler"), "{h}");
    assert!(!h.contains("launchd"), "{h}");
    let sh = sb.run(&["schedule", "--help"], &[]);
    let s = String::from_utf8_lossy(&sh.stdout);
    assert!(s.contains("Task Scheduler"), "{s}");
    assert!(!s.contains("launchd"), "{s}");
    let sh = sb.run(&["schedule", "install", "--help"], &[]);
    assert!(String::from_utf8_lossy(&sh.stdout).contains("Task Scheduler"), "{}", String::from_utf8_lossy(&sh.stdout));
}
