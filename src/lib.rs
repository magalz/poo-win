//! poo: find and safely free disk space eaten by dev builds, worktrees, caches,
//! simulators and the rest. Every piece of knowledge lives in mods (`rules/core`).

pub mod agent;
pub mod ask;
pub mod backup;
pub mod bulk;
pub mod catalog;
pub mod clean;
pub mod config;
pub mod contrib;
mod credentials;
pub mod delete;
pub mod fsevents;
pub mod fsutil;
pub mod growth;
pub mod hints;
pub mod hooks;
pub mod ignored;
pub mod mcp;
pub mod ops;
pub mod render;
pub mod safety;
pub mod model;
pub mod plan;
pub mod platform;
pub mod procs;
pub mod providers;
pub mod recycle_bin;
pub mod scan;
pub mod schedule;
#[cfg(windows)]
pub mod task_scheduler;
pub mod telemetry;
pub mod tui;
pub mod update;
pub mod usn;
pub mod util;
pub mod watch;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO: &str = "morajabi/poo";
#[cfg(windows)]
pub mod floor_windows;
