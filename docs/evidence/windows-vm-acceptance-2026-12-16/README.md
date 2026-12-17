# Windows VM acceptance — 2026-12-16

First clean-VM acceptance run of the Windows port, using
[dockur/windows](https://github.com/dockur/windows) on local Podman Desktop
(Podman 6.1.4, WSL2 machine, KVM). The VM was Windows 11 LTSC (Evaluation),
`Microsoft Windows NT 10.0.26100.0`, 4 vCPU, 6 GB RAM, 64 GB sparse disk.

Installer: local unsigned release build `Poo_0.1.0_x64-setup.exe` with the
bundled release `poo.exe` (version 0.1.0, static C runtime). The OEM hook
`install.bat` ran `scripts/windows-vm-acceptance.ps1 -AllowUnsigned` during
Windows first boot and copied the report and log to the shared folder.

Result: **5 passed, 0 failed**.

1. prerequisites — Windows 11 x64, clean profile, unsigned allowed for preview
2. silent per-user install — app, bundled `bin\poo.exe` (version 0.1.0), uninstaller, Start Menu shortcut
3. bundled CLI in an isolated profile — doctor, scan, ls, dry-run, real clean of a
   sandbox `rust.target`, gc, and cancel-file clean leaving the item intact
4. agent integration status — `integration status` and `hooks status`
5. uninstall preserves user config — both executables removed, config marker kept

The first run with the same installer failed at step 2: the CLI did not start on a clean
Windows 11 LTSC because it linked `VCRUNTIME140.dll`, which that image does not ship.
The build now links the static C runtime for both the CLI and the app
(`.cargo/config.toml` and `app-win/src-tauri/.cargo/config.toml`), and this second run
passed. A first automated attempt also exposed a test-script bug (the cancel check
recreated an invalid target folder); the script now rebuilds a valid `rust.target`.

Not covered by this automated VM run: launching the desktop app UI inside the VM
(WebView2/tray live check was done on the host, see `docs/windows.md`), the opt-in real
Task Scheduler round trip, Authenticode signing, and the signed Tauri updater cycle.
