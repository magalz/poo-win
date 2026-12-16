# Poo for Windows (`app-win`)

The Windows 11 desktop app: **Tauri 2 (Rust shell) + React + TypeScript + Vite + pnpm**, per
ADR-010. It is a CLI-only client (ADR-008): the React UI never deletes anything itself, it spawns
the allowlisted `poo.exe` through a narrow set of Tauri commands, streams stderr progress and
reads the cached `report.json` read-only.

This is the Phase 4 base slice: shell window + tray, CLI runner with cooperative cancel, cached
report loading, Overview and Browse, the i18n groundwork, tests and a per-user NSIS installer.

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
    model.ts, browse.ts, format.ts, itemText.ts, theme.ts
    store.tsx                      app state: report, scan, clean dialog/run, selection, filters
    i18n/                          catalogs (11 locales), windows namespace, t() helper, provider
    components/                    Sidebar, Header, Overview, Browse, ItemInspector, CleanDialog...
    fixtures/report.json           report fixture mirroring the JSON contract
    __tests__/                     model, format, browse, i18n, Overview, Browse, app shell tests
  src-tauri/
    Cargo.toml, build.rs, tauri.conf.json, capabilities/default.json
    nsis/hooks.nsh                 moves the per-user install to %LOCALAPPDATA%\Programs\Poo
    icons/                         icon.ico, 32/128/256 PNGs and tray.png generated from docs/images/icon.png
    resources/bin/                 sidecar destination (poo.exe is not committed)
    src/
      main.rs                      windows entry point (no console in release)
      lib.rs                       Tauri builder, tray, hide-on-close, quit flow
      cli.rs                       command allowlist, arg validation, CLI discovery, error/stderr parsing
      paths.rs                     state/config/home dir rules mirroring the CLI's Windows logic
      process.rs                   direct spawn, CREATE_NO_WINDOW, stderr line streaming, stdout capture
      commands.rs                  poo_status, poo_run, poo_cancel, poo_read_report, poo_open_path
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
`poo_run` rejects with `{ kind: "missing", message, hint }`, which the UI shows instead of the
Overview.

### Sidecar in development and releases

`tauri.conf.json` maps `resources/bin/poo.exe` to `bin/poo.exe` in the bundle. Tauri validates at
build time that the resource exists. `build.rs` writes a tiny `POO_SIDECAR_PLACEHOLDER` marker to
`src-tauri/resources/bin/poo.exe` **only for debug builds** when no real CLI is present, so
`cargo build`, `cargo test` and `pnpm tauri dev` work without it. `resolve_cli` rejects the
placeholder and falls through to `POO_BIN` / `target/debug/poo.exe` / `PATH`.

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
`capabilities/default.json` grants only `core:event:default`, `core:window:default` and
`core:tray:default` to the `main` window.

| Command | Behaviour |
| --- | --- |
| `poo_status()` | `cliFound`, `cliPath`, `cliVersion`, `appVersion`, config/state/report/home dirs, platform. Never fails when the CLI is missing. |
| `poo_run(args, json?, runId?)` | Validates `args` against the allowlist, appends `--json` unless `json: false` or `--text` is given, spawns directly with `POO_CLIENT=app`, `POO_AGENT=0`, null stdin and `CREATE_NO_WINDOW`. Emits `poo://stderr` `{runId, line}` per stderr line and `poo://exit` `{runId, code}`. Resolves with `{runId, code, stdout, parsed}`; rejects with `PooError {kind, message?, hint?, output?}` mirroring `PooCLI.Failure` (stdout is attached as `output` so `partial` clean results survive). |
| `poo_cancel(runId)` | Writes the cancel file of a running `clean`; returns `false` if that run already finished. |
| `poo_read_report()` | Reads `<state dir>/report.json` (or `null` when absent) read-only; never writes. |
| `poo_open_path(path)` | Validates an absolute local path and reveals it in Explorer (`/select,` for a file); rejects `scheme://` virtual items and relative paths. |

Allowed subcommands: `ask, backups, buckets, catalog, clean, config, doctor, growth, history, ls,
mods, overview, plan, projects, prompt, roots, rules, scan, schedule, setup, show, worktrees`.
`update` (the bundled CLI must not self-update; ADR-008), `ui`, `watch`, `mcp`, `hint` and `free`
are refused. Arguments are bounded, free of control characters, and spawned without a shell, so
there is no interpolation. Unknown/oversized arguments fail with `kind: "usage"`.

### Cooperative cancel

Every `clean` invocation gets a fresh app-managed file
`%TEMP%\poo-app-cancel\<runId>.cancel`, passed via the `POO_CANCEL_FILE` environment variable (the
CLI also accepts `--cancel-file`). `poo_cancel` creates that file; the CLI checks it between
items, finishes the current item, returns `cancelled: true` with the completed results and exits.
The app **never kills the process mid-item**. The cancel file and the active run entry are removed
when the process exits. If the tray's **Quit** is clicked while a clean is running, the app writes
the cancel file for every active run and waits up to 10 seconds for the CLI to finish before
exiting the app; the CLI child itself is never terminated, so an item that takes longer keeps
running to completion on its own.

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
- **Scan:** `poo_run(["scan", "--progress"])`; `event: "progress"` stderr lines update the header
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
  (`clean … --dry-run --progress`) or **Clean** (`clean --plan … --yes --progress`, or selected
  ids plus `--yes`). While running it shows `clean-progress` lines and a **Stop after this item**
  button that writes the cancel file. Results (done, cancelled, failed, dry-run) stay in the
  dialog; after a real clean the cached report is reloaded and a scan refreshes the view.
- **Placeholders:** Projects, Worktrees, Big Downloads, Backups and Settings show a "coming in a
  later phase" card; Settings also lists the resolved CLI/version and config/state/report paths.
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

## Verification (run in this worktree on Windows 11, 2026-12-16)

| Command | Result |
| --- | --- |
| `cd app-win && pnpm install` | ok, lockfile generated (pnpm 11.21.0) |
| `pnpm build` (`tsc --noEmit && vite build`) | ok; `dist/assets/index-*.js` 890.61 kB (281 kB gzip), CSS 24.10 kB |
| `pnpm test` | 7 files, **66 tests passed** |
| `cd src-tauri && cargo test` | **25 tests passed** (lib), 0 failed (also runs the `cmd.exe` process/env/exit test) |
| `pnpm tauri build --debug --no-bundle` | ok; `src-tauri/target/debug/poo-app.exe` built |
| `pnpm tauri build --debug` | ok; NSIS downloaded (`nsis-3.13`, `nsis_tauri_utils-0.6.1`) and `src-tauri/target/debug/bundle/nsis/Poo_0.1.0_x64-setup.exe` (2.81 MiB) produced |
| Generated NSIS script inspection | `installer.nsi` includes `nsis/hooks.nsh`; `bin\poo.exe` copied; install mode `currentUser`; `allowDowngrades` checked by the template |

The debug installer contains the placeholder sidecar (development build); a release build was
not run here because the real release sidecar is produced by the release pipeline and
`build.rs` intentionally refuses to bundle the placeholder. The installer was not executed on
the host (clean-VM verification remains per ADR-009); the built Vite app was not launched in a
WebView2 window in this session.

## Notes and gaps

- `poo_run` with `json: false` simply omits `--json`; commands whose text output is the point
  should pass `--text` themselves.
- `poo_open_path` uses `explorer.exe` with a raw `/select,"<path>"` argument on Windows only;
  other platforms return `unsupported` (tests run on Windows).
- `build.rs` placeholder is written into the ignored `src-tauri/resources/bin/poo.exe` during
  debug builds; release builds fail loudly if it is still there.
- The JS bundle includes all 11 locale catalogs eagerly (~50–80 kB each); code-splitting the
  non-default locales is a Phase 5/performance follow-up if startup size matters.
- The base UI covers Overview, Browse and placeholders; Projects, Worktrees, Big Downloads,
  Backups, Settings, schedule, mods/catalog and full i18n are later phases.
