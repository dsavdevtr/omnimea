# Privacy policy

[Русский](docs/ru/privacy.md)

In force from 29 December 2026, for Omnimea 0.6.0 and later.

**Omnimea collects nothing about you.** The app has no accounts, no advertising, no analytics and no crash reports that
are sent anywhere. Its authors run no server that the app talks to.

## What the app stores, and where

| What | Where |
|---|---|
| Hosts, passwords, keys, tunnels, snippets, known hosts | In your vault: an encrypted file on your device, and in the place *you* choose for its copy |
| Keys "only on this device", command history, earlier versions of edited files, storage logins | On your device, encrypted |
| Agent chats and drafts | On your device, encrypted. **Settings** → **Agent chat history** sets for how long |
| Theme, language and other settings; the device's ID and name; the list of vaults | On your device, not encrypted |

A device's name and system (such as "laptop, linux") are written in the vault, so that you can tell your devices apart.

## What the app connects to

Only to what you set up yourself:

- **your servers**, over SSH;
- **your storage** for the vault's copy (WebDAV, Yandex Disk, S3, SFTP), if you turned it on. It receives the encrypted
  file and, like any server, sees your network address and login. Its own privacy policy applies;
- **links** you tap open in your browser.

The app does not check for updates by itself.

## AI agents

If you use an AI agent, it runs on your server under your own account with its maker. Your messages, attached files and
the parts of the project the agent reads go from your server to that maker, under its terms. Omnimea passes your
messages to the agent on the server and nowhere else.

Omnimea keeps some files on the server for this. They are listed in [AI agents](docs/agents.md#what-omnimea-leaves-on-the-server).

## Android permissions

| Permission | Why | When it is asked |
|---|---|---|
| Internet | Connections to your servers and storage | Not asked by Android |
| Fingerprint | Opening the vault with a fingerprint | When you turn it on |
| Notifications | Showing open connections; an agent waits for you | When first needed |
| Work in the background (foreground service) | Keeping sessions and tunnels alive | Not asked by Android |
| All files access | Showing the phone's folders in **Files** | When you open the phone's files. Everything else works without it |

Camera and photos are used only through the system's own window, when you attach a picture.

## Deleting your data

Delete the vault file and its copies, then uninstall the app. On a computer, also delete the app's data folder
`app.omnimea` ([where it is](docs/troubleshooting.md#where-the-data-is)). On servers, delete the files named above.

## Questions and changes

Ask in [Issues](https://github.com/dsavdevtr/omnimea/issues). Do not put private data there. If this policy changes, the
new text appears in this file, and its history can be seen in the repository.
