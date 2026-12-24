# Security Policy

## Security Philosophy

AetherRS is built around three core safety principles:

1. **Per-User, Non-Elevated by Default:** Installation (`AetherRS-Setup.exe`) and everyday operation require no Administrator/UAC privileges and only touch `%LOCALAPPDATA%\AetherRS` and `HKCU`.
2. **Local-First & Privacy-Preserving:** Search indices, clipboard history, notifications, and `Aether Island` activities (`\\.\pipe\aether-island`) remain strictly local by default. No telemetry or analytics are collected.
3. **Never Spoof OS Security Boundaries:** AetherRS does not patch Windows system binaries (`explorer.exe`, `shell32.dll`) and never replaces or mimics UAC prompts, Windows Hello, or Windows Security authentication dialogs.

---

## Supported Versions

| Version | Supported |
| :--- | :---: |
| `0.6.x` (beta) | Yes |
| `0.5.x` and older | No, please update |

---

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues.**

Instead, please report them privately using **GitHub Security Advisories**:
1. Open the repository's **Security** tab on GitHub.
2. Click **Report a vulnerability** to open a private advisory.
3. Include:
   - Affected module/binary and version or commit SHA
   - Steps to reproduce or a minimal proof of concept
   - Expected impact and any suggested mitigation

Maintainers aim to acknowledge private reports within **72 hours** and coordinate a fix before public disclosure.
