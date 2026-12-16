---
id: ADR-010
title: "Tauri 2 + React + TypeScript + Vite + pnpm desktop stack"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, app]
---

# ADR-010: Tauri 2 + React + TypeScript + Vite + pnpm desktop stack

## Context
The existing desktop app is SwiftUI under `app/`, with 11 locales including English in `app/Resources/Localizable.xcstrings` (synced by `scripts/sync-strings.sh`) and 10 hand-translated locales in `app/Resources/Core.xcstrings`; `scripts/check-strings.py` checks both catalogs. The Windows 11 x64 app needs a desktop stack that shares the JSON contract and translations while keeping a narrow native command surface and a per-user installer; Windows 11 ships with WebView2.

## Options considered
1. **Electron with a web frontend:** Mature ecosystem, but bundles a large runtime, adds Node instead of Rust integration and diverges from the existing Rust/CLI toolchain.
2. **Native WinUI/WPF:** Native look and performance, but requires a separate UI language and does not reuse the TypeScript model/fixtures planned for the contract.
3. **Tauri 2 with React, TypeScript, Vite and pnpm:** Rust shell matches the project toolchain, small footprint, WebView2 present on Windows 11, and React/TS reuses the shared fixtures.

## Decision
Use Tauri 2 (Rust shell) with React, TypeScript, Vite and pnpm for the Windows 11 x64 desktop app. Package it with a per-user NSIS installer. Expose custom allowlisted Rust commands (sidecar run, cached report read, cancel file, settings where needed) instead of the broad shell plugin. Export i18n catalogs from the existing `xcstrings` files and add Windows-only catalogs. Show a clear message when WebView2 is missing and cannot be loaded.

## Consequences
- **Positive:** Small app footprint, reuse of shared TypeScript fixtures and translation catalogs, and a constrained command surface that keeps destructive work in the CLI.
- **Negative / risks:** WebView2 runtime availability must be detected with a helpful message; allowlisted commands must be maintained as UI features grow, and exported i18n catalogs must stay in sync with `scripts/check-strings.py`.

## Verification and links
- **Code / contracts:** `app/` Tauri project (planned), `app/Resources/Localizable.xcstrings`, `app/Resources/Core.xcstrings`, `scripts/sync-strings.sh`, `scripts/check-strings.py`
- **Tests:** `scripts/check-strings.py`; frontend and TS fixture tests (planned)
- **Tracker:** none
