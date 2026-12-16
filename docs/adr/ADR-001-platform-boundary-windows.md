---
id: ADR-001
title: "Compile-time platform modules and cfg-selected Windows backends"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, platform]
---

# ADR-001: Compile-time platform modules and cfg-selected Windows backends

## Context
The engine currently assumes Unix at compile time: `src/delete.rs` uses `libc` `openat`/`unlinkat`, `src/fsevents.rs`, `src/procs.rs` and `src/schedule.rs` depend on macOS/Unix APIs, and `Cargo.toml` links `libc` unconditionally. On Windows `cargo check --all-targets` fails with 152 of 160 errors originating in these Unix-only modules. The port must compile and run on macOS, Linux and Windows 11 x64 without regressing the existing platforms.

## Options considered
1. **Generic trait layer (`Deleter`, `Journal`, `Scheduler`):** One shared interface with per-OS implementations gives a uniform call site, but introduces speculative abstractions for differences that are compile-time facts and invites behavior drift across backends.
2. **`#[cfg]` branches inside each existing Unix module:** Keeps modules in place, but spreads platform conditionals through large files and makes the Windows code hard to locate, review and test in isolation.
3. **Compile-time platform modules in `src/platform/` plus cfg-selected backends per subsystem:** OS-specific operations live in `cfg`-selected files under `src/platform/`, while delete, journal, process and scheduler each select their backend with `cfg`; no generic trait layer is added.

## Decision
Use `src/platform/` modules compiled per target for home/config/state/paths/disk/file identity/reparse/mounts/trash/open/detach/notify/user/privileges. Keep separate backends selected with `cfg` for deletion (Unix current, Windows handles), journal (FSEvents, Windows USN and fallback), processes and scheduler. Platform-specific dependencies (`windows-sys`, `windows`) are target-specific dependencies behind `cfg(windows)`. macOS and Linux keep their current code paths.

## Consequences
- **Positive:** Platform differences are visible per file, Unix behavior stays untouched, and Windows code compiles only where relevant with no trait indirection.
- **Negative / risks:** Every backend must be built and tested on all three operating systems in CI; Windows-only dependencies are not compiled on Unix targets, so Windows-specific code needs a Windows CI job to catch errors.

## Verification and links
- **Code / contracts:** `src/platform/` (planned), `src/delete.rs`, `src/fsutil.rs`, `src/fsevents.rs`, `src/procs.rs`, `src/schedule.rs`, `Cargo.toml`
- **Tests:** `tests/platform.rs` (planned); `cargo check --all-targets` and `cargo test` on Windows, macOS and Linux in `.github/workflows/ci.yml`
- **Tracker:** none
