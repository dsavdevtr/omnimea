# Sync and backup

[Русский](ru/sync.md) · [All documents](README.md)

Omnimea has no servers and no accounts. You keep one encrypted file, the vault, and choose where its
copy lives. Every device merges its changes into that copy.

- [How it works](#how-it-works)
- [Choosing a place](#choosing-a-place)
- [A second device](#a-second-device)
- [A lost or stolen device](#a-lost-or-stolen-device)
- [Backups](#backups)
- [Messages you may see](#messages-you-may-see)

## How it works

- The storage sees only encrypted bytes. It cannot read your hosts, passwords or keys.
- You can work offline. Changes are merged the next time the copy is within reach.
- Two devices may change things at the same moment. Both changes stay; if it was the same field of the
  same host, the later one wins, and the earlier value is kept in the file's history.
- Deleting is final: a deleted host does not come back from an old copy.
- A vault file in a folder is written at every change; the folder's own program carries it on.
- A copy on WebDAV, Yandex Disk, S3, SFTP or in another app is synced **when the vault opens** and when you
  open **Sync** or press **Check & sync now** there. After changing something important, press the button.

**Never synced:** keys marked "only on this device", command history, earlier versions of edited files,
agent chats, the settings of this device, and the login to the storage itself.

A vault made with **Start right away** has no password and opens only on its own device. Set a password first:
**Settings** → **Set password**.

## Choosing a place

Open **Sync** → **Where to keep a copy**.

| Place | What you need |
|---|---|
| **A folder** synced by another program (Nextcloud, Dropbox, Google Drive, OneDrive, Syncthing) | On a computer, keep the vault file in that folder. Nothing else to set up. |
| **Nextcloud, or other WebDAV** | The server address, the file's path, your login and an *app password* (Nextcloud: Settings → Security). |
| **Yandex Disk** | Your login and an app password (Yandex ID → Security → App passwords → Files). |
| **S3-compatible storage** (AWS, MinIO, Backblaze B2, Cloudflare R2…) | The object's address, region, access key and secret. The bucket must exist. The key must be able to read and write the object and list the bucket. |
| **Own server over SFTP** | A host from your vault that you have connected to at least once. |
| **File of another app** (Android) | A file that Nextcloud or another app offers in Android's file picker. |

Good to know:

- The folder must already exist; Omnimea creates only the file.
- Use an app password, not your main one. It can be withdrawn without touching the account.
- Plain `http` works only inside your own network.
- If your server has its own (self-signed) certificate, Omnimea shows its fingerprint and asks once.
- Signing in to Google Drive, Dropbox and OneDrive directly is not there yet. On a computer, use their
  synced folder.

## A second device

1. On the first device, make sure the vault has a password and a copy in one of the places above.
2. Install Omnimea on the second device.
3. On the first screen point to the copy: **Open from WebDAV**, **Choose a vault file…** on a computer, or **File of
   another app** on a phone.
4. Enter the master password. The device stays connected to the same copy.

A vault cannot be opened *from SFTP* on a new device, because the server's address is inside the vault. Take
the file over once in another way (**Share vault file**), then switch SFTP on.

## A lost or stolen device

1. On a device you still have: **Sync** → the lost device → **Revoke**.
2. Set a new master password and write down the **new** 24 words. The old password and words stop working for
   the shared vault.
3. Your other devices say that the vault got a new key and ask for the new password once. Changes they had not
   synced yet are kept.
4. **Replace the SSH keys and passwords that were on the lost device**, on the servers themselves. What a
   device has already opened cannot be taken back.
5. Withdraw the device's app password in Nextcloud or another storage.

If a device was only sold or given away, delete the app and its data there, and revoke it too.

## Backups

Sync is not a backup: a host deleted by mistake is deleted everywhere. Once in a while, copy the `.omnimea`
file to another place, such as a USB stick. It is encrypted, so the place does not have to be secret.

To check a backup, open it on another device with your password. Keep the 24 words somewhere else than the
file.

> A backup opens with the password it had on the day it was made.

## Messages you may see

**"The vault got a new key on another device."** Somebody revoked a device or changed the key. If that was
you, enter the new password. If you did nothing of the kind, somebody with access to the sync folder put a
file there. Choose **Not mine**: the file is set aside and your vault goes on as before. Then find out who
can write to that folder.

**"This is an older copy."** The storage has not finished downloading, or somebody put an old file back. Wait
for the sync program to finish, then press **Check & sync now**.

**"Copies kept."** Omnimea found files of the same vault that it merged but did not delete, because they may
be your backups. That is fine.

**A file named `… (previous key 1)` or `… (not mine 1)`.** Set aside after a key change or after **Not mine**.
When everything works, you can delete it.
