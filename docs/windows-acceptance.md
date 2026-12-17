# Windows acceptance in a clean VM

Run this on a fresh Windows 11 x64 virtual machine with a new user profile and no
administrator rights. It proves the installed artifacts, not just the source tree.

## Automated smoke

Download the signed `Poo_<version>_x64-setup.exe` (or use a local build and pass
`-AllowUnsigned` for a preview) and run from the repository root:

```powershell
pwsh -NoProfile -File scripts/windows-vm-acceptance.ps1 `
  -InstallerPath C:\Users\me\Downloads\Poo_0.1.0_x64-setup.exe `
  -ReportPath C:\Users\me\Desktop\poo-acceptance.json
```

The script performs, and records PASS/FAIL plus a JSON report for:

1. OS is 64-bit Windows 11 (build 22000+), no previous install in
   `%LOCALAPPDATA%\Programs\Poo`, installer Authenticode is valid unless `-AllowUnsigned`.
2. Silent per-user install (`/S`), app, bundled `bin\poo.exe`, `uninstall.exe` and Start Menu
   shortcut exist, and the bundled CLI version equals the installer version.
3. Bundled CLI in an isolated temp profile: `doctor --json`, `scan --root`, `ls`, dry-run,
   real clean of a sandbox `rust.target`, `gc`, and a cancel-file clean that leaves its item
   intact.
4. `integration status --json` and `hooks status --json` run cleanly.
5. Uninstaller `/S` removes both executables while keeping user config.

Add `-TestScheduler` to exercise the real Task Scheduler round trip in the VM's real profile
(`schedule add nightly --yes`, verify the task is installed, `schedule uninstall`, verify it is
removed, restore config). The script refuses to run if Poo is already installed; reset the VM
snapshot between runs.

The script does not install Windows certificates or reach the network; signed releases and
the updater are verified separately below.

## Manual checks on the VM

- **First run/onboarding:** launch Poo from the Start Menu, confirm the onboarding flow adds
  dev folders and schedules only after the confirmation that names the Task Scheduler effect,
  and that a scan runs and shows the sandbox project. Close the window: it stays in the tray.
- **Tray and single instance:** tray menu Show/Scan Now/Quit; launch Poo again and confirm the
  existing window is focused instead of a second tray icon appearing.
- **Clean flow:** click a plan in Overview, preview and dry-run, then Clean. Confirm risks,
  safeguards and the dangerous-mode acknowledgment; press **Stop after this item** during a
  multi-item clean and confirm the rest stay intact.
- **Task Scheduler:** enable a nightly schedule; check `\poo\poo-scheduler` under Task Scheduler
  (or `poo schedule ls`) shows installed and runs `poo schedule tick` every 15 minutes; click
  Quit while a guard clean runs and confirm the app waits for it.
- **Agents/hooks:** `poo integration install all`, verify skill and MCP config paths for the
  detected agent, install a hook, run a session and confirm the hook commands (PowerShell
  `-EncodedCommand`) execute the installed `poo.exe`.
- **Updater (signed release):** with a signed release and Tauri updater keys configured, install
  the previous version, open Settings > Updates, check for updates, confirm install; the app
  restarts and reports the new version, and `bin\poo.exe` (`--version`) matches. Verify the
  downloaded installer's Authenticode publisher and that an unsigned/tampered manifest is
  rejected by `requireSignedVersion`.
- **Command-line tool in Terminal:** install the app, open Settings > General > Command-line
  tool in Terminal, click Install command-line tool, then confirm a new terminal runs
  `poo --version`, the user PATH contains `%LOCALAPPDATA%\Programs\Poo\bin` once with no
  `\\?\` prefix, and a separate `poo` install is left untouched. The automated local/VM check is
  `scripts/windows-terminal-cli-e2e.ps1 -AppExe <app> -ReportPath <report>`.
- **Uninstall:** Settings > Apps > Poo uninstall (or `uninstall.exe /S`); confirm config in
  `%APPDATA%\poo` and state in `%LOCALAPPDATA%\poo\state` remain, shortcuts and the Run key
  entry are removed, the user PATH no longer contains `%LOCALAPPDATA%\Programs\Poo\bin`
  (a standalone `poo` stays), and a reinstall picks up the same config.
- **Accessibility/localization:** keyboard-only navigation and focus trap in dialogs, high
  contrast, 100%/150% DPI, each of the 11 languages in Settings, and reduced motion.

## What cannot be tested in CI

No CI runner has a fresh Windows 11 desktop session, an Authenticode certificate, or the
Tauri updater private key. This checklist plus the automated script is the evidence package;
record the VM snapshot name, Windows build, installer hash and report JSON with the release.
