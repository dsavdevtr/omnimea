use super::*;
use serde_json::json;

const PW: &str = "correct horse battery";

fn kdf() -> Kdf {
    Kdf { m_kib: 8, t: 1, p: 1, ..Kdf::default() } // tests only: check_create is relaxed under cfg(test)
}

fn dev(n: u8) -> Device {
    Device::with_id(&format!("{n:016x}"), &format!("dev{n}")).unwrap()
}

fn pw() -> Unlock<'static> {
    Unlock::Password { password: PW, keyfile: None }
}

fn new_vault() -> (Vault, Zeroizing<String>) {
    Vault::create(PW, None, &kdf(), dev(1)).unwrap()
}

fn host(v: &mut Vault, name: &str) -> String {
    v.add("host", vec![("name".into(), json!(name)), ("port".into(), json!(22))]).unwrap()
}

/// Re-pack a vault file after editing its entries (to simulate tampering or truncation).
fn rezip(bytes: &[u8], edit: impl FnOnce(&mut BTreeMap<String, Vec<u8>>)) -> Vec<u8> {
    let mut files = read_zip(bytes, &mut Vec::new()).unwrap();
    edit(&mut files);
    let list: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    write_zip(&list).unwrap()
}

fn ops_names(bytes: &[u8]) -> Vec<String> {
    inspect(bytes).unwrap().1.into_iter().filter(|n| n.starts_with("ops/")).collect()
}

#[test]
fn create_save_open_roundtrip() {
    let (mut v, phrase) = new_vault();
    assert_eq!(phrase.split(' ').count(), 24);
    let id = host(&mut v, "web");
    let bytes = v.to_bytes().unwrap();
    let back = Vault::open(&bytes, pw(), dev(1)).unwrap();
    assert!(back.warnings().is_empty(), "{:?}", back.warnings());
    assert_eq!(back.records(), v.records());
    assert_eq!(back.records()[&id]["name"], json!("web"));
    assert_eq!(back.header().vault_id, v.header().vault_id);
    // Nothing secret in the open part of the file.
    let (header, _) = inspect(&bytes).unwrap();
    assert!(!serde_json::to_string(&header).unwrap().contains("web"));
}

#[test]
fn unlock_paths() {
    let (mut v, phrase) = Vault::create(PW, Some(b"key file bytes"), &kdf(), dev(1)).unwrap();
    host(&mut v, "a");
    let bytes = v.to_bytes().unwrap();
    let open = |u| Vault::open(&bytes, u, dev(1)).map(|_| ());
    assert!(matches!(open(pw()), Err(Error::KeyfileRequired)));
    let kf = |k: &'static [u8], p: &'static str| Unlock::Password { password: p, keyfile: Some(k) };
    assert!(matches!(open(kf(b"other file", PW)), Err(Error::WrongSecret)));
    assert!(matches!(open(kf(b"key file bytes", "wrong")), Err(Error::WrongSecret)));
    assert!(open(kf(b"key file bytes", PW)).is_ok());
    assert!(open(Unlock::Recovery(&phrase)).is_ok());
    assert!(matches!(open(Unlock::Recovery("abandon abandon")), Err(Error::Invalid(_))));
}

#[test]
fn password_change_and_recovery() {
    let (mut v, phrase) = new_vault();
    let id = host(&mut v, "a");
    let bytes = v.to_bytes().unwrap();
    let mut r = Vault::open(&bytes, Unlock::Recovery(&phrase), dev(1)).unwrap();
    r.set_password("new password", None, &kdf()).unwrap();
    let bytes = r.to_bytes().unwrap();
    assert!(matches!(Vault::open(&bytes, pw(), dev(1)), Err(Error::WrongSecret)));
    let n = Vault::open(&bytes, Unlock::Password { password: "new password", keyfile: None }, dev(1)).unwrap();
    assert_eq!(n.records()[&id]["name"], json!("a"));
    assert!(Vault::open(&bytes, Unlock::Recovery(&phrase), dev(1)).is_ok());
}

#[test]
fn hostile_or_newer_header_is_rejected() {
    let (mut v, _) = new_vault();
    let bytes = v.to_bytes().unwrap();
    let edit_header = |f: &dyn Fn(&mut serde_json::Value)| {
        rezip(&bytes, |files| {
            let mut h: serde_json::Value = serde_json::from_slice(&files["header.json"]).unwrap();
            f(&mut h);
            files.insert("header.json".into(), serde_json::to_vec(&h).unwrap());
        })
    };
    let huge = edit_header(&|h| h["slots"][0]["kdf"]["m_kib"] = json!(u32::MAX));
    // The excessive slot is skipped without running Argon2; no other password slot opens.
    assert!(matches!(Vault::open(&huge, pw(), dev(1)), Err(Error::WrongSecret)));
    let over = edit_header(&|h| h["slots"][0]["kdf"]["m_kib"] = json!((256 << 10) + 1));
    assert!(matches!(Vault::open(&over, pw(), dev(1)), Err(Error::WrongSecret)), "past the 256 MiB ceiling");
    let newer = edit_header(&|h| h["version"] = json!(2));
    assert!(matches!(Vault::open(&newer, pw(), dev(1)), Err(Error::Format(m)) if m.contains("version 2")));
    // Dropping the recovery slot is noticed after unlock.
    let no_recovery = edit_header(&|h| h["slots"].as_array_mut().unwrap().truncate(1));
    let opened = Vault::open(&no_recovery, pw(), dev(1)).unwrap();
    assert!(opened.warnings().iter().any(|w| w.contains("header.json was changed")));
    assert!(matches!(Vault::open(b"not a zip", pw(), dev(1)), Err(Error::Format(_))));
}

#[test]
fn damaged_missing_and_renamed_segments() {
    let (mut v, _) = new_vault();
    let a = host(&mut v, "a");
    v.to_bytes().unwrap();
    let b = host(&mut v, "b");
    let bytes = v.to_bytes().unwrap();
    let names = ops_names(&bytes);
    assert_eq!(names.len(), 2);
    let (first, second) = (names[0].clone(), names[1].clone());

    // A flipped byte loses only that segment; the bytes are kept when the file is written again.
    let damaged = rezip(&bytes, |f| *f.get_mut(&second).unwrap().last_mut().unwrap() ^= 1);
    let mut d = Vault::open(&damaged, pw(), dev(1)).unwrap();
    assert!(d.warnings().iter().any(|w| w.contains(&second) && w.contains("damaged")));
    assert!(d.records().contains_key(&a) && !d.records().contains_key(&b));
    let again = d.to_bytes().unwrap();
    let kept = read_zip(&again, &mut Vec::new()).unwrap();
    assert_eq!(kept[&second], read_zip(&damaged, &mut Vec::new()).unwrap()[&second]);

    // A missing segment is reported by the manifest.
    let truncated = rezip(&bytes, |f| drop(f.remove(&second)));
    let t = Vault::open(&truncated, pw(), dev(1)).unwrap();
    assert!(t.warnings().iter().any(|w| w.contains(&second) && w.contains("missing")));

    // Renaming a segment breaks its AEAD (the name is in the AAD).
    let renamed = rezip(&bytes, |f| {
        let data = f.remove(&first).unwrap();
        f.insert(first.replace("-1.bin", "-7.bin"), data);
    });
    let r = Vault::open(&renamed, pw(), dev(1)).unwrap();
    assert!(!r.records().contains_key(&a));
    assert!(r.warnings().iter().any(|w| w.contains("-7.bin") && w.contains("damaged")));
}

#[test]
fn rollback_is_detected() {
    let (mut v, _) = new_vault();
    host(&mut v, "a");
    let old = v.to_bytes().unwrap();
    host(&mut v, "b");
    let new = v.to_bytes().unwrap();
    let known = Vault::open(&new, pw(), dev(1)).unwrap().counters().clone();
    let mut o = Vault::open(&old, pw(), dev(1)).unwrap();
    assert_eq!(o.check_rollback(&known), vec![dev(1).id()]);
    // Next segment number does not collide with the one in the newer copy.
    host(&mut o, "c");
    let after = o.to_bytes().unwrap();
    assert!(ops_names(&after).contains(&format!("ops/{}-3.bin", dev(1).id())));
    let mut n = Vault::open(&new, pw(), dev(1)).unwrap();
    assert!(n.check_rollback(&known).is_empty());
}

#[test]
fn conflicted_copies_merge_in_any_order() {
    let (mut v, _) = new_vault();
    let shared = host(&mut v, "shared");
    let base = v.to_bytes().unwrap();

    let mut a = Vault::open(&base, pw(), dev(1)).unwrap();
    let mut b = Vault::open(&base, pw(), dev(2)).unwrap();
    let only_a = host(&mut a, "from a");
    let only_b = host(&mut b, "from b");
    a.set(&shared, "name", json!("renamed on a")).unwrap();
    b.set(&shared, "name", json!("renamed on b")).unwrap();
    let (copy_a, copy_b) = (a.to_bytes().unwrap(), b.to_bytes().unwrap());

    let mut ab = Vault::open(&copy_a, pw(), dev(1)).unwrap();
    ab.merge_bytes(&copy_b).unwrap();
    let mut ba = Vault::open(&copy_b, pw(), dev(2)).unwrap();
    ba.merge_bytes(&copy_a).unwrap();
    assert_eq!(ab.records(), ba.records());
    let recs = ab.records();
    assert!(recs.contains_key(&only_a) && recs.contains_key(&only_b));
    // The losing concurrent edit stays in the field history.
    let hist: Vec<_> = ab.history(&shared, "name").iter().map(|x| x.1.clone()).collect();
    assert!(hist.contains(&json!("renamed on a")) && hist.contains(&json!("renamed on b")));

    // The merged file carries everything; merging twice changes nothing.
    let merged = ab.to_bytes().unwrap();
    ab.merge_bytes(&copy_b).unwrap();
    assert_eq!(ab.records(), recs);
    let back = Vault::open(&merged, pw(), dev(3)).unwrap();
    assert_eq!(back.records(), recs);
    assert!(back.warnings().is_empty(), "{:?}", back.warnings());
    assert_eq!(back.devices().len(), 2);

    // Another vault or a foreign key cannot be merged.
    let (mut other, _) = new_vault();
    let other_bytes = other.to_bytes().unwrap();
    assert!(matches!(ab.merge_bytes(&other_bytes), Err(Error::Invalid(_))));
}

#[test]
fn save_merges_changes_made_on_disk_meanwhile() {
    let dir = std::env::temp_dir().join(format!("sbvault-test-{}", hex(&crypto::random::<6>())));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("v.sbvault");
    let (mut v, _) = new_vault();
    v.save(&path).unwrap();
    let mut a = Vault::open_file(&path, pw(), dev(1)).unwrap();
    let mut b = Vault::open_file(&path, pw(), dev(2)).unwrap();
    let ida = host(&mut a, "a");
    let idb = host(&mut b, "b");
    b.save(&path).unwrap();
    a.save(&path).unwrap(); // must not drop b's host
    let r = Vault::open_file(&path, pw(), dev(3)).unwrap().records();
    assert!(r.contains_key(&ida) && r.contains_key(&idb));
    // No temp files left behind.
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn compaction_waits_for_every_device() {
    let (mut v, _) = new_vault();
    let id = host(&mut v, "h");
    let base = v.to_bytes().unwrap();
    // Device 2 registers by writing once, then goes away.
    let mut b = Vault::open(&base, pw(), dev(2)).unwrap();
    b.set(&id, "note", json!("from b")).unwrap();
    let mut a = Vault::open(&b.to_bytes().unwrap(), pw(), dev(1)).unwrap();
    let mut bytes = Vec::new();
    for i in 0..40 {
        a.set(&id, "port", json!(i)).unwrap();
        bytes = a.to_bytes().unwrap();
    }
    // Device 2 has not seen a's later segments, so they stay.
    assert!(ops_names(&bytes).len() > COMPACT_AFTER);

    let mut b = Vault::open(&bytes, pw(), dev(2)).unwrap();
    b.set(&id, "note", json!("b again")).unwrap();
    let mut a = Vault::open(&b.to_bytes().unwrap(), pw(), dev(1)).unwrap();
    a.set(&id, "port", json!(99)).unwrap();
    let compacted = a.to_bytes().unwrap();
    assert!(ops_names(&compacted).len() <= 2, "{:?}", ops_names(&compacted));
    let r = Vault::open(&compacted, pw(), dev(3)).unwrap();
    assert!(r.warnings().is_empty(), "{:?}", r.warnings());
    assert_eq!(r.records()[&id]["port"], json!(99));
    assert_eq!(r.records()[&id]["note"], json!("b again"));
    assert_eq!(r.history(&id, "port").len(), KEEP_FOR_TEST);
}

const KEEP_FOR_TEST: usize = state::KEEP;

#[test]
fn records_api() {
    let (mut v, _) = new_vault();
    let id = host(&mut v, "x");
    assert!(v.set(&id, "deleted", json!(true)).is_err());
    assert!(v.set("nope", "name", json!(1)).is_err());
    assert!(v.add("host", vec![(String::new(), json!(1))]).is_err());
    v.delete(&id).unwrap();
    assert!(v.records().is_empty());
    assert!(v.set(&id, "name", json!("y")).is_err());
    let bytes = v.to_bytes().unwrap();
    assert!(Vault::open(&bytes, pw(), dev(1)).unwrap().records().is_empty());
}

// Regression tests for the independent review (2026-11-29).

#[test]
fn old_manifest_cannot_hide_a_dropped_segment() {
    let (mut v, _) = new_vault();
    host(&mut v, "a");
    let old = v.to_bytes().unwrap();
    let dropped = host(&mut v, "b");
    v.to_bytes().unwrap();
    host(&mut v, "c");
    let new = v.to_bytes().unwrap();
    let names = ops_names(&new);
    let old_files = read_zip(&old, &mut Vec::new()).unwrap();
    // Drop segment 2 and put the old manifest and device list back; keep the newest segment.
    let forged = rezip(&new, |f| {
        f.remove(&names[1]);
        f.insert("manifest.mac".into(), old_files["manifest.mac"].clone());
        f.insert("devices.bin".into(), old_files["devices.bin"].clone());
    });
    let o = Vault::open(&forged, pw(), dev(1)).unwrap();
    assert!(!o.records().contains_key(&dropped));
    assert!(
        o.warnings().iter().any(|w| w.contains(&names[2]) && w.contains("not in the manifest")),
        "{:?}",
        o.warnings()
    );
}

#[test]
fn non_ascii_header_stamp_is_an_error_not_a_panic() {
    let (mut v, _) = new_vault();
    let bytes = v.to_bytes().unwrap();
    let bad = rezip(&bytes, |f| {
        let mut h: serde_json::Value = serde_json::from_slice(&f["header.json"]).unwrap();
        h["rev"] = json!("0000000000é-00000000-0000000000000001"); // 38 bytes, 'é' across byte 12
        f.insert("header.json".into(), serde_json::to_vec(&h).unwrap());
    });
    assert!(matches!(inspect(&bad), Err(Error::Format(_))));
    assert!(matches!(Vault::open(&bad, pw(), dev(1)), Err(Error::Format(_))));
}

#[test]
fn junk_entries_are_dropped_not_kept_forever() {
    let (mut v, _) = new_vault();
    host(&mut v, "a");
    let bytes = v.to_bytes().unwrap();
    let padded = rezip(&bytes, |f| {
        for i in 1..=50 {
            f.insert(format!("ops/{:016x}-{i}.bin", 0xbad), vec![0; 64]);
        }
    });
    let mut o = Vault::open(&padded, pw(), dev(1)).unwrap();
    assert_eq!(o.warnings().iter().filter(|w| w.contains("dropped")).count(), 50);
    let again = o.to_bytes().unwrap();
    assert_eq!(ops_names(&again).len(), 1);
}

#[test]
fn values_a_reader_would_reject_are_refused() {
    let (mut v, _) = new_vault();
    let id = host(&mut v, "a");
    let mut deep = json!(1);
    for _ in 0..33 {
        deep = json!([deep]);
    }
    assert!(matches!(v.set(&id, "x", deep.clone()), Err(Error::Invalid(_))));
    assert!(v.add("host", vec![("x".into(), deep)]).is_err());
}

#[test]
fn rollback_check_does_not_claim_other_devices_history() {
    let (mut v, _) = new_vault();
    host(&mut v, "a");
    let bytes = v.to_bytes().unwrap();
    let mut o = Vault::open(&bytes, pw(), dev(2)).unwrap();
    let known = BTreeMap::from([(dev(1).id(), 9), (dev(2).id(), 4)]);
    assert_eq!(o.check_rollback(&known).len(), 2);
    assert_eq!(o.counters()[&dev(1).id()], 1);
    assert_eq!(o.counters()[&dev(2).id()], 4);
}

#[test]
fn failed_merge_leaves_the_vault_unchanged() {
    let (mut v, _) = new_vault();
    host(&mut v, "a");
    let bytes = v.to_bytes().unwrap();
    // Same vault_id (it is public), but entries sealed with another key.
    let (mut other, _) = new_vault();
    other.header.vault_id = v.header().vault_id.clone();
    host(&mut other, "intruder");
    let foreign = other.to_bytes().unwrap();
    let mut o = Vault::open(&bytes, pw(), dev(1)).unwrap();
    let (sealed, records) = (o.sealed.clone(), o.records());
    // No known key opens it, so it may be a rekey elsewhere: kept aside to try the password on.
    assert!(matches!(o.merge_bytes(&foreign), Err(Error::Rekeyed)));
    assert!(o.rekeyed_copies() == [foreign]);
    assert_eq!(o.sealed, sealed);
    assert!(o.unreadable.is_empty());
    assert_eq!(o.records(), records);
}

#[test]
fn a_broken_slot_is_skipped() {
    let (mut v, _) = new_vault();
    let bytes = v.to_bytes().unwrap();
    let edited = rezip(&bytes, |f| {
        let mut h: serde_json::Value = serde_json::from_slice(&f["header.json"]).unwrap();
        let mut broken = h["slots"][0].clone();
        broken["kdf"]["t"] = json!(0);
        broken["salt"] = json!("zz");
        h["slots"].as_array_mut().unwrap().insert(0, broken);
        f.insert("header.json".into(), serde_json::to_vec(&h).unwrap());
    });
    assert!(Vault::open(&edited, pw(), dev(1)).is_ok());
}

#[test]
fn quick_unlock_with_the_data_key() {
    let (mut v, _) = new_vault();
    host(&mut v, "a");
    let bytes = v.to_bytes().unwrap();
    let key = v.data_key();
    let o = Vault::open(&bytes, Unlock::DataKey(&key), dev(1)).unwrap();
    assert_eq!(o.records(), v.records());
    let (other, _) = new_vault();
    assert!(matches!(Vault::open(&bytes, Unlock::DataKey(&other.data_key()), dev(1)), Err(Error::WrongSecret)));
    let no_manifest = rezip(&bytes, |f| drop(f.remove("manifest.mac")));
    assert!(matches!(Vault::open(&no_manifest, Unlock::DataKey(&key), dev(1)), Err(Error::WrongSecret)));
}

#[test]
fn linked_vault_opens_only_with_its_parent() {
    let (mut parent, _) = new_vault();
    let mut local = Vault::create_linked(&parent, dev(1));
    let id = local.add("key", vec![("private".into(), json!("device-only secret"))]).unwrap();
    let bytes = local.to_bytes().unwrap();
    // Parent reopened from its file still opens the local vault.
    let parent = Vault::open(&parent.to_bytes().unwrap(), pw(), dev(1)).unwrap();
    let back = Vault::open(&bytes, Unlock::Linked(&parent), dev(1)).unwrap();
    assert_eq!(back.records()[&id]["private"], json!("device-only secret"));
    assert!(back.warnings().is_empty(), "{:?}", back.warnings());
    // No password slot, another vault cannot open it, and the header names only the parent.
    assert!(matches!(Vault::open(&bytes, pw(), dev(1)), Err(Error::WrongSecret)));
    let (stranger, _) = new_vault();
    assert!(matches!(Vault::open(&bytes, Unlock::Linked(&stranger), dev(1)), Err(Error::WrongSecret)));
    let (header, _) = inspect(&bytes).unwrap();
    assert_eq!(header.slots[0].parent.as_deref(), Some(parent.header().vault_id.as_str()));
    assert!(header.slots[0].kdf.is_none());
}

// Regressions from the review of the device-state commit.

#[test]
fn tampered_header_is_neither_opened_by_data_key_nor_signed_by_a_save() {
    let (mut v, _) = new_vault();
    host(&mut v, "a");
    let bytes = v.to_bytes().unwrap();
    let key = v.data_key();
    let stripped = rezip(&bytes, |f| {
        let mut h: serde_json::Value = serde_json::from_slice(&f["header.json"]).unwrap();
        h["slots"] = json!([h["slots"][0].clone()]); // recovery slot removed in transit
        f.insert("header.json".into(), serde_json::to_vec(&h).unwrap());
    });
    assert!(matches!(Vault::open(&stripped, Unlock::DataKey(&key), dev(1)), Err(Error::WrongSecret)));
    // The password still opens it, with a warning, but a save will not bless the header...
    let mut o = Vault::open(&stripped, pw(), dev(1)).unwrap();
    assert!(o.warnings().iter().any(|w| w.contains("header.json was changed")));
    host(&mut o, "b");
    assert!(matches!(o.to_bytes(), Err(Error::Invalid(m)) if m.contains("header.json was changed")));
    // ...nor a new password, which would sign it without its recovery slot (audit 2026-12-04)...
    assert!(matches!(o.set_password(PW, None, &kdf()), Err(Error::Invalid(m)) if m.contains("recovery")));
    // ...only a new key and recovery phrase, written whole.
    let phrase = o.rekey(PW, None, &kdf(), &[]).unwrap();
    assert!(o.to_bytes().is_ok());
    assert!(Vault::open(&o.to_bytes().unwrap(), Unlock::Recovery(&phrase), dev(1)).is_ok());
}

#[test]
fn vault_id_must_be_a_uuid() {
    let (mut v, _) = new_vault();
    let bytes = v.to_bytes().unwrap();
    for id in ["../../../tmp/escaped", "/abs", "1B4E28BA-2FA1-41D2-883F-0016D3CCA427", ""] {
        let bad = rezip(&bytes, |f| {
            let mut h: serde_json::Value = serde_json::from_slice(&f["header.json"]).unwrap();
            h["vault_id"] = json!(id);
            f.insert("header.json".into(), serde_json::to_vec(&h).unwrap());
        });
        assert!(matches!(inspect(&bad), Err(Error::Format(_))), "{id}");
    }
}

#[test]
fn needs_write_only_for_real_changes() {
    let (mut v, _) = new_vault();
    assert!(v.needs_write(None));
    host(&mut v, "a");
    let file = v.to_bytes().unwrap();
    assert!(!v.needs_write(Some(&file)));
    // Reading it on another device and merging changes nothing to write.
    let mut other = Vault::open(&file, pw(), dev(2)).unwrap();
    assert!(!other.needs_write(Some(&file)));
    other.merge_bytes(&file).unwrap();
    assert!(!other.needs_write(Some(&file)));
    // An edit, or a header change, does.
    host(&mut other, "b");
    assert!(other.needs_write(Some(&file)));
    let mut third = Vault::open(&file, pw(), dev(3)).unwrap();
    third.set_password("another password", None, &kdf()).unwrap();
    assert!(third.needs_write(Some(&file)));
    assert!(third.needs_write(Some(b"not a zip")));
}

#[test]
fn password_is_compared_in_nfc() {
    let composed = "пароль й ё 12345";
    let decomposed = "пароль и\u{306} е\u{308} 12345";
    assert_ne!(composed, decomposed);
    let (mut v, _) = Vault::create(decomposed, None, &kdf(), dev(1)).unwrap();
    let bytes = v.to_bytes().unwrap();
    let open = |p: &str| Vault::open(&bytes, Unlock::Password { password: p, keyfile: None }, dev(1)).map(|_| ());
    open(composed).unwrap();
    open(decomposed).unwrap();
    assert!(matches!(open("пароль и е 12345"), Err(Error::WrongSecret)));

    // A slot made before normalization (raw bytes of a decomposed password) still opens.
    let id = v.header.vault_id.clone();
    v.header.slots[0] = make_slot("password", decomposed.as_bytes(), None, &kdf(), &id, &v.dek).unwrap();
    v.header.rev = v.tick();
    let legacy = v.to_bytes().unwrap();
    Vault::open(&legacy, Unlock::Password { password: decomposed, keyfile: None }, dev(1)).unwrap();
    // ...also when typed composed elsewhere (made on macOS, opened on Windows).
    Vault::open(&legacy, Unlock::Password { password: composed, keyfile: None }, dev(1)).unwrap();
}

#[test]
fn saves_of_one_file_wait_for_each_other() {
    let dir = std::env::temp_dir().join(format!("sbvault-lock-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("v.sbvault");
    let (mut a, _) = new_vault();
    a.save(&path).unwrap();
    let mut b = Vault::open_file(&path, pw(), dev(2)).unwrap();
    host(&mut a, "from a");
    host(&mut b, "from b");
    a.save(&path).unwrap();

    // Another program holds the lock: b's save waits for it, then merges a's write.
    let held = lock_file(&path).unwrap().expect("lock file");
    let t = std::time::Instant::now();
    let waiter = std::thread::spawn(move || {
        b.save(&path).unwrap();
        t.elapsed()
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    drop(held);
    assert!(waiter.join().unwrap() >= std::time::Duration::from_millis(300));
    let back = Vault::open_file(&dir.join("v.sbvault"), pw(), dev(3)).unwrap();
    let names: BTreeSet<_> = back.records().values().filter_map(|r| r["name"].as_str().map(String::from)).collect();
    assert_eq!(names, BTreeSet::from(["from a".to_string(), "from b".to_string()]));
    let _ = fs::remove_dir_all(&dir);
}

fn names_of(v: &Vault, id: &str) -> String {
    v.records()[id].get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string()
}

fn names(v: &Vault) -> BTreeSet<String> {
    v.records().values().filter_map(|r| r.get("name")?.as_str().map(String::from)).collect()
}

#[test]
fn rekey_revokes_the_old_key() {
    let (mut a, _) = new_vault();
    host(&mut a, "shared");
    let bytes0 = a.to_bytes().unwrap();
    // A thief's device (3) wrote once before; another device (2) has a change not yet synced.
    let mut thief = Vault::open(&bytes0, pw(), dev(3)).unwrap();
    a.merge_bytes(&thief.to_bytes().unwrap()).unwrap();
    let mut b = Vault::open(&bytes0, pw(), dev(2)).unwrap();
    host(&mut b, "b unsynced");
    let b_own = b.to_bytes().unwrap();
    let old_key = a.data_key();

    assert!(a.rekey("new password", None, &kdf(), &[dev(1).id()]).is_err()); // not itself
    let phrase = a.rekey("new password", None, &kdf(), &[dev(3).id()]).unwrap();
    let bytes1 = a.to_bytes().unwrap();
    assert_eq!(ops_names(&bytes1), Vec::<String>::new());
    let open = |u| Vault::open(&bytes1, u, dev(1));
    assert!(matches!(open(pw()), Err(Error::WrongSecret)));
    assert!(matches!(open(Unlock::DataKey(&old_key)), Err(Error::WrongSecret)));
    open(Unlock::Recovery(&phrase)).unwrap();
    let mut fresh = open(Unlock::Password { password: "new password", keyfile: None }).unwrap();
    assert!(fresh.warnings().is_empty(), "{:?}", fresh.warnings());
    assert_eq!(names(&fresh), BTreeSet::from(["shared".to_string()]));
    assert!(!fresh.devices().contains_key(&dev(3).id()));
    assert!(fresh.records().values().any(|r| r["kind"] == json!("retired_key")));

    // The thief writes with the old key, adding or deleting: not taken in, also by the session
    // that changed the key; an old copy that adds nothing counts as merged.
    host(&mut thief, "evil");
    let stolen = thief.to_bytes().unwrap();
    assert!(matches!(fresh.merge_bytes(&stolen), Err(Error::OldKey)));
    fresh.merge_bytes(&bytes0).unwrap();
    assert!(!names(&fresh).contains("evil"));
    let mut wiper = Vault::open(&bytes0, pw(), dev(3)).unwrap();
    let shared = wiper.records().into_keys().find(|id| names_of(&wiper, id) == "shared").unwrap();
    wiper.delete(&shared).unwrap();
    assert!(matches!(a.merge_bytes(&wiper.to_bytes().unwrap()), Err(Error::OldKey)));
    assert!(matches!(a.merge_bytes(&b_own), Err(Error::OldKey))); // b's comes from its replica below
    assert_eq!(names(&a), BTreeSet::from(["shared".to_string()]));
    // Retired keys stay, or other devices could not follow.
    let retired = a.records().into_iter().find(|(_, r)| r["kind"] == json!("retired_key")).unwrap().0;
    assert!(a.delete(&retired).is_err());
    assert!(a.set(&retired, "key", json!("00")).is_err());

    // Device 2 meets a forged copy (same vault ID, any key) and the new file: both kept to try
    // the password on, no copy under the old key is taken any more (only this device's own files).
    let (mut forger, _) = new_vault();
    forger.header.vault_id = b.header().vault_id.clone();
    let forged = forger.to_bytes().unwrap();
    assert!(matches!(b.merge_bytes(&forged), Err(Error::Rekeyed)));
    assert!(matches!(b.merge_bytes(&bytes1), Err(Error::Rekeyed)));
    assert!(b.rekeyed_copies() == [forged, bytes1.clone()]);
    assert!(matches!(b.merge_bytes(&stolen), Err(Error::Rekeyed)));
    assert!(!names(&b).contains("evil"));
    // Review 04: a copy under a known key that adds nothing (the main file as this device wrote
    // it) counts as merged, so the main file is written on.
    let b_now = b.to_bytes().unwrap();
    b.merge_bytes(&b_now).unwrap();
    b.merge_bytes(&bytes0).unwrap();
    let copy = &b.rekeyed_copies()[1];
    assert!(matches!(Vault::open(copy, pw(), dev(2)), Err(Error::WrongSecret)));
    let mut b2 = Vault::open(copy, Unlock::Password { password: "new password", keyfile: None }, dev(2)).unwrap();
    assert!(matches!(b2.merge_bytes(&b_own), Err(Error::OldKey))); // as a shared copy: refused
    b2.merge_own(&b_own).unwrap();
    assert_eq!(names(&b2), BTreeSet::from(["shared".to_string(), "b unsynced".to_string()]));
    assert!(!b2.devices().contains_key(&dev(3).id()));
    let back =
        Vault::open(&b2.to_bytes().unwrap(), Unlock::Password { password: "new password", keyfile: None }, dev(1));
    assert!(names(&back.unwrap()).contains("b unsynced"));
}

#[test]
fn linked_vault_follows_its_parent_to_a_new_key() {
    let (mut parent, _) = new_vault();
    let mut local = Vault::create_linked(&parent, dev(1));
    local.add("key", vec![("name".into(), json!("only here"))]).unwrap();
    let local_bytes = local.to_bytes().unwrap();
    let old = parent.data_key();
    parent.rekey("new password", None, &kdf(), &[]).unwrap();
    let parent_bytes = parent.to_bytes().unwrap();

    // Another run: the parent opens with the new password, the local vault through a retired key.
    let reopened =
        Vault::open(&parent_bytes, Unlock::Password { password: "new password", keyfile: None }, dev(1)).unwrap();
    let mut relinked = Vault::open(&local_bytes, Unlock::Linked(&reopened), dev(1)).unwrap();
    assert_eq!(names(&relinked), BTreeSet::from(["only here".to_string()]));
    assert!(relinked.needs_write(Some(&local_bytes)));
    let renewed = relinked.to_bytes().unwrap();
    let again = Vault::open(&renewed, Unlock::Linked(&reopened), dev(1)).unwrap();
    assert!(!again.needs_write(Some(&renewed)));
    assert!(Vault::open(&renewed, Unlock::DataKey(&old), dev(1)).is_err());
}

#[test]
fn two_devices_change_the_key_at_once() {
    let (mut a0, _) = new_vault();
    let bytes0 = a0.to_bytes().unwrap();
    let mut a = Vault::open(&bytes0, pw(), dev(1)).unwrap();
    let mut b = Vault::open(&bytes0, pw(), dev(2)).unwrap();
    let local_a = Vault::create_linked(&a, dev(1)).to_bytes().unwrap();
    a.rekey("password a", None, &kdf(), &[]).unwrap();
    host(&mut a, "a after its rekey");
    let a_own = a.to_bytes().unwrap();
    b.rekey("password b", None, &kdf(), &[]).unwrap();
    let from_b = b.to_bytes().unwrap();

    // A meets B's file, opens it with B's password and keeps its own key in it.
    assert!(matches!(a.merge_bytes(&from_b), Err(Error::Rekeyed)));
    let mut a2 = Vault::open(&from_b, Unlock::Password { password: "password b", keyfile: None }, dev(1)).unwrap();
    a2.keep_key_of(&a).unwrap();
    a2.keep_key_of(&a).unwrap(); // once
    assert_eq!(a2.records().values().filter(|r| r["kind"] == json!("retired_key")).count(), 2);
    a2.merge_own(&a_own).unwrap();
    assert!(names(&a2).contains("a after its rekey"));
    Vault::open(&local_a, Unlock::Linked(&a2), dev(1)).unwrap();
    // B takes A's result: its key did not change.
    b.merge_bytes(&a2.to_bytes().unwrap()).unwrap();
    assert!(names(&b).contains("a after its rekey"));
}

#[test]
fn one_open_spends_a_bounded_kdf_budget() {
    // One slot at the ceiling uses it all; at the default about 21 runs fit (8 slots, 3 forms each).
    let ceiling = Kdf { m_kib: 256 << 10, t: 16, ..Kdf::default() };
    assert!(ceiling.check_open().is_ok());
    let mut left = KDF_BUDGET;
    assert!(spend(&mut left, ceiling.cost()));
    assert!(!spend(&mut left, ceiling.cost()) && !spend(&mut left, Kdf::default().cost()));
    let mut left = KDF_BUDGET;
    let runs = std::iter::repeat_with(|| spend(&mut left, Kdf::default().cost())).take_while(|&b| b).count();
    assert_eq!(runs, 21);
    assert!(Kdf { t: 17, ..Kdf::default() }.check_open().is_err());
}
