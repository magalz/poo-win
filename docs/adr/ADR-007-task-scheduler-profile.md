---
id: ADR-007
title: "Per-user Task Scheduler task with profile-conflict guard"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, scheduler]
---

# ADR-007: Per-user Task Scheduler task with profile-conflict guard

## Context
`src/schedule.rs` installs one launchd agent per user (`com.morajabi.poo.scheduler`) running `poo schedule tick` every 900 seconds, with `due_at` handling missed wakes and a conflict guard (`plan_agent`/`agent_state`) refusing temporary or overridden config profiles on every entry point. Windows equivalents differ in lifecycle and credentials; the port must run scheduled cleanups without admin and without storing passwords.

## Options considered
1. **Windows service:** Runs reliably before login, but requires admin installation and a service identity, contradicting the per-user, no-admin design.
2. **Startup folder script or custom background daemon:** No Task Scheduler registration, but adds process lifecycle management and does not provide a 15-minute cadence across logons.
3. **Per-user Task Scheduler task in `\poo\` running `poo schedule tick` every 15 minutes:** Uses the OS scheduler, needs no stored password or admin, and can mirror the existing profile-conflict rules.

## Decision
Create a per-user Task Scheduler task under `\poo\` (task `poo-scheduler`) that runs `poo schedule tick` every 15 minutes as the current user, with no stored password and no admin requirement. The task is registered through COM as the interactive user (`TASK_LOGON_INTERACTIVE_TOKEN`, least privilege), hidden, repeating indefinitely. Refuse explicit install, removal and takeover as well as automatic sync when the profile is temporary or uses an overridden config/state location. Because the Task Scheduler task cannot carry another profile's environment, Windows refuses any profile with `POO_HOME`, `POO_CONFIG_DIR` or `POO_STATE_DIR` set. The task's description carries a hash of the profile environment, and a marker in state records the installed executable, environment and task path; any mismatch is refused rather than overwritten. Honor `POO_NO_SCHEDULER` analogously to `POO_NO_LAUNCHD`. Notifications use a short-lived hidden window and `Shell_NotifyIconW` balloon (no shell, no AUMID registration), falling back to a line in `scheduler.log` when Windows rejects or hides them. Keep due-time and DST calculations pure and unit-testable.

## Consequences
- **Positive:** Scheduled cleanups work per user without elevation or credentials, and test sandboxes cannot overwrite the real user's task.
- **Negative / risks:** Tasks only run while the user session exists and Task Scheduler policy can throttle them; toast delivery depends on Windows notification settings.

## Verification and links
- **Code / contracts:** `src/schedule.rs` (`LABEL`, `due_at`, `plan_agent`, `plan_agent_windows`, `windows_agent_state_at`, `sync_agent`), `src/task_scheduler.rs` (`TaskSpec`, `install_task`, `uninstall_task`, `notify`), `src/platform/`
- **Tests:** `tests/schedule.rs`, `src/schedule.rs` planner/marker tests, `src/task_scheduler.rs` pure tests and opt-in COM/notification tests (`POO_TEST_TASK_SCHEDULER=1`, `POO_TEST_NOTIFY=1`)
- **Tracker:** none
