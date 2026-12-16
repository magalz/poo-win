#!/usr/bin/env python3
"""Writes the Tauri updater manifest latest-win.json.

usage: updater-manifest.py VERSION URL SIGNATURE_PATH NOTES_PATH OUTPUT_PATH
"""
import datetime
import base64
import json
import pathlib
import sys


def build_manifest(version, url, signature, notes, now=None):
    version = version.strip()
    if not version or any(ch.isspace() for ch in version):
        raise SystemExit("invalid version")
    if not url.startswith("https://") or not url.endswith(".exe"):
        raise SystemExit("updater URL must be an https URL to the installer")
    signature = signature.strip()
    if not signature:
        raise SystemExit("empty updater signature")
    if signature.startswith("untrusted comment: "):
        lines = signature.splitlines()
        if len(lines) < 4 or not lines[2].startswith("trusted comment: "):
            raise SystemExit("updater signature lacks a trusted comment")
    else:
        try:
            decoded = base64.b64decode(signature, validate=True).decode("utf-8")
        except Exception as exc:
            raise SystemExit("updater signature is not a Tauri minisign signature") from exc
        lines = decoded.splitlines()
        if (
            len(lines) < 4
            or not lines[0].startswith("untrusted comment: ")
            or not lines[2].startswith("trusted comment: ")
        ):
            raise SystemExit("updater signature is not a Tauri minisign signature")
    stamp = (now or datetime.datetime.now(datetime.timezone.utc)).strftime("%Y-%m-%dT%H:%M:%SZ")
    return {
        "version": version,
        "notes": notes.strip(),
        "pub_date": stamp,
        "platforms": {
            "windows-x86_64": {
                "signature": signature,
                "url": url,
            }
        },
    }


def main(argv):
    if len(argv) != 6:
        raise SystemExit(__doc__.strip())
    version, url, sig_path, notes_path, out_path = argv[1:6]
    signature = pathlib.Path(sig_path).read_text(encoding="utf-8")
    notes = pathlib.Path(notes_path).read_text(encoding="utf-8")
    doc = build_manifest(version, url, signature, notes)
    pathlib.Path(out_path).write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main(sys.argv)
