#!/usr/bin/env python3
"""Checks the release workflow, version stamping and latest.json manifest logic.

usage: check-release.py
"""
import base64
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
    # Windows desktop app: signed installer and optional Tauri updater manifest.
    wagon = release["jobs"]["windows-app"]
    assert wagon["needs"] == "version"
    assert wagon["runs-on"] == "windows-2025"
    secret_keys = (
        "WINDOWS_CERT_PFX_BASE64",
        "WINDOWS_CERT_PASSWORD",
        "TAURI_SIGNING_PRIVATE_KEY",
        "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
        "TAURI_UPDATER_PUBKEY",
    )
    for key in secret_keys:
        assert key not in wagon.get("env", {}), f"windows-app job env exposes {key} to every step"
    app_steps = wagon["steps"]
    ordered_names = [
        "import Windows signing certificate",
        "stamp version",
        "build CLI",
        "sign the CLI",
        "stage the sidecar",
        "configure updater",
        "install and test app dependencies",
        "build the NSIS installer",
        "verify app artifacts",
        "package the app artifacts",
        "remove signing certificate",
    ]
    indexed = [next(i for i, s in enumerate(app_steps) if s.get("name") == name) for name in ordered_names]
    assert indexed == sorted(indexed), "windows-app steps are out of order"
    step_names = [s.get("name") for s in app_steps if s.get("name")]
    assert "build the app without bundling" not in step_names
    assert "sign the app executable" not in step_names
    assert "sign the installer" not in step_names
    allowed_secret_steps = {
        "import Windows signing certificate": {"WINDOWS_CERT_PFX_BASE64", "WINDOWS_CERT_PASSWORD"},
        "configure updater": {"TAURI_SIGNING_PRIVATE_KEY", "TAURI_UPDATER_PUBKEY"},
        "build the NSIS installer": {
            "TAURI_SIGNING_PRIVATE_KEY",
            "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
        },
        "verify app artifacts": {"TAURI_UPDATER_PUBKEY"},
    }
    for step in app_steps:
        env = step.get("env") or {}
        exposed = {key for key in secret_keys if key in env}
        name = step.get("name")
        allowed = allowed_secret_steps.get(name, set())
        assert exposed <= allowed, f"step {name!r} exposes secrets {sorted(exposed - allowed)}"
    imported = step_named(app_steps, "import Windows signing certificate")
    assert imported.get("id") == "cert"
    assert imported.get("shell") == "pwsh"
    assert "X509Certificate2" in imported["run"]
    assert "X509Store" in imported["run"]
    assert "PersistKeySet" in imported["run"]
    assert "POO_WINDOWS_SIGNER_SHA1" in imported["run"]
    assert "try {" in imported["run"] and "finally {" in imported["run"]
    assert "Remove-Item $pfx" in imported["run"]
    assert "has_cert" in imported["run"]
    assert "certutil -user -delstore" in step_named(app_steps, "remove signing certificate")["run"]
    assert "always()" in step_named(app_steps, "remove signing certificate").get("if", "")
    sign_cli = step_named(app_steps, "sign the CLI")
    assert "/sha1 $env:POO_WINDOWS_SIGNER_SHA1" in sign_cli["run"]
    assert "WINDOWS_CERT_PFX_BASE64" not in sign_cli.get("env", {})
    assert "Get-AuthenticodeSignature" in sign_cli["run"]
    assert "SignerCertificate.Thumbprint" in sign_cli["run"]
    app_stage = step_named(app_steps, "stage the sidecar")
    assert "--version" in app_stage["run"]
    assert "resources/bin/poo.exe" in app_stage["run"]
    assert "app-win/src-tauri/Cargo.toml" in app_stage["run"]
    updater = step_named(app_steps, "configure updater")
    assert "createUpdaterArtifacts" in updater["run"]
    assert "TAURI_UPDATER_PUBKEY" in updater["run"]
    assert "TAURI_SIGNING_PRIVATE_KEY" in updater["run"]
    assert "requireSignedVersion" in updater["run"]
    assert "certificateThumbprint" in updater["run"]
    assert "signCommand" in updater["run"]
    assert "sign-windows.ps1" in updater["run"]
    assert "steps.cert.outputs.has_cert" in updater["run"]
    assert "digestAlgorithm" in updater["run"]
    assert "timestampUrl" in updater["run"]
    build_index = next(i for i, s in enumerate(app_steps) if s.get("name") == "build the NSIS installer")
    verify_index = next(i for i, s in enumerate(app_steps) if s.get("name") == "verify app artifacts")
    bundle = step_named(app_steps, "build the NSIS installer")
    assert bundle["run"].strip().splitlines()[-1].strip() == (
        "pnpm tauri build --bundles nsis --ci --config src-tauri/updater.conf.json"
    )
    assert "--no-bundle" not in bundle["run"]
    assert "--no-sign" not in bundle["run"]
    assert "tauri signer" not in bundle["run"]
    for step in app_steps[build_index + 1:]:
        assert "signtool" not in step.get("run", "").lower(), f"{step.get('name')} signs after bundling"
    verify = step_named(app_steps, "verify app artifacts")
    assert "Get-AuthenticodeSignature" in verify["run"]
    assert "SignerCertificate.Thumbprint" in verify["run"]
    assert "LastWriteTimeUtc" in verify["run"]
    assert "verify-updater-signature.mjs" in verify["run"]
    assert "--version $env:VERSION" in verify["run"]
    assert "poo-app.exe was not signed during bundling" in verify["run"]
    assert "Poo_.*_x64-setup" in verify["run"]
    assert "the installer was not signed after the app executable" in verify["run"]
    assert "poo-sign.log" in bundle.get("env", {}).get("POO_SIGN_LOG", "")
    package_app = step_named(app_steps, "package the app artifacts")
    assert "updater=$updater" in package_app["run"]
    assert "installer=Poo_$env:VERSION" in package_app["run"]
    uploads = [s for s in app_steps if str(s.get("uses", "")).startswith("actions/upload-artifact")]
    assert any(s.get("with", {}).get("name") == "app-windows" for s in uploads)
    assert "windows-app" in release["jobs"]["publish"]["needs"]
    publish_env = release["jobs"]["publish"]["env"]
    assert "WINDOWS_APP_SIGNED" in publish_env
    assert "WINDOWS_APP_UPDATER" in publish_env
    assert "WINDOWS_APP_INSTALLER" in publish_env
    for key in secret_keys:
        assert key not in publish_env, f"publish job env exposes {key}"
    publish_steps = release["jobs"]["publish"]["steps"]
    verify_pub = step_named(publish_steps, "verify Windows app updater signature")
    assert verify_pub.get("if") == "needs.windows-app.outputs.updater == '1'"
    assert set((verify_pub.get("env") or {}).keys()) == {"TAURI_UPDATER_PUBKEY"}
    assert "verify-updater-signature.mjs" in verify_pub["run"]
    assert '--version "$VERSION"' in verify_pub["run"]
    assert "TAURI_UPDATER_PUBKEY" in verify_pub["run"]
    assert "latest-win.json" in publish
    assert "unsigned Windows app installer would enter latest-win.json" in publish
    assert "missing from the release artifacts" in publish
    assert "updater-manifest.py" in publish
    assert "Automatic updates are not configured for this release" in publish
    assert "if [ \"$WINDOWS_APP_UPDATER\" = \"1\" ]" in publish
    assert "*.exe" in publish
    publish_job = step_named(release["jobs"]["publish"]["steps"], "publish the release")["run"]
    assert "artifacts/*.exe" in publish_job
    assert "latest-win.json" in publish_job
    # Tauri configuration: require signed versions and valid updater defaults.
    conf = json.loads((ROOT / "app-win/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    assert conf["plugins"]["updater"]["requireSignedVersion"] is True
    assert conf["plugins"]["updater"]["pubkey"] == "POO_UPDATER_PUBKEY_NOT_CONFIGURED"
    assert conf["bundle"]["createUpdaterArtifacts"] is True
    assert conf["bundle"]["windows"]["nsis"]["installMode"] == "currentUser"
    # Signing helper uses the imported certificate, never a PFX password on argv.
    signer = (ROOT / "app-win/scripts/sign-windows.ps1").read_text(encoding="utf-8")
    assert "POO_WINDOWS_SIGNER_SHA1" in signer
    assert "/sha1 $env:POO_WINDOWS_SIGNER_SHA1" in signer
    assert "Get-AuthenticodeSignature" in signer
    assert "POO_SIGN_LOG" in signer and "Add-Content" in signer
    assert "WINDOWS_CERT_PASSWORD" not in signer
    assert " /p " not in signer
    for name in ("release.yml", "ci.yml"):
        raw_yaml = (ROOT / ".github/workflows" / name).read_text(encoding="utf-8")
        assert "\t" not in raw_yaml, f"{name} contains a tab character"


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


def check_updater_manifest():
    script = ROOT / "app-win/scripts/updater-manifest.py"
    with tempfile.TemporaryDirectory(prefix="poo-updater-manifest-") as tmp:
        root = pathlib.Path(tmp)
        raw_sig = (
            "untrusted comment: signature from tauri secret key\n"
            "AAAA\n"
            "trusted comment: timestamp:1\tfile:Poo_1.2.3_x64-setup.exe\tversion:1.2.3\n"
            "BBBB\n"
        )
        sig = base64.b64encode(raw_sig.encode("utf-8")).decode("ascii")
        (root / "sig").write_text(sig, encoding="utf-8")
        (root / "notes.md").write_text("Release notes\n", encoding="utf-8")
        url = "https://example.test/releases/download/v1.2.3/Poo_1.2.3_x64-setup.exe"
        out = root / "latest-win.json"
        subprocess.run(
            [sys.executable, str(script), "1.2.3", url, str(root / "sig"), str(root / "notes.md"), str(out)],
            check=True,
        )
        doc = json.loads(out.read_text(encoding="utf-8"))
        assert set(doc) == {"version", "notes", "pub_date", "platforms"}, doc
        assert doc["version"] == "1.2.3"
        assert doc["notes"] == "Release notes"
        assert doc["pub_date"].endswith("Z")
        import datetime

        datetime.datetime.strptime(doc["pub_date"], "%Y-%m-%dT%H:%M:%SZ")
        platform = doc["platforms"]["windows-x86_64"]
        assert set(platform) == {"signature", "url"}
        assert platform["url"] == url
        assert platform["signature"] == sig.strip()
        (root / "raw-sig").write_text(raw_sig, encoding="utf-8")
        subprocess.run(
            [
                sys.executable,
                str(script),
                "1.2.3",
                url,
                str(root / "raw-sig"),
                str(root / "notes.md"),
                str(root / "latest-win-raw.json"),
            ],
            check=True,
        )

        bad_cases = []
        (root / "empty-sig").write_text("", encoding="utf-8")
        bad_cases.append(("1.2.3", url, root / "empty-sig"))
        (root / "bad-sig").write_text("not a signature\n", encoding="utf-8")
        bad_cases.append(("1.2.3", url, root / "bad-sig"))
        bad_cases.append(("1.2.3", "http://example.test/Poo_1.2.3_x64-setup.exe", root / "sig"))
        bad_cases.append(("1.2.3", "https://example.test/latest-win.json", root / "sig"))
        bad_cases.append(("bad version", url, root / "sig"))
        for version, bad_url, sig_path in bad_cases:
            run = subprocess.run(
                [
                    sys.executable,
                    str(script),
                    version,
                    bad_url,
                    str(sig_path),
                    str(root / "notes.md"),
                    str(root / "bad-out.json"),
                ],
                capture_output=True,
                text=True,
            )
            assert run.returncode != 0, (version, bad_url, sig_path)
        assert not (root / "bad-out.json").exists()


def check_updater_verifier():
    script = ROOT / "app-win/scripts/verify-updater-signature.mjs"
    node = shutil.which("node")
    if not node:
        print("check-release: node not found, skipping updater signature verifier")
        return
    with tempfile.TemporaryDirectory(prefix="poo-updater-verify-") as tmp:
        root = pathlib.Path(tmp)
        # Reference minisign test vector (prehashed Ed25519).
        (root / "data").write_text("test", encoding="utf-8")
        (root / "ref.sig").write_text(
            "untrusted comment: signature from minisign secret key\n"
            "RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\n"
            "trusted comment: timestamp:1556193335\tfile:test\n"
            "y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==\n",
            encoding="utf-8",
        )
        pub = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"
        ref = subprocess.run(
            [node, str(script), str(root / "data"), str(root / "ref.sig"), pub],
            capture_output=True,
            text=True,
        )
        assert ref.returncode == 0, ref.stderr
        ref_version = subprocess.run(
            [node, str(script), str(root / "data"), str(root / "ref.sig"), pub, "--version", "1.2.3"],
            capture_output=True,
            text=True,
        )
        assert ref_version.returncode != 0
        assert "does not carry a signed version" in ref_version.stderr

        generator = root / "make-fixture.mjs"
        generator.write_text(
            """
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { writeFileSync } from 'node:fs';
const [outDir, data, version] = process.argv.slice(2);
const bytes = Buffer.from(data);
writeFileSync(outDir + '/data.bin', bytes);
const { publicKey, privateKey } = generateKeyPairSync('ed25519');
const rawPub = Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url');
const keyId = Buffer.from('0102030405060708', 'hex');
writeFileSync(outDir + '/key.pub', 'untrusted comment: minisign public key\\n' +
  Buffer.concat([Buffer.from('Ed'), keyId, rawPub]).toString('base64') + '\\n');
function writeSig(name, comment) {
  const digest = createHash('blake2b512').update(bytes).digest();
  const sig = sign(null, digest, privateKey);
  const global = sign(null, Buffer.concat([sig, Buffer.from(comment, 'utf8')]), privateKey);
  const bin = Buffer.concat([Buffer.from('ED'), keyId, sig]);
  writeFileSync(outDir + '/' + name,
    'untrusted comment: signature from tauri secret key\\n' +
    bin.toString('base64') + '\\n' +
    'trusted comment: ' + comment + '\\n' +
    global.toString('base64') + '\\n');
}
writeSig('sig-version.sig', 'timestamp:1700000000\\tfile:Poo_1.2.3_x64-setup.exe\\tversion:' + version);
writeSig('sig-noversion.sig', 'timestamp:1700000000\\tfile:Poo_1.2.3_x64-setup.exe');
""",
            encoding="utf-8",
        )
        subprocess.run([node, str(generator), str(root), "installer-bytes", "1.2.3"], check=True)
        key_pub = (root / "key.pub").read_text(encoding="utf-8").strip().splitlines()[1]
        for sig_name, extra, expect_ok in [
            ("sig-version.sig", ["--version", "1.2.3"], True),
            ("sig-version.sig", [], True),
            ("sig-version.sig", ["--version", "1.2.4"], False),
            ("sig-noversion.sig", [], True),
            ("sig-noversion.sig", ["--version", "1.2.3"], False),
        ]:
            run = subprocess.run(
                [
                    node,
                    str(script),
                    str(root / "data.bin"),
                    str(root / sig_name),
                    key_pub,
                    *extra,
                ],
                capture_output=True,
                text=True,
            )
            assert (run.returncode == 0) == expect_ok, (sig_name, extra, run.stdout, run.stderr)
        (root / "tampered.bin").write_bytes(b"installer-bytes!")
        tampered = subprocess.run(
            [
                node,
                str(script),
                str(root / "tampered.bin"),
                str(root / "sig-version.sig"),
                key_pub,
                "--version",
                "1.2.3",
            ],
            capture_output=True,
            text=True,
        )
        assert tampered.returncode != 0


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
    check_updater_manifest()
    check_updater_verifier()
    check_stamp()
    print("check-release: ok")


if __name__ == "__main__":
    main()
