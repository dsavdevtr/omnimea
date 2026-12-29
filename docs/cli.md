# Command line

[All documents](README.md)

Two tools for scripts and for people who like the terminal:

- [`sbvault`](#sbvault-the-vault-without-the-app) on your computer: opens the vault without the app;
- [`omnimea-acp`](#omnimea-acp-on-the-server) on a server: lets scripts and agents use the agent chats.

## `sbvault`: the vault without the app

It is not in the installers. Build it from the source ([Rust](https://rustup.rs) is needed):

```sh
git clone https://github.com/dsavdevtr/omnimea.git
cd omnimea
cargo build --release -p sbvault-cli    # target/release/sbvault (and the same program as `omnimea`)
```

`sbvault --help` lists all commands. The password is asked for when needed.

### Vault

```sh
sbvault init my.omnimea                          # a new vault; prints the 24 recovery words
sbvault info my.omnimea                          # what can be seen without a password
sbvault add my.omnimea host name=web address=192.0.2.10 user=alex
sbvault export my.omnimea                        # all records as JSON, SECRETS INCLUDED
sbvault import-ssh my.omnimea                    # from ~/.ssh/config
sbvault sync my.omnimea --watch                  # keep merging conflicted copies in the folder
sbvault passwd my.omnimea                        # change the password
sbvault recover my.omnimea                       # a new password with the 24 words
```

The kinds of records and their fields are in [records.md](records.md).

### Servers

```sh
sbvault exec my.omnimea web uptime               # run a command, through jump hosts if any
sbvault keygen my.omnimea laptop                 # a new Ed25519 key
sbvault copy-id my.omnimea web laptop            # allow it on the server
sbvault put my.omnimea web backup.tar            # upload; an interrupted transfer resumes
sbvault get my.omnimea web /var/log/syslog
sbvault tunnel my.omnimea db                     # run a saved tunnel until Ctrl+C
```

A server seen for the first time is refused unless you add `--accept-new`. Check its key first.

### Agents in tmux

```sh
sbvault inbox my.omnimea --json                              # who waits, who works, who is done
sbvault spawn my.omnimea --host web --dir ~/app --agent claude --prompt "Add unit tests"
sbvault send my.omnimea web %1 "Run the tests"               # %1 is a tmux pane
sbvault wait my.omnimea web %1 --until done --timeout 300
sbvault read my.omnimea web %1 --lines 120
sbvault diff my.omnimea web ~/app
sbvault checkpoint-create my.omnimea web ~/app --label before-refactor
sbvault handoff my.omnimea web %1 --to codex
```

`notify` needs no vault. An agent's hook can call it on the server to show its state in Omnimea:

```sh
omnimea notify --level blocked --msg "Need approval to deploy"
```

### In scripts

| Variable | Instead of being asked for |
|---|---|
| `SBVAULT_PASSWORD` | the master password |
| `SBVAULT_NEW_PASSWORD` | the new password (`init`, `passwd`, `recover`) |
| `SBVAULT_RECOVERY` | the 24 words |
| `SBVAULT_KEY_PASSPHRASE` | the passphrase of a PuTTY key |

Do not write them into a script or on the command line: other users may see them in the process list or the shell's
history. Take them from a secret store.

## `omnimea-acp` on the server

Omnimea puts this small Python script into `~/.cache/omnimea/bin/` on a server where it starts an agent chat, and adds the
folder to the agent's `PATH`. With it, a script or another agent takes part in the chats just like one more device.

```sh
omnimea-acp list                                             # running chats: ID, agent, folder, title
omnimea-acp read 3f2a --last 10                              # the conversation; --tools adds steps, --json data
omnimea-acp send 3f2a "Run the tests" --wait --from reviewer # every device sees it; prints the answer
omnimea-acp wait 3f2a                                        # until the agent has finished
```

`3f2a` is the beginning of a chat's ID, 4 characters or more. `self` means the agent the command runs in. If the agent is
busy, `send` waits for its turn to end; `--now` does not.
