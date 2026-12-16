---
id: ADR-006
title: "Best-effort USN journal with full-scan fallback"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, scan]
---

# ADR-006: Best-effort USN journal with full-scan fallback

## Context
Incremental scans on macOS use FSEvents (`src/fsevents.rs`) with `src/watch.rs` for live changes. Windows has no FSEvents; NTFS exposes the USN Change Journal, which may be unavailable, wrapped, disabled, or absent on FAT/exFAT and network volumes, and reading it may require elevation. Live watching on Windows uses `ReadDirectoryChangesW`. A stale cache must never hide a complete walk when incremental data is missing.

## Options considered
1. **Require elevation for USN journal access:** Gives reliable incremental scans, but violates the no-admin requirement and breaks the default installation.
2. **Always full scan on Windows:** Simple and predictable, but slow on large development disks and leaves the journal infrastructure unused.
3. **Best-effort USN without elevation, `ReadDirectoryChangesW` for watch, full scan fallback:** Keeps the fast path when possible and reports fallback when not.

## Decision
Use the NTFS USN Change Journal best-effort without elevation. Use `ReadDirectoryChangesW` for watch mode. Fall back to a full scan when the journal is unavailable, wrapped (checkpoint lost), or on non-NTFS volumes, and report that fallback. Never reuse a cached incremental report in a way that hides a full walk; a trusted journal checkpoint is required to skip walking.

## Consequences
- **Positive:** No elevation is needed, ordinary NTFS development disks get fast rescans, and correctness does not depend on journal availability.
- **Negative / risks:** Scans on non-NTFS or inaccessible-journal volumes are slower; journal wrap and checkpoint handling need explicit tests to avoid silently missing changes.

## Verification and links
- **Code / contracts:** `src/fsevents.rs`, `src/watch.rs`, `src/scan.rs`, `src/platform/` (planned)
- **Tests:** `tests/incremental.rs`, `tests/windows_journal.rs` (planned)
- **Tracker:** none
