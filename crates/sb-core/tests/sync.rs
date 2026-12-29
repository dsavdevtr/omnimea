//! "A week" of three devices sharing a vault through a cloud folder, simulated: each device has
//! its own mirror folder; a model of a cloud client uploads and downloads files between mirrors and
//! turns concurrent writes into conflicted copies, as Dropbox does; deletions sync too.
//! Checks: all devices end up with the same records, nothing written is lost, no extra copies stay.

use sb_core::sync;
use sbvault::{Device, Kdf, Unlock, Value, Vault};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const MAIN: &str = "vault.sbvault";

fn hash(b: &[u8]) -> [u8; 32] {
    sb_core::sftp::content_hash(b)
}

/// Tiny deterministic PRNG (xorshift), so a failure can be replayed.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[derive(Default)]
struct Cloud {
    files: BTreeMap<String, (Vec<u8>, u64)>,
    version: u64,
    conflicts: u64,
}

struct Dev {
    name: String,
    vault: Vault,
    dir: PathBuf,
    replica: PathBuf,
    /// What the cloud client last synced: name -> (cloud version, content hash).
    synced: BTreeMap<String, (u64, [u8; 32])>,
}

impl Dev {
    fn main(&self) -> PathBuf {
        self.dir.join(MAIN)
    }

    fn local_files(&self) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(&self.dir)
            .unwrap()
            .flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.')) // temp files of atomic writes
            .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap()))
            .collect()
    }

    /// One round of the cloud client on this device: upload local changes, then download.
    fn cloud_sync(&mut self, cloud: &mut Cloud) {
        let local = self.local_files();
        for (name, bytes) in &local {
            let h = hash(bytes);
            let base = self.synced.get(name).copied();
            if base.is_some_and(|(_, sh)| sh == h) {
                continue; // unchanged here
            }
            let cloud_ver = cloud.files.get(name).map(|(_, v)| *v);
            if cloud_ver.is_none() && base.is_none() || cloud_ver.is_some() && cloud_ver == base.map(|(v, _)| v) {
                cloud.version += 1;
                cloud.files.insert(name.clone(), (bytes.clone(), cloud.version));
                self.synced.insert(name.clone(), (cloud.version, h));
            } else {
                // Changed here and in the cloud: keep ours as a conflicted copy, take theirs.
                cloud.conflicts += 1;
                let copy = format!("vault (conflicted copy {} {}).sbvault", self.name, cloud.conflicts);
                cloud.version += 1;
                cloud.files.insert(copy.clone(), (bytes.clone(), cloud.version));
                fs::write(self.dir.join(&copy), bytes).unwrap();
                self.synced.insert(copy, (cloud.version, h));
                self.synced.remove(name); // the download below brings the cloud version
                if cloud_ver.is_none() {
                    fs::remove_file(self.dir.join(name)).unwrap();
                }
            }
        }
        for (name, (ver, _)) in self.synced.clone() {
            if !local.contains_key(&name) && cloud.files.get(&name).is_some_and(|(_, v)| *v == ver) {
                cloud.files.remove(&name); // deleted here
                self.synced.remove(&name);
            }
        }
        for (name, (bytes, ver)) in &cloud.files {
            if self.synced.get(name).map(|(v, _)| v) != Some(ver) {
                fs::write(self.dir.join(name), bytes).unwrap();
                self.synced.insert(name.clone(), (*ver, hash(bytes)));
            }
        }
        for name in self.synced.keys().cloned().collect::<Vec<_>>() {
            if !cloud.files.contains_key(&name) {
                let _ = fs::remove_file(self.dir.join(&name));
                self.synced.remove(&name);
            }
        }
    }

    fn app_sync(&mut self) {
        let main = self.main();
        sync::sync(&mut self.vault, &main, Some(&self.replica)).unwrap();
    }
}

#[test]
fn a_week_of_three_devices_through_a_cloud_folder() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sync-week");
    let _ = fs::remove_dir_all(&root);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);

    let names = ["a", "b", "c"];
    let me = |i: usize| Device::with_id(&format!("00000000000000a{}", i + 1), names[i]).unwrap();
    let dev = |i: usize, vault: Vault| {
        let dir = root.join(names[i]).join("Dropbox");
        fs::create_dir_all(&dir).unwrap();
        let replica = root.join(names[i]).join("replica.sbvault");
        Dev { name: names[i].to_string(), vault, dir, replica, synced: BTreeMap::new() }
    };
    // Device a starts the vault; the others join by opening the file it shared.
    let (first, _) = Vault::create("long enough", None, &Kdf::default(), me(0)).unwrap();
    let key = first.data_key();
    let mut cloud = Cloud::default();
    let mut devs = vec![dev(0, first)];
    devs[0].app_sync();
    devs[0].cloud_sync(&mut cloud);
    let shared = cloud.files[MAIN].0.clone();
    for i in 1..names.len() {
        devs.push(dev(i, Vault::open(&shared, Unlock::DataKey(&key), me(i)).unwrap()));
        devs[i].cloud_sync(&mut cloud);
    }

    // Oracle. Field f_<device> of a record is written only by that device, so its last write must win.
    let mut owned: BTreeMap<(String, String), Value> = BTreeMap::new();
    let mut created: BTreeSet<String> = BTreeSet::new();
    let mut deleted: BTreeSet<String> = BTreeSet::new();
    let mut notes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for step in 0..2000 {
        let d = rng.below(devs.len());
        match rng.below(100) {
            0..=44 => {
                let dev = &mut devs[d];
                let live: Vec<String> = dev.vault.records().keys().cloned().collect();
                let field = format!("f_{}", dev.name);
                match rng.below(20) {
                    0..=5 => {
                        let id = dev.vault.add("host", vec![(field.clone(), json!(step))]).unwrap();
                        owned.insert((id.clone(), field), json!(step));
                        created.insert(id);
                    }
                    6..=15 if !live.is_empty() => {
                        let id = &live[rng.below(live.len())];
                        dev.vault.set(id, &field, json!(step)).unwrap();
                        owned.insert((id.clone(), field), json!(step));
                    }
                    16..=18 if !live.is_empty() => {
                        let id = &live[rng.below(live.len())];
                        let note = format!("{} at {step}", dev.name);
                        dev.vault.set(id, "note", json!(note)).unwrap();
                        notes.entry(id.clone()).or_default().insert(note);
                    }
                    19 if !live.is_empty() => {
                        let id = &live[rng.below(live.len())];
                        dev.vault.delete(id).unwrap();
                        deleted.insert(id.clone());
                    }
                    _ => {}
                }
                if rng.below(2) == 0 {
                    dev.app_sync(); // the app saves soon after an edit
                }
            }
            45..=69 => devs[d].app_sync(),
            _ => devs[d].cloud_sync(&mut cloud),
        }
    }

    // Everyone comes online and stays until things settle.
    for _ in 0..6 {
        for dev in devs.iter_mut() {
            dev.cloud_sync(&mut cloud);
            dev.app_sync();
            dev.cloud_sync(&mut cloud);
        }
    }

    // Settled: another full round writes nothing and changes nothing in the cloud.
    let cloud_before = cloud.version;
    for dev in devs.iter_mut() {
        dev.cloud_sync(&mut cloud);
        let main = dev.main();
        let report = sync::sync(&mut dev.vault, &main, Some(&dev.replica)).unwrap();
        assert!(!report.wrote && report.removed.is_empty(), "{}: {report:?}", dev.name);
        dev.cloud_sync(&mut cloud);
    }
    assert_eq!(cloud.version, cloud_before, "devices kept rewriting the file");

    let records = devs[0].vault.records();
    for dev in &devs[1..] {
        assert!(dev.vault.records() == records, "device {} differs", dev.name);
    }
    // What is on disk alone (main file and each replica) holds everything: a restart loses nothing.
    for dev in &devs {
        for file in [dev.main(), dev.replica.clone()] {
            let reopened = Vault::open(&fs::read(&file).unwrap(), Unlock::DataKey(&key), Device::new("x")).unwrap();
            assert!(reopened.records() == records, "{}: {file:?} differs from memory", dev.name);
        }
    }
    assert!(cloud.conflicts > 0, "the simulation should have produced conflicted copies");
    assert_eq!(cloud.files.keys().collect::<Vec<_>>(), [MAIN], "extra copies left in the cloud");
    for id in &created {
        assert_eq!(records.contains_key(id), !deleted.contains(id), "record {id}");
    }
    for ((id, field), value) in &owned {
        if !deleted.contains(id) {
            assert_eq!(records[id].get(field), Some(value), "{id}.{field}: a write was lost");
        }
    }
    for (id, written) in &notes {
        if let Some(note) = records.get(id).and_then(|r| r.get("note")).and_then(Value::as_str) {
            assert!(written.contains(note), "{id}: unknown note {note}");
        }
    }
    // The file stays compact, and a reader that was never part of it opens it cleanly.
    let (_, names) = sbvault::inspect(&cloud.files[MAIN].0).unwrap();
    let segments = names.iter().filter(|n| n.starts_with("ops/")).count();
    assert!(segments <= 40, "{segments} segments");
    let fresh = Vault::open(&cloud.files[MAIN].0, Unlock::DataKey(&key), Device::new("fresh")).unwrap();
    assert!(fresh.warnings().is_empty(), "{:?}", fresh.warnings());
    assert!(fresh.records() == records);
    eprintln!(
        "{} records ({} deleted), {} conflicted copies merged, {segments} segments",
        records.len(),
        deleted.len(),
        cloud.conflicts
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn damaged_copies_and_other_vaults_are_left_alone() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sync-kept");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let main = dir.join("v.omnimea"); // copies below use both extensions, new and old
    let (mut v, _) =
        Vault::create("long enough", None, &Kdf::default(), Device::with_id("00000000000000b1", "a").unwrap()).unwrap();
    v.add("host", vec![]).unwrap();
    v.save(&main).unwrap();
    let key = v.data_key();

    // A conflicted copy with its own change, but one damaged byte in it.
    let b = Device::with_id("00000000000000b2", "b").unwrap();
    let mut other = Vault::open(&fs::read(&main).unwrap(), Unlock::DataKey(&key), b.clone()).unwrap();
    let id = other.add("host", vec![("name".into(), json!("from b"))]).unwrap();
    let mut copy = other.to_bytes().unwrap();
    let at = {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&copy)).unwrap();
        let entry = zip.by_name(&format!("ops/{}-1.bin", b.id())).unwrap(); // b's own change
        (entry.data_start().unwrap() + entry.size() / 2) as usize
    };
    copy[at] ^= 1; // one damaged byte inside a journal segment
    fs::write(dir.join("v (conflicted copy).omnimea"), &copy).unwrap();
    // Another vault in the same folder.
    let (mut foreign, _) = Vault::create("long enough", None, &Kdf::default(), Device::new("x")).unwrap();
    foreign.save(&dir.join("other.sbvault")).unwrap();
    let foreign_bytes = fs::read(dir.join("other.sbvault")).unwrap();

    let report = sync::sync(&mut v, &main, None).unwrap();
    assert!(dir.join("v (conflicted copy).omnimea").exists(), "a damaged copy must be kept");
    assert_eq!(report.kept.len(), 1, "{report:?}");
    assert!(report.removed.is_empty());
    assert_eq!(fs::read(dir.join("other.sbvault")).unwrap(), foreign_bytes);

    // Nothing new: a second pass writes nothing.
    assert!(!sync::sync(&mut v, &main, None).unwrap().wrote);
    let mut w = sync::Watcher::new(&dir);
    assert!(!w.changed());
    fs::write(dir.join("v (conflicted copy 2).omnimea"), other.to_bytes().unwrap()).unwrap();
    // A backup made by the user is merged but stays.
    fs::write(dir.join("v backup.sbvault"), fs::read(&main).unwrap()).unwrap();
    assert!(w.changed());
    let report = sync::sync(&mut v, &main, None).unwrap();
    assert!(report.wrote && report.removed.len() == 1, "{report:?}");
    assert!(dir.join("v backup.sbvault").exists());
    assert!(
        report.kept.iter().any(|(p, why)| p.ends_with("v backup.sbvault") && why.contains("not a conflicted copy"))
    );
    assert_eq!(v.records()[&id]["name"], json!("from b"));
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)] // a symlink to the main file; Windows needs privileges for those
#[test]
fn main_file_is_never_its_own_copy() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sync-self");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("real")).unwrap();
    let real = dir.join("real").join("v.sbvault");
    let (mut v, _) = Vault::create("long enough", None, &Kdf::default(), Device::new("a")).unwrap();
    v.add("host", vec![]).unwrap();
    v.save(&real).unwrap();
    // Through "./", through a symlink in the same folder and from another folder.
    std::os::unix::fs::symlink(&real, dir.join("real").join("current.sbvault")).unwrap();
    std::os::unix::fs::symlink(&real, dir.join("link.sbvault")).unwrap();
    for main in [
        dir.join("real").join(".").join("v.sbvault"),
        dir.join("real").join("current.sbvault"),
        dir.join("link.sbvault"),
    ] {
        let report = sync::sync(&mut v, &main, None).unwrap();
        assert!(report.removed.is_empty(), "{main:?}: {report:?}");
        assert!(real.exists(), "{main:?} removed the vault");
    }
    // A replica is written even when the folder is gone.
    let replica = dir.join("replica.sbvault");
    v.add("host", vec![]).unwrap();
    assert!(sync::sync(&mut v, &dir.join("unmounted").join("v.sbvault"), Some(&replica)).is_err());
    let from_replica =
        Vault::open(&fs::read(&replica).unwrap(), Unlock::DataKey(&v.data_key()), Device::new("a")).unwrap();
    assert_eq!(from_replica.records(), v.records());
    fs::remove_dir_all(dir).unwrap();
}

/// Anybody who can write to the folder can put a vault with our ID there (the ID is readable):
/// it neither stops the main file nor, once disowned, the change of the key.
#[test]
fn a_forged_new_key_is_disowned() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sync-forged");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let main = dir.join("v.omnimea");
    let kdf = Kdf { m_kib: 19456, t: 2, p: 1, ..Kdf::default() };
    let (mut a, _) = Vault::create("long enough", None, &kdf, Device::new("a")).unwrap();
    a.save(&main).unwrap();
    // The same vault_id under a key nobody here knows, as after a rekey elsewhere.
    let forge = |n: u8| {
        let pw = Unlock::Password { password: "long enough", keyfile: None };
        let mut f = Vault::open_file(&main, pw, Device::new("evil")).unwrap();
        f.rekey("another password", None, &kdf, &[]).unwrap();
        f.add("host", vec![("name".into(), json!(format!("evil {n}")))]).unwrap();
        f.to_bytes().unwrap()
    };
    let (beside, over) = (forge(1), forge(2));
    let copy = dir.join("anything.omnimea");
    fs::write(&copy, &beside).unwrap();
    a.add("host", vec![("name".into(), json!("mine"))]).unwrap();
    let report = sync::sync(&mut a, &main, None).unwrap();
    assert!(report.wrote && report.main_error.is_none(), "the main file is written on: {report:?}");
    assert_eq!(a.rekeyed_copies().len(), 1);

    let hashes = a.disown_rekeyed().to_vec();
    assert!(a.rekeyed_copies().is_empty() && hashes.len() == 1);
    let report = sync::sync(&mut a, &main, None).unwrap();
    assert!(a.rekeyed_copies().is_empty(), "not asked about again");
    assert!(report.kept.iter().any(|(p, why)| *p == copy && why.contains("not yours")), "{report:?}");

    // Over the main file: nothing is written until the user says it is not theirs, then it goes
    // aside and the vault is back in its place.
    fs::write(&main, &over).unwrap();
    let report = sync::sync(&mut a, &main, None).unwrap();
    assert!(!report.wrote && report.main_error.is_some());
    a.disown_rekeyed();
    let report = sync::sync(&mut a, &main, None).unwrap();
    assert!(report.wrote && report.main_error.is_none(), "{report:?}");
    assert_eq!(fs::read(dir.join("v (not mine 1).omnimea")).unwrap(), over);
    let names = |v: &Vault| v.records().values().filter_map(|r| r.get("name").cloned()).collect::<Vec<_>>();
    assert_eq!(names(&a), [json!("mine")]);

    // The answer is kept across a restart, and the key can be changed again.
    let pw = Unlock::Password { password: "long enough", keyfile: None };
    let mut again = Vault::open_file(&main, pw, Device::new("a")).unwrap();
    again.set_not_mine(a.disown_rekeyed().to_vec());
    assert!(matches!(again.merge_bytes(&over), Err(sbvault::Error::NotMine)));
    a.rekey("new long enough", None, &kdf, &[]).unwrap();
    assert!(sync::sync(&mut a, &main, None).unwrap().wrote);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_main_file_under_the_old_key_is_kept_aside_and_written_anew() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sync-old-key");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let main = dir.join("v.sbvault");
    let kdf = Kdf { m_kib: 19456, t: 2, p: 1, ..Kdf::default() };
    let (mut a, _) = Vault::create("long enough", None, &kdf, Device::new("a")).unwrap();
    a.save(&main).unwrap();
    let mut b =
        Vault::open_file(&main, Unlock::Password { password: "long enough", keyfile: None }, Device::new("b")).unwrap();
    a.rekey("new long enough", None, &kdf, &[]).unwrap();
    // A device that missed the new key writes its change over the main file first.
    b.add("host", vec![("name".into(), json!("from b"))]).unwrap();
    b.save(&main).unwrap();
    let old = fs::read(&main).unwrap();

    let report = sync::sync(&mut a, &main, None).unwrap();
    let aside = dir.join("v (previous key 1).sbvault");
    assert!(report.wrote, "{report:?}");
    assert_eq!(fs::read(&aside).unwrap(), old, "kept as it was");
    assert!(report.kept.iter().any(|(p, why)| *p == aside && why.contains("previous data key")), "{report:?}");
    Vault::open_file(&main, Unlock::Password { password: "new long enough", keyfile: None }, Device::new("c")).unwrap();
    // B learns of the new key from the main file; the next pass adds no second backup.
    assert!(matches!(b.merge_file(&main), Err(sbvault::Error::Rekeyed)));
    assert!(!sync::sync(&mut a, &main, None).unwrap().wrote);
    assert!(!dir.join("v (previous key 2).sbvault").exists());
    fs::remove_dir_all(dir).unwrap();
}
