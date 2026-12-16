#![cfg(windows)]

use poo::procs;
use std::path::Path;

#[test]
fn lists_real_processes_on_this_host() {
    // Another user's build tool or interpreter is a deliberate fail-closed "unknown list",
    // so only assert the contents when this host lets poo read every relevant process.
    let Some(list) = procs::try_list() else { return };
    let me = std::process::id() as i32;
    let own = list.iter().find(|p| p.pid == me).expect("current process is listed");
    let exe = std::env::current_exe().expect("test executable path");
    let base = exe.file_name().expect("test executable name").to_string_lossy().to_ascii_lowercase();
    let expected = base.strip_suffix(".exe").unwrap_or(&base);
    assert_eq!(own.name, expected);
    assert!(!own.cwd.as_os_str().is_empty(), "own cwd should be readable");
    assert!(own.works_in(Path::new(&own.cwd)));
    assert!(list.iter().all(|p| p.pid != 0 && p.pid != 4));
    assert!(!list.iter().any(|p| matches!(p.name.as_str(), "system" | "system idle process")));
    assert!(!procs::unreadable_known_build_tool_is_unknown("explorer.exe", false, false));
    assert!(procs::unreadable_known_build_tool_is_unknown("cargo.exe", false, true));
}
