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

**Trust model for CLI install and self-update.** The release workflow derives the SHA-1 signer thumbprint from `WINDOWS_CERT_PFX_BASE64` before compiling the CLI and passes it as `POO_WINDOWS_SIGNER_SHA1`; `build.rs` compiles it into the binary. After `signtool` signs `poo.exe`, the workflow verifies `Get-AuthenticodeSignature` reports `Valid` with that thumbprint. `poo update` verifies the manifest SHA-256, then verifies the extracted `poo.exe` with WinVerifyTrust (`WINTRUST_ACTION_GENERIC_VERIFY_V2`, trusted chain and valid signature) and requires the signer thumbprint to match the pinned value. A release build without a pinned thumbprint fails closed and refuses to self-update; a build from an unsigned preview zip must be replaced manually. `install.ps1` verifies the manifest SHA-256, requires `Get-AuthenticodeSignature` status `Valid` (and optionally matches `POO_WINDOWS_SIGNER_SHA1`), checks the exact `poo <version>` output before and after the swap, restores the previous binary on failure and leaves an unrecovered previous binary at a named path. The publish job keeps unsigned Windows zips out of `latest.json` and fails if the manifest disagrees with the `windows-cli` job's `signed` output.

**Rollback and cleanup.** Windows replacement stages into a unique `.poo-update-<pid>-<millis>` directory next to the executable. The old binary is renamed to `old-poo.exe` in that directory; if the new binary cannot be renamed into place, the old binary is restored, and if restoration fails the staging directory is kept and the error names the kept old binary. The detached cleanup helper accepts only `<pid>` and a path to `old-poo.exe` directly inside a `.poo-update-*` directory under the running executable's own directory, waits for the old process, and removes the staging directory only after `old-poo.exe` is gone. Stale update directories are swept on later updates only when older than an hour, the running `poo.exe` exists, and the directory does not contain both `new-poo.exe` and `old-poo.exe`. `is_release_build()` requires `POO_RELEASE_BUILD=1` and a stamped version other than `0.1.0`; a `v0.1.0` release tag would therefore behave as a development build and must not be used for a release.

**Windows app signing and updater pipeline.** The Tauri bundler rewrites the main executable in
place for bundle type information and restores the original binary after bundling, so signing
the app before a second bundling pass loses the signature and signing the installer after
Tauri generated its `.sig` makes the updater signature stale. The release job therefore runs
one `pnpm tauri build --bundles nsis` pass with `bundle.windows.signCommand` (and the pinned
certificate thumbprint) configured in `updater.conf.json`. During that pass Tauri signs the
patched app executable, NSIS plugins, uninstaller and installer, then generates the updater
`.sig` from the final installer bytes with the app version bound into the signed trusted
comment. The job verifies the installer Authenticode signature and pinned thumbprint, the
signing order from the sign-command log, that the `.sig` is newer than the installer, and the
final signature and signed version with `app-win/scripts/verify-updater-signature.mjs`; the
publish job re-verifies the downloaded artifact before generating `latest-win.json`.

**Updater downgrade protection and build-only endpoint override.** `plugins.updater.requireSignedVersion`
is enabled in `tauri.conf.json` and the generated `updater.conf.json`, so a manifest cannot
pair a newer version with an older validly signed installer; all updater artifacts must be
signed with the release version. `POO_APP_UPDATE_URL` is honoured only by debug/test builds
(and not when compiled with `POO_RELEASE_BUILD=1`); release builds ignore it.

**Update lock and guard interaction.** `install_app_update` acquires an exclusive update lock
atomically before its check and holds it through download and install, rechecking for active
work before launching the installer. While held, scans, confirmed cleans, schedule runs and
the guard refuse/defer, and tray Quit waits. The guard run itself is registered as an active
run with a cancel file; manual cleans/schedule runs are refused while the guard flag is held.
After a guard run the app rescans so the cached report is fresh before emitting
`poo://report-changed`. The update check request is bounded by a 30-second timeout and the
download by a 10-minute timeout (the plugin in use has one builder timeout and leaves the
download timeout unset, so the app enforces the download bound).

**Partial signing keys.** A signed installer built without the Tauri updater keys is
published under its normal name with release notes saying automatic updates are not
configured for that release and without `latest-win.json`; an unsigned installer is renamed
`*-setup-unsigned.exe` and never enters `latest-win.json`.

## Consequences
- **Positive:** Users install and update without admin, releases stay verifiable when keys exist, and dry runs cannot silently enable unverifiable auto-updates.
- **Negative / risks:** Signing keys and updater secrets must be managed in CI; missing keys limit release distribution to marked artifacts, and NSIS per-user install must be verified on a clean VM. The Windows CLI updater does not check certificate revocation online (`WTD_REVOKE_NONE`); the pinned publisher thumbprint, chain validation and GitHub-hosted hash carry the trust instead. Unsigned preview CLIs cannot self-update and need a manual signed install. Release signing secrets are passed to `signtool` on its command line as before, so CI runners must keep process arguments private.

## Verification and links
- **Code / contracts:** `.github/workflows/release.yml` (`windows-cli`, `windows-app`, `publish` jobs), `.github/workflows/ci.yml` (`linux`, `windows` jobs), `scripts/release-manifest.py`, `scripts/check-release.py`, `scripts/stamp-version.sh`, `app-win/scripts/sign-windows.ps1`, `app-win/scripts/verify-updater-signature.mjs`, `app-win/scripts/updater-manifest.py`, `build.rs`, `src/update.rs`, `src/update_windows.rs`, `install.ps1`, `app-win/src-tauri/tauri.conf.json`
- **Tests:** `scripts/check-release.py` (workflow YAML/step checks, secret scoping, signing order, Tauri config, manifest generators, signature verifier and stamp tests; run in Linux CI); `install.ps1` PowerShell parser check on Windows CI; Rust unit tests `update::update_windows::tests` and `app-win/src-tauri` tests for the update lock/recheck/guard/rescan/notification fallback; frontend tests for persisted update state and report-driven refreshes; Windows CI job; Windows release job (added, not yet run with a real certificate or live GitHub release)
- **Tracker:** none
