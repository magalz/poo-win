---
id: ADR-009
title: "Windows release assets, per-user install, signing and updater"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, release]
---

# ADR-009: Windows release assets, per-user install, signing and updater

## Context
`scripts/release.sh` tags `origin/main` and pushes the tag; `.github/workflows/release.yml` then builds and publishes macOS/Linux archives, `Poo.app.zip`, `latest.json`, `appcast.xml` and `SHA256SUMS`, with optional macOS signing and notarization described in `docs/releasing.md`. The Windows 11 x64 port must add a CLI archive, a per-user desktop installer that works without admin, Authenticode signing and a signed Tauri updater, without shipping unsigned artifacts as trusted auto-updates.

## Options considered
1. **Machine-wide MSI installer with admin:** Familiar enterprise packaging, but requires elevation and contradicts the per-user, no-admin requirement.
2. **Publish unsigned Windows artifacts as normal releases:** Fastest pipeline, but SmartScreen trust and update integrity are missing and users cannot verify what they run.
3. **Per-user CLI zip and NSIS installer with optional Authenticode keys and signed updater:** Matches the approved no-admin flow and can degrade safely to clearly marked unsigned dry-run artifacts.

## Decision
Publish `poo-x86_64-pc-windows-msvc.zip` and a per-user NSIS installer for the Tauri app. Provide `install.ps1` for per-user installation of the CLI without admin (to `%LOCALAPPDATA%\Programs\poo-cli\bin`; the desktop app manages its own `%LOCALAPPDATA%\Programs\Poo` folder and bundled sidecar). Sign Windows binaries and installers with Authenticode when signing keys are configured, and sign the Tauri updater. Unsigned dry-run artifacts are clearly marked as such and kept out of `latest.json`, so no auto-update release is published without keys.

## Consequences
- **Positive:** Users install and update without admin, releases stay verifiable when keys exist, and dry runs cannot silently enable unverifiable auto-updates.
- **Negative / risks:** Signing keys and updater secrets must be managed in CI; missing keys limit release distribution to marked artifacts, and NSIS per-user install must be verified on a clean VM.

## Verification and links
- **Code / contracts:** `.github/workflows/release.yml` (`windows-cli` job), `.github/workflows/ci.yml` (`windows` job), `scripts/release-manifest.py`, `install.ps1`, Tauri bundle configuration (planned)
- **Tests:** Windows CI job (added); Windows release job (added, not yet run); release dry-run check (planned)
- **Tracker:** none
