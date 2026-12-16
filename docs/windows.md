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
does not join the machine-wide `PATH`. The app never deletes anything itself: every action
goes through its bundled CLI so the safety floor, guards and history stay in one place.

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
  mismatched action is refused instead of overwritten. `poo schedule install`, `uninstall`
  and `poo schedule remove` manage it; `POO_NO_SCHEDULER=1` stops automatic changes. The
  low-disk guard works with the same presets as macOS. Notifications are a Windows balloon;
  if Windows hides them, the line goes to `%LOCALAPPDATA%\poo\state\scheduler.log`.
- **Hooks and agents:** `poo integration install all` discovers Claude Code, Codex,
  Antigravity, Cursor, OpenCode, Gemini CLI, Windsurf, Claude Desktop and a shared
  `.agents\skills` folder using their Windows config locations, writes the skill (with
  Windows wording) and registers the MCP server by full executable path. `poo hooks install`
  writes the same opt-in hooks; on Windows a hook invokes the executable through Windows
  PowerShell (`-NoProfile -Command "& '...'"`) so paths with spaces and apostrophes work in
  cmd, PowerShell and Git Bash. `.cmd`/`.bat` tool shims are run safely without a free-form
  shell, and command-line tools are resolved from `PATH` only, never from the current folder.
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
The desktop installer and its signed Tauri updater are added in a later phase; see
`app-win/README.md` for the build steps and `docs/releasing.md` for secrets.
