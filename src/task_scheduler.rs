//! Windows Task Scheduler backend and notification helper for `poo schedule`.

use anyhow::{anyhow, Result};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{BSTR, Error, GUID, HRESULT, Interface, PCWSTR};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, RPC_E_CHANGED_MODE, VARIANT_FALSE, VARIANT_TRUE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskDefinition, ITaskFolder, ITaskService, ITimeTrigger, TASK_ACTION_EXEC,
    TASK_CREATE_OR_UPDATE, TASK_INSTANCES_IGNORE_NEW, TASK_LOGON_INTERACTIVE_TOKEN, TASK_RUNLEVEL_LUA,
    TASK_STATE_DISABLED, TASK_TRIGGER_TIME,
};
use windows::Win32::System::Variant::VARIANT;

pub const INTERVAL: &str = "PT15M";
pub const EXECUTION_TIME_LIMIT: &str = "PT1H";
pub const TICK_ARGUMENTS: &str = "schedule tick";

const SCHEDULE_SERVICE_CLSID: GUID = GUID::from_u128(0x0f87369f_a4e5_4cfc_bd3e_73e6154572dd);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskInfo {
    pub path: String,
    pub arguments: String,
    pub description: String,
    pub enabled: bool,
    pub disabled: bool,
}

pub struct TaskSpec<'a> {
    pub folder: &'a str,
    pub name: &'a str,
    pub exe: &'a Path,
    pub arguments: &'a str,
    pub working_dir: &'a Path,
    pub description: &'a str,
}

pub fn canonical_folder(folder: &str) -> String {
    let trimmed = folder.trim().trim_matches('\\');
    if trimmed.is_empty() {
        "\\".into()
    } else {
        format!("\\{}", trimmed)
    }
}

pub fn task_path(folder: &str, name: &str) -> String {
    let canonical = canonical_folder(folder);
    if canonical == "\\" {
        format!("\\{}", name)
    } else {
        format!("{}\\{}", canonical, name)
    }
}

pub fn format_start_boundary(year: u16, month: u16, day: u16, hour: u16, minute: u16, second: u16) -> String {
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", year, month, day, hour, minute, second)
}

pub fn interval_iso(secs: i64) -> Result<String> {
    if secs <= 0 || secs % 60 != 0 {
        anyhow::bail!("invalid Task Scheduler interval: {} seconds", secs);
    }
    Ok(format!("PT{}M", secs / 60))
}

struct Com(bool);

impl Com {
    fn init() -> Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self(false))
        } else {
            Err(anyhow!("Task Scheduler: COM initialization failed ({})", hr_text(hr)))
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn hr_text(hr: HRESULT) -> String {
    format!("0x{:08X}: {}", hr.0 as u32, hr.message())
}

fn ts_err(action: &str, e: Error) -> anyhow::Error {
    anyhow!("Task Scheduler: {}: {}", action, hr_text(e.code()))
}

fn is_not_found(e: &Error) -> bool {
    e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) || e.code() == HRESULT::from_win32(ERROR_PATH_NOT_FOUND.0)
}

fn connect_service() -> Result<ITaskService> {
    let service: ITaskService = unsafe {
        CoCreateInstance(&SCHEDULE_SERVICE_CLSID, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER)
    }
    .map_err(|e| ts_err("cannot start the Task Scheduler service", e))?;
    let empty = VARIANT::default();
    unsafe { service.Connect(&empty, &empty, &empty, &empty) }
        .map_err(|e| ts_err("cannot connect to the local Task Scheduler service", e))?;
    Ok(service)
}

fn open_folder(service: &ITaskService, folder: &str) -> Result<Option<ITaskFolder>> {
    let canonical = canonical_folder(folder);
    match unsafe { service.GetFolder(&BSTR::from(canonical.as_str())) } {
        Ok(f) => Ok(Some(f)),
        Err(e) if is_not_found(&e) => Ok(None),
        Err(e) => Err(ts_err(&format!("cannot open folder {}", canonical), e)),
    }
}

fn ensure_folder(service: &ITaskService, folder: &str) -> Result<ITaskFolder> {
    if let Some(f) = open_folder(service, folder)? {
        return Ok(f);
    }
    let canonical = canonical_folder(folder);
    let root = unsafe { service.GetFolder(&BSTR::from("\\")) }.map_err(|e| ts_err("cannot open the root folder", e))?;
    unsafe { root.CreateFolder(&BSTR::from(canonical.as_str()), &VARIANT::default()) }
        .map_err(|e| ts_err(&format!("cannot create folder {}", canonical), e))
}

fn read_action(def: &ITaskDefinition) -> (String, String) {
    let Ok(actions) = (unsafe { def.Actions() }) else {
        return (String::new(), String::new());
    };
    let Ok(action) = (unsafe { actions.get_Item(1) }) else {
        return (String::new(), String::new());
    };
    let Ok(exec) = action.cast::<IExecAction>() else {
        return (String::new(), String::new());
    };
    let mut path = BSTR::new();
    let path = if unsafe { exec.Path(&mut path) }.is_ok() { path.to_string() } else { String::new() };
    let mut arguments = BSTR::new();
    let arguments =
        if unsafe { exec.Arguments(&mut arguments) }.is_ok() { arguments.to_string() } else { String::new() };
    (path, arguments)
}

fn read_description(def: &ITaskDefinition) -> Result<String> {
    let info = unsafe { def.RegistrationInfo() }.map_err(|e| ts_err("cannot read task registration info", e))?;
    let mut description = BSTR::new();
    let _ = unsafe { info.Description(&mut description) };
    Ok(description.to_string())
}

pub fn query_task(folder: &str, name: &str) -> Result<Option<TaskInfo>> {
    let _com = Com::init()?;
    let service = connect_service()?;
    let Some(f) = open_folder(&service, folder)? else {
        return Ok(None);
    };
    let task: IRegisteredTask = match unsafe { f.GetTask(&BSTR::from(name)) } {
        Ok(t) => t,
        Err(e) if is_not_found(&e) => return Ok(None),
        Err(e) => return Err(ts_err(&format!("cannot read task {}", task_path(folder, name)), e)),
    };
    let enabled = unsafe { task.Enabled() }.map_err(|e| ts_err("cannot read task enabled state", e))?.0 != 0;
    let state = unsafe { task.State() }.map_err(|e| ts_err("cannot read task state", e))?;
    let def = unsafe { task.Definition() }.map_err(|e| ts_err("cannot read task definition", e))?;
    let (path, arguments) = read_action(&def);
    let description = read_description(&def)?;
    Ok(Some(TaskInfo { path, arguments, description, enabled, disabled: state == TASK_STATE_DISABLED }))
}

pub fn task_exists(folder: &str, name: &str) -> Result<bool> {
    Ok(query_task(folder, name)?.is_some())
}

pub fn task_loaded(folder: &str, name: &str) -> Result<bool> {
    Ok(query_task(folder, name)?.is_some_and(|t| t.enabled && !t.disabled))
}

fn local_now_boundary() -> String {
    let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
    format_start_boundary(st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond)
}

pub fn install_task(spec: &TaskSpec<'_>) -> Result<()> {
    let _com = Com::init()?;
    let service = connect_service()?;
    let folder = ensure_folder(&service, spec.folder)?;
    let full_path = task_path(spec.folder, spec.name);
    let exe = spec.exe.to_string_lossy();
    let wd = spec.working_dir.to_string_lossy();
    let start = local_now_boundary();
    let interval = interval_iso(crate::schedule::TICK_SECS)?;
    let def = unsafe { service.NewTask(0) }.map_err(|e| ts_err("cannot create a task definition", e))?;

    let registration = unsafe { def.RegistrationInfo() }.map_err(|e| ts_err("cannot read registration info", e))?;
    unsafe {
        registration.SetDescription(&BSTR::from(spec.description))
            .map_err(|e| ts_err("cannot set task description", e))?;
        registration.SetAuthor(&BSTR::from("poo")).map_err(|e| ts_err("cannot set task author", e))?;
    }

    let settings = unsafe { def.Settings() }.map_err(|e| ts_err("cannot read task settings", e))?;
    unsafe {
        settings.SetEnabled(VARIANT_TRUE).map_err(|e| ts_err("cannot enable task", e))?;
        settings.SetHidden(VARIANT_TRUE).map_err(|e| ts_err("cannot hide task", e))?;
        settings.SetRunOnlyIfIdle(VARIANT_FALSE).map_err(|e| ts_err("cannot set RunOnlyIfIdle", e))?;
        settings
            .SetDisallowStartIfOnBatteries(VARIANT_FALSE)
            .map_err(|e| ts_err("cannot set DisallowStartIfOnBatteries", e))?;
        settings
            .SetStopIfGoingOnBatteries(VARIANT_FALSE)
            .map_err(|e| ts_err("cannot set StopIfGoingOnBatteries", e))?;
        settings
            .SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW)
            .map_err(|e| ts_err("cannot set MultipleInstances", e))?;
        settings
            .SetExecutionTimeLimit(&BSTR::from(EXECUTION_TIME_LIMIT))
            .map_err(|e| ts_err("cannot set ExecutionTimeLimit", e))?;
        settings
            .SetStartWhenAvailable(VARIANT_TRUE)
            .map_err(|e| ts_err("cannot set StartWhenAvailable", e))?;
    }

    let principal = unsafe { def.Principal() }.map_err(|e| ts_err("cannot read task principal", e))?;
    unsafe {
        principal
            .SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)
            .map_err(|e| ts_err("cannot set LogonType", e))?;
        principal.SetRunLevel(TASK_RUNLEVEL_LUA).map_err(|e| ts_err("cannot set RunLevel", e))?;
    }

    let triggers = unsafe { def.Triggers() }.map_err(|e| ts_err("cannot read task triggers", e))?;
    let trigger = unsafe { triggers.Create(TASK_TRIGGER_TIME) }.map_err(|e| ts_err("cannot create time trigger", e))?;
    let time_trigger: ITimeTrigger =
        trigger.cast().map_err(|e| ts_err("time trigger does not support ITimeTrigger", e))?;
    let repetition = unsafe { time_trigger.Repetition() }.map_err(|e| ts_err("cannot read trigger repetition", e))?;
    unsafe {
        time_trigger
            .SetStartBoundary(&BSTR::from(start.as_str()))
            .map_err(|e| ts_err("cannot set trigger StartBoundary", e))?;
        time_trigger
            .SetEndBoundary(&BSTR::from(""))
            .map_err(|e| ts_err("cannot set trigger EndBoundary", e))?;
        time_trigger.SetEnabled(VARIANT_TRUE).map_err(|e| ts_err("cannot enable trigger", e))?;
        repetition
            .SetInterval(&BSTR::from(interval.as_str()))
            .map_err(|e| ts_err("cannot set repetition interval", e))?;
        repetition.SetDuration(&BSTR::from("")).map_err(|e| ts_err("cannot set repetition duration", e))?;
        repetition
            .SetStopAtDurationEnd(VARIANT_FALSE)
            .map_err(|e| ts_err("cannot set StopAtDurationEnd", e))?;
    }

    let actions = unsafe { def.Actions() }.map_err(|e| ts_err("cannot read task actions", e))?;
    let action = unsafe { actions.Create(TASK_ACTION_EXEC) }.map_err(|e| ts_err("cannot create exec action", e))?;
    let exec: IExecAction = action.cast().map_err(|e| ts_err("action is not an exec action", e))?;
    unsafe {
        exec.SetPath(&BSTR::from(exe.as_ref())).map_err(|e| ts_err("cannot set action path", e))?;
        exec.SetArguments(&BSTR::from(spec.arguments))
            .map_err(|e| ts_err("cannot set action arguments", e))?;
        exec.SetWorkingDirectory(&BSTR::from(wd.as_ref()))
            .map_err(|e| ts_err("cannot set action working directory", e))?;
    }

    let _registered: IRegisteredTask = unsafe {
        folder.RegisterTaskDefinition(
            &BSTR::from(spec.name),
            &def,
            TASK_CREATE_OR_UPDATE.0,
            &VARIANT::default(),
            &VARIANT::default(),
            TASK_LOGON_INTERACTIVE_TOKEN,
            &VARIANT::default(),
        )
    }
    .map_err(|e| ts_err(&format!("cannot register task {}", full_path), e))?;
    Ok(())
}

pub fn uninstall_task(folder: &str, name: &str) -> Result<()> {
    let _com = Com::init()?;
    let service = connect_service()?;
    let canonical = canonical_folder(folder);
    let Some(f) = open_folder(&service, folder)? else {
        return Ok(());
    };
    match unsafe { f.DeleteTask(&BSTR::from(name), 0) } {
        Ok(()) => {}
        Err(e) if is_not_found(&e) => {}
        Err(e) => return Err(ts_err(&format!("cannot delete task {}", task_path(folder, name)), e)),
    }
    if canonical != "\\" {
        if let Ok(root) = unsafe { service.GetFolder(&BSTR::from("\\")) } {
            let _ = unsafe { root.DeleteFolder(&BSTR::from(canonical.as_str()), 0) };
        }
    }
    Ok(())
}

fn copy_wide(dst: &mut [u16], text: &str) {
    let max = dst.len().saturating_sub(1);
    for (slot, u) in dst.iter_mut().take(max).zip(text.encode_utf16()) {
        *slot = u;
    }
}

unsafe extern "system" fn notify_wnd_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn notify(title: &str, body: &str) -> Result<()> {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::Foundation::{HINSTANCE, HWND};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, LoadIconW, PeekMessageW, RegisterClassExW, TranslateMessage,
        UnregisterClassW, IDI_APPLICATION, MSG, PM_REMOVE, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSEXW,
    };
    static SEQ: AtomicU32 = AtomicU32::new(0);

    let module = unsafe { GetModuleHandleW(None) }.map_err(|e| anyhow!("GetModuleHandleW failed: {e}"))?;
    let instance = HINSTANCE(module.0);
    let class = format!("poo-notify-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed));
    let class_wide: Vec<u16> = class.encode_utf16().chain(std::iter::once(0)).collect();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(notify_wnd_proc),
        hInstance: instance,
        lpszClassName: PCWSTR(class_wide.as_ptr()),
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        return Err(anyhow!("RegisterClassExW failed for {}", class));
    }
    let hwnd: HWND = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_wide.as_ptr()),
            PCWSTR(class_wide.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    } {
        Ok(h) => h,
        Err(e) => {
            let _ = unsafe { UnregisterClassW(PCWSTR(class_wide.as_ptr()), Some(instance)) };
            return Err(anyhow!("CreateWindowExW failed: {e}"));
        }
    };

    let result = (|| -> Result<()> {
        let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.map_err(|e| anyhow!("LoadIconW failed: {e}"))?;
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_TIP;
        nid.hIcon = icon;
        copy_wide(&mut nid.szTip, "poo");
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool() {
            return Err(anyhow!("Shell_NotifyIconW(NIM_ADD) failed"));
        }
        let mut info = nid;
        info.uFlags = NIF_INFO;
        info.dwInfoFlags = NIIF_INFO;
        copy_wide(&mut info.szInfoTitle, title);
        copy_wide(&mut info.szInfo, body);
        let shown = unsafe { Shell_NotifyIconW(NIM_MODIFY, &info) }.as_bool();
        let started = Instant::now();
        let mut msg = MSG::default();
        while started.elapsed() < Duration::from_secs(6) {
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        if !shown {
            return Err(anyhow!("Shell_NotifyIconW(NIM_MODIFY) failed"));
        }
        Ok(())
    })();

    let _ = unsafe { DestroyWindow(hwnd) };
    let _ = unsafe { UnregisterClassW(PCWSTR(class_wide.as_ptr()), Some(instance)) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task_xml(folder: &str, name: &str) -> String {
        let _com = Com::init().unwrap();
        let service = connect_service().unwrap();
        let f = open_folder(&service, folder).unwrap().unwrap();
        let task: IRegisteredTask = unsafe { f.GetTask(&BSTR::from(name)) }.unwrap();
        let def = unsafe { task.Definition() }.unwrap();
        let mut xml = BSTR::new();
        unsafe { def.XmlText(&mut xml) }.unwrap();
        xml.to_string()
    }

    #[test]
    fn folder_paths_are_canonical() {
        assert_eq!(canonical_folder("\\poo\\"), "\\poo");
        assert_eq!(canonical_folder("poo"), "\\poo");
        assert_eq!(canonical_folder("\\poo"), "\\poo");
        assert_eq!(canonical_folder("\\"), "\\");
        assert_eq!(task_path("\\poo\\", "poo-scheduler"), "\\poo\\poo-scheduler");
        assert_eq!(task_path("\\", "poo-scheduler"), "\\poo-scheduler");
    }

    #[test]
    fn interval_and_arguments_match_the_tick() {
        assert_eq!(interval_iso(crate::schedule::TICK_SECS).unwrap(), INTERVAL);
        assert_eq!(INTERVAL, "PT15M");
        assert_eq!(TICK_ARGUMENTS, "schedule tick");
        assert!(interval_iso(0).is_err());
    }

    #[test]
    fn start_boundary_is_local_iso8601() {
        assert_eq!(format_start_boundary(2026, 12, 16, 9, 5, 7), "2026-12-16T09:05:07");
    }

    #[test]
    fn task_scheduler_round_trip_when_opted_in() {
        if std::env::var("POO_TEST_TASK_SCHEDULER").as_deref() != Ok("1") {
            return;
        }
        let folder = format!("\\poo-test-{}\\", std::process::id());
        let name = "poo-scheduler-test";
        let exe = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let wd = exe.parent().unwrap().to_path_buf();
        struct Cleanup<'a>(&'a str, &'a str);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = uninstall_task(self.0, self.1);
            }
        }
        let _cleanup = Cleanup(&folder, name);
        let _ = uninstall_task(&folder, name);
        let spec = TaskSpec {
            folder: &folder,
            name,
            exe: &exe,
            arguments: TICK_ARGUMENTS,
            working_dir: &wd,
            description: "poo-scheduler profile test",
        };
        install_task(&spec).expect("register test task");
        assert!(task_exists(&folder, name).unwrap(), "task should exist");
        assert!(task_loaded(&folder, name).unwrap(), "task should be loaded");
        let info = query_task(&folder, name).unwrap().expect("task info");
        assert_eq!(info.path.to_lowercase(), exe.to_string_lossy().to_lowercase());
        assert_eq!(info.arguments, TICK_ARGUMENTS);
        assert_eq!(info.description, "poo-scheduler profile test");
        assert!(info.enabled);
        assert!(!info.disabled);
        let xml = task_xml(&folder, name);
        for needle in [
            "<Interval>PT15M</Interval>",
            "<ExecutionTimeLimit>PT1H</ExecutionTimeLimit>",
            "<Hidden>true</Hidden>",
            "<RunOnlyIfIdle>false</RunOnlyIfIdle>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
            "<LogonType>InteractiveToken</LogonType>",
            "<RunLevel>LeastPrivilege</RunLevel>",
            "<Arguments>schedule tick</Arguments>",
        ] {
            assert!(xml.contains(needle), "task XML missing {}:\n{}", needle, xml);
        }
        uninstall_task(&folder, name).expect("unregister test task");
        assert!(!task_exists(&folder, name).unwrap(), "task should be removed");
    }

    #[test]
    fn notification_when_opted_in() {
        if std::env::var("POO_TEST_NOTIFY").as_deref() != Ok("1") {
            return;
        }
        notify("poo test", "scheduler notification test").expect("show notification");
    }
}
