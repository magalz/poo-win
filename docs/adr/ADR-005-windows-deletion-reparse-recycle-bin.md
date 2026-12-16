---
id: ADR-005
title: "Handle-relative Windows deletion with reparse checks and Recycle Bin"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, deletion]
---

# ADR-005: Handle-relative Windows deletion with reparse checks and Recycle Bin

## Context
The Unix deletion engine in `src/delete.rs` operates relative to open directory descriptors, never follows symlinks, renames folders into a graveyard on the same volume and lets a detached reaper erase them. Windows lacks `openat`/`unlinkat`; `std::fs::remove_dir_all` can follow junctions and reparse points, sharing and read-only semantics differ, cloud placeholders must not be hydrated, and `--trash` needs the Recycle Bin API. Temporary failures must not silently become permanent deletion.

## Options considered
1. **Use `std::fs::remove_dir_all` on Windows:** Minimal code, but it is unsafe on third-party trees containing reparse points and junctions and has no handle-based guarantees.
2. **Shell out to `rmdir`/`del` or PowerShell:** Reuses system tools, but loses precise error handling, safe quoting and reliable refusal behavior.
3. **Handle-relative deletion with reparse checks and explicit Recycle Bin handling:** More Windows-specific code, but preserves the Unix engine's safety properties.

## Decision
Delete relative to verified parent handles, checking reparse points on every component, and never use `remove_dir_all` on third-party trees. Clear read-only attributes via the handle rather than by path. Sharing violations fail the item instead of forcing deletion. Rename folders into the same-volume graveyard when possible, otherwise erase in place; run the reaper detached with a lock file (`LockFileEx`). `--trash` uses `IFileOperation` and fails when the Recycle Bin is unavailable, never falling back silently to permanent deletion. Cloud placeholders are never hydrated for deletion.

## Consequences
- **Positive:** Symlinks, junctions and cloud placeholders cannot cause out-of-tree deletion or hydration, and `--trash` guarantees recoverability or failure.
- **Negative / risks:** Some trees with open handles or immutable attributes fail and require user action; handle-relative Windows code is more complex and needs targeted sandbox tests.

## Verification and links
- **Code / contracts:** `src/delete.rs`, `src/fsutil.rs`, `src/platform/` (planned)
- **Tests:** `tests/delete.rs`, `tests/clean_outcomes.rs`, `tests/windows_delete.rs` (planned)
- **Tracker:** none
