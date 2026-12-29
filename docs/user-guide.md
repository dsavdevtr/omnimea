# User guide

[Русский](ru/user-guide.md) · [All documents](README.md)

This guide goes through Omnimea from the first start to daily work. You do not have to read it in
order: each section stands on its own.

- [Installing](#installing)
- [The vault: your one file](#the-vault-your-one-file)
- [Hosts and groups](#hosts-and-groups)
- [Keys and identities](#keys-and-identities)
- [Terminal](#terminal)
- [Files and the editor](#files-and-the-editor)
- [Tunnels](#tunnels)
- [Snippets](#snippets)
- [On a phone or tablet](#on-a-phone-or-tablet)
- [Settings](#settings)
- [Keyboard](#keyboard)

Two topics have pages of their own: [sync and backup](sync.md) and [AI agents](agents.md).

## Installing

Take the file for your system from [Releases](https://github.com/dsavdevtr/omnimea/releases).

**Android** (7.0 or newer, 64-bit ARM). Open the `.apk` on the phone. Android asks you to allow
installing apps from the browser or file manager you opened it with; allow it and go on. An update
is installed over the old version and keeps your data.

**Windows** (10 or 11, 64-bit). Run the `-setup.exe`. The installer is not signed with a paid
certificate yet, so Windows shows "Windows protected your PC". Choose **More info**, then **Run anyway**.

**Linux** (64-bit). `sudo apt install ./Omnimea_…_linux_amd64.deb`. The file's page in Releases says
which systems it suits; on others, [build it yourself](building.md).

**macOS and iOS.** There are no ready files yet: [build from source](building.md#macos-and-ios).

### Check the file you downloaded

Each release has a `SHA256SUMS` file. Compute the checksum of your download and compare it with the
line there: they must be the same.

```sh
# Windows (PowerShell)
Get-FileHash .\Omnimea_0.6.0_windows_x64-setup.exe

# Linux
sha256sum Omnimea_0.6.0_linux_amd64.deb
```

## The vault: your one file

All you save in Omnimea is in one encrypted file with the ending `.omnimea`. We call it the *vault*.

On the first start there are three ways to begin:

| Button | When to choose it |
|---|---|
| **Create a new vault** | The usual choice. You choose where the file is and set a password. |
| **Start right away** | To look around. No password: the file opens only on this device and cannot be copied to others. Set a password later: **Settings** → **Set password**. |
| **Open from WebDAV**, or a file you already have | You already use Omnimea on another device. See [sync](sync.md#a-second-device). |

### Master password and the 24 words

The master password opens the vault. A phrase of several random words is best: long, and easy to
remember. **Suggest a password** makes one for you. The meter shows how long guessing it would take
if someone got hold of the file.

Next, Omnimea shows **24 recovery words**. They open the vault if you forget the password.

> Write the words on paper and keep the paper away from the computer. Do not photograph them. There
> is no "forgot my password" service: without the password and the words nobody can help you.

**Stronger protection** makes each guess about five times dearer for an attacker. Opening the vault
then takes a second or two longer.

**A key file** is an optional second secret: any file without which the password does not work. If you
lose it, only the 24 words help.

### Unlocking faster

- **Quick unlock**: the fingerprint on Android, the system's key store on a computer. On Linux it
  lasts until the restart.
- **PIN** (6 to 12 digits): opens the vault after a lock. The master password is still asked for once a
  day, after five wrong PINs, and after the app restarts.

Both are for convenience on *this* device. They do not weaken the file itself.

### Bringing hosts from other programs

Press **Ctrl+K** and type "import":

- `~/.ssh/config` with keys, jump hosts and port forwards;
- PuTTY, MobaXterm, SecureCRT: addresses, ports, users, keys and jump hosts.

Saved passwords are never brought over. Termius has no export, so its hosts are added by hand.

## Hosts and groups

<img src="images/en/desktop-hosts.png" alt="The hosts screen" width="720">

**New host** asks for an address, a user, and a password or key. The rest is optional. For a quick
visit, type `ssh user@host` in the search field and press Enter: nothing has to be saved first.

**Groups** save typing. Set a user, key or jump host on the group, and every host in it uses them
unless it has its own. Groups can be inside groups.

**Via host (ProxyJump)** is for servers you cannot reach directly. Choose the host to go through;
that host can have a jump host too.

**Production server** marks a host you must be careful with: a red mark, and a question before
dangerous snippets.

Right-click a host (long press on a phone) for the menu: open in the terminal, in files, in the pane
beside, duplicate, copy the address, delete.

### The first connection

Every server has a key that proves it is the same server. The first time, Omnimea shows the key's
fingerprint and asks. Compare it with the server:

```sh
ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub
```

or with what the administrator gave you. After that the key is in the vault, on all your devices.

If the key *changes*, Omnimea does not connect. That happens after a server is reinstalled, but also
when somebody intercepts the connection. If you know the reason, delete the old key in **Known hosts**
and connect again.

## Keys and identities

**Keys** → **New key** makes an Ed25519 key: a good choice if nothing else is required. ECDSA and RSA
are there for old servers. **Import** takes keys in the OpenSSH, PEM and PuTTY formats.

- **Send to a host** adds the public key to `~/.ssh/authorized_keys` on the server, like `ssh-copy-id`.
- **Only on this device** keeps a key out of the synced file. Other devices will not have it.
- A **passphrase** can be saved in the vault or asked for each time.

An **identity** is a user with a password or key that many hosts share. Change it once and it changes
for all of them.

## Terminal

<img src="images/en/desktop-terminal.png" alt="The terminal with the files panel" width="720">

Click a host. Omnimea connects and shows the `tmux` sessions and AI agents running there. Choose one of
them, **New agent**, or **Terminal** for a plain one. More about [agents](agents.md).

**Tabs and panes.** Each connection is a tab. **Panes** puts up to four in one window, in columns,
rows or a grid.

**If the connection drops**, Omnimea reconnects by itself and shows the last screen meanwhile. A
program that ran in the plain terminal ends with the connection, as in any SSH client. To keep it, run
it in `tmux`.

**Suggestions.** The grey text is the rest of a command from this host's history, your snippets or
common commands. **→** takes it, **Ctrl+Space** opens the list. A command that starts with a space is
not remembered.

**Copying.** Select with the mouse, then right-click or **Ctrl+Shift+C**. In programs that take the
mouse themselves, hold **Shift**. **All text** in the menu opens the output as ordinary text.

**Pasting several lines.** When the shell would run each line at once, Omnimea shows them first.

**Search** finds words in the output, and turns suggestions, highlighting and the paste check on and off.

**Appearance** changes the colours for this tab, for the host on every device, or for all terminals.

**The connection log** (host menu) tells step by step how a connection went. Look there first if a
server does not let you in.

**Local terminal** (computers only) opens a shell on this computer: PowerShell on Windows.

## Files and the editor

<img src="images/en/desktop-files.png" alt="Two file panes and the transfer queue" width="720">

The **Files** tab has two panes. Each shows this device or a server, so you can also copy from one
server to another. Choose files (**Ctrl** or **Shift** with a click for several) and press an arrow,
or drag them. From your file manager, drop files on the server's pane.

- Folders are copied whole.
- An interrupted transfer goes on where it stopped.
- A file with the same name is replaced only after you confirm.
- Right-click for rename, permissions, delete, "Open in…". There is no recycle bin on a server.
- The magnifier searches in the folder's files, also with regular expressions.

A click on a text file opens the **editor**:

- highlighting for common languages and configuration files;
- encodings other than UTF-8, and both kinds of line endings;
- if you may not write the file, **Save with sudo**;
- if the file changed on the server meanwhile, you are told before anything is overwritten;
- **History** keeps the last 20 versions your saves replaced, on this device only, encrypted.

## Tunnels

A tunnel leads a port through the SSH connection.

| Type | What it does | Example |
|---|---|---|
| **Local (-L)** | A port on your computer leads to an address the server can reach | Open a database on the server as `localhost:5433` |
| **Remote (-R)** | A port on the server leads to an address your computer can reach | Show a site from your laptop to someone who can reach the server |
| **SOCKS5 (-D)** | A proxy on your computer; connections leave from the server | A browser that must reach pages of the office network |

Create one with **New tunnel**, then switch it on. The table shows traffic and connections. By default
a tunnel listens on `127.0.0.1`, that is, only for this device. With `0.0.0.0` everyone on your network
can use it, so do that only on purpose.

## Snippets

A snippet is a command you keep. Variables look like `{{service}}`: Omnimea asks for the value when the
snippet runs. **Dangerous** snippets need a confirmation on production servers. A **Quick action** is a
button in the agent chat.

## On a phone or tablet

- **The key row** above the keyboard has Esc, Tab, Ctrl, Alt, arrows and more. Choose which keys in
  **Settings** → **Keys above the keyboard**.
- **A long press** is the right mouse button: menus, selecting text.
- **Swipe** in the terminal to scroll.
- **In the background** open terminals, files and tunnels go on running. Android shows a notification
  with **Disconnect all**. If nothing is open, the vault locks after five minutes (**Settings** →
  **Lock in the background**).
- **Files on the phone**: the first time, Android asks for "All files access". Without it everything
  else works; only the phone's own folders are not shown.
- Some phones stop background apps to save power. If sessions break off, allow Omnimea to work without
  battery limits in the phone's settings.

## Settings

Theme, accent colour, language (English, Russian), interface size, terminal font and colours, agent
notices and how long agent chats are kept, security, and **About** with the version and the licences
of everything Omnimea is made of. Settings belong to this device. Colours kept for a host go with the
vault.

## Keyboard

| Keys | What they do |
|---|---|
| **Ctrl+K** (**Ctrl+Shift+K** in a terminal, **Cmd+K** on a Mac) | Palette: find a host, a snippet or an action |
| **Ctrl+Shift+C** or **Ctrl+Insert** | Copy in the terminal |
| **Ctrl+C** | Copies while text is selected, otherwise interrupts the program |
| **Ctrl+Shift+V** or **Shift+Insert** (on Windows also **Ctrl+V**) | Paste in the terminal |
| **→** | Take the grey suggestion |
| **Ctrl+Space** | List of suggestions |
| **Ctrl+S** | Save in the editor |
| **Enter** / **Ctrl+Enter** | In the agent chat: send / new line |
| **Alt+Enter** | In the agent chat: send now, without waiting for the turn to end |
| **Middle click** on a tab | Close it |
