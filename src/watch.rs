//! `poo watch`: keeps the report current while someone is looking (the app, a terminal).
//! File changes stream in from FSEvents; after a quiet moment poo updates the report from
//! the journal, so only what changed is measured again.

use crate::ops::Ctx;
use crate::scan::{self, ScanOptions};
use crate::util::{bytes, now};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

pub struct WatchOptions {
    /// Quiet time after the last change before updating.
    pub debounce: Duration,
    /// Update at least this often anyway (ages move tiers, other apps use the disk).
    pub every: Duration,
    pub json: bool,
}

/// Changes outside dev folders (app caches churn constantly) update at most this often.
const OTHER_GAP: Duration = Duration::from_secs(60);
/// A clean in progress holds updates back (its own deletions would trigger them, and the
/// clean saves the report itself), but never longer than this.
const CLEAN_HOLD: Duration = Duration::from_secs(10 * 60);
/// A build that keeps writing still shows up this often.
const MAX_WAIT: Duration = Duration::from_secs(30);

pub fn run(ctx: &mut Ctx, o: &WatchOptions) -> Result<()> {
    let (roots, _, _) = scan::scan_roots(&ctx.cfg, &ctx.cat);
    let watched = scan::watch_roots(&roots);
    let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
    #[cfg(windows)]
    let (watching, watch_failed, _watcher) = {
        let w = watched.clone();
        let watcher = crate::fsevents::Watch::start(&w, 0.5, tx);
        let watching = watcher.opened().to_vec();
        let failed = watcher.failed().to_vec();
        (watching, failed, Some(watcher))
    };
    #[cfg(not(windows))]
    let (watching, watch_failed, _watcher): (Vec<PathBuf>, Vec<PathBuf>, Option<()>) = {
        let w = watched.clone();
        std::thread::spawn(move || crate::fsevents::watch(&w, 0.5, tx));
        (watched.clone(), vec![], None)
    };
    let parent = crate::platform::parent_pid();
    // Started with a pipe on stdin (the app): leave when it closes, even if the app crashed.
    if crate::platform::stdin_is_pipe() {
        std::thread::spawn(|| {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            std::process::exit(0);
        });
    }
    let state = crate::config::state_dir();
    let config_file = crate::config::config_dir().join("config.toml");
    let mut config_mtime = crate::fsutil::mtime(&config_file);

    emit(o.json, json!({"event": "ready", "roots": roots, "watching": watching}), &format!("watching {} folders for changes (Ctrl-C to stop)", watching.len()));
    if !watch_failed.is_empty() {
        let names: Vec<String> = watch_failed.iter().map(|p| p.display().to_string()).collect();
        let msg = format!("could not watch {} folder(s): {}", watch_failed.len(), names.join(", "));
        emit(o.json, json!({"event": "warn", "message": msg}), &msg);
    }
    let stream_dead_init = watching.is_empty();
    if stream_dead_init {
        emit(
            o.json,
            json!({"event": "warn", "message": "file watching unavailable; falling back to periodic scans"}),
            "file watching unavailable; falling back to periodic scans",
        );
    }
    let mut known = update(ctx, o, 0);
    let mut known_lookup = scan::known_keys(&known);

    let mut last_update = Instant::now();
    let mut first_dev: Option<Instant> = None;
    let mut last_dev = Instant::now();
    let mut other = false;
    let mut changed = 0usize;
    let mut held_since: Option<Instant> = None;
    let mut stream_dead = stream_dead_init;
    loop {
        // Started by the app: leave with it.
        if crate::platform::parent_exited(parent) {
            return Ok(());
        }
        let batch = if stream_dead {
            std::thread::sleep(Duration::from_millis(500));
            None
        } else {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(batch) => Some(batch),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    if cfg!(windows) {
                        if !stream_dead {
                            stream_dead = true;
                            emit(
                                o.json,
                                json!({"event": "warn", "message": "file watching unavailable; falling back to periodic scans"}),
                                "file watching unavailable; falling back to periodic scans",
                            );
                        }
                        None
                    } else {
                        emit(o.json, json!({"event": "error", "message": "the file-change stream stopped"}), "the file-change stream stopped");
                        anyhow::bail!("the file-change stream stopped");
                    }
                }
            }
        };
        if let Some(batch) = batch {
            for p in batch {
                if scan::path_under(&p, &state) {
                    continue;
                }
                let root_marker = scan::path_forms(&p)
                    .iter()
                    .any(|f| watching.iter().any(|w| scan::path_key(w) == scan::path_key(f)));
                if root_marker || roots.iter().any(|r| scan::path_under(&p, r)) {
                    first_dev.get_or_insert_with(Instant::now);
                    last_dev = Instant::now();
                    changed += 1;
                } else if scan::nearest_known_in(&p, &known_lookup).is_some() {
                    other = true;
                    changed += 1;
                }
            }
        }
        let config_now = crate::fsutil::mtime(&config_file);
        let config_changed = config_now != config_mtime;
        let dev_due = first_dev.map_or(false, |f| last_dev.elapsed() >= o.debounce || f.elapsed() >= MAX_WAIT);
        let other_due = other && last_update.elapsed() >= OTHER_GAP;
        if dev_due || other_due || config_changed || last_update.elapsed() >= o.every {
            if crate::schedule::clean_running() && held_since.get_or_insert_with(Instant::now).elapsed() < CLEAN_HOLD {
                continue;
            }
            held_since = None;
            if config_changed {
                config_mtime = config_now;
                if let Err(e) = ctx.reload() {
                    emit(o.json, json!({"event": "error", "message": e.to_string()}), &format!("config: {}", e));
                }
            }
            if changed > 0 {
                emit(o.json, json!({"event": "changed", "paths": changed}), &format!("{} folders changed", changed));
            }
            known = update(ctx, o, changed);
            known_lookup = scan::known_keys(&known);
            last_update = Instant::now();
            first_dev = None;
            other = false;
            changed = 0;
        }
    }
}

/// Updates and saves the report; returns the item paths outside dev folders worth watching.
fn update(ctx: &Ctx, o: &WatchOptions, _changed: usize) -> HashSet<PathBuf> {
    let t = Instant::now();
    // One scan at a time: a scan the app or a schedule ran meanwhile serves.
    let (r, incremental, lock) = match scan::scan_turn(true) {
        scan::ScanTurn::Done(r) => (r, true, None),
        scan::ScanTurn::Go(lock) => {
            // Nobody waits on these: they follow what changes, at background priority.
            let opts = ScanOptions { background: true, ..Default::default() };
            let (r, incremental) = match scan::scan_incremental(&ctx.cfg, &ctx.cat, &opts) {
                Some(r) => (r, true),
                None => (scan::scan(&ctx.cfg, &ctx.cat, &opts), false),
            };
            if let Err(e) = scan::save_report(&r) {
                emit(o.json, json!({"event": "error", "message": e.to_string()}), &format!("could not save the report: {}", e));
            }
            (r, incremental, Some(lock))
        }
    };
    drop(lock);
    let took = t.elapsed().as_millis() as u64;
    emit(
        o.json,
        json!({
            "event": "report",
            "generated_at": r.scanned_at,
            "took_ms": took,
            "incremental": incremental,
            "items": r.items.len(),
            "total_bytes": r.total_bytes,
            "free": r.disk.free,
        }),
        &format!(
            "{} updated in {:.1}s{} · {} tracked · {} free",
            clock(now()),
            took as f64 / 1000.0,
            if incremental { "" } else { " (full walk)" },
            bytes(r.total_bytes),
            bytes(r.disk.free)
        ),
    );
    scan::load_index()
        .map(|i| i.raws.into_iter().filter(|r| !r.is_virtual && r.origin != "walk" && r.origin != "worktree").map(|r| r.path).collect())
        .unwrap_or_default()
}

fn emit(json: bool, v: Value, human: &str) {
    use std::io::Write;
    if json {
        println!("{}", v);
    } else {
        println!("{}", human);
    }
    let _ = std::io::stdout().flush();
}

/// Local wall-clock time as HH:MM:SS.
fn clock(secs: i64) -> String {
    let (h, m, s) = crate::platform::local_hms(secs);
    format!("{:02}:{:02}:{:02}", h, m, s)
}
