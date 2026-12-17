use crate::clean::{clean_only_under, snapshot_command_check, NEVER};
use crate::model::{ActionKind, Item, RiskLevel, RuleKind};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileAttributesW, GetVolumePathNameW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT,
    INVALID_FILE_ATTRIBUTES,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_RAMDISK: u32 = 6;

const SHELL_FOLDER_NAMES: &[&str] = &[
    "Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music", "Contacts", "Favorites", "Links",
    "Saved Games", "Searches",
];

const WINDOWS_PROTECTED_NAMES: &[&str] = &[
    ".ssh", ".gnupg", ".aws", ".kube", ".azure", ".docker", ".password-store", "Credentials",
    "Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music", "Contacts", "Favorites", "Links",
    "Saved Games", "Searches", "Dropbox", "Google Drive", "iCloudDrive", "iCloud Drive", "Creative Cloud Files",
    "System32", "SysWOW64", "WinSxS", "WindowsApps", "System Volume Information", "$Recycle.Bin",
    "$WinREAgent", "Windows.old", "Program Files", "Program Files (x86)", "ProgramData",
];

/// The Windows environment roots the floor consults.
#[derive(Debug, Clone)]
pub struct WinEnv {
    home: PathBuf,
    temp_roots: Vec<PathBuf>,
    system_root: PathBuf,
    program_roots: Vec<PathBuf>,
    program_data_roots: Vec<PathBuf>,
    local_app_roots: Vec<PathBuf>,
    roaming_roots: Vec<PathBuf>,
    shell_folders: Vec<PathBuf>,
    cloud_roots: Vec<PathBuf>,
    poo_dirs: Vec<PathBuf>,
}

fn env_var(get: &dyn Fn(&str) -> Option<OsString>, names: &[&str]) -> Option<PathBuf> {
    names
        .iter()
        .find_map(|name| get(name))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .map(|p| normalize_path(&p))
}

fn drive_root(p: &Path) -> Option<PathBuf> {
    let p = normalize_path(p);
    match p.components().next()? {
        Component::Prefix(pre) if matches!(pre.kind(), Prefix::Disk(_)) => {
            Some(PathBuf::from(format!("{}\\", pre.as_os_str().to_string_lossy())))
        }
        _ => None,
    }
}

impl WinEnv {
    /// Builds the floor environment from a supplied variable lookup.
    pub fn from_get(get: &dyn Fn(&str) -> Option<OsString>) -> Self {
        let home = normalize_path(&crate::platform::home_from(get));
        let system_root = env_var(get, &["SystemRoot", "WINDIR"])
            .or_else(|| env_var(get, &["SystemDrive"]).map(|d| normalize_path(&d.join("Windows"))))
            .or_else(|| {
                let root = drive_root(&home)?;
                Some(root.join("Windows"))
            })
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

        let mut local_app_roots = vec![home.join("AppData").join("Local")];
        if let Some(p) = env_var(get, &["LOCALAPPDATA"]) {
            local_app_roots.push(p);
        }
        let mut roaming_roots = vec![home.join("AppData").join("Roaming")];
        if let Some(p) = env_var(get, &["APPDATA"]) {
            roaming_roots.push(p);
        }

        let mut temp_roots: Vec<PathBuf> = vec![];
        if let Some(p) = env_var(get, &["TEMP", "TMP"]) {
            temp_roots.push(p);
        }
        for local in &local_app_roots {
            temp_roots.push(local.join("Temp"));
        }
        dedup_paths(&mut temp_roots);

        let sys_drive = drive_root(&system_root).or_else(|| drive_root(&home));
        let mut program_roots: Vec<PathBuf> = vec![];
        if let Some(p) = env_var(get, &["ProgramFiles"]) {
            program_roots.push(p);
        }
        if let Some(p) = env_var(get, &["ProgramFiles(x86)", "PROGRAMFILES(X86)"]) {
            program_roots.push(p);
        }
        if let Some(d) = &sys_drive {
            program_roots.push(d.join("Program Files"));
            program_roots.push(d.join("Program Files (x86)"));
        }
        dedup_paths(&mut program_roots);

        let mut program_data_roots: Vec<PathBuf> = vec![];
        if let Some(p) = env_var(get, &["ProgramData"]) {
            program_data_roots.push(p);
        }
        if let Some(d) = &sys_drive {
            program_data_roots.push(d.join("ProgramData"));
        }
        dedup_paths(&mut program_data_roots);

        let poo_home = env_var(get, &["POO_HOME"]);
        let mut poo_dirs: Vec<PathBuf> = vec![];
        if let Some(p) = &poo_home {
            poo_dirs.push(p.clone());
            poo_dirs.push(p.join("config"));
            poo_dirs.push(p.join("state"));
        }
        if let Some(p) = env_var(get, &["POO_CONFIG_DIR"]) {
            poo_dirs.push(p);
        } else if let Some(p) = env_var(get, &["POO_HOME"]) {
            poo_dirs.push(p.join("config"));
        }
        if let Some(p) = env_var(get, &["POO_STATE_DIR"]) {
            poo_dirs.push(p);
        } else if let Some(p) = env_var(get, &["POO_HOME"]) {
            poo_dirs.push(p.join("state"));
        }
        for root in &roaming_roots {
            poo_dirs.push(root.join("poo"));
        }
        for root in &local_app_roots {
            poo_dirs.push(root.join("poo"));
        }
        poo_dirs.push(home.join(".poo"));
        dedup_paths(&mut poo_dirs);

        let shell_folders = SHELL_FOLDER_NAMES.iter().map(|n| normalize_path(&home.join(n))).collect();
        let mut cloud_roots: Vec<PathBuf> = vec![];
        for key in ["OneDrive", "OneDriveCommercial", "OneDriveConsumer"] {
            if let Some(p) = env_var(get, &[key]) {
                cloud_roots.push(p);
            }
        }
        dedup_paths(&mut cloud_roots);

        WinEnv {
            home,
            temp_roots,
            system_root,
            program_roots,
            program_data_roots,
            local_app_roots,
            roaming_roots,
            shell_folders,
            cloud_roots,
            poo_dirs,
        }
    }

    /// Builds the floor environment from the current process.
    pub fn current() -> Self {
        let mut env = Self::from_get(&|k| std::env::var_os(k));
        let tmp = normalize_path(&std::env::temp_dir());
        if !env.temp_roots.iter().any(|t| same_path(t, &tmp)) {
            env.temp_roots.push(tmp);
        }
        env
    }
}

fn normalize_path(p: &Path) -> PathBuf {
    let raw = p.as_os_str().to_string_lossy().replace('/', "\\");
    let stripped = if raw.len() >= 4 && raw.is_char_boundary(4) && raw[..4].eq_ignore_ascii_case("\\\\?\\") {
        let rest = &raw[4..];
        if rest.len() >= 4 && rest.is_char_boundary(4) && rest[..4].eq_ignore_ascii_case("UNC\\") {
            format!("\\\\{}", &rest[4..])
        } else {
            rest.to_string()
        }
    } else {
        raw
    };
    PathBuf::from(stripped)
}

fn key_of(p: &Path) -> Vec<String> {
    normalize_path(p)
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

fn same_path(a: &Path, b: &Path) -> bool {
    key_of(a) == key_of(b)
}

fn within(a: &Path, root: &Path) -> bool {
    let a = key_of(a);
    let r = key_of(root);
    !r.is_empty() && a.len() >= r.len() && a[..r.len()] == r[..]
}

fn strict_within(a: &Path, root: &Path) -> bool {
    within(a, root) && !same_path(a, root)
}

fn depth_below(p: &Path, root: &Path) -> Option<usize> {
    let p = key_of(p);
    let r = key_of(root);
    if r.is_empty() || p.len() < r.len() || p[..r.len()] != r[..] {
        return None;
    }
    Some(p.len() - r.len())
}

fn dedup_paths(paths: &mut Vec<PathBuf>) {
    let mut out: Vec<PathBuf> = vec![];
    for p in paths.drain(..) {
        if !out.iter().any(|q| same_path(q, &p)) {
            out.push(p);
        }
    }
    *paths = out;
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn file_attributes(path: &Path) -> Option<u32> {
    let w = wide(normalize_path(path).as_os_str());
    let attrs = unsafe { GetFileAttributesW(w.as_ptr()) };
    (attrs != INVALID_FILE_ATTRIBUTES).then_some(attrs)
}

fn is_reparse_or_cloud(attrs: u32) -> bool {
    attrs
        & (FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_OFFLINE)
        != 0
}

/// The first ancestor of `p` that is a reparse point or cloud placeholder, without following it.
pub fn reparse_ancestor(p: &Path) -> Option<PathBuf> {
    let p = normalize_path(p);
    let mut ancestors: Vec<PathBuf> = p.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()).map(Path::to_path_buf).collect();
    ancestors.reverse();
    for a in ancestors {
        if let Some(attrs) = file_attributes(&a) {
            if is_reparse_or_cloud(attrs) {
                return Some(a);
            }
        }
    }
    None
}

fn is_protected_component(lower: &str) -> bool {
    NEVER.iter().any(|n| n.eq_ignore_ascii_case(lower))
        || WINDOWS_PROTECTED_NAMES.iter().any(|n| n.eq_ignore_ascii_case(lower))
        || lower.starts_with("onedrive")
        || lower == "ntuser.dat"
        || lower.starts_with("ntuser.dat.")
        || lower == "ntuser.ini"
        || lower == "usrclass.dat"
        || lower.starts_with("usrclass.dat.")
}

fn has_protected_component(p: &Path) -> bool {
    let p = normalize_path(p);
    let comps: Vec<Component> = p.components().collect();
    if matches!(comps.first(), Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_)))
        && matches!(comps.get(1), Some(Component::RootDir))
    {
        if let Some(Component::Normal(n)) = comps.get(2) {
            let l = n.to_string_lossy().to_lowercase();
            if matches!(l.as_str(), "windows" | "boot" | "recovery") {
                return true;
            }
        }
    }
    comps.iter().filter_map(|c| match c {
        Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
        _ => None,
    }).any(|l| is_protected_component(&l) || l.starts_with(".env"))
}

fn protected_reason(p: &Path, env: &WinEnv) -> Result<(), String> {
    let pk = key_of(p);
    if pk.len() == 2 {
        return Err("a volume root poo never deletes".into());
    }
    let hk = key_of(&env.home);
    if pk == hk || hk.starts_with(&pk) {
        return Err("that is your home folder or one of its parents".into());
    }
    for t in &env.temp_roots {
        let tk = key_of(t);
        if !tk.is_empty() && (pk == tk || tk.starts_with(&pk)) {
            return Err("that is your temp folder or one of its parents".into());
        }
    }
    for r in &env.poo_dirs {
        if within(p, r) || within(r, p) {
            return Err("inside poo's own config, state or home folder".into());
        }
    }
    let comps: Vec<String> = normalize_path(p)
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    for (i, raw) in comps.iter().enumerate() {
        let l = raw.to_lowercase();
        if is_protected_component(&l) {
            return Err(format!("path goes through protected `{}`", raw));
        }
        if l.starts_with(".env") {
            return Err("looks like an env file".into());
        }
        if l == "microsoft" && i + 1 < comps.len() {
            let next = comps[i + 1].to_lowercase();
            if next == "protect" || next == "credentials" {
                return Err("path goes through protected credentials".into());
            }
        }
        if l == "appdata" && i + 1 < comps.len() {
            let next = comps[i + 1].to_lowercase();
            if next == "roaming" {
                return Err("inside AppData\\Roaming, which poo never touches".into());
            }
            if next == "local" && i + 2 < comps.len() {
                let sub = comps[i + 2].to_lowercase();
                if sub == "packages" {
                    return Err("inside protected Windows packages".into());
                }
                if sub == "docker" {
                    return Err("inside protected Docker data".into());
                }
            }
        }
    }
    let normalized = normalize_path(p);
    let pcs: Vec<Component> = normalized.components().collect();
    if matches!(pcs.first(), Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_)))
        && matches!(pcs.get(1), Some(Component::RootDir))
    {
        if let Some(Component::Normal(n)) = pcs.get(2) {
            let l = n.to_string_lossy().to_lowercase();
            if matches!(l.as_str(), "windows" | "boot" | "recovery") {
                return Err("a protected Windows system folder".into());
            }
        }
    }
    if within(p, &env.system_root) || within(&env.system_root, p) {
        return Err("a protected Windows system folder".into());
    }
    for r in &env.program_roots {
        if within(p, r) || within(r, p) {
            return Err("a protected Program Files folder".into());
        }
    }
    for r in &env.program_data_roots {
        if within(p, r) || within(r, p) {
            return Err("a protected ProgramData folder".into());
        }
    }
    for root in &env.roaming_roots {
        if within(p, root) || within(root, p) {
            return Err("inside AppData\\Roaming, which poo never touches".into());
        }
    }
    for root in &env.local_app_roots {
        let rk = key_of(root);
        if pk == rk || rk.starts_with(&pk) {
            return Err("that is your AppData\\Local folder or one of its parents".into());
        }
        for sub in ["Packages", "Docker"] {
            let dir = normalize_path(&root.join(sub));
            if within(p, &dir) || within(&dir, p) {
                return Err(format!("inside protected {}\\", sub));
            }
        }
    }
    for folder in &env.shell_folders {
        if within(p, folder) {
            return Err("inside a protected Windows shell folder".into());
        }
    }
    for root in &env.cloud_roots {
        if within(p, root) || within(root, p) {
            return Err("inside a protected cloud sync folder".into());
        }
    }
    Ok(())
}

fn path_policy(p: &Path, env: &WinEnv, rule_system: bool, mode: RiskLevel, allowed_roots: &[PathBuf]) -> Result<Vec<String>, String> {
    let p = normalize_path(p);
    protected_reason(&p, env)?;
    let pk = key_of(&p);
    let inside_home = within(&p, &env.home);
    let inside_temp = env.temp_roots.iter().any(|t| strict_within(&p, t));
    if inside_home {
        if depth_below(&p, &env.home).map_or(true, |d| d < 2) {
            return Err("too close to your home folder".into());
        }
    }
    for r in allowed_roots {
        if let Some(d) = depth_below(&p, r) {
            if d < 2 {
                return Err("too close to a configured dev root".into());
            }
        }
    }
    let in_root = allowed_roots.iter().any(|r| within(&p, r));
    let mut warnings = vec![];
    if !(inside_home || inside_temp || rule_system || in_root) {
        if mode < RiskLevel::Danger {
            return Err("outside your home and temp folders (needs --dangerously-include-protected)".into());
        }
        if pk.len() < 4 {
            return Err("a system folder poo never deletes".into());
        }
        warnings.push(format!("outside your home folder: {}", p.display()));
    } else if !(inside_home || inside_temp || in_root) && pk.len() < 4 {
        return Err("a system folder poo never deletes".into());
    }
    Ok(warnings)
}

fn validate_path(item: &Item) -> Result<PathBuf, String> {
    let raw = PathBuf::from(&item.path);
    if raw.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("path contains `..`".into());
    }
    if !raw.is_absolute() {
        return Err("path is not absolute".into());
    }
    let p = normalize_path(&raw);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("path is not absolute".into());
    }
    let Some(Component::Prefix(pre)) = p.components().next() else {
        return Err("path is not absolute".into());
    };
    match pre.kind() {
        Prefix::Disk(_) => {}
        Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _) => {
            let s = p.to_string_lossy().to_lowercase();
            if s.starts_with(r"\\wsl$\") || s.starts_with(r"\\wsl.localhost\") {
                return Err("WSL data is protected; poo never touches \\\\wsl$".into());
            }
            return Err("network paths are refused; poo only cleans local volumes".into());
        }
        _ => return Err("device paths are refused".into()),
    }
    Ok(p)
}

/// The Windows floor for one item under the supplied environment.
pub fn floor_check_env(
    item: &Item,
    rule_kind: Option<RuleKind>,
    rule_system: bool,
    mode: RiskLevel,
    allowed_roots: &[PathBuf],
    env: &WinEnv,
) -> Result<Vec<String>, String> {
    let mut warnings = vec![];
    let only_under = clean_only_under().transpose()?;
    if only_under.is_some() && item.path.contains("://") {
        return Err("POO_CLEAN_ONLY_UNDER is set: virtual items are refused".into());
    }
    if item.action.kind == ActionKind::Command {
        snapshot_command_check(item)?;
    }
    if item.path.contains("://") {
        return match item.action.kind {
            ActionKind::Command => Ok(warnings),
            _ => Err("virtual items can only be cleaned by a command".into()),
        };
    }
    let p = validate_path(item)?;
    if let Some(root) = &only_under {
        let comparable = std::fs::canonicalize(&p)
            .map(|c| normalize_path(&c))
            .unwrap_or_else(|_| p.clone());
        if !strict_within(&comparable, root) {
            return Err(format!("outside POO_CLEAN_ONLY_UNDER ({})", root.display()));
        }
    }
    warnings.extend(path_policy(&p, env, rule_system, mode, allowed_roots)?);
    if let Some(link) = reparse_ancestor(&p) {
        return Err(format!("a folder above it is a symlink, junction or reparse point ({})", link.display()));
    }
    let attrs = file_attributes(&p).ok_or_else(|| "no longer exists".to_string())?;
    if is_reparse_or_cloud(attrs) {
        return Err("is a symlink, junction, cloud placeholder or reparse point".into());
    }
    let md = std::fs::symlink_metadata(&p).map_err(|_| "no longer exists".to_string())?;
    if md.file_type().is_symlink() {
        return Err("is a symlink".into());
    }
    if crate::hints::declared(&item.rule, &item.meta) {
        if !crate::hints::enabled() {
            return Err("only a hint says it is build output, and hints are off (hints.enabled)".into());
        }
        if let Err(e) = crate::hints::deletable(&p) {
            return Err(format!("a hint calls it build output, but it {}; poo never deletes it because of a hint", e));
        }
    }
    if rule_kind == Some(RuleKind::Artifact) && md.is_dir() && std::fs::symlink_metadata(p.join(".git")).is_ok() {
        if mode < RiskLevel::Danger {
            return Err("contains a .git entry (needs --dangerously-include-protected)".into());
        }
        warnings.push("contains a .git entry".into());
    }
    if item.action.kind == ActionKind::WorktreeRemove && !std::fs::symlink_metadata(p.join(".git")).is_ok_and(|m| m.is_file()) {
        return Err("is not a linked git worktree".into());
    }
    Ok(warnings)
}

/// Validates `POO_CLEAN_ONLY_UNDER` on Windows: canonicalized, normalized and an existing directory.
pub fn clean_only_under_value(v: &OsStr) -> Result<PathBuf, String> {
    let raw = PathBuf::from(v);
    let canon = std::fs::canonicalize(&raw)
        .map_err(|_| format!("POO_CLEAN_ONLY_UNDER `{}` does not exist; refusing everything", raw.display()))?;
    if !canon.is_dir() {
        return Err(format!("POO_CLEAN_ONLY_UNDER `{}` is not a directory; refusing everything", raw.display()));
    }
    Ok(normalize_path(&canon))
}

fn volume_root(path: &Path) -> Option<PathBuf> {
    let normalized = normalize_path(path);
    let w = wide(normalized.as_os_str());
    let mut buf = vec![0u16; 1024];
    let ok = unsafe { GetVolumePathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]);
    Some(normalize_path(Path::new(&s)))
}

fn local_volume(vol_root: &Path) -> bool {
    let normalized = normalize_path(vol_root);
    if matches!(
        normalized.components().next(),
        Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _))
    ) {
        return false;
    }
    let w = wide(normalized.as_os_str());
    matches!(unsafe { GetDriveTypeW(w.as_ptr()) }, DRIVE_REMOVABLE | DRIVE_FIXED | DRIVE_RAMDISK)
}

/// Accepts configured roots with the boot volume and volume queries supplied by the caller.
pub fn configured_roots_with(
    roots: &[String],
    home: &Path,
    temp_roots: &[PathBuf],
    boot_volume: &Path,
    volume_root: &dyn Fn(&Path) -> Option<PathBuf>,
    local_volume: &dyn Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let home_key = key_of(home);
    let temp_keys: Vec<Vec<String>> = temp_roots.iter().map(|t| key_of(t)).collect();
    let boot_key = key_of(boot_volume);
    roots
        .iter()
        .filter_map(|raw| {
            let expanded = crate::util::expand(raw);
            if expanded.components().any(|c| matches!(c, Component::ParentDir)) || !expanded.is_absolute() {
                return None;
            }
            let root = normalize_path(&expanded);
            if !root.is_absolute() {
                return None;
            }
            if !matches!(root.components().next(), Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_))) {
                return None;
            }
            let attrs = file_attributes(&root)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 || is_reparse_or_cloud(attrs) || reparse_ancestor(&root).is_some() {
                return None;
            }
            let rk = key_of(&root);
            if rk.len() <= 2 || has_protected_component(&root) {
                return None;
            }
            if rk.starts_with(&home_key) || home_key.starts_with(&rk) {
                return None;
            }
            if temp_keys.iter().any(|tk| !tk.is_empty() && (rk.starts_with(tk) || tk.starts_with(&rk))) {
                return None;
            }
            let vol = normalize_path(&volume_root(&root)?);
            let vk = key_of(&vol);
            if vk == rk || vk == boot_key || !local_volume(&vol) {
                return None;
            }
            Some(root)
        })
        .collect()
}

/// Windows configured roots: existing directories on local volumes other than the boot volume.
pub fn safe_configured_roots(roots: &[String]) -> Vec<PathBuf> {
    let env = WinEnv::current();
    let Some(boot) = volume_root(&env.system_root) else {
        return vec![];
    };
    configured_roots_with(
        roots,
        &env.home,
        &env.temp_roots,
        &boot,
        &volume_root,
        &local_volume,
    )
}
