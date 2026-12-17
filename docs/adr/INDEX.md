# Decision index

> Statuses: `proposed` | `accepted` | `superseded` | `refuted` | `deprecated` | `stale`

| ID | File | Short description | Status | Superseded by | Issues / scope |
| :--- | :--- | :--- | :--- | :--- | :--- |
| ADR-001 | [ADR-001-platform-boundary-windows.md](./ADR-001-platform-boundary-windows.md) | Compile-time platform modules and cfg-selected backends for Windows | `accepted` | - | `windows-port`, `platform` |
| ADR-002 | [ADR-002-windows-safety-floor.md](./ADR-002-windows-safety-floor.md) | Windows safety floor and the single configured-root exception | `accepted` | - | `windows-port`, `safety` |
| ADR-003 | [ADR-003-rule-os-scoping.md](./ADR-003-rule-os-scoping.md) | Optional `os` scoping field on mods and rules | `accepted` | - | `windows-port`, `rules` |
| ADR-004 | [ADR-004-path-identity-and-json.md](./ADR-004-path-identity-and-json.md) | Windows path display, input normalization, item identity and JSON schema | `accepted` | - | `windows-port`, `paths` |
| ADR-005 | [ADR-005-windows-deletion-reparse-recycle-bin.md](./ADR-005-windows-deletion-reparse-recycle-bin.md) | Handle-relative Windows deletion, graveyard and Recycle Bin | `accepted` | - | `windows-port`, `deletion` |
| ADR-006 | [ADR-006-usn-journal-fallback.md](./ADR-006-usn-journal-fallback.md) | Best-effort USN journal with full-scan fallback and ReadDirectoryChangesW watch | `accepted` | - | `windows-port`, `scan` |
| ADR-007 | [ADR-007-task-scheduler-profile.md](./ADR-007-task-scheduler-profile.md) | Per-user Task Scheduler task and profile-conflict guard | `accepted` | - | `windows-port`, `scheduler` |
| ADR-008 | [ADR-008-tauri-cli-client-and-cancel.md](./ADR-008-tauri-cli-client-and-cancel.md) | Tauri app as CLI-only client and cooperative cancel file | `accepted` | - | `windows-port`, `app` |
| ADR-009 | [ADR-009-windows-release-signing.md](./ADR-009-windows-release-signing.md) | Windows release assets, per-user install, signing and updater | `accepted` | - | `windows-port`, `release` |
| ADR-010 | [ADR-010-tauri-react-desktop-stack.md](./ADR-010-tauri-react-desktop-stack.md) | Tauri 2 + React + TypeScript + Vite + pnpm desktop stack | `accepted` | - | `windows-port`, `app` |
