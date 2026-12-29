# Security

[Русский](ru/security.md) · [All documents](README.md)

What protects your data in Omnimea, and what does not. To report a vulnerability, see
[SECURITY.md](../SECURITY.md).

> Omnimea is a beta. It has tests and was reviewed by its authors, but **no independent security audit has been
> made yet**. Take that into account for servers where a mistake is costly.

## In short

- Everything you save is in one file, encrypted on your device. Clouds and file servers get only encrypted bytes.
- The key comes from your master password. We do not have it and cannot restore it.
- There is no Omnimea server, no account and no telemetry.
- The code is open, and the [file format](sbvault-format.md) is described so that others can check it.

## How the vault is encrypted

| Part | What is used |
|---|---|
| Password → key | Argon2id, 64 MiB of memory, 3 passes. **Stronger protection**: 256 MiB, 4 passes |
| Data | XChaCha20-Poly1305: hidden, and any change is noticed |
| Hashes | BLAKE2b |
| Recovery | 24 words, 256 random bits |

Omnimea uses known algorithms from open libraries and has none of its own making.

**What can be seen without the password:** the vault's ID, IDs and number of devices, the time of the last password
change, the sizes of the parts, and whether a key file is used. Names, addresses, users and keys cannot be seen.

## Can the password be guessed?

If somebody gets the file, they can try passwords on their own computers, and no app can slow them down or lock
them out: they do not need the app. Two things decide:

1. **The password.** Four or more random words, or **Suggest a password**. A short or well-known one is found in spite
   of any encryption.
2. **The price of each guess.** That is what Argon2id is for. **Stronger protection** raises it about five times.

A **key file** helps too: without it, no password fits. Do not keep it beside the vault.

A one-time code (Google Authenticator) would not help here: it protects a login to a server, and there is no server.

## Unlocking on your device

- **Fingerprint (Android)**: the vault's key is encrypted by the phone's secure key store. A new fingerprint added to
  the phone turns this off.
- **Quick unlock (computers)**: the key is in the system's store (Windows Credential Manager, macOS Keychain, the Linux
  kernel's keyring). Any program running as you can ask that store. It is a convenience, not a second lock.
- **PIN**: works only while the app is running, for at most 24 hours after the master password. After five wrong PINs the
  password is needed. Do not use the PIN of your phone or bank card.
- **Start right away**: there is no password, and the key is kept on the device. This protects a copied vault file, not a
  device in someone else's hands.

## Connections

- SSH and SFTP are encrypted by the protocol. Omnimea remembers each server's key and refuses to connect if it changes.
- Passwords are sent only to hidden password prompts, not to questions about one-time codes.
- Tunnels listen only on this device unless you choose otherwise.
- WebDAV and S3 go over `https`. Plain `http` is allowed only inside a local network.
- A program on a server cannot write to your clipboard until you allow it for that host.
- Pasting several lines that would run at once is shown to you first.

## What Omnimea cannot protect from

- **Malware on your device** while the vault is open. It can see what you see.
- **An unlocked device in someone else's hands.** Lock the screen, set a PIN or fingerprint.
- **A server that was broken into.** It sees what you type and send there.
- **A weak master password**, if the file leaks.
- **What a lost device had already opened.** [Revoke it](sync.md#a-lost-or-stolen-device) *and* replace the keys on the
  servers.
- **An AI agent with full access.** See [permissions](agents.md#permissions-what-an-agent-may-do).

## Good habits

1. A master password of several random words, used nowhere else.
2. The 24 words on paper, away from the devices.
3. A backup of the vault file once in a while.
4. A separate SSH key for each device or purpose, with a passphrase for important servers.
5. A host key compared at the first connection.
6. Files downloaded only from [Releases](https://github.com/dsavdevtr/omnimea/releases), with the checksum compared.
