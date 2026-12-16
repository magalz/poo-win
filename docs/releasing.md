# Releasing

For maintainers. Users only need the [install steps in the README](../README.md#install).

## How releases happen

Pushing to `main` runs CI only. A release ships when a version tag is pushed:

```sh
scripts/release.sh            # tags origin/main with the next patch and pushes the tag
scripts/release.sh 0.2.0      # or an explicit version
scripts/release.sh --dry-run  # show the version and the changes since the last tag
```

[`.github/workflows/release.yml`](../.github/workflows/release.yml) then waits for the
`ci` run on that commit to pass (Rust tests on macOS and Linux, `mods validate`, the app
build and tests), builds, signs, notarizes and publishes. Running the workflow by hand
releases `main`'s head with the next patch. Batch changes into one release rather than
tagging every push; installed apps and CLIs pick it up silently.

**Versioning.** `major.minor` come from `Cargo.toml`; the patch counts up from the
highest `v<major>.<minor>.*` tag (the first release uses `Cargo.toml`'s patch), unless you
pass a version. The
version is stamped into the build (`scripts/stamp-version.sh`), never committed; the
release tag `vX.Y.Z` on the commit records it. Bump `major.minor` in `Cargo.toml` to
start a new series. Each build job asserts that `Cargo.toml` carries the stamped version
and that `poo --version` prints exactly `poo <version>`. The Windows job runs the stamp
script with `bash` and checks `Cargo.toml` before compiling. A `v0.1.0` tag would be
treated as a development build (`is_release_build` requires a version other than the
unstamped `0.1.0`), so the first release of a series must use a different version.

**Assets.** `poo-<target>.tar.gz` for macOS and Linux (arm64, x86_64), a universal
`Poo.app.zip`, `poo-x86_64-pc-windows-msvc.zip` (signed Windows CLI), the Tauri NSIS
installer `Poo_<version>_x64-setup.exe`, `latest.json` (read by `install.sh`, `install.ps1`
and `poo update`), `latest-win.json` (the Tauri updater manifest for the Windows app),
`appcast.xml` (read by Sparkle) and `SHA256SUMS`. An unsigned Windows CLI is uploaded as
`poo-x86_64-pc-windows-msvc-unsigned.zip` and deliberately left out of `latest.json`; an
unsigned Windows app installer is uploaded as `Poo_<version>_x64-setup-unsigned.exe` and
`latest-win.json` is omitted. A signed Windows app installer built without the Tauri updater
keys stays `Poo_<version>_x64-setup.exe`, is not self-updating, and the release notes say
automatic updates are not configured for that release; `latest-win.json` is omitted. The
`windows-cli` and `windows-app` jobs print warnings when that happens.

## Secrets

Set these in GitHub under Settings > Secrets and variables > Actions. Without them a
release still publishes, with less in it.

| Secret | What | Without it |
|---|---|---|
| `SPARKLE_PRIVATE_KEY` | Sparkle EdDSA private key (base64 seed, below) | No `appcast.xml`; the app in that release has no `SUPublicEDKey` and never updates itself |
| `MACOS_CERT_P12` | Developer ID Application certificate and key, `.p12`, base64 | App is ad-hoc signed |
| `MACOS_CERT_PASSWORD` | Password of that `.p12` | |
| `MACOS_SIGN_IDENTITY` | e.g. `Developer ID Application: Your Name (TEAMID)` | |
| `APPLE_ID` | Apple ID email used for notarization | Not notarized |
| `APPLE_TEAM_ID` | 10-character team id | |
| `APPLE_APP_PASSWORD` | App-specific password from appleid.apple.com | |
| `APPLE_API_KEY_P8` / `APPLE_API_KEY_ID` / `APPLE_API_ISSUER` | Instead of the three above: an App Store Connect API key (`.p8`, base64), its key id and issuer id | |
| `HOMEBREW_TAP_DEPLOY_KEY` | Private SSH key whose public half is a write deploy key on `morajabi/homebrew-tap` (below) | The tap keeps pointing at the previous release |
| `WINDOWS_CERT_PFX_BASE64` | Authenticode code-signing certificate and key, `.pfx`, base64 | Windows CLI is unsigned, uploaded as `*-unsigned.zip` and kept out of `latest.json`; the Windows app installer is unsigned, renamed `*-unsigned.exe` and kept out of `latest-win.json` |
| `WINDOWS_CERT_PASSWORD` | Password of that `.pfx` | |
| `TAURI_SIGNING_PRIVATE_KEY` | Tauri updater signing private key (contents of the key file from `pnpm tauri signer generate -w <path>`) | No `latest-win.json`; the Windows app installer is built without updater artifacts (signed manual install if the certificate is present, otherwise unsigned preview) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password of the Tauri signing key, if it was generated with one | |
| `TAURI_UPDATER_PUBKEY` | Public half of the Tauri updater key (the `.pub` file printed/written next to the private key) | The `windows-app` job fails when `TAURI_SIGNING_PRIVATE_KEY` is set without it; no `latest-win.json` |

The `windows-app` job passes these secrets only to the steps that need them: the certificate
secrets to the step that imports the certificate once into the runner's `Cert:\CurrentUser\My`
store (the PFX is removed in a `finally` block and the certificate is removed at job end), the
Tauri signing key/password to the NSIS build step, and the updater public key to the configure
and verify steps.

## Windows CLI signing and trust

`docs/windows.md` covers the user-facing behaviour. For release maintenance:

- The `windows-cli` job extracts the certificate thumbprint from `WINDOWS_CERT_PFX_BASE64`
  before building and exports it as `POO_WINDOWS_SIGNER_SHA1`. The root `build.rs` compiles
  that thumbprint into the binary (`cargo:rustc-env`). The job then builds, signs `poo.exe`
  with `signtool` (SHA-256, timestamped), and checks `Get-AuthenticodeSignature` returns
  `Valid` with the same thumbprint before packaging.
- `poo update` verifies the manifest's SHA-256 for the zip, then verifies the extracted
  `poo.exe` with WinVerifyTrust (trusted chain and valid signature) and requires the signer's
  SHA-1 thumbprint to equal the compiled-in `POO_WINDOWS_SIGNER_SHA1`. A release build
  compiled without a pinned thumbprint refuses to replace itself instead of accepting any
  trusted signer. A build made from an unsigned preview zip therefore cannot self-update;
  install a signed release manually.
- `install.ps1` verifies the SHA-256, requires a valid Authenticode signature
  (`Get-AuthenticodeSignature` status `Valid`), optionally pins a publisher with the
  `POO_WINDOWS_SIGNER_SHA1` environment variable, and checks the extracted and installed
  `poo.exe` report exactly the manifest version. A failed swap restores the previous binary
  and leaves any unrecovered previous binary in place with its path in the error.
- The updater does not perform online revocation checks (`WTD_REVOKE_NONE`); trust rests on
  the pinned publisher thumbprint, the certificate chain and the GitHub-hosted hash.
- The publish job moves an unsigned Windows zip to `*-unsigned.zip` and fails if the
  manifest contains a Windows entry while `windows-cli` reported `signed=0` (or lacks one
  when it reported `signed=1`).

## Windows app signing and Tauri updater

The `windows-app` job builds the Tauri 2 desktop app with the signed `poo.exe` staged as its
sidecar (`app-win/src-tauri/resources/bin/poo.exe`). It runs the same Authenticode signer
thumbprint resolution and `signtool` flow as `windows-cli` on the CLI, then stamps the app
version and writes `app-win/src-tauri/updater.conf.json`. When the certificate is present,
that config sets `bundle.windows.certificateThumbprint`, `digestAlgorithm: "sha256"`,
`timestampUrl`/`tsp` and a custom `bundle.windows.signCommand` pointing at
`app-win/scripts/sign-windows.ps1`, which signs with `signtool /sha1` from the imported
certificate store, verifies each signature against the pinned thumbprint and appends the path
to the signing log. One `pnpm tauri build --bundles nsis --ci --config
src-tauri/updater.conf.json` pass then does everything in order:

1. Tauri patches and signs the main `poo-app.exe` through `signCommand`, signs the NSIS plugins
   and resources (the already-signed sidecar is skipped), and creates the installer with the
   signed uninstaller/executable.
2. Tauri signs the NSIS installer with `signCommand`; the signing log records the app
   executable before the installer, and no `.sig` exists while the installer is being signed.
3. Only after bundling returns, the Tauri CLI generates `Poo_<version>_x64-setup.exe.sig` from
   the final signed installer bytes, embedding the app version in the signed trusted comment.

The verify step checks the installer's Authenticode signature and pinned thumbprint, checks
the signing log order, requires the `.sig` to be newer than the installer, and verifies the
final installer against the `.sig` and `TAURI_UPDATER_PUBKEY` with
`app-win/scripts/verify-updater-signature.mjs --version <version>` (which also enforces the
signed version). The publish job verifies the downloaded artifact again the same way before
generating `latest-win.json`. Do not add a separate post-bundle `signtool` step or a second
`tauri build`: either would invalidate the app signature and/or the updater `.sig`.

`app-win/src-tauri/tauri.conf.json` is committed with the updater endpoint
`https://github.com/morajabi/poo/releases/latest/download/latest-win.json`, a placeholder
public key (`POO_UPDATER_PUBKEY_NOT_CONFIGURED`) and `bundle.createUpdaterArtifacts: true`.
The job writes `app-win/src-tauri/updater.conf.json` (passed via `--config`) with the release
version, `plugins.updater.requireSignedVersion: true` and either the real
`TAURI_UPDATER_PUBKEY` with updater artifacts enabled, or `createUpdaterArtifacts: false`
when the Tauri signing key, its public key or the Windows certificate is missing. If
`TAURI_SIGNING_PRIVATE_KEY` is set without `TAURI_UPDATER_PUBKEY`, the job fails rather than
silently shipping an unsigned updater.

When updater signing is enabled and the installer signature verifies, the `publish` job writes
`latest-win.json` through `app-win/scripts/updater-manifest.py`:

```json
{
  "version": "<version>",
  "notes": "<release notes>",
  "pub_date": "<UTC RFC 3339 timestamp>",
  "platforms": {
    "windows-x86_64": {
      "signature": "<contents of Poo_<version>_x64-setup.exe.sig>",
      "url": "https://github.com/<owner>/<repo>/releases/download/v<version>/Poo_<version>_x64-setup.exe"
    }
  }
}
```

The app verifies the downloaded installer's Tauri signature and signed version against the
compiled-in public key before running it. It takes an exclusive update lock, refuses while a
clean, scan, guard or another update is active, and rechecks before launching the installer;
scans, cleans, schedule runs and the guard refuse/defer while the lock is held, and tray Quit
waits. The job output flags (`signed`, `updater`) gate the manifest: an unsigned installer is
renamed `Poo_<version>_x64-setup-unsigned.exe` and never enters `latest-win.json`; a signed
installer without updater keys is published without `latest-win.json` and noted as not
self-updating. The app build itself replaces the bundled sidecar; the standalone CLI still
updates through `latest.json`. `POO_APP_UPDATE_URL` is a debug/test-only endpoint override;
release builds compiled with `POO_RELEASE_BUILD=1` ignore it.

Generate the updater key pair once:

```sh
pnpm --dir app-win tauri signer generate -w ~/.tauri/poo.key
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/poo.key
gh secret set TAURI_UPDATER_PUBKEY < ~/.tauri/poo.key.pub
# only if the key was generated with a password:
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD
```

Keep `~/.tauri/poo.key` backed up: losing it means shipped apps can only update again through
a manually installed build signed with a new key.

`scripts/check-release.py` (run in the Linux CI job) parses the workflows with PyYAML,
checks these job/step invariants (including that signing secrets are scoped to their steps
and that no step signs after bundling), asserts the `requireSignedVersion` Tauri config and
tests `release-manifest.py`, `stamp-version.sh`, `updater-manifest.py` and the updater
signature verifier against throwaway inputs. The Windows CI job parses `install.ps1`.

## Sparkle key

Once. `generate_keys` comes with Sparkle:

```sh
swift package --package-path app resolve
app/.build/artifacts/sparkle/Sparkle/bin/generate_keys            # creates the key in your login keychain, prints the public key
app/.build/artifacts/sparkle/Sparkle/bin/generate_keys -x sparkle-private-key.txt
gh secret set SPARKLE_PRIVATE_KEY < sparkle-private-key.txt
rm sparkle-private-key.txt
```

The private key lives in your login keychain. Back it up: losing it means shipped apps
can only update again through a Developer ID signed build. The public key is not stored
anywhere; the release derives it from the secret (`scripts/sparkle.sh pubkey`).

## Developer ID signing and notarization

Optional. Signs Poo.app, its bundled CLI and the macOS CLI binaries, notarizes both and
staples the app.

1. In Keychain Access > login > My Certificates, right-click "Developer ID Application:
   Your Name (TEAMID)" and export it as `cert.p12` with a password. (No certificate yet:
   Xcode > Settings > Accounts > Manage Certificates > + > Developer ID Application.)
2. Notarization credentials, either:
   - an app-specific password: appleid.apple.com > Sign-In and Security > App-Specific
     Passwords, plus your Apple ID email and team id; or
   - an App Store Connect API key: App Store Connect > Users and Access > Integrations >
     Team Keys, role Developer; download `AuthKey_<id>.p8` and note the key id and issuer id.
3. Store them:

```sh
base64 -i cert.p12 | gh secret set MACOS_CERT_P12
gh secret set MACOS_CERT_PASSWORD             # the export password
gh secret set MACOS_SIGN_IDENTITY --body "Developer ID Application: Your Name (TEAMID)"
# app-specific password route
gh secret set APPLE_ID --body "you@example.com"
gh secret set APPLE_TEAM_ID --body "TEAMID"
gh secret set APPLE_APP_PASSWORD             # xxxx-xxxx-xxxx-xxxx
# or the API key route
base64 -i AuthKey_ABC123.p8 | gh secret set APPLE_API_KEY_P8
gh secret set APPLE_API_KEY_ID --body "ABC123"
gh secret set APPLE_API_ISSUER --body "<issuer uuid>"
rm cert.p12
```

Locally, `SIGN_IDENTITY="Developer ID Application: ..." ./scripts/build-app.sh` signs,
and `NOTARY_PROFILE=<profile> scripts/notarize.sh dist/Poo.app.zip` notarizes with a
profile saved by `xcrun notarytool store-credentials`.

## Ad-hoc signed builds and Sparkle

Sparkle 2 accepts an update when its EdDSA signature verifies against the running app's
key and the new app's code signature is valid; it does not require the old and new
designated requirements to match when EdDSA passes. So ad-hoc builds update each other,
and moving to Developer ID later is a normal update.

What ad-hoc costs: Gatekeeper blocks the first launch of a download (right-click > Open,
or `xattr -dr com.apple.quarantine /Applications/Poo.app`), and macOS ties privacy grants
such as Full Disk Access to the exact build, so each ad-hoc update asks for them again.
Ad-hoc builds are signed without the hardened runtime, which would refuse to load the
ad-hoc signed Sparkle framework.

## Homebrew tap

[`morajabi/homebrew-tap`](https://github.com/morajabi/homebrew-tap) holds the `poo` formula
and the `poo-app` cask. The templates live in `packaging/homebrew`; after each release the
`homebrew` job renders them with `scripts/homebrew.sh` (versions and sha256 from the
release's `latest.json`) and pushes to the tap. Once, to let it push:

```sh
ssh-keygen -t ed25519 -N '' -C poo-release -f tap-key
gh repo deploy-key add tap-key.pub -R morajabi/homebrew-tap --allow-write -t poo-release
gh secret set HOMEBREW_TAP_DEPLOY_KEY -R morajabi/poo < tap-key
rm tap-key tap-key.pub
```

To update the tap by hand: `scripts/homebrew.sh 0.1.16 path/to/homebrew-tap`, then commit
and push there.
