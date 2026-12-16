# Poo for Windows (`app-win`)

The Windows 11 desktop app: **Tauri 2 (Rust shell) + React + TypeScript + Vite + pnpm**, per
ADR-010. It is a CLI-only client (ADR-008): the React UI never deletes anything itself, it spawns
the bundled `poo.exe` through typed Tauri commands that build argv in Rust, streams stderr
progress and reads the cached `report.json` read-only.

The app covers the first-run onboarding flow, the main window sections (Overview, Browse,
Projects, Worktrees, Big Downloads, Elsewhere on this PC, Backups, History and Settings), the
clean dialog with cooperative cancel, the i18n groundwork, tests and a per-user NSIS installer.
Every screen talks to `poo.exe` through typed Rust commands; no shell, fs, dialog or HTTP plugin
is enabled.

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
| `poo_cancel(runId)` | Writes the cancel file of a running `clean`; returns `false` if that run already finished. |
| `poo_read_report()` | Reads `<state dir>/report.json` (or `null` when absent) read-only; never writes. |
| `poo_open_path(path)` | Accepts only local drive absolute paths (`C:\...`); a local `\\?\C:\...` prefix is stripped, `/` is normalized, and trailing separators are removed. Rejects UNC/device paths (`\\server\...`, `\\?\UNC\...`, `\\.\...`), other schemes, quotes, control characters, `..` components, wildcards, `:` beyond the drive and invalid filename characters. Reveals through the Shell API (`SHOpenFolderAndSelectItems`), never by passing path text to Explorer's command line. |
| `poo_config_show()` | `poo config show --json`, read-only. Used for the setup gate, cleaning settings, safety lists, backup/hook/update/telemetry prefs and project notes. |
| `poo_complete_setup()` | `poo setup --done --by "Poo for Windows" --json`. Fixed argv, no renderer input. |
| `poo_projects_ls()` / `poo_project_set(path, policy, note?)` | `poo projects ls --json`; `poo projects set <path> <policy> [--note=<text>] --yes --json`. `policy` is the typed `auto \| active \| stale \| protected` enum; path must be a local drive folder (or `~/...` config reference) that exists; the note is optional, at most 500 chars and single-line. The UI asks for confirmation before calling. |
| `poo_worktrees()` | `poo worktrees --json`, read-only. |
| `poo_roots_ls()` / `poo_root_add(path)` / `poo_root_rm(path)` | `roots ls --json`; `roots add <folder> --yes --json` after validation and an existing-directory check; `roots rm <root> --json` with the same path validation. |
| `poo_history(rebuilt?, limit?)` | `poo history -n <1..500> [--rebuilt] --json`, read-only cleans and rebuilt-items history. |
| `poo_backups_ls()` | `poo backups ls --json`. |
| `poo_backups_prune(ids?, olderThanDays?, all?, dryRun)` | `poo backups prune <ids...> \| --older-than <1..3650>d \| --all [--dry-run] --json`. Exactly one selection kind; ids are unique safe tokens; `--yes` is added by Rust only when `dryRun` is false. The UI confirms before calling with `dryRun: false`. |
| `poo_backups_restore(id, to?)` | `poo backups restore <id> [--to <folder>] --yes --json`. Id is a safe token; `to` must be an existing validated local folder. `--yes` is always added for this confirmed restore command. |
| `poo_schedule_ls()` / `poo_schedule_presets()` / `poo_schedule_log(limit?)` | Read-only schedule list, CLI presets and scheduler log (`limit` 1..200). |
| `poo_schedule_add_preset(preset)` | `poo schedule add <preset> --preset <preset> --yes --json`; `preset` is typed `nightly \| quick \| guard \| weekly`. |
| `poo_schedule_set_guard(enabled, whenFreeBelow, targetFree)` | Validates the threshold (`5G/10G/20G/30G`) and target (`10G/20G/30G/50G/100G`) against fixed allowlists, then adds/replaces the `guard` preset with `--preset guard --when-free-below ... --target-free ... --yes --json`; adds `schedule disable guard` when disabled. |
| `poo_schedule_enable(id)` / `poo_schedule_disable(id)` / `poo_schedule_remove(id)` / `poo_schedule_run(id, dryRun?)` | Validate the schedule id as a safe token; enable/run use typed args only, enable carries `--yes`, remove/disable carry no flags. The UI confirms every state change and a run. |
| `poo_schedule_install()` / `poo_schedule_uninstall()` | `poo schedule install --json` / `uninstall --json`; no arguments. UI confirms. |
| `poo_hooks_status()` / `poo_hooks_log(limit?)` | Read-only hook status/log. |
| `poo_hooks_install(agent)` / `poo_hooks_uninstall(agent)` | Typed `claude \| codex \| antigravity \| all`; install adds `--yes`, uninstall uses `--json`; UI confirms. |
| `poo_integration_status()` | Read-only integration targets/version. |
| `poo_integration_install(agent)` / `poo_integration_uninstall(agent)` | Typed agent enum (`claude`, `codex`, `antigravity`, `cursor`, `opencode`, `gemini`, `windsurf`, `claude-desktop`, `agents`, and `all` only for install). Install adds `--yes`; UI confirms. |
| `poo_rules_ls()` / `poo_rule_toggle(id, enabled)` | `rules ls --json`; `rules enable <id> --yes --json` or `rules disable <id> --json`. Rule id is a validated safe token; UI confirms. |
| `poo_set_config(key, value)` | Allowlisted `SettingKey` enum matched to CLI keys (`safety.auto_max_tier`, `agents.auto_clean_max_tier`, `scan.pace/hot_minutes/warm_days/idle_days/idle_hours/keep_recent_checkouts/landed_idle_hours/worktree_idle_hours/pr_lookup`, `updates.check/auto`, `telemetry.enabled`, `hints.enabled`, `hooks.on_agent_done/remove_landed_worktrees/notify`, `backup.*` booleans, budget options, prune days). Every value is validated in Rust and normalized before `config set <key> <value> --yes --json`. Unknown keys are rejected by serde. |
| `poo_config_list_edit(list, entry, add)` | Typed `SafetyList` (`keep \| check_first \| disposable`) mapped to `safety.*`; `entry` must be `bucket:<token>`, `rule:<token>`, `tag:<token>`, a `~/` or local drive path/glob without `..`, control characters, quotes or a leading `-`. Builds `config add\|rm <key> <entry> --yes --json`. |
| `poo_check_updates()` | `poo update --check --json`, read-only version check (does not install). |
| `poo_login_item_get()` / `poo_login_item_set(enabled)` | Reads or writes only the per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Poo` value pointing at this app executable through `reg.exe` with fixed arguments (no shell). The UI confirms before changing it. No path comes from the renderer. |

There is still no generic `poo_run` or free-form argument command. The renderer can reach only
the typed commands above; `config edit`, mods, bucket editing/removal, plan overrides, `ask`,
`prompt`, `watch`, `hint`, `mods`, `update` (install) and `gc`, plus `--root`, `--cancel-file`,
`--text` and caller-supplied `--json`, remain unreachable. Every builder appends `--json` itself
and spawns without a shell. The new commands add no plugins or capabilities; the capability file
is unchanged (`core:event:allow-listen`/`allow-unlisten` only).

### Timeouts

`poo --version` is bounded to 5 seconds, plan previews to 60 seconds, scans to 30 minutes and
cleans to 6 hours. A timed-out child is killed and the command rejects with `kind: "timeout"`; the
UI shows the error instead of hanging. Normal cancellation remains cooperative through the cancel
file, so a clean is never killed between items.

### Cooperative cancel

Every `clean` invocation gets a fresh app-managed file
`%TEMP%\poo-app-cancel\<runId>.cancel`, passed via the `POO_CANCEL_FILE` environment variable (the
CLI also accepts `--cancel-file`). `poo_cancel` creates that file; the CLI checks it between
items, finishes the current item, returns `cancelled: true` with the completed results and exits.
The app **never kills the process mid-item** (apart from the timeout above).

Run bookkeeping is race-free: `begin_clean_run` checks the active map and inserts the run under one
mutex before touching any file, rejects a duplicate active run id without side effects, and
returns an RAII guard that removes the cancel file and active entry on normal completion, error,
timeout or panic. Cleanup removes the cancel file while holding the lock and only when the
generation token still matches, so an older guard can never delete a newer run's marker or a
pending cancel request.

If the tray's **Quit** is clicked while a clean is running, the app asks every active clean to
cancel cooperatively, hides the main window and **stays alive until the active clean finishes**,
then exits. It does not impose a quit timeout and never closes the CLI's stdout/stderr pipes while
the child is still writing, so a long item cannot hit a broken pipe. OS shutdown/logoff is not
handled specially; a clean killed that way may be interrupted between items.

## Tray, window and lifecycle

- Tray icon (`icons/tray.png` at runtime from the embedded window icon) with menu **Show Poo**,
  **Scan Now** and **Quit**. Left-click (or double-click) shows and focuses the main window.
- **Scan Now** shows the window and emits `poo://scan-now`; the UI starts the same scan as the
  header button.
- Closing the main window hides it to the tray (`WindowEvent::CloseRequested` is prevented);
  the app stays running until **Quit**.
- **Quit** requests cooperative cancellation for active runs (see above) then exits.
- The window opens at 1120×740 with a 900×560 minimum, standard Windows decorations, centred.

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
  routines (nightly cleanup and low-disk guard toggles applied through schedule commands),
  and a ready step showing what Poo found, with **Skip setup** available throughout and **Run
  setup again** in Settings. Finishing runs `poo_complete_setup` and starts a scan. Windows has
  no Full Disk Access step; that is explained in the flow.
- **Projects:** lists `poo projects ls` (falling back to report projects on error), with kind,
  path, status/branch/dirty/merged, size, note from config, Show in Explorer, and a policy
  selector (auto/active/stale/protected) plus optional note. Policy and note changes are
  confirmed in a dialog before the typed command runs.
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
  confirmation) and About (CLI/version/folders). Every mutating control routes through a
  confirmation dialog; every successful read has loading/error/empty states.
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
- Windows-only strings live in the `windows.*` namespace (`src/i18n/windows/en.json`,
  `pt-BR.json`); locales without a Windows bundle fall back to English. Add new UI text there in
  both languages (the source-key test fails on missing keys or mismatched placeholders).
  Relative ages (`formatAge`) use the `windows.age*` keys with the active translator instead of
  hardcoded English; the remaining locales still fall back to English for the Windows namespace.
- `detectLocale()` maps `navigator.language` (e.g. `pt`, `pt-BR`, `zh-CN`, `zh-TW`) to a catalog,
  defaulting to English. The choice is persisted in `localStorage`.
- The base screens use the shared catalog for tier/status/bucket/plan names, descriptions and
  common labels, and the Windows namespace for new shell labels. Full translation of every
  screen and the remaining 9 Windows-namespace locales is Phase 5.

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
- Not done in this slice: Authenticode signing, the Tauri updater plugin/endpoints, clean-VM
  install verification (ADR-009), a custom WebView2-missing HTML message (the NSIS bootstrapper
  covers install-time).

### Release CI steps needed (workflow edits are owned by the release work, not this slice)

1. Set up Node 26 + pnpm 11 and the Rust MSVC toolchain on `windows-latest`.
2. Build the CLI: `cargo build --release --bin poo` (the `windows` CI job already runs root
   tests); stage `poo/poo.exe` for `poo-x86_64-pc-windows-msvc.zip` as the release manifest
   expects.
3. Copy `target/release/poo.exe` to `app-win/src-tauri/resources/bin/poo.exe`.
4. `cd app-win && pnpm install --frozen-lockfile && pnpm test && pnpm tauri build`.
5. Upload `app-win/src-tauri/target/release/bundle/nsis/Poo_<version>_x64-setup.exe` together
   with the CLI zip and manifest (`scripts/release-manifest.py` builds the `latest` assets and
   sha256 maps per the lead's note). Sign the CLI, the app exe, the sidecar and the installer
   with Authenticode when keys exist (Tauri supports certificate thumbprint / signCommand in the
   bundle config); configure the Tauri updater signing keys and never publish an unsigned
   auto-update.
6. Optional CI check: run `cargo test` in `app-win/src-tauri` and `pnpm test`/`pnpm build` in
   `app-win`; no NSIS install on a clean VM yet.

## Verification (run in this worktree on Windows 11, 2026-12-16, after the parity slice)

| Command | Result |
| --- | --- |
| `cd app-win && pnpm install` | ok, lockfile generated (pnpm 11.21.0) |
| `pnpm build` (`tsc --noEmit && vite build`) | ok; JS bundle 1,015.69 kB (308.71 kB gzip), CSS 32.51 kB |
| `pnpm test` | 9 files, **94 tests passed** (includes section, onboarding and settings tests) |
| `cd src-tauri && cargo test` | **41 tests passed** (lib), 0 failed (34 base + 7 new typed-command/validation/login-item tests) |
| `pnpm tauri build --debug --no-bundle` | ok; `src-tauri/target/debug/poo-app.exe` built |
| `pnpm tauri build --debug` (base slice) | ok; debug NSIS installer was produced before this slice; not re-run after these changes |
| Generated NSIS script inspection | `installer.nsi` includes `nsis/hooks.nsh`; `bin\poo.exe` copied; install mode `currentUser`; `allowDowngrades` checked by the template |

The debug installer contains the placeholder sidecar (development build); a release build was
not run here because the real release sidecar is produced by the release pipeline and
`build.rs` intentionally refuses to bundle the placeholder. The installer was not executed on
the host (clean-VM verification remains per ADR-009); the built Vite app was not launched in a
WebView2 window in this session.

## Notes and gaps

- **Not implemented in this slice (remaining macOS parity gaps):**
  - App-side low-disk free-space polling/notification (`LowDiskGuard.swift` in the macOS app)
    is not implemented; the guard runs only through the Windows Task Scheduler `guard` preset
    once the scheduler task is installed. Tray/window notifications are not present (no
    notification plugin was added).
  - No native folder picker: dev folders and restore destinations are validated text/path
    inputs. `manage_url` actions in Elsewhere are displayed but only local folders can be
    revealed; no URL opener command exists.
  - Tauri updater/install flow is not implemented; Settings only runs the CLI read-only
    `poo update --check` and shows the result, with update-check/auto toggles in config.
  - Buckets/mods editing, custom schedule creation beyond presets + guard thresholds,
    `backup enforce`, launcher/MCP configuration, live `poo watch` sync and the menu-bar panel
    are not exposed. Rules support search and enable/disable only.
  - Backups restore is offered for file backups only (stash/branch restore is not a CLI
    feature); prune supports ids, older-than-days and all.
  - `safety` entries using glob `rule:` patterns (e.g. `rule:rust.*`) are rejected by the
    client-side allowlist even though the CLI accepts them.
  - Text size uses CSS `zoom` on `#root` with width/height compensation; it was not visually
    verified in a real WebView2 window.
- Integration with a real built `poo.exe` sidecar was not exercised end-to-end here: the root
  CLI and tests were being modified concurrently by other agents and the root workspace was
  left untouched. Rust command construction/validation is unit-tested and the frontend tests
  mock the Tauri adapter; the debug app binary was built, not launched in a window.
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
- The Windows namespace is complete in `en` and `pt-BR` for every screen added in this slice;
  the other 9 locales still fall back to English for `windows.*` keys.
