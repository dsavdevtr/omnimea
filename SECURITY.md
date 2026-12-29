# Security policy

Omnimea keeps SSH keys and passwords in an encrypted vault file, so security reports matter a lot.

## Reporting a vulnerability

**Please do not open a public issue.** Use one of these:

1. GitHub: **Security** → **Report a vulnerability** in this repository (only you and the maintainer see it);
2. e-mail **dsavdevtr@gmail.com** with "Security" in the subject.

Tell us the version and platform, the steps to reproduce, and the impact you see. Do not send real vaults, passwords or
keys: make a test vault.

You will get an answer within 7 days. A fix is released as soon as it is ready, and you are credited in the release
notes unless you ask otherwise. Please give us time to release the fix before you publish the details.

По-русски тоже можно.

## Supported versions

The latest release only. Omnimea is a beta and has not had an independent security audit yet.

## Scope

- the vault format and its implementation (`docs/sbvault-format.md`, `crates/sbvault`);
- sync, merging and device revocation;
- quick unlock and PIN (OS key stores, Android Keystore);
- SSH, SFTP and tunnels (`crates/sb-core`), host key checking;
- the calls between the window and the app (Tauri IPC);
- what Omnimea runs and leaves on a server.

Out of scope: the servers you connect to and the AI agents themselves, and attacks that need full control of a device whose
vault is open. What we already know and accept is in [docs/security.md](docs/security.md#what-omnimea-cannot-protect-from).
