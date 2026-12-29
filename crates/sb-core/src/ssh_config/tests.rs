use super::*;
use sbvault::{Device, Kdf};

const CONFIG: &str = r#"# comment
Include config.d/*
Host web
    HostName 192.0.2.5
    User deploy
    IdentityFile ~/.ssh/id_web
    LocalForward 8080 localhost:80
    LocalForward 127.0.0.1:5433 [::1]:5432
Host db !web
    HostName=db.internal
    ProxyJump bastion,admin@203.0.113.9:2222
    DynamicForward 1080
Host bastion
    HostName "bastion.example.com"
    Port 2200
Match host foo
    User matched
Host *.internal db
    User fromwildcard
    Port 22
Host *
    User everyone
    ServerAliveInterval 30
    ProxyCommand nc %h %p
    IdentityFile ~/.ssh/id_default
"#;

const EXTRA: &str =
    "Host extra\n  HostName %h.example.org\n  RemoteForward 9000 localhost:9000\n  RemoteForward 9001\n";

fn fake_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("sb-core-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(home.join(".ssh/config.d")).unwrap();
    fs::write(home.join(".ssh/config"), CONFIG).unwrap();
    fs::write(home.join(".ssh/config.d/extra"), EXTRA).unwrap();
    let (private, info) = crate::keys::generate("ed25519", None, "", None).unwrap();
    fs::write(home.join(".ssh/id_web"), private.as_str()).unwrap();
    let blob = info.public.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    fs::write(home.join(".ssh/id_web.pub"), format!("{blob} web@laptop\n")).unwrap();
    home
}

fn host<'a>(p: &'a Parsed, alias: &str) -> &'a SshHost {
    p.hosts.iter().find(|h| h.alias == alias).unwrap()
}

#[test]
fn wildcard_and_tokenizer() {
    assert!(wildcard("*.internal", "DB.Internal"));
    assert!(wildcard("w?b*", "web-1") && !wildcard("w?b", "web-1"));
    assert!(wildcard("*", "") && !wildcard("a*", ""));
    assert_eq!(tokenize("  HostName = \"a b\" c"), Some(("hostname".into(), vec!["a b".into(), "c".into()])));
    assert_eq!(tokenize("Port=22"), Some(("port".into(), vec!["22".into()])));
    assert_eq!(tokenize("# x"), None);
}

#[test]
fn options_follow_ssh_rules() {
    let home = fake_home("parse");
    let p = parse(&home.join(".ssh/config"), &home);
    let aliases: Vec<&str> = p.hosts.iter().map(|h| h.alias.as_str()).collect();
    assert_eq!(aliases, ["extra", "web", "db", "bastion"]);

    let web = host(&p, "web");
    assert_eq!((web.address.as_deref(), web.user.as_deref(), web.port), (Some("192.0.2.5"), Some("deploy"), None));
    assert_eq!(web.keepalive, Some(30));
    assert_eq!(web.identity_files, [home.join(".ssh/id_web"), home.join(".ssh/id_default")]);
    assert_eq!(
        web.forwards[1],
        Forward {
            kind: "local",
            bind_address: Some("127.0.0.1".into()),
            bind_port: 5433,
            target: Some(("::1".into(), 5432))
        }
    );

    let db = host(&p, "db");
    assert_eq!(
        (db.address.as_deref(), db.user.as_deref(), db.port),
        (Some("db.internal"), Some("fromwildcard"), Some(22))
    );
    assert_eq!(db.jump, ["bastion", "admin@203.0.113.9:2222"]);
    assert_eq!(db.forwards, [Forward { kind: "dynamic", bind_address: None, bind_port: 1080, target: None }]);

    let bastion = host(&p, "bastion");
    assert_eq!(
        (bastion.address.as_deref(), bastion.port, bastion.user.as_deref()),
        (Some("bastion.example.com"), Some(2200), Some("everyone"))
    );
    assert_eq!(host(&p, "extra").address.as_deref(), Some("extra.example.org"));

    let w = p.warnings.join("\n");
    assert!(
        w.contains("Match block not imported") && w.contains("proxycommand") && w.contains("remoteforward 9001"),
        "{w}"
    );
    assert!(!w.contains("matched"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn import_into_vault_once() {
    let home = fake_home("import");
    let p = parse(&home.join(".ssh/config"), &home);
    let (mut v, _) = Vault::create("long enough", None, &Kdf::default(), Device::new("t")).unwrap();
    let mut warnings = Vec::new();
    let sum = import(&mut v, &p, &mut warnings).unwrap();
    assert_eq!(sum, Summary { hosts: 5, skipped: 0, keys: 1, tunnels: 4 });
    assert!(warnings.iter().any(|w| w.contains("id_default")), "{warnings:?}");

    let r = v.records();
    let id = |name: &str| model::find(&r, "host", name).unwrap();
    let db = &r[&id("db")];
    assert_eq!(db["jump"], json!([id("bastion"), id("admin@203.0.113.9:2222")]));
    let hop = &r[&id("admin@203.0.113.9:2222")];
    assert_eq!(
        (hop["address"].clone(), hop["user"].clone(), hop["port"].clone()),
        (json!("203.0.113.9"), json!("admin"), json!(2222))
    );
    let key = &r[r[&id("web")]["key"].as_str().unwrap()];
    assert!(
        key["public"].as_str().unwrap().starts_with("ssh-ed25519 ")
            && key["public"].as_str().unwrap().ends_with(" web@laptop")
    );
    assert!(key["private"].as_str().unwrap().contains("OPENSSH PRIVATE KEY"));
    let group = model::find(&r, "group", GROUP).unwrap();
    assert_eq!(model::effective(&r, &id("web"))["group"], json!(group));
    let tunnels: Vec<_> = r.values().filter(|x| x["kind"] == json!("tunnel")).collect();
    assert!(
        tunnels.iter().any(|t| t["type"] == json!("remote")
            && t["target_port"] == json!(9000)
            && t["host"] == json!(id("extra")))
    );

    let again = import(&mut v, &p, &mut Vec::new()).unwrap();
    assert_eq!(again, Summary { hosts: 0, skipped: 4, keys: 0, tunnels: 0 });
    assert_eq!(v.records().len(), r.len());
    fs::remove_dir_all(home).unwrap();
}

// Regression tests for the independent review of steps 2–4 (2026-11-29).

fn parse_text(name: &str, config: &str, extra: &[(&str, &str)]) -> (PathBuf, Parsed) {
    let home = std::env::temp_dir().join(format!("sb-core-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(home.join(".ssh")).unwrap();
    fs::write(home.join(".ssh/config"), config).unwrap();
    for (f, text) in extra {
        fs::write(home.join(".ssh").join(f), text).unwrap();
    }
    let p = parse(&home.join(".ssh/config"), &home);
    (home, p)
}

#[test]
fn trailing_comments_quotes_and_escapes() {
    let (home, p) =
        parse_text("comments", "Host web # not prod\n  HostName 192.0.2.5\nHost prod\n  HostName 192.0.2.9\n", &[]);
    assert_eq!(p.hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["web", "prod"]);
    assert_eq!(host(&p, "prod").address.as_deref(), Some("192.0.2.9"));
    fs::remove_dir_all(home).unwrap();
    let args = tokenize(r#"IdentityFile 'my key' a\ b "c\"d" e#f"#).unwrap().1;
    assert_eq!(args, ["my key", "a b", "c\"d", "e#f"]);
}

#[test]
fn include_inside_host_only_narrows() {
    let config = "Host work\n  Include inc.conf\nHost other\n  HostName other.example\n";
    let inc = "Host *\n  User alice\nHost bar\n  HostName bar.example\n";
    let (home, p) = parse_text("include-in-host", config, &[("inc.conf", inc)]);
    assert_eq!(p.hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["work", "other"]);
    assert_eq!(host(&p, "work").user.as_deref(), Some("alice"));
    assert_eq!(host(&p, "other").user, None);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn identity_file_percent_h_is_the_hostname() {
    let (home, p) =
        parse_text("percent-h", "Host prod\n  HostName prod.example.com\n  IdentityFile ~/.ssh/%h.key\n", &[]);
    assert_eq!(host(&p, "prod").identity_files, [home.join(".ssh/prod.example.com.key")]);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn jump_hops_use_the_configured_host() {
    let (private, _) = crate::keys::generate("ed25519", None, "b", None).unwrap();
    let config = "Host bastion\n  HostName bastion.corp\n  Port 2222\n  User admin\n  IdentityFile ~/.ssh/id_b\n\
                  Host app\n  ProxyJump bastion\nHost app2\n  ProxyJump ops@Bastion:2200\n\
                  Host old\n  IdentityFile ~/.ssh/id_pem\n";
    let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIB\n-----END RSA PRIVATE KEY-----\n";
    let (home, p) = parse_text("jumps", config, &[("id_b", private.as_str()), ("id_pem", pem)]);
    let (mut v, _) = Vault::create("long enough", None, &Kdf::default(), Device::new("t")).unwrap();
    let mut warnings = Vec::new();
    import(&mut v, &p, &mut warnings).unwrap();
    let r = v.records();
    let id = |name: &str| model::find(&r, "host", name).unwrap();
    assert_eq!(r[&id("app")]["jump"], json!([id("bastion")]));
    let hop = &r[&id("ops@Bastion:2200")];
    assert_eq!(r[&id("app2")]["jump"], json!([id("ops@Bastion:2200")]));
    assert_eq!(
        (hop["address"].clone(), hop["port"].clone(), hop["user"].clone()),
        (json!("bastion.corp"), json!(2200), json!("ops"))
    );
    assert_eq!(hop["key"], r[&id("bastion")]["key"]);
    // A PEM key the engine cannot use is reported and not stored.
    assert!(!r[&id("old")].contains_key("key"));
    assert!(warnings.iter().any(|w| w.contains("id_pem") && w.contains("PEM")), "{warnings:?}");
    fs::remove_dir_all(home).unwrap();
}
