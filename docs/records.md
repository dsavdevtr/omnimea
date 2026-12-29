# Vault records: kinds and fields

A supplement to the [vault format](sbvault-format.md) (section 6): which records and fields a client writes.
The file format does not depend on these schemes, but clients must understand each other, so the schemes are
shared. The licence is the same as that of the specification (Apache-2.0 or MIT).

Rules for all kinds:

- All fields are optional except `kind`. A missing field and `null` mean the same: "not set".
- A link to another record is its ID (a string). A link to a deleted or unknown record counts as "not set".
  The exception is `jump`: a missing jump host makes the connection impossible (an error, not a connection
  that goes around it).
- Number fields (`port`, `keepalive` and so on) are numbers. A client also accepts a string of digits;
  anything else is an error, not the default value.
- A client neither touches nor loses fields it does not know (merging keeps them).
- Secrets (passwords, private keys, passphrases) are kept in the fields as they are: the vault is
  encrypted. A key "only on this device" never gets into the synced vault at all. It is in the device's
  local vault (a linked slot, [format](sbvault-format.md), section 4) as the same kind of `key` record. A
  host may point to it with its `key` field; on other devices the link leads nowhere and counts as "not set".

Common fields: `name` (a string to show), `group` (ID of a group), `tags` (an array of strings), `notes` (a
string).

## `group`

Groups are nested through `group`. A reader breaks a cycle in the chain of groups at the first repeat.

Inherited fields (a group sets the default for its hosts and subgroups): `user`, `identity`, `key`, `jump`,
`theme`. The value is taken from the host itself, otherwise from the nearest group up the chain that sets
the field.

## `host`

| Field | Type | Meaning |
|---|---|---|
| `address` | string | name or IP; if not set, `name` |
| `port` | number | 22 by default |
| `user` | string | inherited |
| `password` | string | login password |
| `identity` | ID of an `identity` | user and way to log in; inherited |
| `key` | ID of a `key` | login key; inherited |
| `jump` | array of `host` IDs | ProxyJump: the chain of jump hosts in order; inherited |
| `theme` | string | terminal colour scheme: `shellbridge` (the app's own, shown as Omnimea), `dracula`, `nord`, `solarized-dark`, `solarized-light`, `gruvbox`, `catppuccin`, `one-dark`, `tokyo-night`; an unknown value means the client's default; inherited |
| `color`, `os` | strings | card colour and OS icon |
| `prod` | bool | production server: a red terminal frame, a warning before dangerous commands |
| `keepalive` | number | keep-alive interval, seconds |

The user and the way to log in are chosen for each of the fields `user`, `key` and `password`: the host's own
value, otherwise the one from its `identity`, otherwise the one inherited from groups. The key is tried
first, then the password; a key that cannot be used (its passphrase is missing) does not prevent logging in
with the password. The password is also used for keyboard-interactive, but only for hidden password prompts:
a client does not send it when asked for a one-time code or a new password.

`jump` works like ProxyJump in OpenSSH: for `jump = [h1, h2]` a client first builds the chain to `h1` (with
its own `jump`), then goes through `h2` to the host itself. A cycle is an error.

## `identity`

`user`, `password`, `key` (ID of a `key`). One identity can be attached to many hosts.

## `key`

| Field | Type | Meaning |
|---|---|---|
| `private` | string | the private key in the OpenSSH format (as in the file), may be encrypted with a passphrase |
| `public` | string | the public key as one line `type base64 comment` |
| `passphrase` | string | the passphrase, if the user chose to keep it |

Generation: Ed25519 (default), ECDSA P-256/384/521, RSA 2048–16384 bits (3072 by default, like
`ssh-keygen`). Import: an OpenSSH key is kept byte for byte (an encrypted one stays encrypted, its public
part is read without the passphrase); a PuTTY key (`.ppk`) is converted to the OpenSSH format and encrypted
with the same passphrase, and so are keys in the older PEM and PKCS#8 formats.

## `tunnel`

| Field | Type | Meaning |
|---|---|---|
| `host` | ID of a `host` | through which host |
| `type` | `local` \| `remote` \| `dynamic` | -L, -R, -D |
| `bind_address` | string | listening address; `127.0.0.1` by default |
| `bind_port` | number | listening port |
| `target_host`, `target_port` | string, number | where it leads (not for `dynamic`) |
| `autostart` | bool | reserved: start with the app |

`dynamic` is a SOCKS5 proxy (CONNECT, no authentication; the server resolves host names). The default
address is `127.0.0.1`: with `0.0.0.0`, a local or SOCKS tunnel opens the server's network to everyone who can
reach this computer, and the interface must warn about it. For `remote` this is the listening address on the
server; OpenSSH without `GatewayPorts` listens on loopback only.

## `snippet`

`command` (text with variables `{{name}}`), `dangerous` (bool), `tags`.

## `known_host`

`host` (a name or `[name]:port`, as in `known_hosts`), `key_type` (`ssh-ed25519` and so on), `key` (base64 of
the server's public key). A host may have several records (one per key type). A connection is refused if the
server presents a key that is not among this host's records; so that this does not happen for nothing, a
client asks the server for the known key types first, as OpenSSH does. Host names are compared without regard
to case. A damaged record (its key cannot be read) also leads to a refusal, not to "unknown host".

## `retired_key`

`key` (64 hex characters). An internal record, created when the data key changes ([format](sbvault-format.md),
section 10). It is not shown in the interface, and a client does not allow deleting or changing it.

## Records of the device's local vault only

These kinds are in the device's local vault (a linked slot, [format](sbvault-format.md), section 4) and never
get into the synced file: they may contain passwords and the content of configuration files.

### `history`: a host's command history

`host` (ID of the host), `commands` (an array of strings, oldest first; a client keeps the last 500). One
record per host. A client adds a command only if the terminal showed it (without echo, such as a password at
a prompt, it does not), and skips commands that begin with a space.

### `file_version`: earlier content of a file on a server

`host` (ID of the host), `path` (path on the server), `content` (the text as the editor read it), `saved_at`
(Unix milliseconds of the save that replaced it). A client keeps the last 20 per file and at most 32 MiB for
all files together (the oldest go first): the local vault is rewritten whole on every write.

### `webdav`: a copy of the vault on a WebDAV server

`url` (the address of the file itself, `…/name.omnimea`; `https`, plain `http` only to this computer and the
local network), `user`, `password` (an app password is better). At most one per device. A client merges this
copy every time the vault is opened and when the sync button is pressed: it reads the file (`GET`, an `ETag`
is required), writes what is missing (`PUT` with `If-Match`, the first time with `If-None-Match: *`) and reads
again until the copy has everything (some servers do not check `If-Match`). A copy that does not merge
(damaged, another vault) is not overwritten.

S3 storage (AWS, MinIO, Yandex Object Storage, Backblaze B2, Cloudflare R2) is the same record with a
non-empty `region`. Then `url` is the address of the object (path-style or virtual-hosted), `user` is the
access key and `password` its secret. Requests are signed with AWS Signature Version 4; conditional writes use
the same `If-Match` / `If-None-Match: *`. The key needs the right to list the bucket: without it, S3 answers
403 instead of 404 for a missing object.

### `pin`: the app's PIN lock

`salt` and `key` (arrays of bytes: the salt and Argon2id of the PIN with the vault's default parameters),
`password_at` (Unix seconds: when the master password last opened the vault on this device). At most one.
When the app locks, it seals the data key in memory with `key`; the PIN opens it, no later than 24 hours
after `password_at` and with at most 5 attempts. The sealed key is not written to disk. Whoever knows the data
key can find the PIN itself from `key`, so the PIN must not be the one of the phone or a bank card.

### `sftp_copy`: a copy of the vault on your own server over SFTP

`host` (ID of a host of this same vault: address, login, key and jump hosts are its own), `path` (path of the
file on the server; a relative one starts from the login's home folder). At most one per device. The server's
key must already be known (you connected to it before): no new keys are accepted during sync. The pass is the
same as for WebDAV: read the file, merge, write what is missing to a temporary file beside it and rename it
over, only if the file on the server is still the one that was read (compared by SHA-256 of the content);
otherwise read again. A copy that does not merge is not overwritten. A vault cannot be opened from SFTP on a
new device: the host is kept in the vault itself.

## `setting`

`name` (the setting's key, for example `ui.theme`), `value` (any JSON value).

## Import from `~/.ssh/config`

- Every `Host` without patterns (`*`, `?`, `!`) becomes a host. Its settings are worked out by OpenSSH's rules
  (the first value found wins; `Host *` and other patterns apply to the hosts they match; `IdentityFile` and
  `*Forward` add up). Lines are parsed as in OpenSSH: single and double quotes, `\` escapes, `#` at the
  beginning of a word starts a comment. `Include` is supported (with `*` in the file name); an `Include` inside
  a `Host` block applies to that block only. `%h` in `IdentityFile` is `HostName`.
- `HostName` → `address`, `Port` → `port`, `User` → `user`, the first `IdentityFile` → `key` (the key file and
  the `.pub` beside it are read into a `key` record; a key the engine cannot use is not saved,
  and the import warns about it), `ProxyJump` → `jump` (a hop named like an imported host points to it;
  `user@host:port` creates a separate host with that host's settings and its own user and port; hosts of the
  chain that are not in the config are created), `LocalForward`/`RemoteForward`/`DynamicForward` → `tunnel`
  records.
- `Match`, `ProxyCommand` and other options are not carried over: the import lists them in its warnings.
- Hosts go into the group `~/.ssh/config`. Importing again skips hosts with the same `name` in that group and
  keys with the same content.
