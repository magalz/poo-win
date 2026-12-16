//! Spawns `poo.exe` directly (no shell), streams stderr lines and collects the outcome.
//! Cancellation is cooperative through the CLI's cancel file; a timeout is the only path that
//! kills the process.

use crate::cli::{PooError, StderrCollector};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

enum Waited {
    Exited(std::io::Result<ExitStatus>),
    TimedOut,
}

fn wait_with_timeout(child: &mut Child, timeout: Option<Duration>) -> Waited {
    let Some(limit) = timeout else {
        return Waited::Exited(child.wait());
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Waited::Exited(Ok(status)),
            Ok(None) => {
                if started.elapsed() >= limit {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Waited::TimedOut;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Waited::Exited(Err(e)),
        }
    }
}

/// Runs `spec.program` with null stdin, capturing stdout and forwarding each stderr line to
/// `on_line` as it arrives. `on_exit` is called once with the exit code (when the process
/// started). On Windows the child gets no console window.
#[cfg(test)]
pub fn run_process<F, E>(spec: &RunSpec, on_line: F, on_exit: E) -> Result<RunOutcome, PooError>
where
    F: Fn(&str) + Send + 'static,
    E: Fn(i32) + Send + 'static,
{
    run_process_with_timeout(spec, None, on_line, on_exit)
}

/// Like `run_process`, but kills the child and returns `kind: "timeout"` when it runs longer
/// than `timeout`. Reader threads are detached on timeout so a grandchild holding the pipes
/// cannot keep the caller waiting.
pub fn run_process_with_timeout<F, E>(
    spec: &RunSpec,
    timeout: Option<Duration>,
    on_line: F,
    on_exit: E,
) -> Result<RunOutcome, PooError>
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

    let stdout_job = child.stdout.take().map(|mut out| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = out.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    });

    let waited = wait_with_timeout(&mut child, timeout);
    if let Waited::TimedOut = waited {
        on_exit(-1);
        return Err(PooError::new(
            "timeout",
            "The poo command-line tool stopped responding and was ended.",
        ));
    }

    let status = match waited {
        Waited::Exited(status) => status,
        Waited::TimedOut => unreachable!(),
    };
    let code = match &status {
        Ok(s) => s.code().unwrap_or(-1),
        Err(_) => -1,
    };

    let stdout = stdout_job.map(|h| h.join().unwrap_or_default()).unwrap_or_default();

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

/// `poo --version`, parsed to the bare version when possible, with a bounded wait.
pub fn cli_version_with_timeout(program: &Path, timeout: Duration) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().ok()?;
    let status = match wait_with_timeout(&mut child, Some(timeout)) {
        Waited::Exited(Ok(status)) => status,
        Waited::Exited(Err(_)) | Waited::TimedOut => return None,
    };
    if !status.success() {
        return None;
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        out = String::from_utf8_lossy(&bytes).into_owned();
    }
    let first = out.lines().next()?.trim().to_string();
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

    #[cfg(windows)]
    #[test]
    fn hung_process_is_killed_at_the_timeout() {
        let spec = RunSpec {
            program: PathBuf::from("cmd.exe"),
            args: vec!["/C".to_string(), "ping -n 5 127.0.0.1 >nul".to_string()],
            env: vec![],
        };
        let exit = Arc::new(Mutex::new(None));
        let seen_exit = exit.clone();
        let started = Instant::now();
        let err = run_process_with_timeout(
            &spec,
            Some(Duration::from_millis(150)),
            |_| {},
            move |code| *seen_exit.lock().unwrap() = Some(code),
        )
        .unwrap_err();
        assert_eq!(err.kind, "timeout");
        assert!(started.elapsed() < Duration::from_secs(2), "elapsed {:?}", started.elapsed());
        assert_eq!(*exit.lock().unwrap(), Some(-1));
    }

    #[cfg(windows)]
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("poo-process-test-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(windows)]
    #[test]
    fn version_check_reads_a_fake_cli_and_times_out_a_hung_one() {
        let dir = temp_dir("version");
        let fake = dir.join("poo-fake.cmd");
        std::fs::write(&fake, "@echo off\r\necho poo 9.8.7\r\n").unwrap();
        assert_eq!(cli_version_with_timeout(&fake, Duration::from_secs(5)), Some("9.8.7".to_string()));

        let hang = dir.join("poo-hang.cmd");
        std::fs::write(&hang, "@echo off\r\nping -n 5 127.0.0.1 >nul\r\n").unwrap();
        let started = Instant::now();
        assert_eq!(cli_version_with_timeout(&hang, Duration::from_millis(150)), None);
        assert!(started.elapsed() < Duration::from_secs(2), "elapsed {:?}", started.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
