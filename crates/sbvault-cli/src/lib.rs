//! `sbvault`: open, edit, export and merge Omnimea vault files (.omnimea, formerly .sbvault) without the app.

mod agent_cli;

use sb_core::{device, keys, model, sftp, ssh, ssh_config, sync, tunnel};
use sbvault::{Device, Kdf, Unlock, Value, Vault};
use std::error::Error;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs};
use zeroize::Zeroizing;

const USAGE: &str = "usage: sbvault <command> <file> [arguments] [options]

commands:
  init <file>                     create a vault and print its recovery phrase
  info <file>                     show the unencrypted header (no password)
  export <file>                   print all records as JSON (includes secrets)
  add <file> <kind> [field=text | field:=json]...
                                  add a record (host, group, key, ...), print its id
  set <file> <id> <field=text | field:=json>...
                                  change fields of a record
  rm <file> <id>                  delete a record
  history <file> <id> <field>     current and previous values of a field
  passwd <file>                   change the master password (always asks for the current one)
  recover <file>                  open with the recovery phrase and set a new password
  merge <file> <copy>...          merge other copies of the same vault into <file>
  sync <file> [--watch]           merge the other copies of the vault in its folder (conflicted copies
                                  made by a sync program), write the result, remove merged copies;
                                  --watch keeps doing it whenever a vault file there changes
  remember <file>                 quick unlock: keep the vault's key in the OS keyring of this device
  forget <file>                   turn quick unlock off for this vault on this device
  import-ssh <file> [config]      import hosts, keys and forwards from ~/.ssh/config
  keygen <file> <name> [--type ed25519|ecdsa|rsa] [--bits N]
                                  generate a key into the vault, print its id and public key
  key-import <file> <key file> [name]
                                  add an OpenSSH or PuTTY private key, print its id and public key
  exec <file> <host> <command>... run a command on a host (name or id), through its jump hosts
  copy-id <file> <host> <key>     add a vault key (name or id) to the host's ~/.ssh/authorized_keys
  tunnel <file> <tunnel>...       run tunnels (name or id) until Ctrl+C, showing traffic
  ls <file> <host> [dir]          list a directory on the host (home by default)
  get <file> <host> <remote> [local]
                                  download a file; an interrupted download resumes
  put <file> <host> <local> [remote]
                                  upload a file (to the home directory by default); resumes too
  agent-explain <snapshot> [--agent <kind>] [--json]
                                  explain how Omnimea TOML/OSC 7501 detection classifies a pane snapshot
  inbox <file> [host] [--json]    list active AI-agent tmux panes sorted by attention state
  spawn <file> --host <h> --dir <d> [--worktree <br>] [--agent <kind>] [--prompt <p>]
  send <file> <host> <pane> <text...> [--no-submit]
  read <file> <host> <pane> [--lines N] [--json]
  wait <file> <host> <pane> [--until blocked|done|idle|error] [--timeout S]
  diff <file> <host> [dir] [--json]
  checkpoints <file> <host> [dir] [--session S] [--json]
  checkpoint-create <file> <host> [dir] [--session S] [--label L]
  checkpoint-restore <file> <host> <dir> <ref> [--session S]
  handoff <file> <host> <pane> --to <agent> [--name S]
  notify --level blocked|done|error|working --msg <text> [--pane <id>]

options:
  --keyfile <path>       key file (second factor): to open the vault, or for init
  --new-keyfile <path>   key file for the new password (passwd, recover)
  --force                write even if the file is older than one this device has seen
  --local                keygen, key-import: keep the key only on this device, never synced;
                         export, rm: this device's own records
  --accept-new           commands that connect: trust a host seen for the first time, save its key
  --                     end of options (exec passes its command through untouched anyway)

environment, for scripts (otherwise the program asks):
  SBVAULT_PASSWORD, SBVAULT_NEW_PASSWORD, SBVAULT_RECOVERY, SBVAULT_KEY_PASSPHRASE (PuTTY keys)";

pub(crate) type Res<T> = Result<T, Box<dyn Error>>;

pub fn entry() -> ExitCode {
    sb_core::device::quick_unlock::use_os_keyring();
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sbvault: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `~/.config/sbvault`: the device file and this device's local vaults.
pub(crate) fn config_dir() -> Res<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
        // Windows: the local (not roaming) profile, since the device ID and local keys must stay here.
        .or_else(|| env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .ok_or("cannot find a config directory (set XDG_CONFIG_HOME)")?;
    Ok(base.join("sbvault"))
}

fn secret(var: &str, prompt: &str) -> Res<Zeroizing<String>> {
    match env::var(var) {
        Ok(v) => Ok(Zeroizing::new(v)),
        Err(_) => ask(var, prompt),
    }
}

/// Asked on the terminal; with none (a script, a service) waiting would never end, so it says
/// which variable to set instead.
fn ask(var: &str, prompt: &str) -> Res<Zeroizing<String>> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() && !std::io::stderr().is_terminal() {
        return Err(format!("no terminal to ask on: set {var}").into());
    }
    Ok(Zeroizing::new(rpassword::prompt_password(prompt)?))
}

/// A new password keeps the work of the old one's key derivation (`Kdf::strong` chosen in the app).
fn slot_kdf(v: &Vault) -> Kdf {
    let strong = v.header().slots.iter().any(|s| s.kind == "password" && s.kdf.as_ref().is_some_and(Kdf::is_strong));
    if strong { Kdf::strong() } else { Kdf::default() }
}

fn new_password() -> Res<Zeroizing<String>> {
    let pw = match env::var("SBVAULT_NEW_PASSWORD") {
        Ok(v) => Zeroizing::new(v),
        Err(_) => {
            let a = ask("SBVAULT_NEW_PASSWORD", "New password: ")?;
            let b = ask("SBVAULT_NEW_PASSWORD", "Repeat new password: ")?;
            if a != b {
                return Err("passwords do not match".into());
            }
            a
        }
    };
    sb_core::password::check(&pw, false)?;
    Ok(pw)
}

#[derive(Default)]
pub(crate) struct Opts {
    keyfile: Option<String>,
    new_keyfile: Option<String>,
    key_type: Option<String>,
    bits: Option<usize>,
    pub(crate) force: bool,
    pub(crate) accept_new: bool,
    local: bool,
    watch: bool,
}

/// Split options from positional arguments. Everything after `--`, and the remote command of
/// `exec` (after `exec <file> <host>`), is passed through untouched.
pub(crate) fn parse_args(args: Vec<String>) -> Res<(Opts, Vec<String>)> {
    let (mut o, mut pos) = (Opts::default(), Vec::new());
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--" || (pos.first().is_some_and(|c| c == "exec") && pos.len() >= 3) {
            pos.extend((a != "--").then_some(a));
            pos.extend(it);
            break;
        }
        let mut value = || it.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--keyfile" => o.keyfile = Some(value()?),
            "--new-keyfile" => o.new_keyfile = Some(value()?),
            "--type" => o.key_type = Some(value()?),
            "--bits" => o.bits = Some(value()?.parse().map_err(|_| "--bits needs a number")?),
            "--force" => o.force = true,
            "--accept-new" => o.accept_new = true,
            "--local" => o.local = true,
            "--watch" => o.watch = true,
            _ if a.starts_with("--") => return Err(format!("unknown option {a}").into()),
            _ => pos.push(a),
        }
    }
    Ok((o, pos))
}

fn read_keyfile(path: &Option<String>) -> Res<Option<Zeroizing<Vec<u8>>>> {
    Ok(match path {
        Some(p) => Some(Zeroizing::new(fs::read(p).map_err(|e| format!("key file {p}: {e}"))?)),
        None => None,
    })
}

/// `field=text` or `field:=json`.
fn parse_assign(s: &str) -> Res<(String, Value)> {
    let (k, v) = s.split_once('=').ok_or_else(|| format!("expected field=text or field:=json, got {s:?}"))?;
    Ok(match k.strip_suffix(':') {
        Some(k) => (k.to_string(), serde_json::from_str(v).map_err(|e| format!("{k}: bad JSON: {e}"))?),
        None => (k.to_string(), Value::String(v.to_string())),
    })
}

pub(crate) struct Ctx {
    pub(crate) path: PathBuf,
    keyfile: Option<String>,
    force: bool,
    pub(crate) dir: PathBuf,
    pub(crate) state: device::DeviceState,
    pub(crate) device: Device,
}

impl Ctx {
    fn state_path(&self) -> PathBuf {
        self.dir.join("device.json")
    }

    fn load(&self, unlock: Unlock) -> Res<Vault> {
        let v = Vault::open_file(&self.path, unlock, self.device.clone())?;
        for w in v.warnings() {
            eprintln!("warning: {w}");
        }
        Ok(v)
    }

    fn check_rollback(&mut self, v: &mut Vault, writing: bool) -> Res<()> {
        let behind = self.state.check_rollback(v);
        self.state.save(&self.state_path())?;
        if !behind.is_empty() {
            eprintln!(
                "warning: this file is older than a copy this device has already seen (changes of {} are missing); \
                 merge it with the newer copy",
                behind.join(", ")
            );
            if writing && !self.force {
                return Err("refusing to write to an older copy (use --force to write anyway)".into());
            }
        }
        Ok(())
    }

    /// Quick unlock if it is on and no password is given in the environment, else password and
    /// key file. Rollback is checked by the caller.
    fn unlock(&self, quick: bool) -> Res<Vault> {
        if quick && env::var_os("SBVAULT_PASSWORD").is_none() {
            let bytes = fs::read(&self.path)?;
            let (header, _) = sbvault::inspect(&bytes)?;
            // Any keyring problem just means asking for the password.
            if let Ok(Some(v)) = device::quick_unlock::open(&bytes, &header.vault_id, self.device.clone()) {
                for w in v.warnings() {
                    eprintln!("warning: {w}");
                }
                return Ok(v);
            }
        }
        let password = secret("SBVAULT_PASSWORD", "Password: ")?;
        let keyfile = read_keyfile(&self.keyfile)?;
        self.load(Unlock::Password { password: &password, keyfile: keyfile.as_deref().map(|k| &k[..]) })
    }

    pub(crate) fn open(&mut self, writing: bool) -> Res<Vault> {
        let mut v = self.unlock(true)?;
        self.check_rollback(&mut v, writing)?;
        Ok(v)
    }

    pub(crate) fn save(&mut self, v: &mut Vault) -> Res<()> {
        v.save(&self.path)?;
        self.state.remember(v);
        Ok(self.state.save(&self.state_path())?)
    }

    /// This device's own records for `v` (keys added with --local).
    fn local(&self, v: &Vault) -> Res<Vault> {
        Ok(device::open_local(&self.dir, v, self.device.clone())?)
    }

    /// Local records for connecting: an unreadable local vault must not block hosts that do
    /// not use its keys.
    pub(crate) fn local_or_warn(&self, v: &Vault) -> Option<Vault> {
        self.local(v).map_err(|e| eprintln!("warning: this device's own keys are unavailable: {e}")).ok()
    }

    fn save_local(&self, v: &Vault, local: &mut Vault) -> Res<()> {
        Ok(local.save(&device::local_path(&self.dir, v))?)
    }

    /// A key record in the synced vault, or with `local` only on this device.
    fn add_key(&mut self, fields: Vec<(String, Value)>, local: bool) -> Res<String> {
        let mut v = self.open(!local)?;
        if !local {
            let id = v.add("key", fields)?;
            self.save(&mut v)?;
            return Ok(id);
        }
        let mut l = self.local(&v)?;
        let id = l.add("key", fields)?;
        self.save_local(&v, &mut l)?;
        eprintln!("The key is kept only on this device ({}).", device::local_path(&self.dir, &v).display());
        Ok(id)
    }
}

fn run(args: Vec<String>) -> Res<()> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "-h" | "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    if args[0] == "agent-explain" {
        return cmd_agent_explain(&args[1..]);
    }
    if agent_cli::is_agent_cmd(&args[0]) {
        return agent_cli::dispatch(args);
    }
    let (Opts { keyfile, new_keyfile, key_type, bits, force, accept_new, local, watch }, args) = parse_args(args)?;
    let [cmd, file, rest @ ..] = args.as_slice() else { return Err(USAGE.into()) };
    let path = PathBuf::from(file);

    if cmd == "info" {
        return info(&path, rest);
    }
    if local && !matches!(cmd.as_str(), "keygen" | "key-import" | "export" | "rm") {
        return Err("--local works with keygen, key-import, export and rm".into());
    }
    if watch && cmd != "sync" {
        return Err("--watch works with sync".into());
    }
    let dir = config_dir()?;
    let state = device::DeviceState::load(&dir.join("device.json"))?;
    let device = state.device("sbvault CLI")?;
    let mut ctx = Ctx { path, keyfile, force, dir, state, device };

    match (cmd.as_str(), rest) {
        ("init", []) => {
            if ctx.path.exists() {
                return Err(format!("{} already exists", ctx.path.display()).into());
            }
            let pw = new_password()?;
            let kf = read_keyfile(&ctx.keyfile)?;
            let (mut v, phrase) =
                Vault::create(&pw, kf.as_deref().map(|k| &k[..]), &Kdf::default(), ctx.device.clone())?;
            ctx.save(&mut v)?;
            println!("Created {}", ctx.path.display());
            println!("Recovery phrase. Write it down and keep it offline: without it a lost password means lost data.");
            println!("\n  {}\n", *phrase);
        }
        ("export", []) => {
            let v = ctx.open(false)?;
            let records = if local { ctx.local(&v)?.records() } else { v.records() };
            println!("{}", serde_json::to_string_pretty(&records)?);
        }
        ("history", [id, field]) => {
            let v = ctx.open(false)?;
            for (t, value) in v.history(id, field) {
                println!("{t}  {value}");
            }
        }
        ("add", [kind, fields @ ..]) => {
            let fields = fields.iter().map(|f| parse_assign(f)).collect::<Res<Vec<_>>>()?;
            let mut v = ctx.open(true)?;
            let id = v.add(kind, fields)?;
            ctx.save(&mut v)?;
            println!("{id}");
        }
        ("set", [id, fields @ ..]) if !fields.is_empty() => {
            let fields = fields.iter().map(|f| parse_assign(f)).collect::<Res<Vec<_>>>()?;
            let mut v = ctx.open(true)?;
            for (f, value) in fields {
                v.set(id, &f, value)?;
            }
            ctx.save(&mut v)?;
        }
        ("rm", [id]) if local => {
            let v = ctx.open(false)?;
            let mut l = ctx.local(&v)?;
            l.delete(id)?;
            ctx.save_local(&v, &mut l)?;
        }
        ("rm", [id]) => {
            let mut v = ctx.open(true)?;
            v.delete(id)?;
            ctx.save(&mut v)?;
        }
        ("passwd", []) => {
            // The password itself, not quick unlock: whoever changes it must know it.
            let mut v = ctx.unlock(false)?;
            ctx.check_rollback(&mut v, true)?;
            let pw = new_password()?;
            let kf = read_keyfile(&new_keyfile.or(ctx.keyfile.clone()))?;
            let kdf = slot_kdf(&v);
            v.set_password(&pw, kf.as_deref().map(|k| &k[..]), &kdf)?;
            ctx.save(&mut v)?;
            println!("Password changed. Quick unlock, if on, keeps working here until `sbvault forget`.");
        }
        ("recover", []) => {
            let phrase = secret("SBVAULT_RECOVERY", "Recovery phrase: ")?;
            let mut v = ctx.load(Unlock::Recovery(&phrase))?;
            ctx.check_rollback(&mut v, true)?;
            let pw = new_password()?;
            let kf = read_keyfile(&new_keyfile)?;
            let kdf = slot_kdf(&v);
            v.set_password(&pw, kf.as_deref().map(|k| &k[..]), &kdf)?;
            ctx.save(&mut v)?;
            println!("New password set.");
        }
        ("merge", copies) if !copies.is_empty() => {
            // Merging is how an older copy catches up, so check for rollback only afterwards.
            let mut v = ctx.unlock(true)?;
            let before = v.warnings().len();
            for c in copies {
                v.merge_file(Path::new(c)).map_err(|e| format!("{c}: {e}"))?;
            }
            for w in &v.warnings()[before..] {
                eprintln!("warning: {w}");
            }
            ctx.check_rollback(&mut v, true)?;
            ctx.save(&mut v)?;
            println!(
                "Merged {} cop{} into {}. Delete the copies yourself once you have checked the result.",
                copies.len(),
                if copies.len() == 1 { "y" } else { "ies" },
                ctx.path.display()
            );
        }
        ("import-ssh", extra) if extra.len() <= 1 => {
            let home = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")).map(PathBuf::from);
            let home = home.ok_or("cannot find the home directory")?;
            let config = extra.first().map(PathBuf::from).unwrap_or_else(|| home.join(".ssh").join("config"));
            if !config.is_file() {
                return Err(format!("{}: no such file", config.display()).into());
            }
            let parsed = ssh_config::parse(&config, &home);
            let mut warnings = parsed.warnings.clone();
            let mut v = ctx.open(true)?;
            let sum = ssh_config::import(&mut v, &parsed, &mut warnings)?;
            ctx.save(&mut v)?;
            for w in warnings {
                eprintln!("warning: {w}");
            }
            println!(
                "Imported {} host(s), {} key(s), {} tunnel(s) into group {}; {} host(s) were already there.",
                sum.hosts,
                sum.keys,
                sum.tunnels,
                ssh_config::GROUP,
                sum.skipped
            );
        }
        ("keygen", [name]) => {
            let (private, info) = keys::generate(key_type.as_deref().unwrap_or("ed25519"), bits, name, None)?;
            let fields = vec![
                ("name".to_string(), Value::String(name.clone())),
                ("private".to_string(), Value::String(private.to_string())),
                ("public".to_string(), Value::String(info.public.clone())),
            ];
            let id = ctx.add_key(fields, local)?;
            println!("{id}\n{}\n{}", info.fingerprint, info.public);
        }
        ("key-import", [path, name @ ..]) if name.len() <= 1 => {
            let text = Zeroizing::new(fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?);
            let pass = match keys::needs_passphrase(&text) {
                true => Some(secret("SBVAULT_KEY_PASSPHRASE", "Key passphrase: ")?),
                false => None,
            };
            let (private, info) = keys::import(&text, pass.as_ref().map(|p| p.as_str()))?;
            let public = keys::public_line(fs::read_to_string(format!("{path}.pub")).ok().as_deref(), &info);
            let file_name = Path::new(path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
            let name = name.first().cloned().unwrap_or(file_name);
            let fields = vec![
                ("name".to_string(), Value::String(name)),
                ("private".to_string(), Value::String(private.to_string())),
                ("public".to_string(), Value::String(public.clone())),
            ];
            let id = ctx.add_key(fields, local)?;
            println!("{id}\n{}\n{public}", info.fingerprint);
        }
        ("exec", [host, command @ ..]) if !command.is_empty() => {
            let mut v = ctx.open(true)?;
            let local = ctx.local_or_warn(&v);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            let (status, saved) = rt.block_on(async {
                let (session, saved) = connect(&mut v, local.as_ref(), host, accept_new).await?;
                let status = session
                    .exec(&command.join(" "), |is_err, data| {
                        // Best effort: a closed local pipe must not abort the remote command.
                        let _ =
                            if is_err { std::io::stderr().write_all(data) } else { std::io::stdout().write_all(data) };
                    })
                    .await?;
                Res::Ok((status, saved))
            })?;
            if saved {
                ctx.save(&mut v)?;
            }
            std::io::stdout().flush()?;
            std::process::exit(status.map_or(255, |s| s.min(255) as i32));
        }
        ("copy-id", [host, key]) => {
            let mut v = ctx.open(true)?;
            let local = ctx.local_or_warn(&v);
            let records = device::all_records(&v, local.as_ref());
            let kid = find(&records, "key", key)?;
            let public = match records[&kid].get("public").and_then(Value::as_str) {
                Some(p) => p.to_string(),
                None => {
                    keys::import(records[&kid].get("private").and_then(Value::as_str).unwrap_or(""), None)?.1.public
                }
            };
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            let (added, saved) = rt.block_on(async {
                let (session, saved) = connect(&mut v, local.as_ref(), host, accept_new).await?;
                Res::Ok((session.copy_id(&public, "~/.ssh/authorized_keys").await?, saved))
            })?;
            if saved {
                ctx.save(&mut v)?;
            }
            println!("{}", if added { "Key added." } else { "The key was already there." });
        }
        ("tunnel", names) if !names.is_empty() => {
            let mut v = ctx.open(true)?;
            let local = ctx.local_or_warn(&v);
            let records = v.records();
            let mut by_host: std::collections::BTreeMap<String, Vec<(String, tunnel::Rule)>> = Default::default();
            for n in names {
                let rec = &records[&find(&records, "tunnel", n)?];
                let host = rec.get("host").and_then(Value::as_str).ok_or(format!("tunnel {n}: no host"))?;
                by_host.entry(host.to_string()).or_default().push((n.clone(), tunnel::Rule::from_record(rec)?));
            }
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            rt.block_on(async {
                let (mut sessions, mut running, mut saved) = (Vec::new(), Vec::new(), false);
                for (host, rules) in by_host {
                    let (session, s) = connect(&mut v, local.as_ref(), &host, accept_new).await?;
                    saved |= s;
                    let session = std::sync::Arc::new(session);
                    for (name, rule) in rules {
                        let t = tunnel::start(&session, rule).await.map_err(|e| format!("{name}: {e}"))?;
                        eprintln!("{name}: {}", describe(&t));
                        let local = matches!(t.rule.bind_address.as_str(), "127.0.0.1" | "::1" | "localhost");
                        if !local && t.rule.kind != tunnel::Kind::Remote {
                            eprintln!(
                                "{name}: WARNING: open to every computer that can reach this one on {}",
                                t.rule.bind_address
                            );
                        }
                        running.push((name, t));
                    }
                    sessions.push(session);
                }
                if saved {
                    ctx.save(&mut v)?;
                }
                eprintln!("Tunnels are running; Ctrl+C stops them.");
                let mut last = String::new();
                loop {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => break,
                        _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {}
                    }
                    if sessions.iter().any(|s| s.is_closed()) {
                        return Err("the SSH connection was lost".into());
                    }
                    let now: String = running.iter().map(|(n, t)| format!("{n}: {}\n", traffic(&t.stats))).collect();
                    if now != last {
                        eprint!("{now}");
                        last = now;
                    }
                }
                for (_, t) in running {
                    t.stop().await?;
                }
                Res::Ok(())
            })?;
        }
        ("ls" | "get" | "put", [host, args @ ..])
            if args.len() <= 2 && (cmd != "ls" || args.len() <= 1) && (cmd == "ls" || !args.is_empty()) =>
        {
            let mut v = ctx.open(true)?;
            let local = ctx.local_or_warn(&v);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            let saved = rt.block_on(async {
                let (session, saved) = connect(&mut v, local.as_ref(), host, accept_new).await?;
                let files = sftp::open(&std::sync::Arc::new(session)).await?;
                let home = files.home().await?;
                let base = |p: &str| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string();
                let never = std::sync::atomic::AtomicBool::new(false);
                match cmd.as_str() {
                    "ls" => {
                        for e in files.list(args.first().map_or(home.as_str(), String::as_str)).await? {
                            let kind = match e.kind {
                                sftp::Kind::Dir => 'd',
                                sftp::Kind::Symlink => 'l',
                                sftp::Kind::File => '-',
                                sftp::Kind::Other => '?',
                            };
                            let rwx: String = (0..9)
                                .rev()
                                .map(|i| if e.mode >> i & 1 == 1 { b"rwx"[2 - i % 3] as char } else { '-' })
                                .collect();
                            // Names come from the server: keep their control characters off the terminal.
                            let who =
                                clean(&format!("{} {}", e.owner.unwrap_or_default(), e.group.unwrap_or_default()));
                            println!("{kind}{rwx} {who:>17} {:>12} {}", e.size, clean(&e.name));
                        }
                    }
                    "get" => {
                        let mut local = PathBuf::from(args.get(1).cloned().unwrap_or_else(|| base(&args[0])));
                        if local.is_dir() {
                            local.push(base(&args[0]));
                        }
                        files.download(&args[0], &local, &never, |_, _| {}).await?;
                        eprintln!("{} -> {}", args[0], local.display());
                    }
                    _ => {
                        let mut remote = args.get(1).cloned().unwrap_or_else(|| home.clone());
                        if remote.ends_with('/') || files.stat(&remote).await.is_ok_and(|e| e.kind == sftp::Kind::Dir) {
                            remote = format!("{}/{}", remote.trim_end_matches('/'), base(&args[0]));
                        }
                        files.upload(Path::new(&args[0]), &remote, &never, |_, _| {}).await?;
                        eprintln!("{} -> {remote}", args[0]);
                    }
                }
                Res::Ok(saved)
            })?;
            if saved {
                ctx.save(&mut v)?;
            }
        }
        ("sync", []) => {
            // Merging is how an older copy catches up: no rollback refusal here.
            let mut v = ctx.open(false)?;
            let dir = ctx.path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
            let mut watcher = sync::Watcher::new(&dir);
            loop {
                // Snapshot before the pass, so changes that arrive during it trigger another one.
                watcher.changed();
                match sync::sync(&mut v, &ctx.path, None) {
                    Ok(report) => {
                        ctx.state.remember(&v);
                        ctx.state.save(&ctx.state_path())?;
                        for p in &report.merged {
                            eprintln!("merged   {}", p.display());
                        }
                        for p in &report.removed {
                            eprintln!("removed  {}", p.display());
                        }
                        for (p, why) in &report.kept {
                            eprintln!("kept     {}: {why}", p.display());
                        }
                        if let Some(e) = &report.main_error {
                            eprintln!("error    {}: {e} (not written over)", ctx.path.display());
                        }
                        if report.wrote {
                            eprintln!("wrote    {}", ctx.path.display());
                        }
                    }
                    Err(e) if watch => eprintln!("error    {e}; retrying on the next change"),
                    Err(e) => return Err(e.into()),
                }
                if !watch {
                    break;
                }
                while !watcher.changed() {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            }
        }
        ("remember", []) => {
            // Asks for the password once; from then on this device opens the vault without it.
            let v = ctx.unlock(false)?;
            device::quick_unlock::enable(&v)?;
            println!(
                "Quick unlock is on for this vault on this device: commands no longer ask for the password.\n\
                 Anyone using this OS account can open the vault. `sbvault forget` turns it off."
            );
        }
        ("forget", []) => {
            let (header, _) = sbvault::inspect(&fs::read(&ctx.path)?)?;
            match device::quick_unlock::disable(&header.vault_id)? {
                true => println!("Quick unlock is off for this vault on this device."),
                false => println!("Quick unlock was not on for this vault on this device."),
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// Record id of `kind` by id or by name.
/// Replace control characters, for text that comes from a file or a server.
fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

fn describe(t: &tunnel::Tunnel) -> String {
    let (r, target) = (&t.rule, t.rule.target.as_ref().map(|(h, p)| format!("{h}:{p}")).unwrap_or_default());
    match r.kind {
        tunnel::Kind::Local => format!("listening on {}:{} -> {target} (from the server)", r.bind_address, t.port),
        tunnel::Kind::Dynamic => format!("SOCKS5 proxy on {}:{}", r.bind_address, t.port),
        tunnel::Kind::Remote => format!("server listens on {}:{} -> {target} (from here)", r.bind_address, t.port),
    }
}

fn traffic(s: &tunnel::Stats) -> String {
    use std::sync::atomic::Ordering::Relaxed;
    let size = |b: u64| match b {
        0..1024 => format!("{b} B"),
        1024..1_048_576 => format!("{:.1} KiB", b as f64 / 1024.0),
        _ => format!("{:.1} MiB", b as f64 / 1_048_576.0),
    };
    let mut line = format!(
        "{} active, {} total, sent {}, received {}",
        s.active.load(Relaxed),
        s.total.load(Relaxed),
        size(s.sent.load(Relaxed)),
        size(s.received.load(Relaxed))
    );
    if let Some(e) = s.last_error() {
        line += &format!(", {} failed (last: {e})", s.failed.load(Relaxed));
    }
    line
}

/// Record id of `kind` by id, or by a name that only one such record has.
fn find(records: &model::Records, kind: &str, name_or_id: &str) -> Res<String> {
    let is_kind = |r: &std::collections::BTreeMap<String, Value>| r.get("kind").and_then(Value::as_str) == Some(kind);
    if records.get(name_or_id).is_some_and(is_kind) {
        return Ok(name_or_id.to_string());
    }
    let named: Vec<&String> = records
        .iter()
        .filter(|(_, r)| is_kind(r) && r.get("name").and_then(Value::as_str) == Some(name_or_id))
        .map(|(id, _)| id)
        .collect();
    match named[..] {
        [id] => Ok(id.clone()),
        [] => Err(format!("no {kind} {name_or_id:?}").into()),
        _ => Err(format!(
            "several {kind}s are named {name_or_id:?}; use an id: {}",
            named.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        )
        .into()),
    }
}

/// Connect to a host record through its jump hosts; keys of new hosts go into the vault.
/// `local` adds this device's own records (keys kept only here).
pub(crate) async fn connect(
    v: &mut Vault,
    local: Option<&Vault>,
    host: &str,
    accept_new: bool,
) -> Res<(ssh::Session, bool)> {
    let records = device::all_records(v, local);
    let chain = ssh::chain(&records, &find(&records, "host", host)?)?;
    let policy = if accept_new { ssh::Policy::AcceptNew } else { ssh::Policy::Strict };
    let c = ssh::connect(&chain, &ssh::known_hosts(&records), policy).await.map_err(|e| match e {
        ssh::Error::HostKeyUnknown { .. } => format!("{e} (run again with --accept-new to trust it)"),
        e => e.to_string(),
    })?;
    for k in &c.new_keys {
        let fields = [("name", &k.host), ("host", &k.host), ("key_type", &k.key_type), ("key", &k.key)];
        v.add("known_host", fields.iter().map(|(f, x)| (f.to_string(), Value::String(x.to_string()))).collect())?;
        eprintln!("{}: host key saved to the vault", k.host);
    }
    Ok((c.session, !c.new_keys.is_empty()))
}

fn info(path: &Path, rest: &[String]) -> Res<()> {
    if !rest.is_empty() {
        return Err(USAGE.into());
    }
    let (h, names) = sbvault::inspect(&fs::read(path)?)?;
    let ops: Vec<&String> = names.iter().filter(|n| n.starts_with("ops/")).collect();
    let mut devices: Vec<&str> = ops.iter().filter_map(|n| n.get(4..20)).collect();
    devices.dedup();
    println!("format    {} v{}", h.format, h.version);
    // The header is unauthenticated: keep its strings from driving the terminal.
    println!("vault id  {}", clean(&h.vault_id));
    println!("changed   {}", h.rev);
    for s in &h.slots {
        let kf = if s.keyfile { ", key file" } else { "" };
        let kind = clean(&s.kind);
        match (&s.kdf, &s.parent) {
            (Some(k), _) => println!("slot      {kind} ({} m={} KiB t={} p={}{kf})", clean(&k.alg), k.m_kib, k.t, k.p),
            (None, Some(parent)) => println!("slot      {kind} (opened by vault {})", clean(parent)),
            (None, None) => println!("slot      {kind}"),
        }
    }
    println!("segments  {} from {} device(s)", ops.len(), devices.len());
    Ok(())
}

fn cmd_agent_explain(args: &[String]) -> Res<()> {
    let mut file: Option<&str> = None;
    let mut agent = sb_core::tmux::AgentKind::Antigravity;
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => as_json = true,
            "--agent" => {
                i += 1;
                let val = args.get(i).ok_or("--agent requires a value")?;
                agent = match val.to_ascii_lowercase().as_str() {
                    "claude" => sb_core::tmux::AgentKind::Claude,
                    "codex" => sb_core::tmux::AgentKind::Codex,
                    "antigravity" | "agy" => sb_core::tmux::AgentKind::Antigravity,
                    "opencode" => sb_core::tmux::AgentKind::Opencode,
                    "aider" => sb_core::tmux::AgentKind::Aider,
                    "gemini" => sb_core::tmux::AgentKind::Gemini,
                    "goose" | "cline" => sb_core::tmux::AgentKind::Goose,
                    "tmux" => sb_core::tmux::AgentKind::Tmux,
                    other => return Err(format!("unknown agent kind: {other}").into()),
                };
            }
            "--file" => {
                i += 1;
                file = Some(args.get(i).ok_or("--file requires a path")?);
            }
            other if !other.starts_with('-') && file.is_none() => file = Some(other),
            other => return Err(format!("unknown argument: {other}").into()),
        }
        i += 1;
    }
    let path = file.ok_or("usage: sbvault agent-explain <snapshot-file> [--agent <kind>] [--json]")?;
    let raw = fs::read_to_string(path)?;
    let report = sb_core::detect::explain_buffer(agent, &raw, None, "");
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("agent:   {:?}", report.agent);
        println!("state:   {:?} (source: {:?})", report.state, report.source);
        if let Some(rule) = &report.matched_rule {
            println!("rule:    {rule}");
        }
        if let Some(reason) = &report.reason {
            println!("reason:  {reason}");
        }
        if let Some(tui) = &report.interactive_tui {
            println!("tui:     {tui}");
        }
        if !report.preview.is_empty() {
            println!("preview: {}", report.preview);
        }
    }
    Ok(())
}
