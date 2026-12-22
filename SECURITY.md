# Security Policy

## Reporting a Vulnerability or Signature Issue

If you discover a security vulnerability in Pixel Mirror—or notice any issue with the digital signature or integrity of a released binary—please report it responsibly instead of opening a public issue:

- **GitHub Security Advisories:** Use the [Private Vulnerability Reporting](https://github.com/APATAKER/pixel-mirror/security/advisories/new) form on this repository.
- **Response Target:** Maintainers aim to acknowledge reports within 3 business days and coordinate a fix or revocation before public disclosure.

## Supported Versions

Only the latest release on the `main` branch receives security updates and signed Windows builds.

## Security & Code Signing Model

- **Local-Only Operation:** Pixel Mirror communicates strictly over your local network (`127.0.0.1` for the local REST API / MCP bridge and local Wi-Fi TLS + mDNS for Android Wireless Debugging). No telemetry, credentials, or screen data are sent to external servers.
- **Signed Releases:** Official Windows release artifacts are built transparently in GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)) and signed via [SignPath.io](https://signpath.io) with a certificate provided by the [SignPath Foundation](https://signpath.org). See the [Code Signing Policy](README.md#code-signing-policy) for verification steps.
