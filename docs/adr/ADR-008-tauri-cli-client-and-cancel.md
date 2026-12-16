---
id: ADR-008
title: "Tauri app as CLI-only client with cooperative cancel file"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, app]
---

# ADR-008: Tauri app as CLI-only client with cooperative cancel file

## Context
The existing SwiftUI app never deletes anything itself: `app/Sources/Poo/PooCLI.swift` runs the bundled CLI with `--json`, sets `POO_CLIENT=app`, streams stderr progress and reads the cached `state/report.json` read-only. The Rust `clean` path already supports cancellation via a process signal checked between items. The Windows Tauri 2 app must keep the same single safety boundary and offer cooperative cancel without killing a clean mid-item.

## Options considered
1. **Link the engine into the Tauri app:** One binary and direct API calls, but duplicates or bypasses the CLI safety floor, history and guards, and risks divergence.
2. **Spawn `poo.exe` through a general shell or ad-hoc commands:** Quick to build, but loses an allowlisted command surface, relies on shell quoting and gives weaker progress/error parsing.
3. **App only invokes the bundled `poo.exe` sidecar with `--json`:** Keeps all mutations and safety logic in one place, mirrors the macOS app, and lets cancel be a cooperative file signal.

## Decision
Build the Windows app as a Tauri 2 Rust shell with a React/TypeScript/Vite frontend. The app invokes only the bundled `poo.exe` sidecar with `--json`, streams stderr progress, reads the cached report read-only and never deletes directly. A hidden cancel file (flag `--cancel-file`, environment `POO_CANCEL_FILE`) is checked between items so the current item finishes, remaining items are marked canceled and history records the outcome; the app never terminates a clean mid-item. The bundled CLI is not self-updated by Tauri.

## Consequences
- **Positive:** Safety floor, guards and history stay in the CLI, desktop and CLI behavior cannot drift, and cancellation leaves the filesystem and history consistent.
- **Negative / risks:** Cancel is not instantaneous; the app depends on the bundled CLI's JSON and stderr protocol, and CLI and app updates must be coordinated.

## Verification and links
- **Code / contracts:** `app/Sources/Poo/PooCLI.swift`, `src/clean.rs`, `src/main.rs`, `app/src-tauri/` (planned), `app/` frontend (planned)
- **Tests:** `tests/cli.rs`, `tests/windows_cancel.rs` (planned), Tauri app E2E (planned)
- **Tracker:** none
