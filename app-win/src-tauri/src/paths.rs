//! Directory resolution that mirrors the CLI (`src/config.rs` and `src/platform`) so the app
//! reads the same cached report the CLI writes, without ever creating or modifying it.

use std::ffi::OsString;
use std::path::PathBuf;

/// `%LOCALAPPDATA%\poo\state` on Windows, `~/.local/state/poo` elsewhere; `POO_STATE_DIR`
/// and `POO_HOME` win everywhere.
pub fn state_dir_from(get: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(p) = get("POO_STATE_DIR") {
        return PathBuf::from(p);
    }
    if let Some(p) = get("POO_HOME") {
        return PathBuf::from(p).join("state");
    }
    #[cfg(windows)]
    {
        if let Some(p) = get("LOCALAPPDATA") {
            return PathBuf::from(p).join("poo").join("state");
        }
        home_dir_from(get).join("AppData").join("Local").join("poo").join("state")
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = get("XDG_STATE_HOME") {
            return PathBuf::from(p).join("poo");
        }
        home_dir_from(get).join(".local").join("state").join("poo")
    }
}

/// `%APPDATA%\poo` on Windows, `~/.config/poo` elsewhere; `POO_CONFIG_DIR` and
/// `POO_HOME` win everywhere.
pub fn config_dir_from(get: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(p) = get("POO_CONFIG_DIR") {
        return PathBuf::from(p);
    }
    if let Some(p) = get("POO_HOME") {
        return PathBuf::from(p).join("config");
    }
    #[cfg(windows)]
    {
        if let Some(p) = get("APPDATA") {
            return PathBuf::from(p).join("poo");
        }
        home_dir_from(get).join("AppData").join("Roaming").join("poo")
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = get("XDG_CONFIG_HOME") {
            return PathBuf::from(p).join("poo");
        }
        home_dir_from(get).join(".config").join("poo")
    }
}

/// The user's home directory, matching `platform::home_from` on Windows.
pub fn home_dir_from(get: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(p) = get("USERPROFILE").filter(|p| !p.is_empty()) {
            return PathBuf::from(p);
        }
        if let (Some(drive), Some(path)) = (get("HOMEDRIVE"), get("HOMEPATH")) {
            let mut s = drive;
            s.push(path);
            if !s.is_empty() {
                return PathBuf::from(s);
            }
        }
        if let Some(p) = get("HOME").filter(|p| !p.is_empty()) {
            return PathBuf::from(p);
        }
        std::env::temp_dir()
    }
    #[cfg(not(windows))]
    {
        get("HOME").filter(|p| !p.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
    }
}

/// The cached report the CLI writes: `<state dir>/report.json`.
pub fn report_path_from(get: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    state_dir_from(get).join("report.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let owned: Vec<(String, String)> =
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k: &str| owned.iter().find(|(key, _)| key == k).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn explicit_state_dir_wins() {
        let e = env(&[("POO_STATE_DIR", "/explicit/state"), ("POO_HOME", "/poo-home")]);
        assert_eq!(state_dir_from(&e), PathBuf::from("/explicit/state"));
        assert_eq!(report_path_from(&e), PathBuf::from("/explicit/state/report.json"));
    }

    #[test]
    fn poo_home_uses_state_subdirectory() {
        let e = env(&[("POO_HOME", "/poo-home")]);
        assert_eq!(state_dir_from(&e), PathBuf::from("/poo-home/state"));
        assert_eq!(report_path_from(&e), PathBuf::from("/poo-home/state/report.json"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_local_app_data_is_the_default() {
        let e = env(&[
            ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"),
            ("APPDATA", r"C:\Users\me\AppData\Roaming"),
            ("USERPROFILE", r"C:\Users\me"),
        ]);
        assert_eq!(state_dir_from(&e), PathBuf::from(r"C:\Users\me\AppData\Local\poo\state"));
        assert_eq!(
            report_path_from(&e),
            PathBuf::from(r"C:\Users\me\AppData\Local\poo\state\report.json")
        );
        assert_eq!(config_dir_from(&e), PathBuf::from(r"C:\Users\me\AppData\Roaming\poo"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_falls_back_to_profile_when_local_app_data_is_missing() {
        let e = env(&[("USERPROFILE", r"C:\Users\me")]);
        assert_eq!(state_dir_from(&e), PathBuf::from(r"C:\Users\me\AppData\Local\poo\state"));
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_xdg_is_the_default() {
        let e = env(&[("HOME", "/home/me"), ("XDG_STATE_HOME", "/xdg/state")]);
        assert_eq!(state_dir_from(&e), PathBuf::from("/xdg/state/poo"));
        let e = env(&[("HOME", "/home/me")]);
        assert_eq!(state_dir_from(&e), PathBuf::from("/home/me/.local/state/poo"));
    }
}
