//! Spawns `poo.exe` directly (no shell), streams stderr lines and collects the outcome.
//! The process is never killed: cancellation is cooperative through the CLI's cancel file.

use crate::cli::{PooError, StderrCollector};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Everything needed to run the CLI once. Kept separate from the Tauri command so the
/// process plumbing can be tested with any program.
#[derive(Debug, Clone)]
pub struct RunSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct RunOutcome {
    pub code: i32,
    pub stdout: String,
    /// The failure to report when `code != 0` (structured stderr error or plain fallback).
    pub failure: Option<PooError>,
}

/// Runs `spec.program` with null stdin, capturing stdout and forwarding each stderr line to
/// `on_line` as it arrives. `on_exit` is called once with the exit code (when the process
/// started). On Windows the child gets no console window.
pub fn run_process<F, E>(spec: &RunSpec, on_line: F, on_exit: E) -> Result<RunOutcome, PooError>
where
    F: Fn(&str) + Send + 'static,
    E: Fn(i32) + Send + 'static,
{
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(|e| {
        PooError::new("spawn", format!("Could not start the poo command-line tool: {e}"))
            .with_hint(format!("Looked for {}", spec.program.display()))
    })?;

    let stderr_job = child.stderr.take().map(|stderr| {
        let failure_slot: Arc<Mutex<Option<PooError>>> = Arc::new(Mutex::new(None));
        let slot = failure_slot.clone();
        let handle = std::thread::spawn(move || {
            let mut collector = StderrCollector::default();
            let mut reader = BufReader::new(stderr);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        for line in collector.push_bytes(&buf) {
                            on_line(&line);
                        }
                    }
                }
            }
            for line in collector.finish() {
                on_line(&line);
            }
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = collector.last_error().cloned();
            collector
        });
        (handle, failure_slot)
    });

    let mut stdout = String::new();
    if let Some(mut out) = child.stdout.take() {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        stdout = String::from_utf8_lossy(&bytes).into_owned();
    }

    let status = child.wait();
    let code = match &status {
        Ok(s) => s.code().unwrap_or(-1),
        Err(_) => -1,
    };

    let mut failure = None;
    if let Some((handle, slot)) = stderr_job {
        let collector = handle.join().unwrap_or_default();
        if code != 0 {
            let structured = slot.lock().ok().and_then(|g| g.clone());
            failure = Some(structured.unwrap_or_else(|| collector.failure(code)));
        }
    } else if code != 0 {
        failure = Some(PooError::new("error", format!("poo exited with status {code}")));
    }

    on_exit(code);
    if let Err(e) = status {
        return Err(PooError::new("error", format!("poo could not be waited on: {e}")));
    }
    Ok(RunOutcome { code, stdout, failure })
}

/// `poo --version`, parsed to the bare version when possible.
pub fn cli_version(program: &Path) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let first = String::from_utf8_lossy(&out.stdout).lines().next()?.trim().to_string();
    if first.is_empty() {
        return None;
    }
    Some(first.strip_prefix("poo ").unwrap_or(&first).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_program_is_a_spawn_error() {
        let spec = RunSpec {
            program: PathBuf::from("poo-definitely-not-installed-xyz.exe"),
            args: vec![],
            env: vec![],
        };
        let err = run_process(&spec, |_| {}, |_| {}).unwrap_err();
        assert_eq!(err.kind, "spawn");
    }

    #[cfg(windows)]
    #[test]
    fn process_streams_stderr_exports_env_and_reports_the_exit_code() {
        let spec = RunSpec {
            program: PathBuf::from("cmd.exe"),
            args: vec![
                "/C".to_string(),
                "echo hello 1>&2 & echo client=%POO_CLIENT% & exit /b 3".to_string(),
            ],
            env: vec![("POO_CLIENT".to_string(), "app".to_string())],
        };
        let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen = lines.clone();
        let exit = Arc::new(Mutex::new(None));
        let seen_exit = exit.clone();
        let outcome = run_process(
            &spec,
            move |line| seen.lock().unwrap().push(line.to_string()),
            move |code| *seen_exit.lock().unwrap() = Some(code),
        )
        .unwrap();
        assert_eq!(outcome.code, 3);
        assert_eq!(*exit.lock().unwrap(), Some(3));
        assert!(outcome.stdout.contains("client=app"), "stdout: {:?}", outcome.stdout);
        assert!(lines.lock().unwrap().iter().any(|l| l.contains("hello")), "lines: {:?}", lines.lock().unwrap());
        let failure = outcome.failure.expect("non-zero exit has a failure");
        assert_eq!(failure.kind, "error");
    }

    #[cfg(windows)]
    #[test]
    fn successful_process_has_no_failure() {
        let spec = RunSpec {
            program: PathBuf::from("cmd.exe"),
            args: vec!["/C".to_string(), "echo ok".to_string()],
            env: vec![],
        };
        let outcome = run_process(&spec, |_| {}, |_| {}).unwrap();
        assert_eq!(outcome.code, 0);
        assert!(outcome.failure.is_none());
        assert!(outcome.stdout.contains("ok"));
    }
}
