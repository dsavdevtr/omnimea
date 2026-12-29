<p align="center"><img src="docs/images/banner-en.png" alt="Omnimea: an SSH client with no account and no server" width="100%"></p>

<p align="center">
  <a href="https://github.com/dsavdevtr/omnimea/releases"><img alt="Status: beta" src="https://img.shields.io/badge/status-beta-F2A93B"></a>
  <a href="LICENSE"><img alt="Licence: GPL-3.0-or-later" src="https://img.shields.io/badge/licence-GPL--3.0--or--later-blue"></a>
  <img alt="Platforms: Android, Windows, Linux" src="https://img.shields.io/badge/platforms-Android%20%C2%B7%20Windows%20%C2%B7%20Linux-555">
</p>

<p align="center"><b>English</b> · <a href="README.ru.md">Русский</a></p>

# Omnimea

**Omnimea is an SSH client for your phone and your computer, with no account and no server behind it.**
Hosts, keys, passwords, tunnels and snippets live in one encrypted file that belongs to you. Keep it
on one device, or let your own cloud or server carry it between several.

It has the tools you need on a server in one window: terminal, file manager, editor, tunnels, and a
chat with the AI coding agents that run there.

The name comes from the Latin *Omnia mea mecum porto*, "all that is mine I carry with me".

<p align="center"><img src="docs/images/en/desktop-hosts.png" alt="Hosts in groups, on a computer" width="90%"></p>
<p align="center">
  <img src="docs/images/en/phone-terminal.png" alt="Terminal on a phone" width="24%">
  <img src="docs/images/en/phone-agent.png" alt="Chat with an AI agent on a phone" width="24%">
  <img src="docs/images/en/phone-files.png" alt="Files on a phone" width="24%">
  <img src="docs/images/en/phone-sync.png" alt="Sync on a phone" width="24%">
</p>

## This is a beta

Omnimea works and is used every day, but it is young. Before you trust it with your servers, know this:

- **No independent security audit yet.** The cryptography uses well-known algorithms and libraries,
  and [the file format is documented](docs/sbvault-format.md), but no outside expert has reviewed it.
- **Keep a backup.** Copy the `.omnimea` file somewhere safe now and then, and write the 24 recovery
  words on paper. Without the password *and* the words nobody can open the vault, including us.
- **The file format is version 1, fixed as of 0.6.0.** Later versions of Omnimea will open it.
- **What has been tried on real devices:** Android on one phone model, Windows 11. Linux has been
  started on Debian only. macOS and iOS build from source but have not been tried on real devices,
  so there are no ready files for them.
- **The Windows installer is not signed**, so Windows warns about it. See [Install](#install).
- **Omnimea does not update itself** and does not check for updates. New versions appear in
  [Releases](https://github.com/dsavdevtr/omnimea/releases).

Found a problem? [Tell us](https://github.com/dsavdevtr/omnimea/issues). For anything about security,
[write privately](SECURITY.md).

## What it can do

**Terminal**
- Tabs and up to four panes in one window, connections through intermediate hosts (ProxyJump).
- Reconnects by itself; the last screen stays visible meanwhile.
- Suggestions from the host's history and your snippets as you type; words like `error` highlighted.
- On a phone: a row of keys above the keyboard (Esc, Tab, Ctrl, arrows), sessions that keep running
  in the background, easy selection and copying.

**Hosts and keys**
- Groups inside groups that pass on the user, key and jump host. Production servers are marked in red.
- Ed25519, ECDSA and RSA keys: create, import (OpenSSH, PuTTY), send to a server. A key can be kept
  on one device only.
- Import from `~/.ssh/config`, PuTTY, MobaXterm and SecureCRT.
- The server's key is always checked: a new one is shown to you, a changed one is refused.

**Files**
- Two panes: your device and a server, or two servers. Whole folders, a queue, interrupted copies
  that go on where they stopped.
- An editor with highlighting, encodings, saving through `sudo`, and a history of what you replaced.

**Tunnels**
- Local (`-L`), remote (`-R`) and SOCKS5 (`-D`), switched on and off from one screen.

**AI agents on your servers**
- A proper chat with Claude Code, Codex, OpenCode, Antigravity and others installed on the server:
  steps, edits, plans, questions and permissions, pictures and files.
- The agent goes on working when you close the laptop. Pick the same chat up on your phone.
- One list of all agents on all servers, with a notice when one is waiting for you.

**Sync without an account**
- Through any folder that something else syncs (Nextcloud, Dropbox, Syncthing, a USB stick), or
  directly: Nextcloud and other WebDAV, S3 storage, your own server over SFTP.
- Changes made on two devices at once are merged, not lost. A lost phone can be revoked.

## Install

Take the file for your system from **[Releases](https://github.com/dsavdevtr/omnimea/releases)**.

| System | File | Notes |
|---|---|---|
| Android 7.0 or newer, 64-bit ARM | `Omnimea_…_android_arm64.apk` | Android asks you to allow installing from the browser or file manager. |
| Windows 10 or 11, 64-bit | `Omnimea_…_windows_x64-setup.exe` | "Windows protected your PC" → **More info** → **Run anyway**: the installer is not signed yet. |
| Linux, 64-bit | `Omnimea_…_linux_amd64.deb` | Debian 13, Ubuntu 24.04 or newer: `sudo apt install ./Omnimea_…_linux_amd64.deb` |
| macOS, iOS | build from source | [How to build](docs/building.md) |

Every release has a `SHA256SUMS` file to check the download with:
[how to do it](docs/user-guide.md#check-the-file-you-downloaded).

## First steps

1. Start Omnimea and choose **Create a new vault**. Take a phrase of several random words.
2. Write down the **24 recovery words** on paper. They are the only way in if you forget the password.
3. Bring your hosts in: **Ctrl+K** → *Import from ~/.ssh/config*, PuTTY and others, or **New host**.
4. Click a host. The first time, compare the server's fingerprint and confirm it.
5. Want it on the phone too? **Sync** → choose where to keep a copy, then open the same file on the phone.

Only want to look around? **Start right away** needs no password. You can set one later, and until
then the vault cannot be copied to other devices.

The whole story is in the [user guide](docs/user-guide.md).

## Your data

- Everything you save is encrypted on your device with a key made from your master password
  (Argon2id, XChaCha20-Poly1305). A cloud that carries the file sees only encrypted bytes.
- No account, no analytics, no advertising, no crash reports. Omnimea connects only to the servers
  and storage that you add.
- AI agents run on **your** server and talk to their own services from there, under your sign-in.
  Omnimea does not read their passwords or tokens.

More: [how it protects your data and what it cannot do](docs/security.md) · [privacy](PRIVACY.md).

## Documentation

| | |
|---|---|
| [User guide](docs/user-guide.md) | every screen, step by step |
| [Sync and backup](docs/sync.md) | several devices, a lost phone, a new password |
| [AI agents](docs/agents.md) | chat with agents that run on your servers |
| [Security](docs/security.md) | what is protected, how, and where the limits are |
| [When something goes wrong](docs/troubleshooting.md) | common problems and answers |
| [Command line](docs/cli.md) | the `sbvault` and `omnimea` tools |
| [Building](docs/building.md) · [Architecture](docs/architecture.md) | for developers |
| [Vault format](docs/sbvault-format.md) · [Records](docs/records.md) | the open file format |
| [Changes](CHANGELOG.md) | what is new in each version |

## Contributing

Reports, ideas, translations and code are welcome: [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

© 2026 DSavit. The app and the command-line tools are free software under **GPL-3.0-or-later** ([LICENSE](LICENSE)),
with an [additional permission for app stores](LICENSE-EXCEPTION.md). The vault format and its library
[`crates/sbvault`](crates/sbvault) are under **Apache-2.0 or MIT**, your choice, so that other programs
can read your file too. Omnimea stands on many open-source projects:
[their licences](app/src/licenses.txt).

Claude Code, Codex, OpenCode, Antigravity, Termius, PuTTY and other names belong to their owners.
Omnimea is not connected with them.
