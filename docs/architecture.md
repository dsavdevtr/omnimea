# How Omnimea is built

[All documents](README.md)

For those who want to read or change the code.

```
┌──────────────────────────────────────────────┐
│ app/src            interface: Svelte 5, xterm.js, CodeMirror
├──────────────────────────────────────────────┤
│ app/src-tauri      window, system dialogs, key stores, Android and iOS parts
├──────────────────────────────────────────────┤
│ crates/sb-app      what the window can ask for: open, save, connect, sync
├──────────────────────────────────────────────┤
│ crates/sb-core     hosts, SSH, SFTP, tunnels, sync, agents
├──────────────────────────────────────────────┤
│ crates/sbvault     the encrypted file, and nothing else
└──────────────────────────────────────────────┘
  crates/sbvault-cli the command line, on top of sb-core
```

Each layer knows only those below it.

## The parts

**`crates/sbvault`** reads, writes and merges the vault file. It knows nothing about SSH or hosts. Its format is
[described separately](sbvault-format.md), and it has its own, more permissive licence (Apache-2.0 or MIT), so that other
programs can use it.

**`crates/sb-core`** is all the work that needs no window:

| File | What it does |
|---|---|
| `model.rs` | Records of the vault as hosts, groups, keys ([fields](records.md)) |
| `ssh.rs`, `tunnel.rs`, `sftp.rs` | Connections, on top of [russh](https://github.com/Eugeny/russh) |
| `sync.rs`, `remote.rs`, `webdav.rs` | Merging copies in a folder, on WebDAV and S3 |
| `device.rs` | What belongs to this device; quick unlock |
| `tmux.rs`, `detect/` | Agents in tmux: finding them, reading their state (rules in `manifests/*.toml`) |
| `acp.rs`, `omnimea-acp.py`, `wake.rs` | Agent chats, the helper on the server, wake-ups |
| `git.rs`, `quick.rs` | Changes, checkpoints, worktrees; quick actions |
| `ssh_config.rs`, `clients.rs` | Import from OpenSSH and other programs |

**`crates/sb-app`** holds the open vault, connections and running tunnels, and gives the window ready answers. It does not
depend on Tauri, so its tests run without a window.

**`app/src-tauri`** is thin: it passes calls from the window to `sb-app`, and has the parts that differ between systems. The
Android project is in `gen/android`.

**`app/src`** is the interface. `api/` has two backends: the real one and `mock.ts` with made-up data for a browser, tests and
screenshots. Texts in both languages are in `i18n.ts`. Colours and sizes come from `design/tokens.json`.

## Decisions worth knowing

- **Secrets stay in Rust.** The window gets a private key or password only when the user asks to see it.
- **The window has no network.** The content security policy forbids it; all connections are made in Rust.
- **No conflicts in sync.** The vault is a set of small changes with timestamps. Merging is the union of the sets, in any
  order, with the same result.
- **Nothing to install on servers.** Agents are run and found with ordinary shell commands over SSH. A chat's agent keeps
  running under a small shell wrapper with its messages in files, so devices can come and go.
- **Cryptography only from known libraries** ([RustCrypto](https://github.com/RustCrypto)).

## Where to start

- A text or a colour: `app/src/i18n.ts`, `app/src/design/tokens.json`, then `pnpm dev`.
- A new terminal agent: a manifest in `crates/sb-core/manifests/`.
- A new kind of storage: the `Remote` trait in `crates/sb-core/src/remote.rs`.
- A change in the vault's format: first an issue, then [the specification](sbvault-format.md), then code.

Rules for contributions are in [CONTRIBUTING.md](../CONTRIBUTING.md).
