# Windows

poo runs on Windows 11 x64 with the same engine, CLI, MCP server, TUI and safety rules as the
macOS build. The desktop app is a Tauri 2 app in `app-win/`.

## Install

**CLI** (per user, no administrator rights):

```powershell
irm https://poo.morajabi.com/install.ps1 | iex
```

It installs to `%LOCALAPPDATA%\Programs\poo-cli\bin\poo.exe`, verifies the SHA-256 from
`latest.json`, requires a valid Authenticode signature from a trusted publisher, checks that
the extracted and installed binary report exactly the manifest version, and adds that folder
to your user `PATH`. Set `POO_INSTALL_DIR` to choose another folder; set
`POO_WINDOWS_SIGNER_SHA1` to require a specific signer thumbprint. If the swap fails, the
previous binary is restored; if even that fails, the error names the kept previous binary.
If another `poo.exe` comes first on `PATH`, the installer prints a note saying so.

**Desktop app:** download the NSIS installer (`Poo_<version>_x64-setup.exe`) from the
releases page. It installs for the current user under `%LOCALAPPDATA%\Programs\Poo`, includes
its own `poo.exe` sidecar, creates Start Menu and desktop shortcuts and an uninstaller, and
does not join the machine-wide `PATH`. To use the bundled CLI in a new terminal, open
**Settings → General → Command-line tool in Terminal** and choose **Install command-line tool**;
this adds `%LOCALAPPDATA%\Programs\Poo\bin` to the user `PATH` and leaves a standalone
`poo.exe` already on `PATH` untouched. The app never deletes anything itself: every action
goes through its bundled CLI so the safety floor, guards and history stay in one place.
The app is single-instance: launching it again focuses the existing window and tray icon.

Releases without Authenticode keys are marked unsigned and are kept out of `latest.json`, so
they are never offered as automatic updates. The installer refuses an unsigned download, so
an unsigned preview zip must be unpacked and copied by hand.

## Updates

`poo update` (and the daily background check in a release build) downloads `latest.json`,
checks the zip's SHA-256, then verifies the extracted `poo.exe` with WinVerifyTrust: a valid
Authenticode signature from a trusted chain, and a signer thumbprint matching the one pinned
into the binary at build time (`POO_WINDOWS_SIGNER_SHA1`, set by the release workflow from
the signing certificate). A release build without a pinned thumbprint refuses to replace
itself. Unsigned preview builds therefore do not self-update; download a signed release and
install it manually.

**Desktop app updates.** The app updates itself through the signed Tauri 2 updater, separate
from the standalone CLI. `Settings > Updates > Check for updates` reads `latest-win.json` from
the latest GitHub release and shows whether a newer version is available. **Install update**
asks for confirmation and takes an exclusive update lock: it refuses while a clean, scan,
guard or another update is active, and rechecks for active work right before launching the
installer. It downloads the NSIS installer, verifies its Tauri updater signature and signed
version against the public key compiled into the app (`requireSignedVersion` is enabled, so a
manifest cannot pair a newer version with an older signed installer), and runs
the per-user installer, which replaces the app and its bundled `bin\poo.exe` sidecar and
restarts Poo. While the update lock is held, scans, confirmed cleans, schedule runs and the
guard refuse/defer and tray Quit waits. The update check request has a 30-second timeout and
the download a 10-minute timeout. The manifest is only published for a release with both a
valid Authenticode signature and a Tauri updater signature; unsigned preview installers
(renamed `*-setup-unsigned.exe`) are never offered as updates. A signed installer built
without the updater keys is published under its normal name with release notes saying
automatic updates are not configured for that release and no `latest-win.json`. A build
without an updater public key shows "not configured for automatic updates" and offers the
releases page instead. The `POO_APP_UPDATE_URL` test override is honoured by debug builds
only; release builds ignore it.

The binary swap happens next to the running `poo.exe` inside a uniquely named
`.poo-update-<pid>-<millis>` folder: the old binary is moved aside, the new one takes its
place, and a detached cleanup helper removes the old copy once the old process exits. If the
new copy cannot be placed, the old binary is restored; if restoring also fails, the update
folder is kept and the error names the previous binary so it can be moved back manually.
Cleanup-helper arguments are validated to point at `.poo-update-*`/`old-poo.exe` directly under
the running executable's folder; the folder is only removed after the old binary is gone.
On later updates, stale update folders older than an hour are swept, except a folder without
a working `poo.exe` or one that still holds both the new and old binaries.

## Where things live

| What | Location |
|---|---|
| Config | `%APPDATA%\poo\config.toml` |
| Mods | `%APPDATA%\poo\mods\` |
| State (report cache, history, graveyard, backups, logs) | `%LOCALAPPDATA%\poo\state\` |
| Standalone CLI | `%LOCALAPPDATA%\Programs\poo-cli\bin\poo.exe` |
| Desktop app and bundled CLI | `%LOCALAPPDATA%\Programs\Poo\bin\poo.exe` |

`POO_HOME`, `POO_CONFIG_DIR`, `POO_STATE_DIR` override these locations on every platform;
they are also how tests keep a throwaway profile.

## Safety on Windows

The same floor as macOS, written for Windows paths and never weakenable from config or mods:

- Never cleaned in any mode: drive roots, `%SystemRoot%` and its system directories, Program
  Files, Program Data, system volume folders, your profile's shell folders (Desktop,
  Documents, Downloads, Pictures, Videos, Music, ...), OneDrive and known cloud-sync roots,
  `AppData\Roaming`, `%LOCALAPPDATA%\Packages`, WSL and Docker data, credential folders
  (`.ssh`, `.gnupg`, `.aws`, `.kube`, `.azure`, `Microsoft\Credentials`, `NTUSER.DAT`), and
  poo's own config, state and install folders.
- Cleaned: ordinary folders inside your home or `%TEMP%`, and folders at least two levels
  below a root you configured (`poo roots add D:\dev`) on a non-boot local volume.
- Junctions, symbolic links, mount points and cloud placeholders are never followed while
  measuring or deleting. A cloud file is never forced to download. Deletion uses verified
  parent handles, refuses an item in use by another process, and only falls back to an
  in-place erase when a move into poo's graveyard is provably impossible because it is on
  another volume.
- Worktree removal and contents-only items stage their data first, with the same recovery
  and `poo gc` background reaper as macOS. `--trash` uses `IFileOperation` with recycle-only
  semantics (`FOF_ALLOWUNDO` without `FOFX_RECYCLEONDELETE`; a progress sink aborts unless
  the shell marks the item for recycling and verifies a recycled item was created). Before
  it runs, poo checks that the volume's Recycle Bin exists, is not disabled and can hold the
  item. Subst drives, UNC/device paths, reparse points, cloud placeholders and paths longer
  than 259 characters are refused; whenever recycling is not guaranteed the command fails
  with the item left in place.
- File identity, sizes and free space come from NTFS/Windows APIs. Long paths (over 260
  characters) are handled through extended-length paths internally.

`poo doctor` reports the tools, config/state paths and whether the scheduler is installed.

## Rules

The rules know about Windows: caches under `%LOCALAPPDATA%` and `%TEMP%` (npm, pnpm, pip,
uv, NuGet, .NET/VS caches, JetBrains, browsers' cache folders, Playwright/Cypress, crash dumps
and more), project outputs already shared with macOS/Linux (`target`, `node_modules`, `obj`,
`bin`, `dist`, `.next`, virtualenvs), and a conservative `windows.leftovers-local` rule for
folders of apps that no longer appear in the registry, marked check-first (`review`) and
kept out of plans. macOS-only rules (Xcode, simulators, Homebrew, Time Machine, `~/Library`
paths) are scoped out on Windows.

Mods and rules can declare `os = ["windows"]` (or `macos`, `linux`); see
[docs/mods.md](mods.md#platforms). Environment tokens that `poo` expands on Windows include
`%LOCALAPPDATA%`, `%APPDATA%`, `%TEMP%`, `%USERPROFILE%`, `%PROGRAMDATA%`, `%PROGRAMFILES%`
and `%SYSTEMROOT%`; an unresolved token never matches.

## Automation

- **Schedules:** per-user Task Scheduler task `\poo\poo-scheduler` runs `poo schedule tick`
  every 15 minutes while you are logged on. It needs no administrator rights and stores no
  password. Task Scheduler cannot carry another profile's environment, so scheduling is
  refused when `POO_HOME`, `POO_CONFIG_DIR` or `POO_STATE_DIR` is set, or when any profile
  selector (`APPDATA`, `LOCALAPPDATA`, `USERPROFILE`, `HOMEDRIVE`/`HOMEPATH` or an effective
  `HOME`) differs from the real Windows profile. The task description and marker carry a
  hash of the effective profile and executable; a foreign task, a moved executable or a
  mismatched action is refused instead of overwritten. Adding or enabling any schedule
  installs or updates the task automatically (and disabling all schedules removes it);
  `poo schedule install`, `uninstall` and `poo schedule remove` manage it explicitly and
  `POO_NO_SCHEDULER=1` stops automatic changes. The app's onboarding and Settings confirmation
  dialogs state this effect before adding or enabling a schedule. The low-disk guard works
  with the same presets as macOS. Notifications are a Windows balloon;
  if Windows hides them, the line goes to `%LOCALAPPDATA%\poo\state\scheduler.log`.
- **Low-disk guard in the app:** while the Poo desktop app runs in the tray it checks free space
  on your profile volume every 60 seconds (using the enabled `guard` schedule's
  `when_free_below` threshold, e.g. `5G` or `10%`). Below the threshold, when no clean or scan is
  running, no update is active, and at least 15 minutes passed since the last guard run, it runs
  the same `poo schedule run guard --json` path, then runs an incremental scan so the cached
  report reflects what was freed before notifying the UI to reload report, history and
  schedules. It posts a Windows notification about what was freed, in the app's selected
  language (all 11 locales). A calm low-space notification is posted once per crossing below
  `menubar.warn_below` when `menubar.notify` is enabled in config; `app.notify_cleans` and the
  schedule's `notify` flag control freed-space notifications. If a notification cannot be
  shown, the failure is recorded in `%LOCALAPPDATA%\poo\state\scheduler.log` and the tray
  tooltip keeps the message until a notification succeeds. `POO_NO_GUARD=1` disables the
  in-app loop for development. Schedule runs from the app (Settings **Run now** and the guard)
  are registered as active runs with a `POO_CANCEL_FILE` marker, so **Stop after this item**,
  tray **Quit** and update-busy checks wait for or cooperatively stop them; confirmed cleans
  and manual schedule runs are refused while the guard is running. The Task Scheduler task
  remains the path for schedules when the app is closed.
- **Open at login:** Settings offers a per-user startup entry under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Poo` pointing at the app executable. The
  app writes it only through `%SystemRoot%\System32\reg.exe` resolved from the Windows system
  directory (never `PATH` or the working folder), reads both `REG_SZ` and `REG_EXPAND_SZ`,
  treats a missing key/value as disabled, reports query/access-denied failures as errors, and
  removes only its own `Poo` value after checking it exists.
- **Hooks and agents:** `poo integration install all` discovers Claude Code, Codex,
  Antigravity, Cursor, OpenCode, Gemini CLI, Windsurf, Claude Desktop and a shared
  `.agents\skills` folder using their Windows config locations, writes the skill (with
  Windows wording) and registers the MCP server by full executable path. `poo hooks install`
  writes the same opt-in hooks; on Windows a hook runs the executable through Windows
  PowerShell `-NoProfile -EncodedCommand` (UTF-16LE base64 of `& '<exe>' hook agent-done
  --agent <agent>`), so paths with spaces, apostrophes, `$`, backticks and `%` work in cmd,
  PowerShell and Git Bash without shell interpolation. Commands over the Windows command-line
  limit are refused with a clear error. Uninstall recognises both this form and older quoted
  commands. `.cmd`/`.bat` tool shims are run safely without a free-form shell, and
  command-line tools are resolved from `PATH` only, never from the current folder.
- **File watching:** `poo watch` uses `ReadDirectoryChangesW` on Windows. Incremental
  rescans use the NTFS USN change journal when it is readable without elevation; otherwise
  they fall back to a full scan with the reason recorded by tracing. Nothing requires
  administrator rights.

## Development

Build and test on Windows 11 with Rust stable and Node 22+/pnpm for the app:

```powershell
cargo check --all-targets
cargo test --all-targets
cargo run --quiet -- mods validate --text
cargo run --quiet -- mods lint --core --text

cd app-win
pnpm install
pnpm test
pnpm build
pnpm tauri build --debug --no-bundle
```

Tests use throwaway `POO_HOME`/temp sandboxes and never touch the real profile. Some
Windows-only opt-in tests write a real Task Scheduler task or a Recycle Bin entry; run them
when you mean to and check they were cleaned up:

```powershell
$env:POO_TEST_TASK_SCHEDULER = '1'; cargo test --lib -- schedule
$env:POO_TEST_NOTIFY = '1'; cargo test --lib -- notification_when_opted_in
$env:POO_TEST_RECYCLE_BIN = '1'; cargo test --lib -- recycle_bin
```

Linux/macOS tests that depend on macOS-only rules or APIs are compiled only on macOS.

## Release

The `windows` CI job runs the full Rust test suite and rule validation. The `windows-cli`
release job builds `poo-x86_64-pc-windows-msvc.zip` and signs `poo.exe` with Authenticode
when `WINDOWS_CERT_PFX_BASE64` and `WINDOWS_CERT_PASSWORD` are set; without those secrets the
zip is uploaded as `poo-x86_64-pc-windows-msvc-unsigned.zip` and left out of `latest.json`.
The `windows-app` release job builds the Tauri app with the signed CLI staged as its sidecar,
imports the certificate into the runner's user certificate store, and runs one
`pnpm tauri build --bundles nsis` pass with a bundler `signCommand` that Authenticode-signs
the patched app executable, NSIS plugins, uninstaller and installer with the pinned signer
thumbprint. The Tauri CLI generates the updater `.sig` only after bundling returns, so it
covers the final signed installer; the workflow verifies the installer signature, signing
order, that the `.sig` is newer than the installer, and the final signature (including the
signed version) before publishing. Updater artifacts are produced when
`TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if set) and
`TAURI_UPDATER_PUBKEY` are configured alongside the certificate. The publish job uploads
`Poo_<version>_x64-setup.exe` and `latest-win.json` for a signed build with updater artifacts,
publishes a signed installer without `latest-win.json` when updater keys are missing (with a
release-note warning that automatic updates are not configured), or renames an unsigned
installer to `Poo_<version>_x64-setup-unsigned.exe` without an updater manifest. See
`app-win/README.md` for build details and `docs/releasing.md` for the secrets table.

## Live check on this machine

The debug build of the app was launched against an isolated throwaway profile with a
sandbox report, and the rendered WebView2 UI was inspected: first frame from the cached
report, the overview (plans and clean buttons), Browse navigation and Settings all render
and talk to the bundle through the typed commands; a second launch exits and focuses the
running instance. The clean dialog was also exercised live: preview (plan command), the
confirmation with the permanent-delete warning, the real clean of a sandbox `rust.target`
and the post-clean rescan all completed through the bundled CLI. Screenshots:
[overview](images/windows-overview.png), [browse](images/windows-browse.png),
[clean dialog](images/windows-clean-dialog.png), [clean result](images/windows-clean-result.png),
[settings](images/windows-settings.png). This was a debug build without a real Authenticode
certificate or signed updater; the clean-VM flow remains the release gate in
[windows-acceptance.md](windows-acceptance.md).

## Acceptance

A clean Windows 11 x64 VM checklist and the automated smoke script
(`scripts/windows-vm-acceptance.ps1`) are in [windows-acceptance.md](windows-acceptance.md).
Run it against each release installer; include the JSON report with the release evidence.

### VM run result

The first automated clean-VM run is recorded in
[docs/evidence/windows-vm-acceptance-2026-12-16](evidence/windows-vm-acceptance-2026-12-16/README.md):
Windows 11 LTSC (build 26100) under dockur/windows on Podman, local unsigned installer,
**5/5 checks passed** (silent per-user install, bundled CLI scan/clean/cancel, integration/hooks
status, uninstall preserving config). That run found the missing `VCRUNTIME140.dll` on a clean
LTSC image; the CLI and the desktop app now link the static C runtime (`.cargo/config.toml`).
