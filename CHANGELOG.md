# Changelog

What changed for those who use Omnimea. Versions follow [Semantic Versioning](https://semver.org); while the first number
is 0, the version is a beta.

## 0.6.0, 29 December 2026

The first public release. **Beta**: please keep a backup of your vault.

**What is in it**

- Hosts, groups, identities and keys in one encrypted file; import from `~/.ssh/config`, PuTTY, MobaXterm and SecureCRT.
- Terminal with tabs and panes, suggestions, search, colour schemes, jump hosts; it reconnects by itself.
- Files over SFTP in two panes, with a queue, resuming and an editor.
- Tunnels: local, remote and SOCKS5.
- Sync without an account: a folder, WebDAV and Nextcloud, Yandex Disk, S3, your own server.
- AI agents on your servers: chats over ACP, sessions in `tmux`, notifications, changes and checkpoints.
- Android, Windows and Linux. English and Russian.

**Changed since the test versions (0.5 and earlier)**

- The vault format is fixed as version 1: later versions will read files written by this one.
- If somebody puts a forged file with a "new key" into your sync folder, **Not mine** sets it aside. Before, the forgery
  stopped sync until it was removed by hand.
- Limits of Claude Code are shown only as the agent itself reports or stores them. Omnimea no longer asks Anthropic's service.
- **Settings** → **About** shows the version and the licences of all libraries.
- Android no longer offers to save the master password in Google or another password service. For the same reason these
  services do not fill in the app's fields.
- Much lower use of processor and battery, above all in the background.
