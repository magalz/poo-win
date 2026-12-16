#!/usr/bin/env python3
"""Checks the release workflow, version stamping and latest.json manifest logic.

usage: check-release.py
"""
import hashlib
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent


def load_yaml(path):
    import yaml

    return yaml.safe_load(path.read_text(encoding="utf-8"))


def step_named(steps, name):
    for step in steps:
        if step.get("name") == name:
            return step
    raise AssertionError(f"missing workflow step {name!r}")


def check_workflows():
    release = load_yaml(ROOT / ".github/workflows/release.yml")
    ci = load_yaml(ROOT / ".github/workflows/ci.yml")
    assert release["env"]["POO_RELEASE_BUILD"] == "1"
    assert "windows" in ci["jobs"]
    win = release["jobs"]["windows-cli"]
    steps = win["steps"]
    thumb = step_named(steps, "resolve Windows signer thumbprint")
    stamp = step_named(steps, "stamp version")
    build = step_named(steps, "build")
    sign = step_named(steps, "sign the CLI")
    package = step_named(steps, "package")
    order = [steps.index(s) for s in (thumb, stamp, build, sign, package)]
    assert order == sorted(order), "windows-cli steps are out of order"
    assert thumb.get("shell") == "pwsh"
    assert "X509Certificate2" in thumb["run"]
    assert "POO_WINDOWS_SIGNER_SHA1" in thumb["run"]
    assert stamp.get("shell") == "bash"
    assert "bash scripts/stamp-version.sh" in stamp["run"]
    assert 'grep -qx "version = \\"$VERSION\\"" Cargo.toml' in stamp["run"]
    assert build.get("shell") == "bash"
    assert "cargo build --release --target x86_64-pc-windows-msvc" in build["run"]
    assert "Get-AuthenticodeSignature" in sign["run"]
    assert "SignerCertificate.Thumbprint" in sign["run"]
    assert "Select-String" not in package["run"]
    assert 'if ($v -ne "poo $env:VERSION")' in package["run"]
    assert "$LASTEXITCODE" in package["run"]
    raw = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
    assert "Select-String -SimpleMatch" not in raw
    assert "--version | grep" not in raw
    assert "WINDOWS_CERT_PFX_BASE64" in win["env"]
    # Exact version checks in the Unix jobs.
    cli_pkg = step_named(release["jobs"]["cli"]["steps"], "package")["run"]
    assert 'if [ "$v" != "poo $VERSION" ]' in cli_pkg
    app_sign = step_named(release["jobs"]["app"]["steps"], "sign the macOS CLI binaries")["run"]
    assert 'if [ "$v" != "poo $VERSION" ]' in app_sign
    # Unsigned Windows artifacts must never leak into latest.json.
    publish = step_named(release["jobs"]["publish"]["steps"], "manifest and checksums")["run"]
    assert '"cli-x86_64-pc-windows-msvc"' in publish
    assert "unsigned Windows CLI leaked into latest.json" in publish
    assert "signed Windows CLI is missing from latest.json" in publish


def check_manifest():
    with tempfile.TemporaryDirectory(prefix="poo-manifest-") as tmp:
        root = pathlib.Path(tmp)
        artifacts = root / "artifacts"
        artifacts.mkdir()
        files = {
            "poo-aarch64-apple-darwin.tar.gz": b"mac-arm",
            "poo-x86_64-unknown-linux-gnu.tar.gz": b"linux-x64",
            "poo-x86_64-pc-windows-msvc.zip": b"signed-win",
            "poo-x86_64-pc-windows-msvc-unsigned.zip": b"unsigned-win",
            "Poo.app.zip": b"app",
            "README.txt": b"ignored",
        }
        for name, data in files.items():
            (artifacts / name).write_bytes(data)
        out = subprocess.check_output(
            [
                sys.executable,
                str(ROOT / "scripts/release-manifest.py"),
                "0.9.0",
                "https://example.test/releases/download/v0.9.0/",
                str(artifacts),
            ],
            text=True,
        )
        manifest = json.loads(out)
        assert manifest["version"] == "0.9.0"
        assert set(manifest["assets"]) == {
            "cli-aarch64-apple-darwin",
            "cli-x86_64-unknown-linux-gnu",
            "cli-x86_64-pc-windows-msvc",
            "app-macos",
        }, manifest["assets"]
        assert "cli-x86_64-pc-windows-msvc" in manifest["sha256"]
        assert manifest["assets"]["cli-x86_64-pc-windows-msvc"].startswith(
            "https://example.test/releases/download/v0.9.0/poo-x86_64-pc-windows-msvc.zip"
        )
        for name, data in files.items():
            if "unsigned" in name or name == "README.txt":
                continue
            if name == "poo-aarch64-apple-darwin.tar.gz":
                key = "cli-aarch64-apple-darwin"
            elif name == "poo-x86_64-unknown-linux-gnu.tar.gz":
                key = "cli-x86_64-unknown-linux-gnu"
            elif name == "poo-x86_64-pc-windows-msvc.zip":
                key = "cli-x86_64-pc-windows-msvc"
            else:
                key = "app-macos"
            assert manifest["sha256"][key] == hashlib.sha256(data).hexdigest()
        assert all("unsigned" not in value for value in manifest["assets"].values())


def check_stamp():
    bash = shutil.which("bash")
    if not bash:
        print("check-release: bash not found, skipping stamp-version.sh")
        return
    with tempfile.TemporaryDirectory(prefix="poo-stamp-") as tmp:
        root = pathlib.Path(tmp)
        (root / "scripts").mkdir()
        shutil.copy2(ROOT / "scripts/stamp-version.sh", root / "scripts/stamp-version.sh")
        cargo = '[package]\nname = "poo"\nversion = "0.1.0"\n\n[dependencies]\nfoo = { version = "9" }\n'
        (root / "Cargo.toml").write_text(cargo, encoding="utf-8")
        run = subprocess.run(
            [bash, "scripts/stamp-version.sh", "1.2.3"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        assert run.returncode == 0, run.stderr
        assert run.stdout.strip() == 'version = "1.2.3"', run.stdout
        stamped = (root / "Cargo.toml").read_text(encoding="utf-8")
        assert 'version = "1.2.3"' in stamped
        assert 'foo = { version = "9" }' in stamped
        bad = subprocess.run(
            [bash, "scripts/stamp-version.sh", "1.2.x"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        assert bad.returncode != 0
        assert (root / "Cargo.toml").read_text(encoding="utf-8") == stamped
        ambiguous = '[package]\nversion = "0.1.0"\nversion = "0.2.0"\n'
        (root / "Cargo.toml").write_text(ambiguous, encoding="utf-8")
        dup = subprocess.run(
            [bash, "scripts/stamp-version.sh", "1.2.3"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        assert dup.returncode != 0
        assert (root / "Cargo.toml").read_text(encoding="utf-8") == ambiguous


def main():
    check_workflows()
    check_manifest()
    check_stamp()
    print("check-release: ok")


if __name__ == "__main__":
    main()
