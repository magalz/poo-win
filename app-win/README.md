# Poo for Windows (`app-win`)

The Windows 11 desktop app: **Tauri 2 (Rust shell) + React + TypeScript + Vite + pnpm**, per
ADR-010. It is a CLI-only client (ADR-008): the React UI never deletes anything itself, it spawns
the bundled `poo.exe` through typed Tauri commands that build argv in Rust, streams stderr
progress and reads the cached `report.json` read-only.

The app covers the first-run onboarding flow, the main window sections (Overview, Browse,
Projects, Worktrees, Big Downloads, Elsewhere on this PC, Backups, History and Settings), the
clean dialog with cooperative cancel, full localization in 11 locales, tests and a per-user NSIS
installer. Every screen talks to `poo.exe` through typed Rust commands; no shell, fs, dialog or
HTTP plugin is exposed to the renderer. The Tauri updater, notification and single-instance
plugins are registered in Rust only, and the native folder picker is a typed Rust command.

## Requirements

- Windows 11 x64 (WebView2 is present; the installer carries the bootstrapper as a fallback)
- Rust 1.100+ with the MSVC toolchain
- Node 26+ and pnpm 11+

## Commands

Run from `app-win/`:

| Command | What it does |
| --- | --- |
| `pnpm install` | Installs frontend/CLI dependencies from `pnpm-lock.yaml`. |
| `pnpm dev` | Vite dev server on `http://localhost:5173` (used by `pnpm tauri dev`). |
| `pnpm build` | `tsc --noEmit && vite build` into `dist/`. |
| `pnpm test` | Vitest (jsdom) unit and component tests. |
| `pnpm typecheck` | `tsc --noEmit`. |
| `pnpm tauri dev` | Runs the desktop app against the Vite dev server. |
| `pnpm tauri build` | Release build of the app + NSIS installer. Requires the sidecar (see below). |
| `pnpm tauri build --debug` | Debug app + NSIS installer; works with the dev placeholder sidecar. |
| `pnpm i18n:export` | Regenerates `src/i18n/locales/*.json` from `app/Resources/*.xcstrings`. |
| `cargo test` (in `src-tauri/`) | Rust unit tests for the shell. |

The crate in `src-tauri/` has its own `[workspace]` so it is **not** part of the repository
root workspace; root `cargo test --all-targets` stays fast and unchanged.

## Layout

```
app-win/
  package.json, pnpm-lock.yaml, vite.config.ts, tsconfig.json
  scripts/export-i18n.mjs          exports the Swift string catalogs to flat JSON bundles
  src/                             React + TypeScript UI
    api.ts                         the only module that calls Tauri (mockable adapter)
    model.ts, data.ts, browse.ts, format.ts, itemText.ts, theme.ts, textScale.ts
    store.tsx                      app state: report, config, onboarding, scan, clean dialog/run, selection, filters
    i18n/                          catalogs (11 locales), windows namespace, t() helper, provider
    components/                    Sidebar, Header, Overview, Browse, ItemInspector, CleanDialog,
                                   Projects, Worktrees, BigDownloads, Elsewhere, Backups, History,
                                   Onboarding, Settings, ConfirmDialog...
    fixtures/report.json           report fixture mirroring the JSON contract
    __tests__/                     model, format, browse, i18n, Overview, Browse, clean safety,
                                   app shell and section/onboarding/settings tests
  src-tauri/
    Cargo.toml, build.rs, tauri.conf.json, capabilities/default.json
    nsis/hooks.nsh                 moves the per-user install to %LOCALAPPDATA%\Programs\Poo
    icons/                         icon.ico, 32/128/256 PNGs and tray.png generated from docs/images/icon.png
    resources/bin/                 sidecar destination (poo.exe is not committed)
    src/
      main.rs                      windows entry point (no console in release)
      lib.rs                       Tauri builder, tray, hide-on-close, quit flow
      cli.rs                       typed argv builders, validation, CLI discovery, error/stderr parsing
      paths.rs                     state/config/home dir rules mirroring the CLI's Windows logic
      process.rs                   direct spawn, CREATE_NO_WINDOW, stderr line streaming, stdout capture
      commands.rs                  poo_status, run_scan, run_plan_preview, run_clean_confirmed,
                                   poo_cancel, poo_read_report, poo_open_path
      extra.rs                     typed reads/actions for projects, worktrees, roots, backups,
                                   history, settings, schedules, hooks, integrations, rules and
                                   the per-user Windows login item
      update.rs                    signed Tauri updater check/install commands and progress events
      guard.rs                     low-disk guard background thread, notifications and status
```

## CLI binary resolution

`commands.rs::resolve_cli` searches, in order, using the first usable file (a regular file that
is not the build-time placeholder marker):

1. `POO_BIN` environment variable (development, tests, power users)
2. `<resource dir>/bin/poo.exe` (installed app: `%LOCALAPPDATA%\Programs\Poo\bin\poo.exe`)
3. `<exe dir>/poo.exe`, `<exe dir>/bin/poo.exe` (release/portable layouts)
4. `<exe dir>/../../../../target/{debug,release}/poo.exe` (dev build of the CLI in the repo root)
5. `<cwd>/target/{debug,release}/poo.exe` and `<cwd>/../target/{debug,release}/poo.exe`
6. `PATH` entries: `poo.exe`, `poo`

If nothing is found the app does not fail to start: `poo_status` returns `cliFound: false` and
`run_scan` rejects with `{ kind: "missing", message, hint }`, which the UI shows instead of the
Overview.

### Sidecar in development and releases

`tauri.conf.json` maps `resources/bin/poo.exe` to `bin/poo.exe` in the bundle. Tauri validates at
build time that the resource exists. `build.rs` writes a tiny `POO_SIDECAR_PLACEHOLDER` marker to
`src-tauri/resources/bin/poo.exe` **only for debug builds** when no real CLI is present, so
`cargo build`, `cargo test` and `pnpm tauri dev` work without it. `resolve_cli` rejects the
placeholder and falls through to `POO_BIN` / `target/debug/poo.exe` / `PATH`. There is no build
environment escape hatch: release builds always fail when the sidecar is missing or still the
placeholder.

Release builds (`cargo build --release` / `pnpm tauri build`) **fail in `build.rs`** if the sidecar
is missing or still the placeholder. Before a release build:

```powershell
# from the repository root
cargo build --release --bin poo
Copy-Item target\release\poo.exe app-win\src-tauri\resources\bin\poo.exe -Force
cd app-win
pnpm install --frozen-lockfile
pnpm tauri build
```

The debug build in this slice bundles the placeholder; do not ship it. The installed layout is:

```
%LOCALAPPDATA%\Programs\Poo\
  poo-app.exe
  bin\poo.exe          (sidecar; refuses self-update because of \Programs\Poo\)
  uninstall.exe
```

The Tauri updater must replace the app and `bin\poo.exe` together; a standalone CLI install
(`%LOCALAPPDATA%\Programs\poo-cli\bin\poo.exe`) updates itself separately.

## Native command surface

All commands are implemented in Rust; no shell, fs or dialog plugin is enabled. The capability
`capabilities/default.json` grants only `core:event:allow-listen` and `core:event:allow-unlisten`
to the `main` window. Tray and window behaviour is Rust-side; the renderer cannot call shell, fs,
window, tray or menu APIs. The production CSP is `default-src 'self'; script-src 'self';
style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src ipc: http://ipc.localhost`
(`devCsp` adds the Vite websocket origin for `pnpm tauri dev`).

| Command | Behaviour |
| --- | --- |
| `poo_status()` | `cliFound`, `cliPath`, `cliVersion`, `appVersion`, config/state/report/home dirs, platform. Never fails when the CLI is missing. |
| `run_scan(full?, runId?)` | Builds `poo scan --progress --json [--full]` in Rust. No roots or extra flags are accepted. Spawns directly with `POO_CLIENT=app`, `POO_AGENT=0`, null stdin and `CREATE_NO_WINDOW`. Emits `poo://stderr` `{runId, line}` and `poo://exit` `{runId, code}`; resolves with `{runId, code, stdout, parsed}`. |
| `run_plan_preview(plan, mode?)` | Builds `poo plan <known-plan> [mode flag] --json`. Plan ids are restricted to `quick`, `stale`, `deep`, `emergency`; `mode` is the typed `safe | in-use | dangerous` enum. |
| `run_clean_confirmed(plan?, ids?, mode, dryRun, trash?, runId?)` | Builds `poo clean --plan <known-plan> ...` or `poo clean <ids...> ...` plus `--progress --json`. `--yes` is added inside Rust only for real cleans (`dryRun: false`); `--dry-run` is added for previews. Mode flags come only from the typed `mode` (`--include-in-use` / `--dangerously-include-protected`); `--trash` only when requested. Item ids must match `^[A-Za-z0-9._:-]+$` (no leading `-`), be at most 256 characters, at most 1000 per clean and unique. Pass exactly one of `plan` or `ids`. Rejects with `PooError {kind, message?, hint?, output?}`; stdout is attached as `output` so `partial` clean results survive. |
| `poo_cancel(runId)` | Writes the cancel file of a running `clean`, schedule run or background guard clean; returns `false` if that run already finished. |
| `poo_read_report()` | Reads `<state dir>/report.json` (or `null` when absent) read-only; never writes. |
| `poo_open_path(path)` | Accepts only local drive absolute paths (`C:\...`); a local `\\?\C:\...` prefix is stripped, `/` is normalized, and trailing separators are removed. Rejects UNC/device paths (`\\server\...`, `\\?\UNC\...`, `\\.\...`), other schemes, quotes, control characters, `..` components, wildcards, `:` beyond the drive and invalid filename characters. Reveals through the Shell API (`SHOpenFolderAndSelectItems`), never by passing path text to Explorer's command line. |
| `poo_config_show()` | `poo config show --json`, read-only. Used for the setup gate, cleaning settings, safety lists, backup/hook/update/telemetry prefs and project notes. |
| `poo_complete_setup()` | `poo setup --done --by "Poo for Windows" --json`. Fixed argv, no renderer input. |
| `poo_projects_ls()` / `poo_project_set(path, policy, note?)` | `poo projects ls --json`; `poo projects set <path> <policy> [--note=<text>] --yes --json`. `policy` is the typed `auto \| active \| stale \| protected` enum; path must be a local drive folder (or `~/...` config reference) that exists; the note is optional, at most 500 chars and single-line. An explicit empty note sends `--note=` and clears the saved note (with policy `auto` and no note the project entry is removed); omitting `note` leaves an existing note untouched. The UI asks for confirmation before calling. |
| `poo_worktrees()` | `poo worktrees --json`, read-only. |
| `poo_roots_ls()` / `poo_root_add(path)` / `poo_root_rm(path)` | `roots ls --json`; `roots add <folder> --yes --json` after validation and an existing-directory check; `roots rm <root> --json` with the same path validation. |
| `poo_history(rebuilt?, limit?)` | `poo history -n <1..500> [--rebuilt] --json`, read-only cleans and rebuilt-items history. |
| `poo_backups_ls()` | `poo backups ls --json`. |
| `poo_backups_prune(ids?, olderThanDays?, all?, dryRun)` | `poo backups prune <ids...> \| --older-than <1..3650>d \| --all [--dry-run] --json`. Exactly one selection kind; ids are unique safe tokens; `--yes` is added by Rust only when `dryRun` is false. The UI confirms before calling with `dryRun: false`. |
| `poo_backups_restore(id, to?)` | `poo backups restore <id> [--to <folder>] --yes --json`. Id is a safe token; `to` must be an existing validated local folder. `--yes` is always added for this confirmed restore command. |
| `poo_schedule_ls()` / `poo_schedule_presets()` / `poo_schedule_log(limit?)` | Read-only schedule list, CLI presets and scheduler log (`limit` 1..200). |
| `poo_schedule_add_preset(preset)` | `poo schedule add <preset> --preset <preset> --yes --json`; `preset` is typed `nightly \| quick \| guard \| weekly`. The CLI's `schedule add` refreshes the scheduler agent automatically, so adding a preset with any enabled schedule installs or updates the Windows Task Scheduler task. |
| `poo_schedule_set_guard(enabled, whenFreeBelow, targetFree)` | When enabling, validates the threshold (`5G/10G/20G/30G`) and target (`10G/20G/30G/50G/100G`) against fixed allowlists, then adds/replaces the `guard` preset with `--preset guard --when-free-below ... --target-free ... --yes --json`. When disabling, it first reads `poo schedule ls --json`; a missing `guard` is a successful no-op and an existing `guard` is disabled without adding or enabling it first, with disable/read failures returned as errors. |
| `poo_schedule_enable(id)` / `poo_schedule_disable(id)` / `poo_schedule_remove(id)` / `poo_schedule_run(id, dryRun?, runId?)` | Validate the schedule id as a safe token; enable/run use typed args only, enable carries `--yes`, remove/disable carry no flags. `run` is registered in the active-run map with a `POO_CANCEL_FILE` marker like a confirmed clean (including non-dry-run real cleans), so `poo_cancel(runId)`, tray Quit and update-busy checks treat it as active; the UI confirms every state change and run and offers a cooperative stop while a run is in progress. |
| `poo_schedule_install()` / `poo_schedule_uninstall()` | `poo schedule install --json` / `uninstall --json`; no arguments. UI confirms. |
| `poo_hooks_status()` / `poo_hooks_log(limit?)` | Read-only hook status/log. |
| `poo_hooks_install(agent)` / `poo_hooks_uninstall(agent)` | Typed `claude \| codex \| antigravity \| all`; install adds `--yes`, uninstall uses `--json`; UI confirms. |
| `poo_integration_status()` | Read-only integration targets/version. |
| `poo_integration_install(agent)` / `poo_integration_uninstall(agent)` | Typed agent enum (`claude`, `codex`, `antigravity`, `cursor`, `opencode`, `gemini`, `windsurf`, `claude-desktop`, `agents`, and `all` only for install). Install adds `--yes`; UI confirms. |
| `poo_rules_ls()` / `poo_rule_toggle(id, enabled)` | `rules ls --json`; `rules enable <id> --yes --json` or `rules disable <id> --json`. Rule id is a validated safe token; UI confirms. |
| `poo_set_config(key, value)` | Allowlisted `SettingKey` enum matched to CLI keys (`safety.auto_max_tier`, `agents.auto_clean_max_tier`, `scan.pace/hot_minutes/warm_days/idle_days/idle_hours/keep_recent_checkouts/landed_idle_hours/worktree_idle_hours/pr_lookup`, `updates.check/auto`, `telemetry.enabled`, `hints.enabled`, `hooks.on_agent_done/remove_landed_worktrees/notify`, `backup.*` booleans, budget options, prune days). Every value is validated in Rust and normalized before `config set <key> <value> --yes --json`. Unknown keys are rejected by serde. |
| `poo_set_config_batch(updates)` | Takes a list of `{key, value}` setting pairs. Every pair is validated with the same `SettingKey`/value rules before any command runs, so an invalid later value writes nothing; valid batches still run `config set` sequentially, and the UI reloads the saved config and reports a partial-save warning if a command fails mid-batch. |
| `poo_config_list_edit(list, entry, add)` | Typed `SafetyList` (`keep \| check_first \| disposable`) mapped to `safety.*`; `entry` must be `bucket:<token>`, `rule:<token>`, `tag:<token>`, a `~/` or local drive path/glob without `..`, control characters, quotes or a leading `-`. Builds `config add\|rm <key> <entry> --yes --json`. |
| `poo_check_updates()` | `poo update --check --json`, read-only version check (does not install). |
| `poo_login_item_get()` / `poo_login_item_set(enabled)` | Reads or writes only the per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Poo` value pointing at this app executable through `reg.exe` resolved absolutely from `GetSystemDirectoryW()` (`%SystemRoot%\System32\reg.exe`, never `PATH` or the current folder) with fixed arguments (no shell). The query parser handles both `REG_SZ` and `REG_EXPAND_SZ`; a missing key/value is a typed disabled status, while spawn, access-denied or malformed-output failures return an error that the UI shows (and the checkbox stays disabled). Removing runs a query first, is a no-op when already absent, deletes only when present and verifies removal without matching localized stderr text. The UI confirms before changing it. No path comes from the renderer. |
| `poo_pick_folder(title?)` | Native Windows folder picker (`IFileOpenDialog`, `FOS_PICKFOLDERS`) through a typed Rust command; returns the selected absolute path or `null` on cancel. The title is a short control-free label capped at 80 characters. Used by dev-folder inputs and the backup restore destination. |
| `check_app_update()` | Checks the signed Tauri updater endpoint (`latest-win.json`) without downloading, with a 30-second request timeout. Returns a typed state: `available` (version, notes), `upToDate`, `notConfigured`, or `error`; never throws for network/missing-key conditions. Requires a signed version (`requireSignedVersion: true`); the update endpoint override `POO_APP_UPDATE_URL` (https only) is honoured by debug/test builds only and ignored by release builds (`POO_RELEASE_BUILD=1` or any non-debug build). `POO_UPDATER_PUBKEY_NOT_CONFIGURED`/empty pubkey reports `notConfigured`. |
| `install_app_update()` | Takes an exclusive update lock atomically, refuses with `kind: "busy"` while a clean, scan, guard or another update is active, downloads and verifies the pending signed update, rechecks for active work right before launching the installer, emits `poo://update-progress` `{downloaded, total, done}`, and refuses with `kind: "unavailable"` when the build has no updater key. The check uses a 30-second timeout; the download is bounded by a 10-minute timeout. The Tauri NSIS installer handles the swap and restarts the app; `bin\poo.exe` is replaced with the app. While the lock is held, scans, confirmed cleans, schedule runs and the guard refuse/defer and tray Quit waits. |
| `poo_guard_status()` | Read-only snapshot `{freeBytes, totalBytes, lowDisk, lastRunAt, lastFreedBytes, lastStatus}` published by the background low-disk guard. |
| `poo_set_notification_strings(strings)` | Receives the translated guard notification/tray templates for the selected UI language (allowlisted keys, non-empty, at most 500 characters). The backend falls back to built-in English templates when the shell has not pushed strings yet. |

There is still no generic `poo_run` or free-form argument command. The renderer can reach only
the typed commands above; `config edit`, mods, bucket editing/removal, plan overrides, `ask`,
`prompt`, `watch`, `hint`, `mods`, `update` (install) and `gc`, plus `--root`, `--cancel-file`,
`--text` and caller-supplied `--json`, remain unreachable. Every builder appends `--json` itself
and spawns without a shell. The capability file is unchanged
(`core:event:allow-listen`/`allow-unlisten` only): the updater and notification plugin commands
are not granted to the renderer, so only these Rust commands trigger them.

### Timeouts

`poo --version` is bounded to 5 seconds, plan previews to 60 seconds, scans to 30 minutes and
cleans to 6 hours. A timed-out child is killed and the command rejects with `kind: "timeout"`; the
UI shows the error instead of hanging. Normal cancellation remains cooperative through the cancel
file, so a clean is never killed between items.

### Cooperative cancel

Every `clean` invocation, including real `schedule run` cleans started from Settings and by the
background guard, gets a fresh app-managed file
`%TEMP%\poo-app-cancel\<runId>.cancel`, passed via the `POO_CANCEL_FILE` environment variable (the
CLI also accepts `--cancel-file`). `poo_cancel` creates that file; the CLI checks it between
items, finishes the current item, returns results and exits. The app **never kills the process
mid-item** (apart from the timeout above).

Run bookkeeping is race-free: `begin_clean_run` checks the active map and inserts the run under one
mutex before touching any file, rejects a duplicate active run id without side effects, and
returns an RAII guard that removes the cancel file and active entry on normal completion, error,
timeout or panic. Cleanup removes the cancel file while holding the lock and only when the
generation token still matches, so an older guard can never delete a newer run's marker or a
pending cancel request.

If the tray's **Quit** is clicked while a clean, schedule run or guard clean is running, the app asks every active run to
cancel cooperatively, hides the main window and **stays alive until the active clean finishes**,
then exits. It does not impose a quit timeout and never closes the CLI's stdout/stderr pipes while
the child is still writing, so a long item cannot hit a broken pipe. OS shutdown/logoff is not
handled specially; a clean killed that way may be interrupted between items.

## Tray, window and lifecycle

- Single instance: `tauri-plugin-single-instance` focuses the existing window when the app is
  launched again, so a second tray icon and background guard never start. It is registered first
  in the Rust builder; tests never call `run()` so they are unaffected.
- Tray icon (`icons/tray.png` at runtime from the embedded window icon) with menu **Show Poo**,
  **Scan Now** and **Quit**. Left-click (or double-click) shows and focuses the main window.
  The tooltip shows free space (and a low-space note) refreshed by the guard tick.
- **Scan Now** shows the window and emits `poo://scan-now`; the UI starts the same scan as the
  header button.
- Closing the main window hides it to the tray (`WindowEvent::CloseRequested` is prevented);
  the app stays running until **Quit**.
- **Quit** requests cooperative cancellation for active runs (see above) then exits.
- The window opens at 1120×740 with a 900×560 minimum, standard Windows decorations, centred.

### Low-disk guard

While the app runs in the tray, a Rust background thread (`guard.rs`) ticks every 60 seconds
(disabled by `POO_NO_GUARD` for tests/development). Each tick reads free/total bytes on the
profile volume with `GetDiskFreeSpaceExW`, runs the fixed read-only commands
`poo config show --json` and `poo schedule ls --json` through the hardened process runner, and
parses `menubar.notify`, `menubar.warn_below`, `app.notify_cleans` and the `guard` schedule.

- When the `guard` schedule is enabled with `when_free_below`, free space is below the parsed
  threshold (`5G`, `10%`, decimals and `B`/`I` suffixes supported), no clean/scan/guard run is
  active, and at least 15 minutes passed since the last guard run, it runs
  `poo schedule run guard --json` as a registered active run with its own cancel file and
  guard flag, then runs `poo scan --progress --json` so the cached `report.json` reflects what
  was freed before it emits `poo://report-changed` and `poo://guard-status`. The UI reloads the
  cached report and refreshes History and Schedules; the guard posts a notification when
  something was freed and notifications are enabled.
- Low-space crossing notifications follow the macOS `LowDiskGuard.swift` rule: `menubar.notify`
  posts one calm note per crossing below `menubar.warn_below`, re-armed after recovery above the
  threshold plus 2 GB.
- Notifications use `tauri-plugin-notification` from Rust with templates sent from the UI
  locale (all 11 locales ship them in `src/i18n/windows/*.json`). If showing one fails, the
  failure is logged and appended to `%LOCALAPPDATA%\poo\state\scheduler.log`, and the tray
  tooltip keeps the message as a fallback until a later notification succeeds instead of being
  overwritten by the next tooltip update. Threshold parsing, due/busy logic, crossing,
  localized bodies, fallback tooltips, schedule/config parsing and a live
  `GetDiskFreeSpaceExW` read are unit-tested.
- The guard run and rescan run under a guard busy flag that excludes clean, schedule and update
  starts; dropping the flag (including on panic in unwinding test builds) clears the active
  state, and the guard run's cancel file is cleaned through its RAII guard.

## UI behaviour

- **First frame:** the store calls `poo_status` and `poo_read_report`; a cached report renders
  immediately. If there is no cached report (or it is older than 30 minutes) and the CLI exists,
  a scan starts automatically. A fresh cached report is not re-scanned until asked.
- **Scan:** `api.runScan()` (`run_scan` builds `scan --progress --json`); `event: "progress"` stderr lines update the header
  status (`phase · files · items`, elapsed time, detail path); the parsed stdout report replaces
  the view. A full scan (`--full`) falls back to an incremental scan when an older CLI answers
  `usage`. Errors (with the CLI's hint) appear in a dismissible banner; the previous report stays.
- **Overview:** whole-disk breakdown bar and clickable legend (not in use / in use / check first
  & kept / other files / free), the **Clean Not in Use…** action (disabled or replaced by
  "Nothing to clean" when the stale plan is empty), plan cards for quick / stale / deep with
  bytes and item counts, Preview and Clean buttons (disabled when the plan is empty or a scan or
  clean is running), not-in-use areas and largest items, warnings footnotes.
- **Browse:** search (name or path), status chips, bucket/tier filters, sort by size, age, tier
  or name, group by bucket & group, status or none, collapsible-free dense grouped rows with
  checkboxes, select-not-in-use per group, a persistent inspector (tier explanation, path,
  size/frees, comes-back, files, last-used, project, agent, rebuild, rule, why, safeguards,
  risks, children) and a selection bar that opens the clean dialog for the selected items with
  the required risk flag (`--include-in-use` / `--dangerously-include-protected`).
- **Clean dialog:** previews what the plan would clean (`poo plan <id>`), then **Dry run**
  (`dryRun: true`) or **Clean** (`dryRun: false`). It shows the permanent-deletion / Trash wording
  up front, per-item risks and safeguards, and the items skipped in the current mode. Selection
  cleans start in the safe mode with a visible mode picker up to the risks the selected items
  need (safe / in use / protected); dangerous mode requires a separate acknowledgement checkbox
  before Clean is enabled and never auto-escalates. Plan previews use the typed mode to fetch
  the matching preview. While loading or after a failed preview, Clean and Dry run are disabled;
  actions are only enabled when the preview succeeded and has items. While running it shows
  `clean-progress` lines and a **Stop after this item** button that writes the cancel file.
  Results (done, cancelled, failed, dry-run) stay in the dialog; dry-run `would-clean` entries are
  successes, not failures, and an empty clean result `{freed_bytes:0, results:[]}` renders
  cleanly. After a real clean the cached report is reloaded and a scan refreshes the view.
  Dialogs trap focus, focus their container on open and restore focus when closed.
- **Onboarding:** shown on first run when there is no cached report or `setup.completed_at` is
  unset (unless skipped locally or the CLI is missing). Steps: welcome, dev folders (lists
  `poo roots ls`, adds a typed folder path via `poo_root_add`, removes roots after confirmation),
  routines (nightly cleanup and low-disk guard toggles; the schedule list is refreshed on entry
  and again before deciding, so **Back** and turning a routine off disable the schedules that are
  currently enabled instead of relying on an early snapshot; existing custom guard thresholds
  are preserved by enabling the existing schedule rather than replacing it), and a ready step
  showing what Poo found, with **Skip setup** available throughout and **Run setup again** in
  Settings. Continuing from routines shows a confirmation dialog listing each schedule change
  and explaining that adding or enabling schedules also installs or updates the Windows Task
  Scheduler task (and that disabling all schedules removes it); schedule/agent state is
  refreshed afterwards. Entering Ready starts a scan automatically when there is no report or
  the cached report is stale. Finishing runs `poo_complete_setup` and starts a scan. Windows
  has no Full Disk Access step; that is explained in the flow.
- **Projects:** lists `poo projects ls` (falling back to report projects on error), with kind,
  path, status/branch/dirty/merged, size, note from config, Show in Explorer, and a policy
  selector (auto/active/stale/protected) plus optional note. Policy and note changes are
  confirmed in a dialog before the typed command runs; clearing the note sends an explicit
  empty note (`--note=`), which clears it in config (and removes an `auto` project entry when
  no policy/note remains), and the saved note is reloaded after the command.
- **Worktrees:** grouped read-only listing from `poo worktrees` with branch, dirty/merged,
  agent, policy, status, age, tier and size, plus Show in Explorer; loading/error/empty states.
- **Big Downloads:** groups report items marked check-first + redownload, expands details
  (get it back, last used, notes, path), supports group/item checkboxes and opens the existing
  CleanDialog for the picked items with the mode picker and risks/safeguards flow.
- **Elsewhere on this PC:** report-only items (never cleanable), with bucket, reason, size and
  Show in Explorer; no clean action is offered.
- **Backups:** lists `poo backups ls` with budget/retention summary, kind, source/ref, age and
  files/size; per-item and bulk Prune require a confirmation dialog; Prune older than 30 days
  and Restore (with an optional destination folder) are confirmed and run through typed
  commands. Open folder reveals the backup directory.
- **History:** read-only history from `poo history --json` with a **Came back** tab using
  `--rebuilt`; shows freed bytes, time, actor, path/rule/tier and rebuild details.
- **Settings:** tabs for General (theme, text size with CSS zoom persisted locally, language,
  dev folders, start on login with confirmation, update check and update toggles, telemetry,
  config/state folders, Run setup again), Cleaning (auto tiers, scan windows, PR lookup, three
  safety lists with add/remove, backup and safety settings), Schedules (scheduler install /
  uninstall, list with enable/disable/run/remove, preset add buttons, guard thresholds,
  scheduler log), Hooks & agents (integration status/install/uninstall, hooks
  status/install/remove, hook mode, hook log), Rules (search and enable/disable with
  confirmation) and About (CLI/version/folders). Dev-folder and login-item reads show loading
  states and errors; the login-item error keeps its checkbox disabled instead of showing a
  false "off". Multi-setting Cleaning/Backup saves validate every draft value before sending
  anything (frontend mirror plus the Rust batch allowlist), use one typed batch command for
  multiple changes, reload the config on failure and report that some settings may not have
  changed. Most mutating backend controls route through a confirmation dialog; the exceptions
  are local display preferences (theme, text size, language, applied immediately),
  onboarding's **Add folder**, **Skip setup** and **Finish & scan**. Schedules refresh their
  list and scheduler-agent status after every change; adding/enabling a schedule states in the
  confirmation dialog that it may install or update the Windows Task Scheduler task, and a
  running schedule can be stopped cooperatively with **Stop after this item**. Text reads and
  data-backed lists show loading/error states and empty states where they apply.
  In **Updates**, **Check for updates** calls the signed Tauri updater check and shows
  available / up-to-date / not-configured / error states. When an update is available,
  **Install update** asks for confirmation, is disabled while a clean or scan is active
  (the backend also refuses with `busy` while clean, scan, guard or update is active), shows
  download progress from `poo://update-progress`, and restarts into the installed version.
  Update state (`appUpdate`, `installingUpdate`, progress) lives in the store, so switching
  views or Settings tabs does not lose an in-progress install. **Check CLI updates** keeps the read-only
  `poo update --check --json` check for the standalone CLI.
- **Folder picker:** dev-folder inputs (Settings and onboarding) and the backup restore
  destination have a **Browse…** button backed by the native Windows folder dialog.
- **Theme and accessibility:** system/light/dark theme via CSS variables, `prefers-color-scheme`
  and `prefers-reduced-motion`; semantic buttons/inputs/selects, `aria-current`, `aria-pressed`,
  `aria-label`s, focus-visible outlines, `role="alert"` errors and `role="status"` progress.

## i18n

- `scripts/export-i18n.mjs` reads `app/Resources/Localizable.xcstrings` and `Core.xcstrings` and
  writes `src/i18n/locales/<locale>.json` for all 11 locales (en, de, es, fr, it, ja, ko, pt-BR,
  ru, zh-Hans, zh-Hant), keyed by the English source string. Core entries win on duplicate keys.
  Plural entries are exported as `{one, other}` objects and `translate()` picks a form from
  `vars.count`/`vars.n` (simple one/other handling; no locale-specific plural categories yet).
  Printf placeholders (`%@`, `%lld`, …) are left untouched in catalog strings; Windows UI code
  uses only `{name}` interpolation and avoids printf-keyed catalog entries.
- Windows-only strings live in the `windows.*` namespace with a bundle for every supported
  locale (`src/i18n/windows/{en,de,es,fr,it,ja,ko,pt-BR,ru,zh-Hans,zh-Hant}.json`). Add new UI
  text in all 11 files; the source-key and completeness tests fail on missing keys or mismatched
  placeholders. Entries whose English text also exists in the shared exported catalogs reuse
  those translations; the rest are translated directly.
- `detectLocale()` maps `navigator.language` (e.g. `pt`, `pt-BR`, `zh-CN`, `zh-TW`) to a catalog,
  defaulting to English. The choice is persisted in `localStorage`.
- The base screens use the shared catalog for tier/status/bucket/plan names, descriptions and
  common labels, and the Windows namespace for shell labels.

Regenerate after changing the Swift catalogs: `pnpm i18n:export`.

## Installer and bundling

- `bundle.targets: ["nsis"]`, `bundle.windows.nsis.installMode: "currentUser"` (per-user, no
  admin; `RequestExecutionLevel user`), `allowDowngrades: false`, `webviewInstallMode:
  downloadBootstrapper` (`silent: true`): Windows 11 ships WebView2, so the installer downloads
  the small bootstrapper only when it is missing; embed/offline runtime can be selected later
  for offline deployments.
- Start-menu folder `Poo`, installer icon `icons/icon.ico`, languages English + Portuguese (BR),
  no language selector.
- `nsis/hooks.nsh` moves the install to `%LOCALAPPDATA%\Programs\Poo` (Tauri's per-user default
  is `%LOCALAPPDATA%\Poo`). This matches the bundled CLI's self-update guard (`\Programs\Poo\`)
  and the hook points the uninstaller at the same directory. The generated `installer.nsi` was
  inspected: resources copy `bin\poo.exe`, shortcuts and the uninstaller use `$INSTDIR`.
  Known limitation: Tauri's NSIS template always shows the directory page, so a directory chosen
  there is overridden by the hook. Tauri v2 exposes no option to disable that page without a
  custom template; the installer ignores the choice and installs to `Programs\Poo`. The hook
  removes the old default directory only when empty (`RMDir` without `/r`), never with files in
  it. If the default ever moves to `%LOCALAPPDATA%\Poo`, the CLI self-update guard in
  `src/update.rs` (outside `app-win`) must accept both paths.
- Icons were generated from `docs/images/icon.png` (512×512) with Pillow: `icon.ico` (16–256),
  `32x32.png`, `128x128.png`, `128x128@2x.png` (256), `icon.png`, `tray.png` (32) — committed.
- Not done in this slice: clean-VM install verification (ADR-009) and a custom
  WebView2-missing HTML message (the NSIS bootstrapper covers install-time).
- **Updater:** `tauri.conf.json` sets `bundle.createUpdaterArtifacts: true` and
  `plugins.updater.requireSignedVersion: true` (rejects downgrades to older signed artifacts
  paired with a forged manifest version) and `plugins.updater.endpoints` to
  `https://github.com/morajabi/poo/releases/latest/download/latest-win.json`. The committed
  `plugins.updater.pubkey` is the sentinel `POO_UPDATER_PUBKEY_NOT_CONFIGURED`; a release build
  overrides it (and the app version) with `--config src-tauri/updater.conf.json`, generated by
  the release job from `TAURI_UPDATER_PUBKEY`. Without that key the app reports
  "not configured" and never downloads anything. The Tauri signing key
  (`TAURI_SIGNING_PRIVATE_KEY`, optional `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`) signs the
  installer `.sig` after bundling finishes, with the release version bound into the signature's
  trusted comment (Tauri writes the version from the merged config during `tauri build`); the workflow disables updater
  artifacts when the key, the public key or the Authenticode certificate is missing, and the
  publish job then omits `latest-win.json`. A signed installer built without updater keys is
  still published under its normal name, with release notes saying automatic updates are not
  configured for that release. `POO_APP_UPDATE_URL` overrides the endpoint only in debug/test
  builds (https only); release builds ignore it.
- **Release job `windows-app`** in `.github/workflows/release.yml`: builds and signs the CLI,
  stages it as the sidecar, stamps the app version, runs `pnpm test`, imports the Authenticode
  certificate once into `Cert:\CurrentUser\My` (secrets are scoped to that step), generates
  `updater.conf.json` with `windows.certificateThumbprint` and `windows.signCommand` pointing
  at `app-win/scripts/sign-windows.ps1`, and runs a single
  `pnpm tauri build --bundles nsis --ci --config src-tauri/updater.conf.json`. During that one
  bundling pass Tauri patches and signs `poo-app.exe` through the custom sign command, signs
  the NSIS plugins, uninstaller and installer through the same command, then generates the
  updater `.sig` from the final signed installer. The verify step checks the installer
  Authenticode signature and pinned thumbprint, checks the signing log shows `poo-app.exe`
  signed before the installer, requires the `.sig` to be newer than the installer and verifies
  the final bytes with `app-win/scripts/verify-updater-signature.mjs` including the signed
  version; a cleanup step removes the temporary certificate. It uploads `app-windows` containing
  `Poo_<version>_x64-setup.exe` and, when updater signing is enabled, its `.sig`. The `publish`
  job re-verifies the downloaded installer's updater signature and generates `latest-win.json`
  through `app-win/scripts/updater-manifest.py` (version, notes, `pub_date`,
  `platforms.windows-x86_64` with `signature` and the versioned installer URL) for a signed
  build with updater artifacts, or renames the installer to
  `Poo_<version>_x64-setup-unsigned.exe` and warns; `latest-win.json` is never published for an
  unsigned installer. Secrets needed: `WINDOWS_CERT_PFX_BASE64`,
  `WINDOWS_CERT_PASSWORD`, `TAURI_SIGNING_PRIVATE_KEY`,
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (if the key is password-protected) and
  `TAURI_UPDATER_PUBKEY`. `scripts/check-release.py` validates the job/step invariants.

### Release CI

The `windows-app` job owns the app build. It stamps the root CLI version, builds and signs the
CLI with the imported Authenticode certificate (no PFX on argv), stages the sidecar, patches
`app-win/src-tauri/Cargo.toml` and passes the version, pubkey, signed-version requirement and
signing command through `app-win/src-tauri/updater.conf.json`, then runs one
`tauri build --bundles nsis` pass so signing during bundling happens before the updater `.sig`
is generated. The publish job verifies the final artifact/signature pair, handles
`latest-win.json`, checksums and unsigned-preview renaming. A clean-VM install test is still
manual.

## Verification (run in this worktree on Windows 11, 2026-12-16, after the review fixes)

| Command | Result |
| --- | --- |
| `pnpm build` (`tsc --noEmit && vite build`) | ok; JS bundle 1,290.57 kB (383.39 kB gzip), CSS 32.51 kB |
| `pnpm test` | 10 files, **110 tests passed** (adds dialog focus trap, onboarding schedule confirmation/refresh/toggle-off/custom-threshold/Ready-scan, schedule run cooperative stop, Settings batch validation/partial reload, project note clear, login-item error, refreshed scheduler state; i18n completeness in all 11 locales) |
| `cd src-tauri && cargo test` | **62 tests passed** (adds throwaway-key login-item registry tests, guarded schedule-run cancel/quit-wait fake-CLI tests, guard-disable no-op tests and config batch validation) |
| `cargo check` (in `src-tauri`) | ok |
| `pnpm tauri build --debug --no-bundle --ci` | ok; `src-tauri/target/debug/poo-app.exe` built |
| `cargo test --lib ops` (root) | ok; project note set/preserve/clear/auto-remove test passed |
| `cargo test --all-targets` (root) | ok; all unit and integration suites passed |
| Manual CLI check (throwaway `POO_CONFIG_DIR`) | `poo projects set <dir> protected --note=keep --yes --json` wrote the note and `--note=` cleared it to `note: null` |

The debug installer contains the placeholder sidecar (development build); a release build was
not run here because the real release sidecar is produced by the release pipeline and
`build.rs` intentionally refuses to bundle the placeholder. The installer was not executed on
the host (clean-VM verification remains per ADR-009); the built Vite app was not launched in a
WebView2 window in this session.

## Notes and gaps

- **Not implemented / remaining parity gaps:**
  - `manage_url` actions in Elsewhere are displayed but only local folders can be revealed; no
    allowlisted external-URL opener command exists.
  - Buckets/mods editing, custom schedule creation beyond presets + guard thresholds,
    `backup enforce`, launcher/MCP configuration, live `poo watch` sync and the menu-bar panel
    are not exposed. Rules support search and enable/disable only.
  - Backups restore is offered for file backups only (stash/branch restore is not a CLI
    feature); prune supports ids, older-than-days and all.
  - `safety` entries using glob `rule:` patterns (e.g. `rule:rust.*`) are rejected by the
    client-side allowlist even though the CLI accepts them.
  - Text size uses CSS `zoom` on `#root` with width/height compensation; it was not visually
    verified in a real WebView2 window.
- Integration with a real release `poo.exe` sidecar was not exercised end-to-end in a running
  WebView2 window. The root CLI tests and a throwaway-profile CLI check of project-note clearing
  ran here, Rust command construction/validation is unit-tested, and the frontend tests mock
  the Tauri adapter; the debug app binary was built, not launched in a window.
- **Signed updater:** not live-tested against a real `latest-win.json`, signed installer or
  install-and-restart cycle; the release workflow and real-certificate signing steps were not
  run on CI here. A local debug `tauri build --debug --bundles nsis` with a harmless logging
  `signCommand` and a throwaway Tauri signing key was used to confirm the order: `poo-app.exe`
  is signed before the NSIS plugins/uninstaller/installer, the installer sign call sees no
  `.sig` yet, the `.sig` is written afterwards, and the verifier accepts the final installer
  with its signed version. `check_app_update` maps states via unit-tested pure functions; the
  plugin check/install path compiled only. `POO_APP_UPDATE_URL` override policy,
  `requireSignedVersion` config, signature verification and `notConfigured` behavior are
  unit/script tested; live GitHub release publishing was not run.
- **Low-disk guard:** the background loop, tray tooltip, WinRT notification display and
  notification-failure fallback were not observed live in a running WebView2/tray session; the
  pure logic, localized templates, fallback tooltip selection, fake-CLI guard-run rescan,
  `GetDiskFreeSpaceExW` read and CLI JSON parsing are unit-tested. The macOS-style
  `menubar.notify`/`menubar.warn_below` config keys are read from `poo config show` (there is
  no Windows UI toggle for those two keys yet).
- **Schedules and login item:** the app tests and fake-CLI tests cover confirmation, refreshed
  scheduler status, cancel-file/quit waiting and guard disable no-op behavior, but no real Task
  Scheduler task was installed/uninstalled or real `Run\Poo` entry changed by the tests. Login
  item tests create and delete a uniquely named `HKCU\Software\poo-test-<pid>-*` key with
  `reg.exe`; the production `Run\Poo` value is untouched.
- **Single instance:** compiles and is registered first; a manual two-instance launch was not
  performed here.
- **Folder picker:** `IFileOpenDialog` compiles and title validation is tested; the dialog was
  not interactively exercised in a running app.
- **Translations:** the Windows locale bundles, including the new guard notification/tray
  templates and updated guard/scheduler/update-busy copy, are complete in all 11 locales
  (keys/placeholders validated by tests) but were not reviewed by native speakers; entries
  overlapping the shared Swift catalogs reuse those translations.
- **Debug bundling:** `pnpm tauri build --debug` without updater keys needs
  `--config '{"bundle":{"createUpdaterArtifacts":false}}'` (or the release job's config
  override) because `createUpdaterArtifacts` is enabled in `tauri.conf.json`.
- `poo_open_path` uses the Windows Shell API only; other platforms return `unsupported` (tests
  run on Windows). Validation and path normalization are covered by unit tests; opening a real
  Explorer window is not asserted in tests.
- `build.rs` placeholder is written into the ignored `src-tauri/resources/bin/poo.exe` during
  debug builds; release builds fail loudly if it is still there. The former
  `POO_SIDECAR_ALLOW_PLACEHOLDER` escape hatch is removed.
- The renderer-side contract adapters tolerate the overview shape of `poo scan --json` without
  `--progress` (compact `top_items`, no `schema`; items are not cleanable), the minimal clean
  result `{freed_bytes:0, results:[]}`, and plan previews with missing optional fields.
- The JS bundle includes all 11 locale catalogs eagerly (~50–80 kB each); code-splitting the
  non-default locales is a Phase 5/performance follow-up if startup size matters.
- The Windows namespace is complete in all 11 locales (`en`, `de`, `es`, `fr`, `it`, `ja`, `ko`,
  `pt-BR`, `ru`, `zh-Hans`, `zh-Hant`) with no English fallback for existing keys.
