# Sidecar CLI

`poo.exe` is copied here before a release build (`pnpm tauri build`) and is bundled to
`bin/poo.exe` next to the app resources. It is not committed: see `app-win/README.md`
for the release step and the development fallbacks (`POO_BIN`, `target/debug/poo.exe`, `PATH`).
