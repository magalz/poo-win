#![cfg(windows)]

use poo::catalog::{self, is_platform, os_matches};
use poo::model::RuleKind;
use poo::config::Config;
use poo::model::Cost;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn env_lock() -> MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct TestEnv {
    base: PathBuf,
    previous: Vec<(&'static str, Option<OsString>)>,
}

impl TestEnv {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!("poo-windows-rules-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("config/mods")).unwrap();
        std::fs::create_dir_all(base.join("state")).unwrap();
        let vars = ["POO_HOME", "POO_CONFIG_DIR", "POO_STATE_DIR", "POO_CORE_DIR", "POO_CANCEL_FILE", "POO_CLEAN_ONLY_UNDER"];
        let previous = vars.iter().map(|name| (*name, std::env::var_os(name))).collect();
        std::env::set_var("POO_HOME", &base);
        std::env::set_var("POO_CONFIG_DIR", base.join("config"));
        std::env::set_var("POO_STATE_DIR", base.join("state"));
        std::env::remove_var("POO_CORE_DIR");
        std::env::remove_var("POO_CANCEL_FILE");
        std::env::remove_var("POO_CLEAN_ONLY_UNDER");
        Self { base, previous }
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        for (name, value) in &self.previous {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn load_clean() -> catalog::Catalog {
    let _lock = env_lock();
    let _env = TestEnv::new("clean");
    catalog::load(&Config::default())
}

#[test]
fn core_catalog_loads_cleanly_on_windows() {
    let cat = load_clean();
    assert!(cat.errors.is_empty(), "{:?}", cat.errors);
    assert!(cat.rules.len() > 150, "only {} rules", cat.rules.len());
    for id in ["quick", "stale", "deep", "emergency"] {
        assert!(cat.plan(id).is_some(), "missing plan {}", id);
    }
    for r in &cat.rules {
        assert!(cat.bucket(&r.bucket).is_some(), "{} -> {}", r.id, r.bucket);
        let os = r.spec.os.as_deref().unwrap_or(&[]);
        for value in os {
            assert!(is_platform(value), "{} has unknown os `{}`", r.id, value);
        }
        assert!(os_matches(Some(os), "windows"), "{} leaked onto Windows with os {:?}", r.id, os);
    }
    let windows_rules = cat.rules.iter().filter(|r| r.id.starts_with("windows.")).count();
    assert!(windows_rules >= 30, "only {} windows rules loaded", windows_rules);
}

#[test]
fn expected_windows_rules_are_present() {
    let cat = load_clean();
    for id in [
        "windows.npm-cache",
        "windows.npm-logs",
        "windows.pnpm-store",
        "windows.pnpm-cache",
        "windows.yarn-cache",
        "windows.pip-cache",
        "windows.uv-cache",
        "windows.poetry-cache",
        "windows.poetry-virtualenvs",
        "windows.nuget-http-cache",
        "windows.visual-studio-component-cache",
        "windows.jetbrains-caches",
        "windows.jetbrains-logs",
        "windows.android-system-images",
        "windows.android-sdk-temp",
        "windows.android-studio-logs",
        "windows.unity-package-cache",
        "windows.unity-asset-store",
        "windows.unity-logs",
        "windows.unreal-ddc",
        "windows.playwright-browsers",
        "windows.cypress-cache",
        "windows.electron-cache",
        "windows.node-gyp-cache",
        "windows.deno-cache",
        "windows.go-build-cache",
        "windows.dart-pub-cache",
        "windows.arduino-staging",
        "windows.scoop-cache",
        "windows.winget-downloads",
        "windows.chocolatey-temp",
        "windows.jupyter-runtime",
        "windows.chrome-cache",
        "windows.edge-cache",
        "windows.brave-cache",
        "windows.firefox-cache",
        "windows.crash-dumps",
        "windows.wer-reports",
    ] {
        assert!(cat.rule(id).is_some(), "missing windows rule {}", id);
    }
}

#[test]
fn windows_rules_are_path_or_provider_rules_and_need_no_generic_artifact_fixtures() {
    let cat = load_clean();
    let windows: Vec<_> = cat.rules.iter().filter(|r| r.id.starts_with("windows.")).collect();
    assert!(windows.len() >= 45, "expected all Windows rules, found {}", windows.len());
    for r in windows {
        assert_ne!(r.kind, RuleKind::Artifact, "{} is an artifact rule and may need matcher fixtures", r.id);
        assert!(
            !r.names.raw.iter().any(|n| poo::contrib::GENERIC_NAMES.contains(&n.as_str())),
            "{} has a generic name and needs fixtures",
            r.id
        );
    }
}

#[test]
fn macos_only_rules_do_not_load_on_windows() {
    let cat = load_clean();
    for id in [
        "xcode.derived-data",
        "xcode.custom-derived-data",
        "xcode.legacy-build",
        "xcode.device-support",
        "simulator.devices",
        "simulator.caches",
        "cocoapods.pods",
        "cocoapods.cache",
        "carthage.cache",
        "system.homebrew-cache",
        "system.homebrew-old",
        "system.homebrew-cask-installers",
        "system.time-machine-snapshots",
        "system.purgeable",
        "system.app-caches",
        "system.quicklook",
        "system.saved-state",
        "leftovers.caches",
        "leftovers.support-data",
        "leftovers.containers",
        "browser.chrome-cache",
        "browser.chrome-old-versions",
        "browser.safari-cache",
        "browser.firefox-cache",
        "macos.gpu-shader-caches",
        "macos.library-caches",
        "macos.library-logs",
        "app.spotify-cache",
        "app.slack-cache",
        "app.steam-partial-downloads",
        "aware.messages-attachments",
        "jetbrains.old-config-intellij",
        "iterm2.caches",
        "dbeaver.drivers",
        "unity.editors",
        "unreal.shared-ddc",
        "unreal.engines",
        "android.studio-logs",
        "php.local-server-logs",
        "r.user-libraries",
        "go.build-cache",
        "go.lint-cache",
        "typescript.cache",
        "turbo.global",
        "browsers.playwright",
        "browsers.cypress",
        "editor.vscode-caches",
        "editor.extensions",
        "nix.store",
        "junk.temp",
        "junk.trash",
        "junk.installers",
        "junk.macos-installers",
        "junk.user-logs",
        "junk.crash-reports",
    ] {
        assert!(cat.rule(id).is_none(), "mac-only rule {} loaded on Windows", id);
    }
}

#[test]
fn generic_portable_rules_still_load_on_windows() {
    let cat = load_clean();
    for id in [
        "rust.target",
        "node.modules",
        "node.next",
        "node.dist",
        "python.venv",
        "python.conda-env",
        "dotnet.bin-obj",
        "dotnet.ide-state",
        "dotnet.nuget",
        "rust.cargo-registry",
        "rust.cargo-git",
        "rust.toolchains",
        "git.worktrees",
        "git.ignored",
        "android.avd",
        "android.quickboot",
        "android.caches",
        "gradle.caches",
        "maven.repo",
        "go.mod-cache",
        "npm.cache",
        "pnpm.metadata-cache",
        "docker.engine",
        "docker.buildx-cache",
        "vm.disks",
        "junk.playwright-profiles",
        "rn.metro-cache",
        "cache.cachedir-tag",
        "hint.folder",
        "hint.declared",
    ] {
        assert!(cat.rule(id).is_some(), "portable rule {} missing on Windows", id);
    }
}

fn protected_path(p: &str) -> bool {
    let lower = p.to_ascii_lowercase();
    let blocked = [
        "appdata/roaming",
        "appdata/local/packages",
        "appdata/local/docker",
        "program files",
        "programdata",
        "onedrive",
        "system volume information",
        "$recycle.bin",
        "system32",
        "syswow64",
        "winsxs",
        "windowsapps",
        ".ssh",
        ".gnupg",
        ".aws",
        ".kube",
        ".docker",
        ".password-store",
    ];
    if blocked.iter().any(|b| lower.contains(b)) {
        return true;
    }
    // A component literally named `windows` is the system directory unless it is the
    // per-user Windows Error Reporting store under LocalAppData.
    let wer_ok = lower.starts_with("~/appdata/local/microsoft/windows/wer/");
    lower.split('/').any(|c| c == "windows") && !wer_ok
}

#[test]
fn windows_rule_paths_stay_in_user_locations_and_are_windows_scoped() {
    let cat = load_clean();
    let mut checked = 0;
    for r in cat.rules.iter().filter(|r| r.id.starts_with("windows.")) {
        checked += 1;
        assert_eq!(r.spec.os, Some(vec!["windows".to_string()]), "{} must be windows-scoped", r.id);
        assert!(!r.description.trim().is_empty(), "{} needs a description", r.id);
        if matches!(r.cost, Cost::Rebuild | Cost::Redownload) {
            assert!(r.rebuild.as_deref().is_some_and(|s| !s.trim().is_empty()), "{} needs rebuild guidance", r.id);
        }
        assert!(!r.paths.is_empty(), "{} has no paths", r.id);
        for p in &r.paths {
            assert!(!p.contains('\\'), "{} path {} must use forward slashes", r.id, p);
            assert!(
                p.starts_with("~/AppData/Local/") || p.starts_with("~/scoop/") || p.starts_with("$TMPDIR/"),
                "{} path {} is not a supported Windows user location",
                r.id,
                p
            );
            if protected_path(p) {
                assert!(r.report_only, "{} targets protected path {} and is not report-only", r.id, p);
            }
        }
        let file_level = ["~/AppData/Local/", "~/scoop/", "$TMPDIR/"];
        assert!(r.paths.iter().all(|p| file_level.iter().any(|pre| p.starts_with(pre))));
    }
    assert!(checked >= 30, "checked only {} windows rules", checked);
}
