# Security Policy

## Reporting a Vulnerability

Please report security vulnerabilities privately through GitHub Security Advisories for `InTacht/flow`:

<https://github.com/InTacht/flow/security/advisories/new>

Do not open public issues or pull requests for undisclosed security issues. Include reproduction steps, the affected `flow` version (`flow --version`), target platform, and impact details.

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |

## Key Security and Trust Boundaries

- **Release integrity and self-upgrade**:
  - `scripts/install/install.sh` and `scripts/install/install.ps1` verify downloaded CLI release archives against the release `SHA256SUMS`.
  - `flow upgrade` installs signed release artifacts for `stable` or `nightly` channels from `InTacht/flow`.
- **Signed packages and OTA updates (`flow-package`, `.fpkg` / `FPKG`)**:
  - Packaged apps and over-the-air updates verify Ed25519 archive signatures against configured trust anchors, validate package manifests, and enforce monotonic rollback floors before switching active bundles.
- **JavaScript runtime and module boundary (`flow-js`, `flow-kernel`)**:
  - App code runs inside the embedded QuickJS runtime with explicit host ops and declared capabilities (`flow.json` / native modules) rather than ambient filesystem or arbitrary process access.
- **Image cache (`FIMG002`)**:
  - Cached image headers are magic-tagged (`FIMG002` / `FIMG001`), bounds-checked, and decoded defensively before texture upload.
