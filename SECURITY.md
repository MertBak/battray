# Security Policy

## Supported Versions

Only the latest published release on [GitHub Releases](https://github.com/MertBak/battray/releases/latest) receives security fixes and updates.

## Reporting a Vulnerability

If you discover a security vulnerability in BatTray, please report it privately using [GitHub Security Advisories](https://github.com/MertBak/battray/security/advisories/new) instead of opening a public issue.

Please include:
- A clear description of the vulnerability and potential impact.
- Steps to reproduce (or a proof of concept).
- Affected version and Windows edition/build.

## Verifying Release Artifacts

Every official release publishes:
- `SHA256SUMS.txt` — SHA-256 digests for all release binaries and archives.
- `SHA256SUMS.txt.sig` — Maintainer RSA signature over the checksum manifest (verified automatically by the in-app updater).
- **GitHub Build Provenance Attestations** (for releases built after `v2.21.1`), verifiable with:

```powershell
gh attestation verify .\battray.exe --owner MertBak
Get-FileHash .\battray.exe -Algorithm SHA256
```

See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md) for build provenance, network usage, and Authenticode code signing status.
