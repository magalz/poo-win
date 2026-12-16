//! Tauri validates that every declared bundle resource exists. During development the sidecar
//! is found through `POO_BIN`, the repository's `target/debug` or `PATH`, so a placeholder marker
//! lets `cargo build`/`cargo test`/`tauri dev` compile without the real `poo.exe`. Release builds
//! refuse to continue without the real binary so an installer never ships a placeholder.

use std::path::{Path, PathBuf};

const PLACEHOLDER: &[u8] = b"POO_SIDECAR_PLACEHOLDER\n";

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string());
    let sidecar: PathBuf = Path::new(&manifest_dir).join("resources").join("bin").join("poo.exe");
    println!("cargo:rerun-if-changed=resources/bin/poo.exe");
    println!("cargo:rerun-if-env-changed=POO_SIDECAR_ALLOW_PLACEHOLDER");

    let usable = match std::fs::read(&sidecar) {
        Ok(bytes) => !bytes.is_empty() && !bytes.starts_with(PLACEHOLDER),
        Err(_) => false,
    };
    if !usable {
        let profile = std::env::var("PROFILE").unwrap_or_default();
        let allow_placeholder =
            profile == "debug" || std::env::var_os("POO_SIDECAR_ALLOW_PLACEHOLDER").is_some();
        if !allow_placeholder {
            panic!(
                "The bundled sidecar {} is missing or is a placeholder. Copy the release poo.exe \
                 there before building the installer (see app-win/README.md).",
                sidecar.display()
            );
        }
        if let Some(parent) = sidecar.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if !sidecar.exists() {
            let _ = std::fs::write(&sidecar, PLACEHOLDER);
        }
    }

    tauri_build::build()
}
