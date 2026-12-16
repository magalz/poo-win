---
id: ADR-002
title: "Windows safety floor and the single configured-root exception"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, safety]
---

# ADR-002: Windows safety floor and the single configured-root exception

## Context
The safety floor lives in `src/clean.rs::floor_check` and must never be weakened by a mod or config path. Its one exception is `safe_configured_roots`: a configured root on a mounted non-boot volume, cleaned in standard mode at least two levels down with every other check intact. Windows has different protected locations, drive/volume identities and temp folders, and the port runs without elevation.

## Options considered
1. **Relax the floor on Windows or require admin for system paths:** Simplifies cleanup of system locations but breaks the project guarantee that poo never removes protected system, credential or shell data and contradicts the no-admin constraint.
2. **Reuse macOS path assumptions and add Windows strings opportunistically:** Fast to code, but `/`, `/Volumes` and Unix home checks do not map to drive letters, user shell folders or cloud sync roots, leaving gaps in the boot-volume rules.
3. **Windows-specific floor with the same shape as macOS:** Explicit protected categories and allowed locations, with the same single exception for configured non-boot roots.

## Decision
On Windows, refuse protected shell folders, cloud sync roots, credential directories, critical system directories, WSL/Docker data, poo home/state/config and volume roots in every mode. Allow ordinary directories under the user's home and `%TEMP%`/LocalAppData Temp. The only exception is user-configured roots on non-boot volumes, at least two levels deep under the root, with every other check intact; configured roots on the boot volume outside home are scanned but never cleanable. No elevation or UAC is required or requested.

## Consequences
- **Positive:** The never-clean guarantee carries over to Windows, cloud and credential data remain untouched, and configured non-boot roots work without admin.
- **Negative / risks:** Some paths outside home and temp that macOS danger mode might reach are refused on Windows; the Windows protected list must be kept accurate as shell folder and sync provider locations change.

## Verification and links
- **Code / contracts:** `src/clean.rs` (`floor_check_inner`, `safe_configured_roots`), `src/safety.rs`, `src/platform/` (planned)
- **Tests:** `tests/floor_case.rs`, `tests/external_roots.rs`, `tests/floor_system_volumes.rs`, `tests/windows_safety.rs` (planned)
- **Tracker:** none
