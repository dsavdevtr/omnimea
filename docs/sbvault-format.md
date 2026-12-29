# Omnimea vault format (`.omnimea`), version 1

A vault file is named `<name>.omnimea`. Before the app was renamed in 0.5.0 (its working name was
Shellbridge), files were named `<name>.sbvault`: a client must open and merge them just the same. The
internal name of the format is `sbvault` (the `format` field, the AAD and KEK strings below, the
reference crate). It is part of the encryption and does not change.

**Status: version 1 is fixed as of Omnimea 0.6.0.** Files written by 0.6.0 will stay readable. Any
incompatible change gets a new `version` number. The reference implementation is the crate
[`crates/sbvault`](../crates/sbvault).

The key words "must", "must not" and "may" are used in the sense of RFC 2119.

This specification and the reference crate `sbvault` are licensed under Apache-2.0 or MIT, at your
choice: any client may support the format.

## 1. Goals and threat model

- The file can be kept anywhere (a cloud, a USB stick, an e-mail). Whoever gets the file without the
  password sees only the metadata listed in section 11, never the data.
- The transport is not trusted: a client notices when a file was replaced, damaged, truncated or rolled
  back.
- Several devices write to their own copies independently. Any copies of one vault merge without
  conflicts, and the result does not depend on the order of merging.
- Cryptography uses ready primitives only: Argon2id (RFC 9106), XChaCha20-Poly1305
  (draft-irtf-cfrg-xchacha), BLAKE2b (RFC 7693), DEFLATE (RFC 1951), the BIP-39 word list.

Outside the model: malicious code on a device whose vault is open; a device that already has the data key
(the protection against it is revoking the device, section 10).

## 2. Container

The file is a ZIP archive. All entries are stored without compression (method 0, Stored): data is
compressed before it is encrypted.

| Entry name | Encrypted | Content |
|---|---|---|
| `header.json` | no | format version, vault ID, key slots (section 4) |
| `manifest.mac` | yes | what the archive holds, hashes of the entries, device counters (section 7) |
| `snapshot.bin` | yes | the full state at the last compaction (section 6) |
| `devices.bin` | yes | device registry (section 8) |
| `ops/<device>-<number>.bin` | yes | the log of one device's changes, segment `<number>` |

- `<device>` is the device ID: 16 lowercase hexadecimal characters (8 random bytes).
- `<number>` is a decimal integer ≥ 1 without leading zeros. A segment never changes once written.
- A writer puts `header.json` first and the other entries in byte order of their names. The modification
  time of every entry is 1980-01-01 00:00.
- A reader must reject a file without `header.json`, and must ignore (with a warning) entries with other
  names and compressed entries. If a name repeats, the reader takes one of the entries; a replacement is
  still visible by its hash in the manifest.
- Limits: the file and the sum of all entries read ≤ 256 MiB (entries of a forged ZIP can overlap),
  ≤ 10,000 entries, the unpacked JSON of one entry ≤ 64 MiB. A writer must refuse to write a file that
  breaks these limits rather than create an unreadable one.

## 3. Sealed entry

All entries except `header.json` are sealed in the same way:

```
entry      = nonce (24 bytes) || ciphertext || tag (16 bytes)
ciphertext = XChaCha20-Poly1305(key = DEK, nonce, plaintext, AAD)
plaintext  = raw DEFLATE (RFC 1951, no zlib header) of UTF-8 JSON
AAD        = "sbvault/1\n" || vault_id || "\n" || entry name    (ASCII)
```

- `nonce` is 24 random bytes from the OS generator, new for every entry written.
- `DEK` is the data key, 32 random bytes (section 4).
- The AAD ties an entry to its vault and its name: a segment cannot be renamed or moved to another vault.
- An entry whose tag does not match (or whose JSON does not parse) is dropped with a warning; the others
  are still read. If a verified manifest lists such an entry, the client keeps its bytes as they are the
  next time it writes the file (what we could not read is not destroyed). If the manifest does not list
  it, the entry is removed: otherwise a file could be inflated with junk that never goes away.
  `devices.bin` and `manifest.mac` are built anew on every write.

## 4. `header.json` and key slots

```json
{
  "format": "sbvault",
  "version": 1,
  "vault_id": "1b4e28ba-2fa1-41d2-883f-0016d3cca427",
  "rev": "0193a0f5e2c1-00000000-9f86d081884c7d65",
  "slots": [
    {
      "kind": "password",
      "keyfile": false,
      "kdf": { "alg": "argon2id", "v": 19, "m_kib": 65536, "t": 3, "p": 1 },
      "salt": "<16 bytes hex>",
      "nonce": "<24 bytes hex>",
      "wrapped": "<48 bytes hex>"
    },
    { "kind": "recovery", "kdf": { ... }, "salt": "...", "nonce": "...", "wrapped": "..." }
  ]
}
```

- If `version` is higher than supported, the reader must refuse to open the file.
- `vault_id` is a UUID v4 in lowercase. All copies of one vault have the same `vault_id`. A reader rejects
  a file where it is anything else: `vault_id` becomes part of file names and OS key store records.
- `rev` is the HLC stamp (section 5) of the last change of the header (a password change and so on). When
  copies merge, the header with the greater `rev` wins.
- The hash of `header.json` is written in the manifest: a header changed without the data key is noticed
  after opening.

A slot holds the data key wrapped with the slot's key (KEK), as in LUKS: a password change replaces the
slot, and the data is not re-encrypted.

```
KEK     = Argon2id(password = input, salt = salt, m = m_kib, t, p, version 0x13,
                   secret K = BLAKE2b-256(key file) if keyfile = true, otherwise empty;
                   output length 32)
wrapped = XChaCha20-Poly1305(KEK, nonce, DEK, AAD = "sbvault/1\n" || vault_id || "\nslot")
```

| `kind` | Argon2id input | Required |
|---|---|---|
| `password` | the master password in the NFC form (Unicode, UAX #15), UTF-8 | yes, at least one |
| `recovery` | the 32 bytes of entropy of the recovery key | yes, created with the vault |
| `linked` | no KDF, see below | for a device's local vault |
| `fido2` | reserved: an hmac-secret/PRF secret | no |

- **Password normalisation.** A keyboard may send the same letter as one character ("é") or as two ("e" and
  an accent). The KDF gets the NFC form, so the password opens the vault on every device. If the text
  typed is not in NFC, a reader must also try the bytes as typed and then the NFD form (macOS sends it):
  this opens slots made before this rule. New slots are made from NFC only.
- **Key file** (a second factor, as in KeePass): any file. The KDF gets its BLAKE2b-256 hash as the secret
  K of Argon2id. A slot with `keyfile: true` does not open without the key file.
- **Recovery key**: 256 bits from the OS generator, shown as 24 English BIP-39 words (the BIP-39 word list
  and 8-bit checksum; the BIP-39/PBKDF2 seed is not used).
- Default parameters: `m_kib = 65536` (64 MiB), `t = 3`, `p = 1`. When making a slot, a client must not go
  below `m_kib = 19456`, `t = 2`. When opening, a client must reject `m_kib > 262144` (256 MiB), `t > 16`,
  `p > 16`: a file with somebody else's parameters must not eat up a phone's memory.
- Opening: the client tries all slots of the wanted kind; the one whose tag matches is the right one. A slot
  with wrong or excessive parameters is skipped. There are at most 8 slots: a file with more does not open.
  One opening costs at most `2^22` KiB·passes (the sum of `m_kib · t` over all Argon2id runs, including
  retries of the password in another Unicode form). That is one slot at the limit or about 21 runs with
  the default parameters. Slots beyond the budget are skipped as excessive.
- TOTP, biometrics and a PIN are locks of the app on one device and never get into the file.
- **Linked slot** (`linked`) opens a vault with the data key of another vault, without a password. A
  device's local vault (keys "only on this device") works like this: it is never synced and opens when the
  main one is open. The fields `kdf` and `salt` are absent, and `parent` is the `vault_id` of the main vault:
  ```
  KEK = BLAKE2b-256(DEK of the main vault || "sbvault/1 linked\n" || vault_id of the linked vault)
  ```
  `wrapped` and the AAD are as in the other slots. When the main vault gets a new data key (a device is
  revoked, section 10), the client re-links the linked vaults. A device may have several of them. Omnimea
  keeps two: the local one (`<vault_id>.local.sbvault`) and the agents' data (`<vault_id>.agent.sbvault`:
  chat history and drafts). The second is created anew on every write (new `vault_id` and data key) instead
  of being appended to, so what was deleted from it does not stay in old segments.
- **Quick unlock**: a client may keep the data key in the OS key store and open the file with it, without
  a slot. Then the manifest must decrypt with this key and must sign exactly this `header.json`; otherwise
  the key is refused (a header without slots, slipped in by the transport, must not open and then be signed
  on saving).

## 5. Hybrid logical clock (HLC)

A stamp is the string `"<ms>-<counter>-<device>"`: `<ms>` is 12 hex characters (Unix time in
milliseconds), `<counter>` is 8 hex characters, `<device>` is the device ID. All characters are lowercase,
the length is 38. Stamps are ordered as strings, which is the same as ordering the tuples.

A device's new stamp: `ms = max(OS clock, ms of the last stamp seen)`; if `ms` equals the last one seen,
`counter + 1`, otherwise `0`. "Seen" means all stamps in the open vault, so a new change is always later
than anything the device has already seen.

## 6. Data: records, fields and merging

The state of a vault is a set of **elements**:

```json
{ "r": "<record ID, UUID v4>", "f": "<field name>", "t": "<HLC>", "v": <any JSON value> }
```

- A record (host, group, key, tunnel, snippet, known host, setting) is all the elements with one `r`.
- The value of a field is the element with the greatest `t` among the elements of that `(r, f)` (last
  writer wins, per field). If two elements have the same `t` (possible only through a client's mistake),
  the greater JSON text of `v` in compact serialisation wins (no spaces, object keys ascending).
- The value `v` is nested at most 32 levels deep (otherwise readers will not parse the entry).
- For each pair `(r, f)` the 4 elements with the greatest `t` are kept: the value and 3 earlier ones (the
  field's history, so that a value that lost to a simultaneous edit can be brought back).
- **Deletion is final.** If a record has at least one element with `f = "deleted"`, `v = true`, only such
  an element with the greatest `t` is left of the record. All its other elements (and the history of its
  fields, secrets included) are dropped, also those that arrive later from other devices.
- Merging two states: the union of the sets, then the same selection rules. The operation is commutative,
  associative and idempotent, so the order in which segments and copies arrive does not matter. Elements of
  old values leave the file at compaction (section 9).

Reserved fields:

| Field | Value |
|---|---|
| `kind` | kind of record: `host`, `group`, `identity`, `key`, `tunnel`, `snippet`, `known_host`, `setting`; the internal `retired_key` (section 10) |
| `deleted` | `true`: the record is deleted (a tombstone, see above). To bring back a deleted record, create a new one |

A record ID is a string of 1–64 bytes (a client creates a UUID v4), a field name is 1–128 bytes; a reader
drops elements with other lengths. The fields of each kind are described in [records.md](records.md); the
file format does not depend on them.

`snapshot.bin` and `ops/*.bin` hold the same thing: a JSON array of elements. A device's segment holds the
elements that were not in the file at the time of writing; the snapshot holds the whole state.

## 7. Manifest `manifest.mac`

```json
{
  "t": "<HLC of writing the file>",
  "writer": "<device ID>",
  "header": "<BLAKE2b-256 hex of the bytes of header.json>",
  "entries": { "snapshot.bin": "<BLAKE2b-256 hex>", "devices.bin": "...", "ops/9f86d081884c7d65-3.bin": "..." },
  "counters": { "9f86d081884c7d65": 3 }
}
```

The manifest is sealed like any entry, so it is signed with the data key (the AEAD works as a MAC) and hides
the counters. On opening a client checks:

1. The manifest is there and decrypts. Otherwise: a warning "the content of the file is not verified".
2. The hash of `header.json` matches. Otherwise: a warning "the header was changed". The client does not
   write the file over such a header (that would sign the replacement, for example a removed recovery slot)
   until the user sets a new password. Then the password slots are replaced and the others are signed as
   they are. If such a header has no recovery slot, a new password is not accepted: a new data key is needed
   (section 10), which writes the whole header.
3. Every entry in `entries` is there and its hash matches. Otherwise: a warning "a segment is missing or
   changed" (the file is truncated, not fully synced, or replaced). And the other way round: every entry of
   the file is in `entries`. Otherwise: a warning "the file is put together from different versions" (this
   shows an old manifest put in when a segment was removed).
4. **Rollback**: `counters[d]` is the greatest segment number of device `d` ever written to this history
   (it is carried over compaction too). Every device remembers the last counters it saw. If some counter in
   the file being opened is lower, this is an old copy: the client warns and offers to merge it with the
   current one. A device remembers the counters at every opening (only raising them) and takes the maximum of
   the file and its memory for its own next segment number. Other devices' counters from memory do not get
   into the manifest: a file must not claim a history it does not have.

## 8. Device registry `devices.bin`

```json
{
  "9f86d081884c7d65": {
    "name": "laptop", "platform": "linux",
    "t": "<HLC of the device's last write>",
    "seen": { "9f86d081884c7d65": 3, "0c2a77e1d6f04b19": 5 }
  }
}
```

- A device writes only its own line. On merging, the line with the greater `t` wins for each ID.
- `seen` holds the counters the device has already merged into its state.

## 9. Writing the file, compaction, copies

**Writing** (device `me`):

1. If the file on disk changed since it was opened, merge it first (see "Copies"). If it cannot be opened
   with the same data key, write nothing.
2. If the state has elements that no entry of the file contains, write them as a new segment
   `ops/<me>-<n>.bin`, `n = max(counters[me], the last number the device itself remembers) + 1`.
3. Update the device's own line in `devices.bin` (`seen` = the current counters) and the manifest.
4. Atomically: write to a temporary file in the same folder, `fsync`, rename over the file, `fsync` the
   folder.

On one computer, steps 1–4 run under a lock (in the reference: a lock file in the user's runtime or
temporary folder, named after the vault's path). Otherwise two programs would read the same file, and the
rename of one would throw away the new segment of the other. The lock does not concern writes of different
computers: those arrive as copies and are merged.

**When to write.** A device writes the file only if the file lacks elements of the state or the current
header. Internal entries (`devices.bin`, the manifest) are no reason by themselves: otherwise devices that
only read would rewrite the file at every opening and wake each other through the cloud for ever. The
`seen` marks are updated at the next real write.

**Compaction** (any device, when there are many segments): `snapshot.bin` := the whole state; the segment
`ops/<d>-<s>.bin` is removed only if `seen[d] ≥ s` for all devices in the registry.

**Copies** (such as a cloud's "conflicted copy"). If two files have the same `vault_id` and the manifest of
the second decrypts with the same data key, they are merged (a copy without a manifest is not merged, and
the state of the vault does not change): the union of states and registries, the maximum of the counters,
the header with the greater `rev`, and segments with the same name and bytes once. If the names match and
the bytes do not, the elements of the other segment get into the writing device's new segment (step 2).

Any vault file (`*.omnimea` or `*.sbvault`) in the same folder with the same `vault_id` counts as a copy,
whatever the sync program named it. The main file itself never does, however its path is written: files are
compared, not the text of paths. Only conflicted copies are removed: the name begins with the name of the
main file and contains "conflict" or «конфликт» (Dropbox, Nextcloud, Syncthing), and only after the main
file was written, the copy merged without a single warning and did not change while it was being merged.
Other copies (the user's backups, duplicates) are merged but stay; so do damaged ones and those with
another data key. A main file that could not be read is not overwritten.

## 10. Changing the data key and revoking a device

Revoking a device (a lost or stolen phone) means changing the data key. The revoked device still has the old
key; with it, it cannot read new changes, nor add its own in a way the other devices would accept. What the
device has already decrypted cannot be taken back: SSH keys that were on it must be replaced on the servers
(the client says so).

**Changing the key** (device `me`):

1. Write the file as usual (section 9): all that is in the file and the copies is merged with the old key.
2. The new data key is 32 bytes from the OS generator. The header gets only new `password` (new password) and
   `recovery` (new recovery key) slots; other slots are not carried over; `rev` is new.
3. The old data key is added to the state as a record `kind = "retired_key"`, whose field `key` is 64
   lowercase hex characters. Such records are not deleted or changed (the client refuses): with them the
   other devices re-link their linked vaults and merge their own unsynced files (below).
4. The whole state is sealed with the new key in `snapshot.bin`; no `ops/` segments are left in the file.
   Entries the client could not read (section 3) cannot be sealed again, so while there are any, the client
   does not change the key. `counters` are kept (section 7).
5. Revoked devices are removed from `devices.bin`. A device cannot revoke itself.
6. Write the file (section 9, step 4). Only when the file is written does the client move to the new key in
   its own files (the linked vault, the local copy). If it was not written, there was no key change: the new
   key is thrown away and the file opens with the old password.

**Copies with the old key.** If the manifest of a copy does not open with the current key, the client tries
the keys of the `retired_key` records. If one fits:

- the copy has no elements that the state lacks: it counts as merged (it may be overwritten, and a
  conflicted copy may be removed);
- otherwise the copy is not merged: the revoked key may have written it (deletions included, and they are
  final). The client leaves a conflicted copy or somebody's backup alone and tells the user about it. It
  renames the main file in the folder to `<name> (previous key N).<extension>` and writes it anew, and it
  overwrites a remote copy (WebDAV, S3, SFTP, a document): otherwise a device that writes only there and does
  not know about the key change yet would never learn of it. That device's changes are not lost: they are in
  its own files (below).

Only a device's own files that are never synced (the local copy for working offline) are merged whole with
an old key: the device wrote them itself while it had the old key. Elements and `counters` are taken from
them, but not `devices.bin`: a revoked device must not come back into the registry. The device that changed
the key does not merge old-key copies whole right after the change either: step 1 already merged everything
there was, and what arrives later is brought back by its authors.

**The other devices.** If a copy of this vault (the same `vault_id`) opens with neither the current key nor
the keys of `retired_key`, the client remembers it (the last few, without repeats), tells the user that the
vault got a new key on another device, asks for the new master password (or recovery key), and shows which
files these are (name and place). A header cannot be verified without the key, so such a copy may be a
forgery: `rev` is not taken into account, the password is tried on all remembered copies, and the newest of
those that fit is opened. From the first such copy on, the client does not merge copies written with its
current (now old) key or the keys of `retired_key`, except the device's own files: the revoked key may have
written them. A copy that opens with a known key and adds no elements counts as merged, the main file too:
the client goes on writing it as long as it has no new elements of others. If it adds some, the file is
neither merged nor written until the user decides.

**"Not mine".** Anyone who can write to the sync folder or the WebDAV server can put a forgery there
(`vault_id` is visible without the password). If the user changed the key nowhere, they answer "not mine".
The client forgets the remembered copies, takes no more files with the same bytes on this device (their
BLAKE2b-256 hash; at most 8, kept outside the vault in the device's data) and goes on merging as usual;
changing the key is possible again. If such a file lies in the place of the main file, the client renames it
to `<name> (not mine N).<extension>` and writes the main file anew; it overwrites a remote copy. If the user
is wrong (the key was changed after all), the device works as it did before it learned of the change: a
revoked device can reach it until the new password is entered.

What a device merged before it learned of the key change stays in its state. The knowledge of the change
lasts until the vault is closed; after a restart the device learns of it again from the files. Having opened
the copy, the client adds its own current key to it as a `retired_key` record (if it is not there: two
devices changed the key at the same time), merges its unsynced files (by the rules above) before the rollback
check (section 7), replaces the quick-unlock key and re-links the linked vault: the `linked` slot tries the
key of the main vault, then its `retired_key` keys, and if an old one fits, the client writes the slot anew
under the current key.

## 11. What is visible without the password, and what is not described yet

Visible without the password: `vault_id`, the kinds of slots and the Argon2id parameters, whether there is a
key file, the header's `rev` (the time and device ID of the last password or key change), device IDs and the
number of segments (from the `ops/` names), and the sizes of the entries. In version 1 this metadata stays
visible for simplicity; a later version of the format can hide it with opaque segment names.

Reserved, to be described before it is implemented:

- the **`fido2` slot** (hmac-secret / PRF) and **a phone as a key**;
- **exporting a group for a colleague**: a separate vault with its own `vault_id` and password.
