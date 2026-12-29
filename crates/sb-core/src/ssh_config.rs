//! Import hosts from an OpenSSH client config (docs/records.md, "Import from ~/.ssh/config").

use crate::model::{self, Records};
use sbvault::{Value, Vault};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const GROUP: &str = "~/.ssh/config";

/// Options that collect every value instead of keeping the first one (ssh_config(5)).
const ACCUMULATE: [&str; 4] = ["identityfile", "localforward", "remoteforward", "dynamicforward"];
const SUPPORTED: [&str; 5] = ["hostname", "port", "user", "proxyjump", "serveraliveinterval"];

/// When a directive applies: every pattern list must match (an Include inside a Host block can
/// only narrow it, as in OpenSSH). `never` marks Match blocks, which are not evaluated.
#[derive(Clone, Debug, Default)]
struct Cond {
    lists: Vec<Vec<String>>,
    never: bool,
}

impl Cond {
    fn and(&self, patterns: Vec<String>) -> Cond {
        let mut c = self.clone();
        c.lists.push(patterns);
        c
    }
    fn matches(&self, alias: &str) -> bool {
        !self.never && self.lists.iter().all(|pats| host_list_matches(pats, alias))
    }
}

/// A `Host` pattern list: some pattern matches and no negated one does.
fn host_list_matches(patterns: &[String], alias: &str) -> bool {
    let mut hit = false;
    for p in patterns {
        match p.strip_prefix('!') {
            Some(neg) if wildcard(neg, alias) => return false,
            Some(_) => {}
            None => hit |= wildcard(p, alias),
        }
    }
    hit
}

/// `*` and `?` glob, case-insensitive like OpenSSH host matching.
fn wildcard(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) =
        (pattern.to_lowercase().chars().collect(), text.to_lowercase().chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// `Keyword value...` or `Keyword=value`, split like OpenSSH: single or double quotes group words,
/// `\` escapes a quote, a backslash or a space, and `#` at the start of a word ends the line.
/// None for blank and comment lines.
fn tokenize(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
    let rest = line[end..].trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    let (mut args, mut cur, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        let escapable =
            matches!(chars.peek(), Some('\'' | '"' | '\\')) || (quote.is_none() && chars.peek() == Some(&' '));
        match (quote, c) {
            (None, '#') if !any => break,
            (_, '\\') if escapable => {
                cur.extend(chars.next());
                any = true;
            }
            (None, '"' | '\'') => (quote, any) = (Some(c), true),
            (Some(q), c) if c == q => quote = None,
            (None, c) if c.is_whitespace() => {
                if any {
                    args.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            (_, c) => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        args.push(cur);
    }
    Some((line[..end].to_ascii_lowercase(), args))
}

fn expand_home(p: &str, home: &Path) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if p == "~" => home.to_path_buf(),
        None => PathBuf::from(p.replace("%d", &home.to_string_lossy())),
    }
}

struct Directive {
    cond: Cond,
    key: String,
    args: Vec<String>,
}

#[derive(Default)]
struct Reader {
    home: PathBuf,
    directives: Vec<Directive>,
    aliases: Vec<String>,
    warnings: Vec<String>,
}

impl Reader {
    /// `outer` is the condition the file is included under (none at the top level).
    fn read(&mut self, path: &Path, outer: Cond, depth: usize) {
        if depth > 16 {
            self.warnings.push(format!("{}: Include nested too deep", path.display()));
            return;
        }
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => return self.warnings.push(format!("{}: {e}", path.display())),
        };
        let mut cond = outer.clone();
        for (n, line) in text.lines().enumerate() {
            let Some((key, args)) = tokenize(line) else { continue };
            match key.as_str() {
                "host" => {
                    // Hosts named only inside a conditional Include never get those settings on their own.
                    if outer.lists.is_empty() && !outer.never {
                        for a in &args {
                            if !a.contains(['*', '?', '!']) && !self.aliases.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                                self.aliases.push(a.clone());
                            }
                        }
                    }
                    cond = outer.and(args);
                }
                "match" => {
                    self.warnings.push(format!("{}:{}: Match block not imported", path.display(), n + 1));
                    cond = Cond { never: true, ..outer.clone() };
                }
                "include" => {
                    for a in &args {
                        for p in self.include_paths(a) {
                            self.read(&p, cond.clone(), depth + 1);
                        }
                    }
                }
                _ => self.directives.push(Directive { cond: cond.clone(), key, args }),
            }
        }
    }

    /// Include paths are relative to ~/.ssh; `*`/`?` are allowed in the file name. Missing files are skipped, as in ssh.
    fn include_paths(&self, arg: &str) -> Vec<PathBuf> {
        let path = expand_home(arg, &self.home);
        let path = if path.is_absolute() { path } else { self.home.join(".ssh").join(path) };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.contains(['*', '?']) {
            return vec![path];
        }
        let dir = path.parent().unwrap_or(Path::new("/"));
        let mut found: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| wildcard(&name, &e.file_name().to_string_lossy()) && e.path().is_file())
            .map(|e| e.path())
            .collect();
        found.sort();
        found
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forward {
    pub kind: &'static str,
    pub bind_address: Option<String>,
    pub bind_port: u16,
    pub target: Option<(String, u16)>,
}

#[derive(Debug, Default, PartialEq)]
pub struct SshHost {
    pub alias: String,
    pub address: Option<String>,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub keepalive: Option<u32>,
    pub identity_files: Vec<PathBuf>,
    /// ProxyJump hops as written: `[user@]host[:port]`.
    pub jump: Vec<String>,
    pub forwards: Vec<Forward>,
}

pub struct Parsed {
    pub hosts: Vec<SshHost>,
    pub warnings: Vec<String>,
}

/// `host:port` / `[v6]:port` -> (host, port).
pub(crate) fn host_port(s: &str) -> Option<(String, u16)> {
    let (host, port) = match s.strip_prefix('[') {
        Some(rest) => {
            let (h, p) = rest.split_once("]:")?;
            (h, p)
        }
        None => s.rsplit_once(':')?,
    };
    Some((host.to_string(), port.parse().ok()?))
}

/// `[bind_address:]port`.
pub(crate) fn bind(s: &str) -> Option<(Option<String>, u16)> {
    match s.parse() {
        Ok(port) => Some((None, port)),
        Err(_) => host_port(s).map(|(h, p)| (Some(h), p)),
    }
}

fn forward(key: &str, args: &[String]) -> Option<Forward> {
    let kind = match key {
        "localforward" => "local",
        "remoteforward" => "remote",
        _ => "dynamic",
    };
    let (bind_address, bind_port) = bind(args.first()?)?;
    let target = match (kind, args.get(1)) {
        ("dynamic", None) => None,
        (_, Some(t)) if kind != "dynamic" => Some(host_port(t)?),
        _ => return None, // remote SOCKS (-R port) or stray arguments
    };
    Some(Forward { kind, bind_address, bind_port, target })
}

/// Read the config at `path` (with its Includes) and compute each concrete Host's options as ssh would.
pub fn parse(path: &Path, home: &Path) -> Parsed {
    let mut r = Reader { home: home.to_path_buf(), ..Reader::default() };
    r.read(path, Cond::default(), 0);
    let mut warnings = std::mem::take(&mut r.warnings);
    let ignored: BTreeSet<&str> = r
        .directives
        .iter()
        .map(|d| d.key.as_str())
        .filter(|k| !SUPPORTED.contains(k) && !ACCUMULATE.contains(k))
        .collect();
    if !ignored.is_empty() {
        warnings.push(format!("options not imported: {}", ignored.into_iter().collect::<Vec<_>>().join(", ")));
    }
    let hosts = r
        .aliases
        .iter()
        .map(|alias| {
            let mut first: BTreeMap<&str, &[String]> = BTreeMap::new();
            let mut identity_files = Vec::new();
            let mut h = SshHost { alias: alias.clone(), ..SshHost::default() };
            for d in r.directives.iter().filter(|d| d.cond.matches(alias) && !d.args.is_empty()) {
                if !ACCUMULATE.contains(&d.key.as_str()) {
                    first.entry(d.key.as_str()).or_insert(&d.args);
                } else if d.key == "identityfile" {
                    identity_files.push(&d.args[0]);
                } else {
                    match forward(&d.key, &d.args) {
                        Some(f) => h.forwards.push(f),
                        None => warnings.push(format!("{alias}: {} {} not imported", d.key, d.args.join(" "))),
                    }
                }
            }
            let one = |k: &str| first.get(k).map(|a| a[0].clone());
            h.address = one("hostname").map(|v| v.replace("%h", alias).replace("%%", "%"));
            // In IdentityFile, %h is the HostName (ssh_config(5) TOKENS).
            let hostname = h.address.clone().unwrap_or_else(|| alias.clone());
            h.identity_files = identity_files.iter().map(|f| expand_home(&f.replace("%h", &hostname), home)).collect();
            h.user = one("user");
            if let Some(p) = one("port") {
                match p.parse() {
                    Ok(p) => h.port = Some(p),
                    Err(_) => warnings.push(format!("{alias}: bad Port {p}")),
                }
            }
            h.keepalive = one("serveraliveinterval").and_then(|v| v.parse().ok());
            if let Some(j) = one("proxyjump").filter(|j| !j.eq_ignore_ascii_case("none")) {
                h.jump = j.split(',').map(|s| s.trim_start_matches("ssh://").to_string()).collect();
            }
            h
        })
        .collect();
    Parsed { hosts, warnings }
}

#[derive(Debug, Default, PartialEq, serde::Serialize)]
pub struct Summary {
    pub hosts: usize,
    pub skipped: usize,
    pub keys: usize,
    pub tunnels: usize,
}

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

/// `[user@]host[:port]` of a ProxyJump hop.
fn parse_hop(hop: &str) -> (Option<&str>, String, Option<u16>) {
    let (user, rest) = match hop.rsplit_once('@') {
        Some((u, r)) => (Some(u), r),
        None => (None, hop),
    };
    match host_port(rest) {
        Some((h, p)) => (user, h, Some(p)),
        None => (user, rest.trim_matches(['[', ']']).to_string(), None),
    }
}

/// Add parsed hosts to the vault under the `~/.ssh/config` group. Hosts already in that group
/// (same name) and keys with the same content are skipped, so importing again adds nothing.
pub fn import(vault: &mut Vault, parsed: &Parsed, warnings: &mut Vec<String>) -> sbvault::Result<Summary> {
    import_into(vault, GROUP, parsed, warnings)
}

/// As `import`, into the group `name` (hosts from another client: "PuTTY", "SecureCRT", ...).
pub fn import_into(
    vault: &mut Vault,
    name: &str,
    parsed: &Parsed,
    warnings: &mut Vec<String>,
) -> sbvault::Result<Summary> {
    let mut sum = Summary::default();
    let records: Records = vault.records();
    let group = match model::find(&records, "group", name) {
        Some(id) => id,
        // A config with no hosts (only keys, or nothing usable) leaves no empty group behind.
        None if parsed.hosts.is_empty() => String::new(),
        None => vault.add("group", vec![("name".into(), s(name))])?,
    };
    let in_group = |r: &BTreeMap<String, Value>| r.get("group").and_then(Value::as_str) == Some(group.as_str());
    let mut ids: BTreeMap<String, String> = records
        .iter()
        .filter(|(_, r)| in_group(r) && r.get("kind").and_then(Value::as_str) == Some("host"))
        .filter_map(|(id, r)| Some((r.get("name")?.as_str()?.to_string(), id.clone())))
        .collect();
    let mut keys: BTreeMap<String, String> = records
        .iter()
        .filter(|(_, r)| r.get("kind").and_then(Value::as_str) == Some("key"))
        .filter_map(|(id, r)| Some((r.get("private")?.as_str()?.to_string(), id.clone())))
        .collect();

    let mut fresh = Vec::new();
    for h in &parsed.hosts {
        if ids.contains_key(&h.alias) {
            sum.skipped += 1;
            continue;
        }
        let mut f = vec![("name".to_string(), s(&h.alias)), ("group".to_string(), s(&group))];
        f.extend(h.address.as_deref().map(|a| ("address".to_string(), s(a))));
        f.extend(h.port.map(|p| ("port".to_string(), json!(p))));
        f.extend(h.user.as_deref().map(|u| ("user".to_string(), s(u))));
        f.extend(h.keepalive.map(|k| ("keepalive".to_string(), json!(k))));
        if h.identity_files.len() > 1 {
            warnings.push(format!("{}: only the first IdentityFile is used", h.alias));
        }
        if let Some(path) = h.identity_files.first() {
            // Only keys the SSH engine can use are stored (docs/records.md, `key`).
            let read = fs::read_to_string(path).map_err(|e| e.to_string());
            match read.and_then(|private| crate::keys::import(&private, None).map(|(_, info)| (private, info))) {
                Ok((private, info)) => {
                    let id = match keys.get(&private) {
                        Some(id) => id.clone(),
                        None => {
                            let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                            let pub_file = fs::read_to_string(format!("{}.pub", path.display())).ok();
                            let kf = vec![
                                ("name".to_string(), s(&name)),
                                ("private".to_string(), s(&private)),
                                ("public".to_string(), s(&crate::keys::public_line(pub_file.as_deref(), &info))),
                            ];
                            let id = vault.add("key", kf)?;
                            sum.keys += 1;
                            keys.insert(private, id.clone());
                            id
                        }
                    };
                    f.push(("key".to_string(), s(&id)));
                }
                Err(e) => warnings.push(format!("{}: key {} not imported: {e}", h.alias, path.display())),
            }
        }
        let id = vault.add("host", f)?;
        ids.insert(h.alias.clone(), id.clone());
        fresh.push((h, id));
        sum.hosts += 1;
    }

    for (h, id) in &fresh {
        let mut chain = Vec::new();
        for hop in &h.jump {
            let (user, host, port) = parse_hop(hop);
            let alias = ids.iter().find(|(name, _)| name.eq_ignore_ascii_case(&host)).map(|(_, id)| id.clone());
            let hop_id = match (ids.get(hop).cloned(), alias) {
                (Some(id), _) => id,
                (None, Some(id)) if user.is_none() && port.is_none() => id,
                // A hop naming a configured host keeps that host's settings, as in OpenSSH,
                // with the hop's own user and port on top.
                (None, alias) => {
                    let base = alias.and_then(|a| vault.records().remove(&a)).unwrap_or_default();
                    let text = |f: &str| base.get(f).and_then(Value::as_str).map(str::to_string);
                    let mut f = vec![("name".to_string(), s(hop)), ("group".to_string(), s(&group))];
                    f.push(("address".to_string(), s(&text("address").or(text("name")).unwrap_or(host))));
                    f.extend(port.map(|p| json!(p)).or(base.get("port").cloned()).map(|p| ("port".to_string(), p)));
                    f.extend(user.map(str::to_string).or(text("user")).map(|u| ("user".to_string(), s(&u))));
                    for k in ["key", "keepalive"] {
                        f.extend(base.get(k).map(|v| (k.to_string(), v.clone())));
                    }
                    let id = vault.add("host", f)?;
                    ids.insert(hop.clone(), id.clone());
                    sum.hosts += 1;
                    id
                }
            };
            chain.push(s(&hop_id));
        }
        if !chain.is_empty() {
            vault.set(id, "jump", Value::Array(chain))?;
        }
        for fw in &h.forwards {
            let target = fw.target.as_ref().map_or(String::new(), |(th, tp)| format!(" → {th}:{tp}"));
            let mut f = vec![
                ("name".to_string(), s(&format!("{} {}{target}", fw.kind, fw.bind_port))),
                ("host".to_string(), s(id)),
                ("type".to_string(), s(fw.kind)),
                ("bind_port".to_string(), json!(fw.bind_port)),
            ];
            f.extend(fw.bind_address.as_deref().map(|b| ("bind_address".to_string(), s(b))));
            if let Some((th, tp)) = &fw.target {
                f.push(("target_host".to_string(), s(th)));
                f.push(("target_port".to_string(), json!(tp)));
            }
            vault.add("tunnel", f)?;
            sum.tunnels += 1;
        }
    }
    Ok(sum)
}

#[cfg(test)]
mod tests;
