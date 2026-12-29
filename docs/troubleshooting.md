# Troubleshooting

[Русский](ru/troubleshooting.md) · [All documents](README.md)

- [Connecting](#connecting)
- [Terminal](#terminal)
- [Vault and sync](#vault-and-sync)
- [Agents](#agents)
- [Installing and starting](#installing-and-starting)
- [Where the data is](#where-the-data-is)
- [Reporting a problem](#reporting-a-problem)

## Connecting

First open the host's menu → **Connection log**. It shows where the connection stopped: at the address, at the server's key,
or at signing in.

| What you see | What to do |
|---|---|
| The address was not found | Check the spelling. A name from a home or office network works only inside it or over its VPN. |
| No answer, or the connection is refused | Is the server on? Is the port right (usually 22)? Does a firewall let you in? |
| "Server key changed — connection refused" | If the server was reinstalled, delete its old key in **Known hosts** and connect again. If you do not know a reason, ask the administrator first. |
| "Not accepted by the server" | Wrong user, key or password. The public key must be in `~/.ssh/authorized_keys` *of that user*. **Keys** → **Send to a host** puts it there. |
| "The key cannot be used" | The key has a passphrase that was not entered, or it is damaged. |
| It works from a computer but not from a phone | They are often in different networks. Use a VPN or a jump host. |

Omnimea does not yet support `ssh-agent`, agent forwarding, X11 and FIDO keys (`sk-…`).

## Terminal

**The session breaks when the phone's screen is off.** The phone stops background apps. In its settings, set Omnimea's
battery use to "no restrictions" and allow autostart if there is such a switch.

**A program ended when the connection dropped.** Run it in `tmux`: type `tmux`, start the program, and come back
later through the list of sessions.

**Ctrl+C copies instead of stopping the program.** Text is selected. Click once to clear the selection.

**The mouse does not select text.** The program has taken the mouse. Hold **Shift** while selecting.

**Colours are hard to read.** **Appearance** in the terminal's toolbar offers other schemes.

## Vault and sync

**I forgot the master password.** On the unlock screen choose **Recovery phrase** and enter the 24 words, then set a new password. If you
have neither the words nor another device where the vault opens, the data cannot be restored.

**The password does not fit, but I am sure of it.** Check the keyboard language and Caps Lock. Was a key file chosen when the
vault was made? Was the password changed on another device, so that this is an older copy?

**WebDAV refuses the login.** Most services want an *app password* here, not the main one. The folder must already exist.

**S3 answers 403.** The key must also be allowed to list the bucket.

**Changes do not reach the other device.** Press **Check & sync now** on the first one, then on the other. A copy on WebDAV, S3 or
SFTP is synced only when the vault opens and by this button.

## Agents

**The list shows no agents.** The agent must be installed for the user you log in as. Check in the terminal, for example with
`claude --version`.

**"Node.js 22+ is needed."** The system's Node.js is too old. Omnimea shows a command that installs a newer one for your
user only, without `sudo`.

**The agent asks to sign in.** Run the agent once in the server's terminal and sign in there.

**No limits are shown.** The agent does not report them, or has not yet since it was started.

## Installing and starting

**Windows warns about the installer.** It is not signed with a paid certificate yet. Compare the
[checksum](user-guide.md#check-the-file-you-downloaded), then **More info** → **Run anyway**.

**Android does not install the update.** If it says the app conflicts with another one, the installed copy was signed with a
different key (for example, one you built yourself). Sync or copy the vault first, then remove that copy and install again.

**The window stays empty on Windows.** Install the
[WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) from Microsoft.

## Where the data is

| System | Folder |
|---|---|
| Windows | `%APPDATA%\app.omnimea` (interface settings are in `%LOCALAPPDATA%\app.omnimea`) |
| Linux | `~/.local/share/app.omnimea` |
| macOS | `~/Library/Application Support/app.omnimea` |
| Android | The app's private storage. It is removed with the app. |

The vault file itself is where you put it when you created it. On a phone it is in the app's private storage, so **set a sync
copy before you remove the app**.

## Reporting a problem

Open an [issue](https://github.com/dsavdevtr/omnimea/issues/new/choose) and tell us:

- the version (**Settings** → **About**) and your system;
- what you did, what you expected, and what happened;
- if it is about connecting: the **Connection log**. **Before you paste it, remove addresses and names.**

Never send a vault, a password, a private key or the 24 words, to us or to anybody else. For a security problem, see
[SECURITY.md](../SECURITY.md).
