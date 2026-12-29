use super::*;

const PW: &str = "correct horse battery";

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sb-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A fresh device (its own config dir) with a new vault at `<root>/vault.sbvault`.
fn app_with_vault(root: &Path) -> App {
    let mut app = App::new(&root.join("device-a"), "laptop").unwrap();
    let phrase = app.create(&root.join("vault.sbvault"), PW, None).unwrap();
    assert_eq!(phrase.split(' ').count(), 24);
    app
}

/// One mock keyring for all tests: it is process-wide, and tests run in parallel.
fn mock_keyring() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap()));
}

fn host(name: &str) -> HostInput {
    HostInput {
        name: name.into(),
        address: format!("{name}.example.org"),
        user: Some("u".into()),
        ..Default::default()
    }
}

#[test]
fn hosts_groups_and_no_secrets_in_views() {
    let root = tmp("hosts");
    let mut app = app_with_vault(&root);
    let prod =
        app.save_group(GroupInput { name: "Prod".into(), user: Some("deploy".into()), ..Default::default() }).unwrap();
    let web = app
        .save_host(HostInput {
            group: Some(prod.clone()),
            password: Some("s3cret-pw".into()),
            tags: vec!["nginx".into()],
            prod: true,
            port: Some(2222),
            user: None,
            ..host("web")
        })
        .unwrap();
    let v = &app.hosts().unwrap()[0];
    assert_eq!((v.user.as_deref(), v.port, v.prod, v.has_password), (Some("deploy"), 2222, true, true));
    assert_eq!(v.group.as_deref(), Some(prod.as_str()));

    // Updating without a password keeps it; clearing removes it.
    app.save_host(HostInput { id: Some(web.clone()), group: Some(prod.clone()), ..host("web-1") }).unwrap();
    assert!(app.hosts().unwrap()[0].has_password && app.hosts().unwrap()[0].name == "web-1");
    app.save_host(HostInput { id: Some(web.clone()), clear_password: true, ..host("web-1") }).unwrap();
    assert!(!app.hosts().unwrap()[0].has_password);
    app.save_host(HostInput { id: Some(web.clone()), password: Some("s3cret-pw".into()), ..host("web-1") }).unwrap();

    let key = app.generate_key("laptop", "ed25519", None, false).unwrap();
    let views = serde_json::to_string(&(app.hosts().unwrap(), app.groups().unwrap(), app.keys().unwrap())).unwrap();
    assert!(!views.contains("s3cret-pw") && !views.contains("PRIVATE KEY"), "secrets leaked into views");
    assert!(key.public.starts_with("ssh-ed25519 ") && key.fingerprint.starts_with("SHA256:"));

    // Bad input is refused.
    for bad in [
        HostInput { name: " ".into(), ..host("x") },
        HostInput { address: "a b".into(), ..host("x") },
        HostInput { group: Some("nope".into()), ..host("x") },
        HostInput { id: Some(web.clone()), jump: vec![web.clone()], ..host("x") },
        HostInput { port: Some(0), ..host("x") },
    ] {
        assert!(matches!(app.save_host(bad), Err(Error::Invalid(_))));
    }
    // Groups nest, but never inside themselves.
    let eu =
        app.save_group(GroupInput { name: "EU".into(), parent: Some(prod.clone()), ..Default::default() }).unwrap();
    for parent in [&prod, &eu] {
        let cycle = GroupInput {
            id: Some(prod.clone()),
            name: "Prod".into(),
            parent: Some(parent.clone()),
            ..Default::default()
        };
        assert!(matches!(app.save_group(cycle), Err(Error::Invalid(_))));
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn local_keys_stay_on_the_device() {
    let root = tmp("keys");
    let mut app = app_with_vault(&root);
    let synced = app.generate_key("synced", "ed25519", None, false).unwrap();
    let local = app.generate_key("only-here", "ecdsa", None, true).unwrap();
    let ids: Vec<_> = app.keys().unwrap().into_iter().map(|k| (k.id, k.local)).collect();
    assert!(ids.contains(&(synced.id.clone(), false)) && ids.contains(&(local.id.clone(), true)));
    // Another device opening the same file sees only the synced key.
    let mut other = App::new(&root.join("device-b"), "desktop").unwrap();
    other.unlock(&root.join("vault.sbvault"), PW, None).unwrap();
    let theirs: Vec<_> = other.keys().unwrap().into_iter().map(|k| k.id).collect();
    assert_eq!(theirs, [synced.id]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn lock_unlock_quick_unlock_and_sync() {
    mock_keyring();
    let root = tmp("lock");
    let path = root.join("vault.sbvault");
    let mut app = app_with_vault(&root);
    app.save_host(host("nas")).unwrap();
    assert!(!app.quick_unlock_on(&path));
    app.set_quick_unlock(true).unwrap();
    assert!(app.quick_unlock_on(&path));
    app.lock();
    assert!(matches!(app.hosts(), Err(Error::Locked)));
    let wrong = app.unlock(&path, "wrong password", None).unwrap_err();
    assert!(matches!(wrong, Error::Vault(sbvault::Error::WrongSecret)));
    assert_eq!(serde_json::to_value(&wrong).unwrap()["code"], "wrong_secret");
    assert_eq!(serde_json::to_value(app.hosts().unwrap_err()).unwrap()["code"], "locked");
    let opened = app.unlock_quick(&path).unwrap().expect("quick unlock");
    assert!(opened.warnings.is_empty() && opened.behind.is_empty());
    assert_eq!(app.hosts().unwrap().len(), 1);
    app.set_quick_unlock(false).unwrap();
    app.lock();
    assert!(app.unlock_quick(&path).unwrap().is_none());
    app.unlock(&path, PW, None).unwrap();

    let s = app.sync().unwrap();
    assert!(!s.wrote, "nothing changed, nothing to write");
    assert!(s.devices.iter().any(|d| d.this_device && d.name == "laptop"));
    assert_eq!(s.quick_unlock, Some(false));
    let st = app.status();
    assert_eq!(st.open.as_deref(), Some(path.to_str().unwrap()));
    app.lock();
    assert!(app.status().open.is_none());
    // The device remembers the file across restarts, for the open screen.
    let again = App::new(&root.join("device-a"), "laptop").unwrap();
    assert_eq!(again.status().recent, [path.display().to_string()]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn data_dir_moves_after_the_rename() {
    let root = tmp("move");
    let (old, new) = (root.join("org.shellbridge.desktop"), root.join("app.omnimea"));
    let mut app = App::new(&old, "laptop").unwrap();
    let id = app.state.id.clone();
    std::fs::create_dir_all(old.join("vaults")).unwrap();
    app.create(&old.join("vaults").join("v.sbvault"), PW, None).unwrap();
    app.create(&root.join("out.omnimea"), PW, None).unwrap();
    drop(app);

    // A run from the busy old folder left Tauri's window state in the new one: it still moves, and
    // the newer window state stays.
    std::fs::write(old.join(".window-state.json"), "old").unwrap();
    std::fs::create_dir_all(&new).unwrap();
    std::fs::write(new.join(".window-state.json"), "new").unwrap();
    assert!(move_data_dir(&old, &new));
    assert_eq!(std::fs::read_to_string(new.join(".window-state.json")).unwrap(), "new");
    assert!(!old.exists() && !move_data_dir(&old, &new));
    let app = App::new(&new, "laptop").unwrap();
    assert_eq!(app.state.id, id, "the same device");
    let recent = app.status().recent;
    assert!(recent.contains(&root.join("out.omnimea").display().to_string()), "{recent:?}");
    assert!(recent.contains(&new.join("vaults").join("v.sbvault").display().to_string()), "{recent:?}");

    // Omnimea already has its device: nothing moves.
    App::new(&old, "laptop").unwrap();
    assert!(!move_data_dir(&old, &new) && old.join("device.json").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_host_needs_a_user() {
    let root = tmp("user");
    let mut app = app_with_vault(&root);
    let no_user = || HostInput { user: None, ..host("x") };
    assert!(matches!(app.save_host(no_user()), Err(Error::Invalid(_))));
    assert!(matches!(app.save_host(HostInput { user: Some("  ".into()), ..host("x") }), Err(Error::Invalid(_))));
    // From the group, from the host's identity, or from the group's identity.
    let ops = app.save_identity(IdentityInput { name: "ops".into(), user: Some("ops".into()), ..Default::default() });
    let ops = ops.unwrap();
    let top = app.save_group(GroupInput { name: "Top".into(), user: Some("admin".into()), ..Default::default() });
    let top = top.unwrap();
    let sub = app.save_group(GroupInput { name: "Sub".into(), parent: Some(top), ..Default::default() }).unwrap();
    let by_id = app.save_group(GroupInput { name: "Id".into(), identity: Some(ops.clone()), ..Default::default() });
    app.save_host(HostInput { group: Some(sub), ..no_user() }).unwrap();
    app.save_host(HostInput { identity: Some(ops), ..no_user() }).unwrap();
    app.save_host(HostInput { group: Some(by_id.unwrap()), ..no_user() }).unwrap();
    let bare = app.save_group(GroupInput { name: "Bare".into(), ..Default::default() }).unwrap();
    assert!(matches!(app.save_host(HostInput { group: Some(bare), ..no_user() }), Err(Error::Invalid(_))));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pin_lock() {
    let root = tmp("pin");
    let path = root.join("vault.sbvault");
    let mut app = app_with_vault(&root);
    app.save_host(host("nas")).unwrap();
    for bad in ["12345", "1234567890123", "12a456", "١٢٣٤٥٦"] {
        assert!(matches!(app.set_pin(Some(bad)), Err(Error::Invalid(_))), "{bad}");
    }
    // No PIN: a lock needs the password.
    app.lock();
    assert!(app.status().pin.is_none());
    assert!(matches!(app.unlock_pin("123456"), Err(Error::Invalid(_))));
    app.unlock(&path, PW, None).unwrap();
    app.set_pin(Some("246813")).unwrap();
    assert!(app.sync().unwrap().pin);

    app.lock();
    assert!(matches!(app.hosts(), Err(Error::Locked)));
    let st = app.status().pin.expect("PIN lock");
    assert_eq!((st.path.as_str(), st.tries_left), (path.to_str().unwrap(), PIN_TRIES));
    assert!(matches!(app.unlock_pin("135791"), Err(Error::Vault(sbvault::Error::WrongSecret))));
    assert_eq!(app.status().pin.unwrap().tries_left, PIN_TRIES - 1);
    // A second lock (the phone's timer after the user's) keeps the PIN lock.
    app.lock();
    assert!(app.status().pin.is_some());
    app.unlock_pin("246813").unwrap();
    assert_eq!(app.hosts().unwrap().len(), 1);
    assert!(app.status().pin.is_none(), "nothing held while open");

    // Wrong PINs use up the tries; then only the password opens it.
    app.lock();
    for _ in 0..PIN_TRIES {
        assert!(app.unlock_pin("000000").is_err());
    }
    assert!(app.status().pin.is_none());
    assert!(app.unlock_pin("246813").is_err());

    // The PIN is kept on the device (a new run of the app); it opens nothing until a lock in that
    // run, and only within a day of the master password.
    let mut app = App::new(&root.join("device-a"), "laptop").unwrap();
    assert!(app.status().pin.is_none());
    app.unlock(&path, PW, None).unwrap();
    let (id, _) = app.pin_record().unwrap();
    let o = app.open.as_mut().unwrap();
    o.local.set(&id, "password_at", Value::from(now() - PASSWORD_EVERY - 1)).unwrap();
    app.lock();
    assert!(app.status().pin.is_none(), "a day after the password");
    app.unlock(&path, PW, None).unwrap();
    app.lock();
    // The monotonic deadline too: a wall clock set back does not stretch it.
    app.held.as_mut().unwrap().left = std::time::Duration::ZERO;
    assert!(app.status().pin.is_none());
    app.unlock(&path, PW, None).unwrap();
    app.lock();
    app.unlock_pin("246813").unwrap();
    // Removed: the password again.
    app.set_pin(None).unwrap();
    assert!(!app.sync().unwrap().pin);
    app.lock();
    assert!(app.status().pin.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_older_copy_names_the_devices_it_lacks() {
    let root = tmp("behind");
    let mut app = app_with_vault(&root);
    let old = root.join("old.sbvault");
    std::fs::copy(root.join("vault.sbvault"), &old).unwrap();
    app.save_host(host("nas")).unwrap();
    app.lock();
    assert_eq!(app.unlock(&old, PW, None).unwrap().behind, ["laptop"]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_vault_that_could_not_be_written_is_not_left_open() {
    let root = tmp("create-fails");
    let mut app = App::new(&root.join("device-a"), "laptop").unwrap();
    assert!(app.create(&root.join("no-such-folder").join("v.sbvault"), PW, None).is_err());
    assert!(!app.is_open(), "its recovery phrase was never shown");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn recovery_phrase_sets_a_new_password() {
    let root = tmp("recover");
    let path = root.join("vault.sbvault");
    let mut app = App::new(&root.join("device-a"), "laptop").unwrap();
    let phrase = app.create(&path, PW, None).unwrap();
    app.save_host(host("nas")).unwrap();
    app.lock();
    let wrong = "abandon ".repeat(23) + "art";
    assert!(matches!(
        app.recover(&path, &wrong, "new password 1", None),
        Err(Error::Vault(sbvault::Error::WrongSecret))
    ));
    assert!(matches!(app.recover(&path, &phrase, "short", None), Err(Error::Invalid(_))));
    assert!(!app.is_open());
    app.recover(&path, &phrase, "new password 1", None).unwrap();
    assert_eq!(app.hosts().unwrap().len(), 1);
    app.lock();
    assert!(app.unlock(&path, PW, None).is_err(), "the old password no longer opens it");
    app.unlock(&path, "new password 1", None).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tunnels_and_delete() {
    let root = tmp("tunnels");
    let mut app = app_with_vault(&root);
    let db = app.save_host(host("db")).unwrap();
    let t = TunnelInput {
        name: "Postgres".into(),
        host: db.clone(),
        kind: "local".into(),
        bind_port: 5433,
        target_host: Some("localhost".into()),
        target_port: Some(5432),
        ..Default::default()
    };
    let id = app.save_tunnel(t).unwrap();
    let v = &app.tunnels().unwrap()[0];
    assert_eq!((v.id.as_str(), v.bind_address.as_str(), v.target_port), (id.as_str(), "127.0.0.1", Some(5432)));
    let no_target = TunnelInput {
        name: "R".into(),
        host: db.clone(),
        kind: "remote".into(),
        bind_port: 9000,
        ..Default::default()
    };
    assert!(matches!(app.save_tunnel(no_target), Err(Error::Invalid(_))));
    app.delete(&db).unwrap();
    assert!(app.hosts().unwrap().is_empty());
    // Everything is on disk: a fresh start on this device sees the same.
    let mut again = App::new(&root.join("device-a"), "laptop").unwrap();
    again.unlock(&root.join("vault.sbvault"), PW, None).unwrap();
    assert!(again.hosts().unwrap().is_empty() && again.tunnels().unwrap().len() == 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn snippets_keep_their_text() {
    let root = tmp("snippets");
    let mut app = app_with_vault(&root);
    let cmd = "systemctl restart {{service}} && \\\n  journalctl -u {{service}} -n 20";
    let id = app
        .save_snippet(SnippetInput {
            name: "Restart".into(),
            command: cmd.into(),
            tags: vec!["systemd".into()],
            dangerous: true,
            ..Default::default()
        })
        .unwrap();
    let v = &app.snippets().unwrap()[0];
    assert_eq!((v.id.as_str(), v.command.as_str(), v.dangerous), (id.as_str(), cmd, true));
    assert!(matches!(
        app.save_snippet(SnippetInput { name: "x".into(), command: "  ".into(), ..Default::default() }),
        Err(Error::Invalid(_))
    ));
    app.save_snippet(SnippetInput {
        id: Some(id.clone()),
        name: "Restart".into(),
        command: "uptime".into(),
        ..Default::default()
    })
    .unwrap();
    let v = &app.snippets().unwrap()[0];
    assert_eq!((v.command.as_str(), v.dangerous, v.tags.len()), ("uptime", false, 0));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn identities_and_own_values_for_editing() {
    let root = tmp("identities");
    let mut app = app_with_vault(&root);
    let key = app.generate_key("ops-key", "ed25519", None, false).unwrap();
    let ops = app
        .save_identity(IdentityInput {
            name: "ops".into(),
            user: Some("ops".into()),
            key: Some(key.id.clone()),
            password: Some("s3cret".into()),
            ..Default::default()
        })
        .unwrap();
    let i = &app.identities().unwrap()[0];
    assert_eq!((i.user.as_deref(), i.key.as_deref(), i.has_password), (Some("ops"), Some(key.id.as_str()), true));
    // A group hands its identity to its hosts; the host's own fields stay empty for editing.
    let prod =
        app.save_group(GroupInput { name: "Prod".into(), identity: Some(ops.clone()), ..Default::default() }).unwrap();
    app.save_host(HostInput { group: Some(prod), user: None, ..host("web") }).unwrap();
    let v = &app.hosts().unwrap()[0];
    assert_eq!((v.user.as_deref(), v.key.as_deref(), v.has_password), (Some("ops"), Some(key.id.as_str()), true));
    assert_eq!((v.own_user.as_deref(), v.own_key.as_deref(), v.identity.as_deref()), (None, None, None));
    // A group's terminal scheme reaches its hosts; a host's own one wins.
    let g = app.groups().unwrap()[0].id.clone();
    app.save_group(GroupInput {
        id: Some(g.clone()),
        name: "Prod".into(),
        identity: Some(ops.clone()),
        theme: Some("dracula".into()),
        ..Default::default()
    })
    .unwrap();
    let v = &app.hosts().unwrap()[0];
    assert_eq!((v.theme.as_deref(), v.own_theme.as_deref()), (Some("dracula"), None));
    app.save_host(HostInput { id: Some(v.id.clone()), group: Some(g), theme: Some("nord".into()), ..host("web") })
        .unwrap();
    assert_eq!(app.hosts().unwrap()[0].theme.as_deref(), Some("nord"));
    assert!(matches!(app.save_host(HostInput { identity: Some("nope".into()), ..host("x") }), Err(Error::Invalid(_))));
    // Clearing the identity's password leaves its other fields.
    app.save_identity(IdentityInput {
        id: Some(ops),
        name: "ops".into(),
        user: Some("ops".into()),
        clear_password: true,
        ..Default::default()
    })
    .unwrap();
    assert!(!app.identities().unwrap()[0].has_password);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn file_history_is_local_and_bounded() {
    let root = tmp("history");
    let mut app = app_with_vault(&root);
    for i in 0..(VERSIONS_KEPT + 3) {
        app.keep_version("h1", "/etc/x.conf", format!("v{i}").as_bytes(), encoding_rs::UTF_8).unwrap();
    }
    app.keep_version("h1", "/etc/new", b"", encoding_rs::UTF_8).unwrap();
    let v = app.file_versions("h1", "/etc/x.conf").unwrap();
    assert_eq!(v.len(), VERSIONS_KEPT);
    assert_eq!(app.file_version(&v[0].id).unwrap(), format!("v{}", VERSIONS_KEPT + 2));
    assert!(app.file_versions("h1", "/etc/new").unwrap().is_empty(), "a new file had nothing before it");
    // Another device opening the synced file sees none of it.
    let mut other = App::new(&root.join("device-b"), "desktop").unwrap();
    other.unlock(&root.join("vault.sbvault"), PW, None).unwrap();
    assert!(other.file_versions("h1", "/etc/x.conf").unwrap().is_empty());
    // All files together keep at most VERSIONS_BYTES, the oldest dropped first.
    let big = "x".repeat(VERSIONS_BYTES / 4 + 1);
    for i in 0..4 {
        app.keep_version("h1", &format!("/big{i}"), big.as_bytes(), encoding_rs::UTF_8).unwrap();
    }
    let kept = |p: &str| app.file_versions("h1", p).unwrap().len();
    assert_eq!([kept("/big0"), kept("/big1"), kept("/big3"), kept("/etc/x.conf")], [0, 1, 1, 0]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn command_history_is_local_deduplicated_and_bounded() {
    let root = tmp("history-cmds");
    let mut app = app_with_vault(&root);
    for c in ["ls", "df -h", "ls", " secret --token x", "", "uptime"] {
        app.add_history("h1", c).unwrap();
    }
    assert_eq!(app.history("h1").unwrap(), ["df -h", "ls", "uptime"]);
    assert!(app.history("h2").unwrap().is_empty());
    for i in 0..(HISTORY_KEPT + 5) {
        app.add_history("h2", &format!("echo {i}")).unwrap();
    }
    let h2 = app.history("h2").unwrap();
    assert_eq!((h2.len(), h2[0].as_str()), (HISTORY_KEPT, "echo 5"));
    // A burst is written at most every LOCAL_EVERY; locking writes the rest.
    app.lock();
    app.unlock(&root.join("vault.sbvault"), PW, None).unwrap();
    assert_eq!(app.history("h2").unwrap().last().unwrap(), &format!("echo {}", HISTORY_KEPT + 4));
    // Another device opening the synced file sees none of it.
    let mut other = App::new(&root.join("device-b"), "desktop").unwrap();
    other.unlock(&root.join("vault.sbvault"), PW, None).unwrap();
    assert!(other.history("h1").unwrap().is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

/// rclone's WebDAV server on a free port over `dir` (login me:secret); None without rclone.
fn rclone_dav(dir: &Path) -> Option<(impl Drop + use<>, String)> {
    rclone_dav_with(dir, &[])
}

fn rclone_dav_with(dir: &Path, extra: &[&str]) -> Option<(impl Drop + use<>, String)> {
    struct Kill(std::process::Child);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let child = std::process::Command::new("rclone")
        .args(["serve", "webdav", "--addr", &format!("127.0.0.1:{port}"), "--user", "me", "--pass", "secret"])
        .args(extra)
        .arg(dir)
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let k = Kill(child);
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            let scheme = if extra.contains(&"--cert") { "https" } else { "http" };
            return Some((k, format!("{scheme}://127.0.0.1:{port}/personal.sbvault")));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    None
}

#[test]
fn devices_share_a_vault_through_webdav() {
    let root = tmp("webdav");
    std::fs::create_dir_all(root.join("dav")).unwrap();
    let Some((_server, url)) = rclone_dav(&root.join("dav")) else { return };
    let input = |password: &str| WebDavInput {
        url: url.clone(),
        user: "me".into(),
        password: password.into(),
        cert: None,
        region: None,
    };
    let lock = |m: &std::sync::Mutex<App>| m.lock().unwrap().hosts().unwrap().len();

    let a = std::sync::Mutex::new(app_with_vault(&root));
    a.lock().unwrap().save_host(host("nas")).unwrap();
    a.lock().unwrap().set_webdav(Some(input("secret"))).unwrap();
    let view = sync_all(&a).unwrap().webdav.unwrap();
    assert_eq!((view.wrote, view.error), (true, None));

    // A phone: nothing but the address, the login and the master password.
    let b = std::sync::Mutex::new(App::new(&root.join("phone"), "phone").unwrap());
    open_webdav(&b, input("secret"), PW, None).unwrap();
    assert_eq!(b.lock().unwrap().hosts().unwrap()[0].name, "nas");
    assert!(
        b.lock().unwrap().status().open.unwrap().starts_with(&root.join("phone").join("vaults").display().to_string())
    );
    b.lock().unwrap().save_host(host("router")).unwrap();
    sync_all(&b).unwrap();
    // The laptop gets it on its next sync (the window runs one right after opening, too).
    sync_all(&a).unwrap();
    assert_eq!(lock(&a), 2);

    // A wrong WebDAV password is shown, the vault stays usable; none of it is in the synced file.
    a.lock().unwrap().set_webdav(Some(input("wrong"))).unwrap();
    let view = sync_all(&a).unwrap().webdav.unwrap();
    assert!(view.error.is_some_and(|e| e.contains("password")));
    let mut c = App::new(&root.join("device-c"), "desktop").unwrap();
    c.unlock(&root.join("vault.sbvault"), PW, None).unwrap();
    let records = c.records().unwrap();
    assert!(records.values().all(|r| text(r, "kind").as_deref() != Some("webdav")));
    let raw = std::fs::read(root.join("dav").join("personal.sbvault")).unwrap();
    assert!(!raw.windows(6).any(|w| w == b"secret"));
    // A wrong master password on a new device opens nothing.
    let d = std::sync::Mutex::new(App::new(&root.join("phone-2"), "phone").unwrap());
    assert!(open_webdav(&d, input("secret"), "not the password", None).is_err());
    assert!(!d.lock().unwrap().is_open());
    // Stopping: no WebDAV any more.
    a.lock().unwrap().set_webdav(None).unwrap();
    assert!(sync_all(&a).unwrap().webdav.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

/// A self-signed WebDAV server: the sync view offers its certificate, trusting it makes the sync
/// work; a new device is asked about it (`cert_unknown`) and opens once it is trusted.
#[test]
fn webdav_certificate_trusted_by_fingerprint() {
    let root = tmp("webdav-cert");
    std::fs::create_dir_all(root.join("dav")).unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sb-core/tests/data");
    let (cert, key) = (data.join("self-signed.crt"), data.join("self-signed.key"));
    let tls = ["--cert", cert.to_str().unwrap(), "--key", key.to_str().unwrap()];
    let Some((_server, url)) = rclone_dav_with(&root.join("dav"), &tls) else { return };
    let input = |cert: Option<&str>| WebDavInput {
        url: url.clone(),
        user: "me".into(),
        password: "secret".into(),
        cert: cert.map(str::to_string),
        region: None,
    };
    let fp = "AF:31:AD:C0:E3:93:8B:82:31:0B:0C:45:A4:43:EF:2D:50:3C:40:4C:9F:60:9A:C6:0E:FE:EB:78:15:3E:02:07";

    let a = std::sync::Mutex::new(app_with_vault(&root));
    a.lock().unwrap().set_webdav(Some(input(None))).unwrap();
    let view = sync_all(&a).unwrap().webdav.unwrap();
    assert!(!view.wrote && view.error.is_some());
    assert_eq!(view.refused_cert.as_deref(), Some(fp));
    assert!(!view.cert_changed);
    let other = ["00"; 32].join(":");
    assert!(a.lock().unwrap().trust_webdav_cert(&other).is_err(), "only the certificate shown");
    a.lock().unwrap().trust_webdav_cert(fp).unwrap();
    let view = sync_all(&a).unwrap().webdav.unwrap();
    assert_eq!((view.wrote, view.error, view.refused_cert, view.cert.as_deref()), (true, None, None, Some(fp)));

    let b = std::sync::Mutex::new(App::new(&root.join("phone"), "phone").unwrap());
    match open_webdav(&b, input(None), PW, None) {
        Err(Error::CertUnknown { host, fingerprint, changed: false }) => {
            assert_eq!((host.as_str(), fingerprint.as_str()), ("127.0.0.1", fp))
        }
        other => panic!("{other:?}"),
    }
    assert!(!b.lock().unwrap().is_open());
    open_webdav(&b, input(Some(fp)), PW, None).unwrap();
    assert_eq!(sync_all(&b).unwrap().webdav.unwrap().error, None);
    // Another certificate trusted before: a change, said as such.
    let c = std::sync::Mutex::new(App::new(&root.join("phone-2"), "phone").unwrap());
    match open_webdav(&c, input(Some(&other)), PW, None) {
        Err(Error::CertUnknown { changed: true, fingerprint, .. }) => assert_eq!(fingerprint, fp),
        other => panic!("{other:?}"),
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// A file another app keeps in sync, as a phone's document: read and written whole, the version
/// being its content (the app has nothing better from a document provider).
#[derive(Default)]
struct Doc(std::sync::Mutex<Option<Vec<u8>>>);

impl Remote for Doc {
    fn get(&self) -> std::result::Result<Option<(Vec<u8>, String)>, sbvault::Error> {
        Ok(self.0.lock().unwrap().clone().map(|b| (b.clone(), format!("{:x}", b.len()) + &b.len().to_string())))
    }
    fn put(&self, bytes: &[u8], tag: Option<&str>) -> std::result::Result<Option<String>, sbvault::Error> {
        let now = self.get()?.map(|(_, t)| t);
        if now.as_deref() != tag {
            return Ok(None);
        }
        *self.0.lock().unwrap() = Some(bytes.to_vec());
        Ok(self.get()?.map(|(_, t)| t))
    }
}

#[test]
fn file_of_another_app() {
    let root = tmp("document");
    let doc = Doc::default();
    let input = || DocumentInput { uri: "content://cloud/personal.sbvault".into(), name: "personal.sbvault".into() };
    let a = std::sync::Mutex::new(app_with_vault(&root));
    a.lock().unwrap().save_host(host("nas")).unwrap();
    a.lock().unwrap().set_document(Some(input())).unwrap();
    assert_eq!(a.lock().unwrap().document().unwrap().as_deref(), Some("content://cloud/personal.sbvault"));
    sync_document(&a, &doc);
    let view = sync_all(&a).unwrap().document.unwrap();
    assert_eq!((view.name.as_str(), view.wrote, view.error), ("personal.sbvault", true, None));

    // A phone opens it from that file and adds a host; the laptop gets it on its next pass.
    let b = std::sync::Mutex::new(App::new(&root.join("phone"), "phone").unwrap());
    open_document(&b, &doc, input(), PW, None).unwrap();
    assert_eq!(b.lock().unwrap().hosts().unwrap()[0].name, "nas");
    b.lock().unwrap().save_host(host("router")).unwrap();
    sync_document(&b, &doc);
    sync_document(&a, &doc);
    assert_eq!(a.lock().unwrap().hosts().unwrap().len(), 2);
    a.lock().unwrap().set_document(None).unwrap();
    assert!(sync_all(&a).unwrap().document.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

/// "Open with" / "Share" from another app: a new device gets the vault in its folder; a copy of
/// a vault that is there goes beside it and is merged on its next sync; the open vault merges it.
#[test]
fn received_vault_files() {
    let root = tmp("received");
    let mut a = app_with_vault(&root);
    a.save_host(host("nas")).unwrap();
    let copy = std::fs::read(root.join("vault.sbvault")).unwrap();
    let mut phone = App::new(&root.join("phone"), "phone").unwrap();
    assert!(phone.receive(b"not a vault").is_err());
    let path = phone.receive(&copy).unwrap().expect("a file to open");
    phone.unlock(Path::new(&path), PW, None).unwrap();
    assert_eq!(phone.hosts().unwrap().len(), 1);
    phone.lock();

    // Later the laptop has more; its file comes over while the phone is locked.
    a.save_host(host("router")).unwrap();
    let newer = std::fs::read(root.join("vault.sbvault")).unwrap();
    assert_eq!(phone.receive(&newer).unwrap().as_deref(), Some(path.as_str()), "the vault's own file to open");
    phone.unlock(Path::new(&path), PW, None).unwrap();
    let synced = phone.sync().unwrap();
    assert_eq!((synced.merged, synced.removed), (1, 1));
    assert_eq!(phone.hosts().unwrap().len(), 2);

    // And while it is open: merged right away.
    a.save_host(host("printer")).unwrap();
    assert_eq!(phone.receive(&std::fs::read(root.join("vault.sbvault")).unwrap()).unwrap(), None);
    assert_eq!(phone.hosts().unwrap().len(), 3);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deleted_vaults_are_not_offered() {
    let root = tmp("recent");
    let mut app = app_with_vault(&root);
    let path = root.join("vault.sbvault").display().to_string();
    assert!(app.status().recent[0].ends_with("vault.sbvault"));
    app.lock();
    std::fs::remove_file(&path).unwrap();
    assert!(app.status().recent.is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

/// No ~/.ssh/config (a fresh Windows): an error that says so, and no empty group; a config with
/// no hosts leaves no group either.
#[test]
fn import_without_a_config() {
    let root = tmp("no-ssh-config");
    let mut app = app_with_vault(&root);
    let missing = root.join("home").join(".ssh").join("config");
    let e = app.import_ssh_config(&missing, &root.join("home")).unwrap_err();
    assert!(e.to_string().contains("there is no"), "{e}");
    std::fs::create_dir_all(missing.parent().unwrap()).unwrap();
    std::fs::write(&missing, "# nothing here\n").unwrap();
    assert_eq!(app.import_ssh_config(&missing, &root.join("home")).unwrap().summary.hosts, 0);
    assert!(app.groups().unwrap().is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn move_and_duplicate_hosts() {
    let root = tmp("host-menu");
    let mut app = app_with_vault(&root);
    let g = app.save_group(GroupInput { name: "Prod".into(), ..Default::default() }).unwrap();
    let mut input = host("web");
    input.password = Some("s3cret".into());
    input.tags = vec!["nginx".into()];
    let h = app.save_host(input).unwrap();
    app.move_host(&h, Some(g.clone())).unwrap();
    assert_eq!(app.hosts().unwrap()[0].group.as_deref(), Some(g.as_str()));
    assert!(app.move_host(&h, Some("nope".into())).is_err(), "only a group of the vault");
    let copy = app.duplicate_host(&h, "web (copy)").unwrap();
    let hosts = app.hosts().unwrap();
    let c = hosts.iter().find(|x| x.id == copy).unwrap();
    assert_eq!(
        (c.name.as_str(), c.address.as_str(), c.group.as_deref()),
        ("web (copy)", "web.example.org", Some(g.as_str()))
    );
    assert!(c.has_password && c.tags == ["nginx"]);
    app.set_host_theme(&h, Some("nord".into())).unwrap();
    assert_eq!(app.hosts().unwrap().iter().find(|x| x.id == h).unwrap().own_theme.as_deref(), Some("nord"));
    app.set_host_theme(&h, None).unwrap();
    assert_eq!(app.hosts().unwrap().iter().find(|x| x.id == h).unwrap().own_theme, None);
    app.move_host(&h, None).unwrap();
    assert_eq!(app.hosts().unwrap().iter().find(|x| x.id == h).unwrap().group, None);
    assert!(app.duplicate_host(&g, "x").is_err(), "only hosts");
    std::fs::remove_dir_all(root).unwrap();
}

/// Another client's sessions (PuTTY's files on Linux), in a group of its name; again: nothing new.
#[cfg(not(windows))]
#[test]
fn import_from_putty() {
    let root = tmp("putty");
    let mut app = app_with_vault(&root);
    let home = root.join("home");
    assert!(app.import_client("putty", &home).unwrap_err().to_string().contains("no PuTTY sessions found"));
    let dir = home.join(".putty").join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("my%20nas"), "HostName=admin@nas.lan\nPortNumber=2222\nProtocol=ssh\n").unwrap();
    let first = app.import_client("putty", &home).unwrap();
    assert_eq!(first.summary.hosts, 1);
    assert_eq!(app.import_client("putty", &home).unwrap().summary.hosts, 0);
    let h = app.hosts().unwrap().into_iter().find(|h| h.name == "my nas").unwrap();
    assert_eq!((h.address.as_str(), h.port, h.user.as_deref()), ("nas.lan", 2222, Some("admin")));
    assert_eq!(app.groups().unwrap().iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["PuTTY"]);
    std::fs::remove_dir_all(root).unwrap();
}

fn names_in(v: &sbvault::Vault) -> Vec<String> {
    v.records().values().filter_map(|r| r.get("name")?.as_str().map(String::from)).collect()
}

#[test]
fn revoke_a_device() {
    mock_keyring();
    let root = tmp("revoke");
    let path = root.join("vault.sbvault");
    let names = |a: &App| a.hosts().unwrap().into_iter().map(|h| h.name).collect::<std::collections::BTreeSet<_>>();
    let mut a = app_with_vault(&root);
    a.save_host(host("shared")).unwrap();
    a.generate_key("a-only", "ed25519", None, true).unwrap();
    let mut b = App::new(&root.join("device-b"), "desktop").unwrap();
    b.unlock(&path, PW, None).unwrap();
    b.generate_key("b-only", "ed25519", None, true).unwrap();
    b.set_quick_unlock(true).unwrap();
    let mut thief = App::new(&root.join("device-c"), "phone").unwrap();
    thief.unlock(&path, PW, None).unwrap();
    thief.save_host(host("from-phone")).unwrap();

    let phone = a.sync().unwrap().devices.into_iter().find(|d| d.name == "phone").unwrap().id;
    assert!(matches!(a.rekey(std::slice::from_ref(&phone), "short", None), Err(Error::Invalid(_))));
    // The vault file cannot be written: nothing changes, the old password still opens it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = a.rekey(std::slice::from_ref(&phone), "new password 0", None);
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.is_err() && !a.is_open());
        a.unlock(&path, PW, None).unwrap();
        assert!(a.keys().unwrap().iter().any(|k| k.name == "a-only" && k.local));
    }
    let phrase = a.rekey(std::slice::from_ref(&phone), "new password 1", None).unwrap();
    assert_eq!(phrase.split(' ').count(), 24);
    assert!(!a.sync().unwrap().devices.iter().any(|d| d.id == phone));
    a.lock();
    assert!(a.unlock(&path, PW, None).is_err());
    a.unlock(&path, "new password 1", None).unwrap();
    assert!(a.keys().unwrap().iter().any(|k| k.name == "a-only" && k.local), "local vault relinked");

    // The phone keeps writing with the old key: its copy in the folder is refused.
    thief.save_host(host("evil")).unwrap();
    let stolen = std::fs::read(thief.replica(&thief.open.as_ref().unwrap().vault)).unwrap();
    std::fs::write(root.join("vault (conflicted copy).sbvault"), stolen).unwrap();
    let s = a.sync().unwrap();
    assert!(s.kept.iter().any(|k| k.contains("previous data key")), "{:?}", s.kept);
    assert!(!names(&a).contains("evil"));
    // ...or over the vault file itself: kept aside, the file is written anew.
    std::fs::write(&path, std::fs::read(root.join("vault (conflicted copy).sbvault")).unwrap()).unwrap();
    assert!(a.sync().unwrap().wrote);
    assert!(root.join("vault (previous key 1).sbvault").exists());
    let new_pw = sbvault::Unlock::Password { password: "new password 1", keyfile: None };
    assert!(
        !names_in(&sbvault::Vault::open_file(&path, new_pw, sbvault::Device::new("x")).unwrap())
            .contains(&"evil".to_string())
    );
    assert!(!names(&a).contains("evil"));
    std::fs::remove_file(root.join("vault (previous key 1).sbvault")).unwrap();

    // The desktop: its change made meanwhile stays, the new password is asked once.
    b.save_host(host("b-meanwhile")).unwrap();
    let s = b.sync().unwrap();
    assert!(s.rekeyed && s.main_error.is_some());
    assert!(matches!(b.reopen(PW, None), Err(Error::Vault(sbvault::Error::WrongSecret))));
    let opened = b.reopen("new password 1", None).unwrap();
    assert!(opened.behind.is_empty(), "no rollback warning for its own changes: {:?}", opened.behind);
    assert!(!b.sync().unwrap().rekeyed);
    assert_eq!(names(&b), ["b-meanwhile", "from-phone", "shared"].map(String::from).into());
    assert!(b.keys().unwrap().iter().any(|k| k.name == "b-only" && k.local));
    b.lock();
    b.unlock_quick(&path).unwrap().expect("quick unlock got the new key");
    a.sync().unwrap();
    assert!(names(&a).contains("b-meanwhile"));
    std::fs::remove_dir_all(root).unwrap();
}

/// A forged copy in the sync folder: named to the user, disowned for good, and the master password
/// can be changed again.
#[test]
fn a_forged_copy_is_not_mine() {
    let root = tmp("not-mine");
    let path = root.join("vault.omnimea");
    let mut a = App::new(&root.join("device-a"), "laptop").unwrap();
    a.create(&path, PW, None).unwrap();
    let mut evil = sbvault::Vault::open_file(
        &path,
        sbvault::Unlock::Password { password: PW, keyfile: None },
        sbvault::Device::new("evil"),
    )
    .unwrap();
    evil.rekey("their password", None, &sbvault::Kdf { m_kib: 19456, t: 2, p: 1, ..Default::default() }, &[]).unwrap();
    std::fs::write(&path, evil.to_bytes().unwrap()).unwrap();

    let s = a.sync().unwrap();
    assert!(s.rekeyed && s.main_error.is_some());
    assert_eq!(s.rekeyed_files, [path.display().to_string()]);
    assert!(a.rekey(&[], "new password 1", None).is_err());
    a.not_mine().unwrap();
    let s = a.sync().unwrap();
    assert!(!s.rekeyed && s.rekeyed_files.is_empty() && s.main_error.is_none(), "{s:?}");
    // After a restart too: the file set aside is not asked about again.
    a.lock();
    let mut a = App::new(&root.join("device-a"), "laptop").unwrap();
    a.unlock(&path, PW, None).unwrap();
    assert!(!a.sync().unwrap().rekeyed);
    a.rekey(&[], "new password 1", None).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

/// Review 01: each Quick Start vault keeps its own device secret. Creating or opening another
/// vault never strands the first one, and the secret goes only once the password opens the file.
#[test]
fn quick_start_secrets_are_per_vault() {
    let root = tmp("quick-start");
    let dir = root.join("device");
    let a_path = root.join("a.omnimea");
    let b_path = root.join("b.omnimea");
    let mut app = App::new(&dir, "laptop").unwrap();
    let a = app.quick_start(&a_path).unwrap().vault_id;
    assert!(app.is_quick_start() && app.status().quick_start);
    // Not shared or attached elsewhere while it has no master password (review 02).
    assert!(app.export_path().is_err());
    assert!(app.set_sftp_copy(Some(SftpCopyInput { host: "x".into(), path: "a.omnimea".into() })).is_err());
    assert!(app.quick_start(&a_path).is_err(), "an existing file is never overwritten");
    assert!(app.rekey(&[], PW, None).is_err(), "a new password goes through promote_quick_start");
    app.lock();

    // A second vault with a master password: its file does not open with A's secret, and that
    // must not cost A its secret.
    app.create(&b_path, PW, None).unwrap();
    assert!(!app.is_quick_start());
    app.export_path().unwrap();
    app.lock();
    assert!(app.unlock_quick_start(&b_path).unwrap().is_none());
    assert!(!app.status().quick_start, "B (newest) asks for its password");
    assert!(app.unlock_quick_start(&root.join("missing.omnimea")).is_err());

    // A still opens by itself, also on a new start of the app.
    let mut app = App::new(&dir, "laptop").unwrap();
    assert_eq!(app.unlock_quick_start(&a_path).unwrap().unwrap().vault_id, a);
    assert!(app.status().quick_start);

    // Promoted: the secret goes, the password opens the file, copies are allowed.
    let phrase = app.promote_quick_start(PW, None).unwrap();
    assert_eq!(phrase.split(' ').count(), 24);
    assert!(!app.is_quick_start());
    app.export_path().unwrap();
    assert!(app.promote_quick_start(PW, None).is_err());
    app.lock();
    assert!(app.unlock_quick_start(&a_path).unwrap().is_none());
    app.unlock(&a_path, PW, None).unwrap();
    assert!(DeviceState::load(&dir.join("device.json")).unwrap().quick_starts.is_empty());
}

/// A device file from before 0.5.1 (one secret, not bound to a vault): kept when it does not open
/// a file, bound to its vault when it does.
#[test]
fn legacy_quick_start_secret_migrates_safely() {
    let root = tmp("quick-start-legacy");
    let dir = root.join("device");
    let a_path = root.join("a.omnimea");
    let b_path = root.join("b.omnimea");
    let mut app = App::new(&dir, "laptop").unwrap();
    let a = app.quick_start(&a_path).unwrap().vault_id;
    app.lock();
    app.create(&b_path, PW, None).unwrap();
    app.lock();
    // Rewrite the device file the old way.
    let file = dir.join("device.json");
    let mut state = DeviceState::load(&file).unwrap();
    state.quick_start = state.quick_starts.remove(&a);
    state.save(&file).unwrap();

    let mut app = App::new(&dir, "laptop").unwrap();
    assert!(app.unlock_quick_start(&b_path).unwrap().is_none());
    assert!(DeviceState::load(&file).unwrap().quick_start.is_some(), "a miss keeps the old secret");
    assert_eq!(app.unlock_quick_start(&a_path).unwrap().unwrap().vault_id, a);
    let state = DeviceState::load(&file).unwrap();
    assert!(state.quick_start.is_none() && state.quick_starts.contains_key(&a));
}

/// Review 03: agent chats stay in an encrypted file of this device, linked to the vault; nothing
/// readable without it, nothing left once cleared, still readable after the vault's rekey.
#[test]
fn agent_data_is_encrypted_per_vault() {
    let root = tmp("agent-data");
    let mut app = app_with_vault(&root);
    assert!(app.agent_data().unwrap().is_empty());
    let secret = "Fix the deploy of secret-project-x";
    let data = BTreeMap::from([("omnimea.acpHistory.v1".to_string(), format!("{{\"text\":\"{secret}\"}}"))]);
    app.set_agent_data(data.clone()).unwrap();
    assert_eq!(app.agent_data().unwrap(), data);
    let file = std::fs::read_dir(root.join("device-a"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().ends_with(".agent.sbvault"))
        .unwrap();
    let bytes = std::fs::read(&file).unwrap();
    assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()), "no plain text in the file");
    assert!(app.set_agent_data(BTreeMap::from([("kind".to_string(), "x".to_string())])).is_err());

    app.rekey(&[], "another long password", None).unwrap();
    assert_eq!(app.agent_data().unwrap(), data, "opens after a rekey");
    app.lock();
    assert!(app.agent_data().is_err(), "nothing while locked");
    app.unlock(&root.join("vault.sbvault"), "another long password", None).unwrap();
    assert_eq!(app.agent_data().unwrap(), data);
    app.set_agent_data(BTreeMap::new()).unwrap();
    assert!(!file.exists() && app.agent_data().unwrap().is_empty());
}

/// Review 04: a new key seen only on a copy (a conflicted copy, a cloud copy) does not stop this
/// device writing the main file while the main file adds nothing it does not have.
#[test]
fn rekey_on_a_copy_does_not_block_the_main_file() {
    mock_keyring();
    let root = tmp("rekey-copy");
    let path = root.join("vault.sbvault");
    let mut a = app_with_vault(&root);
    a.save_host(host("shared")).unwrap();
    let mut b = App::new(&root.join("device-b"), "desktop").unwrap();
    b.unlock(&path, PW, None).unwrap();
    let before = std::fs::read(&path).unwrap();
    b.rekey(&[], "new password 1", None).unwrap();
    // B\x27s write ended up as a conflicted copy; the main file is still the old one.
    std::fs::rename(&path, root.join("vault (conflicted copy).sbvault")).unwrap();
    std::fs::write(&path, &before).unwrap();

    let s = a.sync().unwrap();
    assert!(s.rekeyed, "a learns of the new key");
    for name in ["after-1", "after-2"] {
        a.save_host(host(name)).unwrap();
        let s = a.sync().unwrap();
        assert!(s.main_error.is_none(), "{:?}", s.main_error);
    }
    let main = sbvault::Vault::open_file(
        &path,
        sbvault::Unlock::Password { password: PW, keyfile: None },
        sbvault::Device::new("x"),
    )
    .unwrap();
    assert!(names_in(&main).contains(&"after-2".to_string()));
    std::fs::remove_dir_all(root).unwrap();
}
