# Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

## Signed Artifacts & Scope

When SignPath signing is active on tagged releases (`v*`), the following official release artifacts produced from `https://github.com/MertBak/battray` are signed with Authenticode:

- `battray.exe` (standalone portable executable and the binary packaged inside `battray-<version>-x64.zip`)
- `BatTray-Setup.exe` (Inno Setup 6 Windows installer)

Every release also publishes `SHA256SUMS.txt` containing SHA-256 digests for all artifacts.

## Build Provenance

- Signed binaries are **never** built on local developer machines.
- All release builds and signing submissions run exclusively on **GitHub-hosted `windows-latest` runners** via [`.github/workflows/ci.yml`](.github/workflows/ci.yml) using `cargo build --release --locked`.
- Every release build must pass `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` before packaging or signing.

## Team Roles & Governance

- **Committers & Reviewers:** `@MertBak`
- **Approvers:** `@MertBak`
- Multi-factor authentication (MFA) is enforced on both GitHub and SignPath accounts.
- Release signing requests are explicitly reviewed and approved before final certificates are applied.

## Privacy & Security Guarantees

- **100% Open Source:** BatTray is released under the [MIT License](LICENSE) using pure Rust and `windows-sys` with zero proprietary or closed-source blobs.
- **No Telemetry or Tracking:** BatTray collects no analytics, telemetry, crash reports, or user data. All settings and battery history remain local under `%APPDATA%\BatTray`.
- **Network Usage:** Network requests are strictly limited to optional GitHub Releases update checks and explicitly requested in-app updates (`api.github.com` / `github.com` via Windows `winhttp.dll`).

## Signing a release manifest

After the tag workflow succeeds, download the draft assets and verify their checksums. Run the following on the maintainer machine with the non-exportable Windows CNG signing key. Attach SHA256SUMS.txt.sig to the draft, verify it with the pinned public key, then publish the release. Publication triggers manifest synchronization.

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\sign-update.ps1 -Tag v2.12.0 -ManifestPath .\SHA256SUMS.txt
```

## Verification

Users can verify the Authenticode signature and SHA-256 checksum in PowerShell:

```powershell
Get-AuthenticodeSignature .\battray.exe
Get-FileHash .\battray.exe -Algorithm SHA256
```

Or with the Windows SDK:

```cmd
signtool verify /pa /v battray.exe
```
