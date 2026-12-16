use poo::catalog::{current_os, invalid_platform, is_platform, os_matches, rule_matches_platform};
use poo::config::Config;
use poo::model::{ModFile, RuleSpec};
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
        let base = std::env::temp_dir().join(format!("poo-rule-os-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("config/mods")).unwrap();
        std::fs::create_dir_all(base.join("state")).unwrap();
        let vars = ["POO_HOME", "POO_CONFIG_DIR", "POO_STATE_DIR", "POO_CORE_DIR"];
        let previous = vars.iter().map(|name| (*name, std::env::var_os(name))).collect();
        std::env::set_var("POO_HOME", &base);
        std::env::set_var("POO_CONFIG_DIR", base.join("config"));
        std::env::set_var("POO_STATE_DIR", base.join("state"));
        std::env::remove_var("POO_CORE_DIR");
        Self { base, previous }
    }

    fn mods_dir(&self) -> PathBuf {
        self.base.join("config/mods")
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

fn os(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| v.to_string()).collect()
}

fn path_rule(id: &str, os_list: Option<&[&str]>) -> String {
    let os_line = os_list
        .map(|values| format!("os = [{}]\n", values.iter().map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join(", ")))
        .unwrap_or_default();
    format!(
        r#"
[[rule]]
id = "{id}"
name = "Rule {id}"
bucket = "build"
kind = "path"
paths = ["~/poo-os-test/{id}"]
cost = "none"
{os_line}"#
    )
}

#[test]
fn given_windows_only_os_when_matching_then_matches_windows_and_not_macos_or_linux() {
    let list = os(&["windows"]);
    assert!(os_matches(Some(&list), "windows"));
    assert!(!os_matches(Some(&list), "macos"));
    assert!(!os_matches(Some(&list), "linux"));
    assert!(rule_matches_platform(Some(&list), None, "windows"));
    assert!(!rule_matches_platform(Some(&list), None, "macos"));
    assert!(!rule_matches_platform(Some(&list), None, "linux"));
}

#[test]
fn given_macos_only_os_when_matching_windows_then_does_not_match() {
    let list = os(&["macos"]);
    assert!(!os_matches(Some(&list), "windows"));
    assert!(!rule_matches_platform(Some(&list), None, "windows"));
    assert!(rule_matches_platform(Some(&list), None, "macos"));
}

#[test]
fn given_absent_os_when_matching_then_matches_every_platform() {
    for platform in ["macos", "linux", "windows"] {
        assert!(os_matches(None, platform));
        assert!(rule_matches_platform(None, None, platform));
    }
}

#[test]
fn given_empty_rule_os_when_matching_then_matches_every_platform() {
    let empty: Vec<String> = vec![];
    for platform in ["macos", "linux", "windows"] {
        assert!(os_matches(Some(&empty), platform));
        assert!(rule_matches_platform(Some(&empty), Some(&os(&["windows"])), platform));
    }
}

#[test]
fn given_empty_mod_level_os_when_matching_then_matches_every_platform() {
    let empty: Vec<String> = vec![];
    for platform in ["macos", "linux", "windows"] {
        assert!(rule_matches_platform(None, Some(&empty), platform));
        assert!(rule_matches_platform(Some(&empty), Some(&empty), platform));
    }
}

#[test]
fn given_multi_value_os_when_matching_then_matches_each_listed_platform_only() {
    let list = os(&["macos", "windows"]);
    for platform in ["macos", "windows"] {
        assert!(os_matches(Some(&list), platform));
        assert!(rule_matches_platform(Some(&list), None, platform));
    }
    assert!(!os_matches(Some(&list), "linux"));
    assert!(!rule_matches_platform(Some(&list), None, "linux"));
}

#[test]
fn given_rule_os_when_mod_os_differs_then_rule_overrides_mod() {
    let rule = os(&["macos"]);
    let mod_os = os(&["windows"]);
    assert!(rule_matches_platform(Some(&rule), Some(&mod_os), "macos"));
    assert!(!rule_matches_platform(Some(&rule), Some(&mod_os), "windows"));
    assert!(rule_matches_platform(None, Some(&mod_os), "windows"));
    assert!(!rule_matches_platform(None, Some(&mod_os), "macos"));
}

#[test]
fn given_unknown_os_value_when_validated_then_rejected() {
    assert_eq!(invalid_platform(Some(&os(&["macos", "beos"]))), Some("beos"));
    assert_eq!(invalid_platform(Some(&os(&["MACOS"]))), Some("MACOS"));
    assert_eq!(invalid_platform(Some(&os(&["windows"]))), None);
    assert!(!is_platform("darwin"));
    assert!(is_platform(current_os()));
}

#[test]
fn given_rule_toml_with_os_when_deserialized_then_os_is_kept() {
    let spec: RuleSpec = toml::from_str("id = \"x\"\nos = [\"windows\"]\n").unwrap();
    assert_eq!(spec.os, Some(os(&["windows"])));
}

#[test]
fn given_mod_toml_with_os_when_deserialized_then_os_is_kept() {
    let file: ModFile = toml::from_str("id = \"x\"\nos = [\"macos\"]\n").unwrap();
    assert_eq!(file.os, Some(os(&["macos"])));
}

#[test]
fn given_rule_toml_with_os_and_unknown_value_when_deserialized_and_validated_then_unknown_is_rejected() {
    let spec: RuleSpec = toml::from_str("id = \"x\"\nos = [\"macos\", \"beos\"]\n").unwrap();
    assert_eq!(spec.os, Some(os(&["macos", "beos"])));
    assert_eq!(invalid_platform(spec.os.as_deref()), Some("beos"));
}

#[test]
fn given_rule_toml_with_unknown_field_when_deserialized_then_rejected() {
    assert!(toml::from_str::<RuleSpec>("id = \"x\"\nplatform = \"windows\"\n").is_err());
    assert!(toml::from_str::<ModFile>("id = \"x\"\nplatform = \"windows\"\n").is_err());
}

#[test]
fn given_mods_with_os_when_catalog_loads_then_rules_are_filtered_counted_and_errors_identify_owner() {
    let current = current_os();
    let other = if current == "windows" { "macos" } else { "windows" };
    let _lock = env_lock();
    let env = TestEnv::new("filtered");
    let testos = format!(
        "id = \"testos\"\nos = [\"{other}\"]\n{}",
        path_rule("testos.inherited", None) + &path_rule("testos.overrides", Some(&[current]))
    );
    std::fs::write(env.mods_dir().join("testos.toml"), testos).unwrap();
    let bados = format!(
        "id = \"bados\"\nos = [\"not-a-platform\"]\n{}{}",
        path_rule("bados.mod-error", None),
        path_rule("bados.rule-error", Some(&["macos", "solaris"]))
    );
    std::fs::write(env.mods_dir().join("bados.toml"), bados).unwrap();

    let cat = poo::catalog::load(&Config::default());

    assert!(cat.rule("testos.inherited").is_none(), "mod-level os {other} must filter the inherited rule");
    assert!(cat.rule("testos.overrides").is_some(), "rule-level os {current} must override mod-level os");
    let info = cat.mods.iter().find(|m| m.id == "testos").unwrap();
    assert_eq!(info.rules, 1, "only the matching compiled rule is counted");

    let errors = cat.errors.join("\n");
    assert!(errors.contains("mod `bados`: unknown os `not-a-platform`"), "{}", errors);
    assert!(errors.contains("rule `bados.rule-error`: unknown os `solaris`"), "{}", errors);
}

#[test]
fn given_unscoped_rules_when_catalog_loads_then_core_and_mod_rules_still_compile() {
    let _lock = env_lock();
    let env = TestEnv::new("unscoped");
    std::fs::write(env.mods_dir().join("plain.toml"), format!("id = \"plain\"\n{}", path_rule("plain.unscoped", None))).unwrap();

    let cat = poo::catalog::load(&Config::default());

    assert!(cat.rule("rust.target").is_some(), "a core rule with no os must still compile");
    assert!(cat.rule("plain.unscoped").is_some(), "a mod rule with no os must still compile");
    let info = cat.mods.iter().find(|m| m.id == "plain").unwrap();
    assert_eq!(info.rules, 1);
}

#[test]
fn given_mod_file_and_rule_os_when_catalog_loads_then_rule_overrides_file_overrides_mod() {
    let current = current_os();
    let other = if current == "windows" { "macos" } else { "windows" };
    let _lock = env_lock();
    let env = TestEnv::new("precedence");
    let dir = env.mods_dir().join("prec");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mod.toml"),
        format!("id = \"prec\"\nos = [\"{current}\"]\n{}", path_rule("prec.manifest", None)),
    )
    .unwrap();
    std::fs::write(
        dir.join("inherits.toml"),
        path_rule("prec.inherits-mod", None),
    )
    .unwrap();
    std::fs::write(
        dir.join("rules.toml"),
        format!(
            "os = [\"{other}\"]\n{}{}",
            path_rule("prec.file-inherited", None),
            path_rule("prec.rule-over-file", Some(&[current]))
        ),
    )
    .unwrap();

    let cat = poo::catalog::load(&Config::default());

    assert!(cat.rule("prec.manifest").is_some(), "mod.toml-level os applies to its own rules");
    assert!(cat.rule("prec.inherits-mod").is_some(), "a file without os inherits mod.toml-level os");
    assert!(cat.rule("prec.file-inherited").is_none(), "file-level os overrides mod.toml-level os");
    assert!(cat.rule("prec.rule-over-file").is_some(), "rule-level os overrides file-level os");
    let info = cat.mods.iter().find(|m| m.id == "prec").unwrap();
    assert_eq!(info.rules, 3, "three compiled rules remain for prec");
}

#[test]
fn given_rule_scoped_to_other_os_when_config_override_sets_current_then_rule_compiles_and_is_counted() {
    let current = current_os();
    let other = if current == "windows" { "macos" } else { "windows" };
    let _lock = env_lock();
    let env = TestEnv::new("flip-on");
    std::fs::write(
        env.mods_dir().join("flip.toml"),
        format!("id = \"flipmod\"\n{}", path_rule("flipmod.rule", Some(&[other]))),
    )
    .unwrap();
    let mut cfg = Config::default();
    cfg.rule_overrides.insert("flipmod.rule".into(), RuleSpec { os: Some(os(&[current])), ..Default::default() });

    let cat = poo::catalog::load(&cfg);

    assert!(cat.rule("flipmod.rule").is_some(), "config override os {current} must make the rule compile");
    let info = cat.mods.iter().find(|m| m.id == "flipmod").unwrap();
    assert_eq!(info.rules, 1, "compiled flipped-on rule is counted for its mod");
}

#[test]
fn given_rule_scoped_to_current_os_when_config_override_sets_other_then_rule_is_filtered_and_not_counted() {
    let current = current_os();
    let other = if current == "windows" { "macos" } else { "windows" };
    let _lock = env_lock();
    let env = TestEnv::new("flip-off");
    std::fs::write(
        env.mods_dir().join("flip.toml"),
        format!("id = \"flipmod\"\n{}", path_rule("flipmod.rule", Some(&[current]))),
    )
    .unwrap();
    let mut cfg = Config::default();
    cfg.rule_overrides.insert("flipmod.rule".into(), RuleSpec { os: Some(os(&[other])), ..Default::default() });

    let cat = poo::catalog::load(&cfg);

    assert!(cat.rule("flipmod.rule").is_none(), "config override os {other} must filter the rule out");
    let info = cat.mods.iter().find(|m| m.id == "flipmod").unwrap();
    assert_eq!(info.rules, 0, "filtered rule is not counted for its mod");
}

#[test]
fn given_invalid_os_in_config_rule_override_when_catalog_loads_then_error_names_owner() {
    let _lock = env_lock();
    let _env = TestEnv::new("config-bad");
    let mut cfg = Config::default();
    cfg.rule_overrides.insert("rust.target".into(), RuleSpec { os: Some(os(&["solaris"])), ..Default::default() });

    let cat = poo::catalog::load(&cfg);

    let errors = cat.errors.join("\n");
    assert!(errors.contains("rule_overrides.rust.target: unknown os `solaris`"), "{}", errors);
}
