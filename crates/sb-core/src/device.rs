//! What belongs to this device only: its identity, the rollback counters it remembers, its own
//! records (a local vault linked to the synced one) and quick unlock through the OS keyring.

use crate::model::Records;
use sbvault::{Device, Error, Unlock, Vault};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The device file: an ID and, per vault, the highest segment counters seen (spec section 7).
#[derive(Default, Serialize, Deserialize)]
pub struct DeviceState {
    pub id: String,
    #[serde(default)]
    pub known: BTreeMap<String, BTreeMap<String, u64>>,
    /// Vault files opened on this device, newest first (the open screen offers them).
    #[serde(default)]
    pub recent: Vec<String>,
    /// Files the user said are not theirs, by vault ID: hashes, the newest last (spec section 10).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub not_mine: BTreeMap<String, Vec<[u8; 32]>>,
    /// Device secrets of Quick Start vaults, by vault ID: each opens only its own vault and is
    /// removed only once that vault opens with the master password the user set.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quick_starts: BTreeMap<String, String>,
    /// The single Quick Start secret of versions before 0.5.1, not bound to a vault: kept as is
    /// (never dropped when it does not open a file) until the vault it opens is found, then moved
    /// to `quick_starts`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_start: Option<String>,
}

impl DeviceState {
    /// Read the device file, creating it (with a new device ID) the first time.
    pub fn load(path: &Path) -> Result<DeviceState, Error> {
        let mut state: DeviceState = match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DeviceState::default(),
            Err(e) => return Err(e.into()),
        };
        if state.id.is_empty() {
            state.id = Device::new("").id();
            state.save(path)?;
        }
        Ok(state)
    }

    pub fn save(&self, path: &Path) -> Result<(), Error> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Ok(sbvault::write_atomic(path, &serde_json::to_vec_pretty(self).expect("plain data"))?)
    }

    pub fn device(&self, name: &str) -> Result<Device, Error> {
        Device::with_id(&self.id, name)
    }

    /// Compare an opened vault with what this device has seen: returns the devices whose changes
    /// are missing (an older copy of the file), then remembers the vault's counters.
    pub fn check_rollback(&mut self, vault: &mut Vault) -> Vec<String> {
        let known = self.known.get(&vault.header().vault_id).cloned().unwrap_or_default();
        let behind = vault.check_rollback(&known);
        self.remember(vault);
        behind
    }

    pub fn add_recent(&mut self, path: &Path) {
        let p = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).display().to_string();
        self.recent.retain(|x| *x != p);
        self.recent.insert(0, p);
        self.recent.truncate(8);
    }

    /// Remember the vault's counters, never lowering one: an older copy must keep looking older.
    pub fn remember(&mut self, vault: &Vault) {
        let known = self.known.entry(vault.header().vault_id.clone()).or_default();
        for (d, s) in vault.counters() {
            let k = known.entry(d.clone()).or_insert(0);
            *k = (*k).max(*s);
        }
    }
}

/// Where this device keeps its own records for `vault`, in `dir`.
pub fn local_path(dir: &Path, vault: &Vault) -> PathBuf {
    dir.join(format!("{}.local.sbvault", vault.header().vault_id))
}

/// This device's own records for `vault` ("only on this device" keys): a vault linked to it,
/// opened by it, never synced. Created empty the first time.
pub fn open_local(dir: &Path, vault: &Vault, me: Device) -> Result<Vault, Error> {
    let path = local_path(dir, vault);
    match std::fs::read(&path) {
        Ok(bytes) => Vault::open(&bytes, Unlock::Linked(vault), me),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vault::create_linked(vault, me)),
        Err(e) => Err(e.into()),
    }
}

/// Records of the synced vault and of this device's local vault, as one set (IDs are UUIDs).
pub fn all_records(vault: &Vault, local: Option<&Vault>) -> Records {
    let mut all = vault.records();
    if let Some(local) = local {
        all.extend(local.records());
    }
    all
}

/// Quick unlock: the vault's data key kept in the OS keyring, so this device opens the vault
/// without the password (and without Argon2). Convenience, not a second factor: anyone with
/// this OS account can open the vault, and with the key, any copy of the vault file.
/// The application chooses the OS store at startup (`keyring_core::set_default_store`).
pub mod quick_unlock {
    use super::*;

    // The working name: renaming it would strand the keys already stored.
    const SERVICE: &str = "Shellbridge vault";

    /// Use this platform's OS keyring (call once at start). On Linux it is the kernel keyring:
    /// it works without a desktop session and forgets the key at reboot.
    // shortcut: a desktop Linux session could use the Secret Service instead, to keep quick
    // unlock across reboots.
    pub fn use_os_keyring() {
        #[cfg(target_os = "linux")]
        let store = linux_keyutils_keyring_store::Store::new();
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        #[cfg(windows)]
        let store = windows_native_keyring_store::Store::new();
        // iPhone: the data-protection keychain; each read asks for Face ID or Touch ID (see entry()).
        // Android: the app sets its own store (app/src-tauri/src/quick_unlock.rs).
        #[cfg(target_os = "ios")]
        let store = apple_native_keyring_store::protected::Store::new();
        #[cfg(any(target_os = "linux", target_os = "macos", windows, target_os = "ios"))]
        if let Ok(store) = store {
            keyring_core::set_default_store(store);
        }
    }

    fn entry(vault_id: &str) -> Result<keyring_core::Entry, Error> {
        // Windows would otherwise let the credential roam with the user's profile to other machines.
        // shortcut: on iOS the crate gives user-presence items "when unlocked", not "this device
        // only", so the key can travel in an encrypted iPhone backup; patch the crate if that matters.
        let modifiers: &[(&str, &str)] = if cfg!(windows) {
            &[("persistence", "Local")]
        } else if cfg!(target_os = "ios") {
            &[("access-policy", "require-user-presence")]
        } else {
            &[]
        };
        // Only the OS store takes them (a test's mock store refuses any).
        let entry = if os_store() && !modifiers.is_empty() {
            keyring_core::Entry::new_with_modifiers(SERVICE, vault_id, &modifiers.iter().copied().collect())
        } else {
            keyring_core::Entry::new(SERVICE, vault_id)
        };
        entry.map_err(keyring)
    }

    fn os_store() -> bool {
        let Some(store) = keyring_core::get_default_store() else { return false };
        #[cfg(windows)]
        return store.as_any().is::<windows_native_keyring_store::Store>();
        #[cfg(target_os = "ios")]
        return store.as_any().is::<apple_native_keyring_store::protected::Store>();
        #[cfg(not(any(windows, target_os = "ios")))]
        {
            drop(store);
            false
        }
    }

    fn keyring(e: keyring_core::Error) -> Error {
        Error::Invalid(format!("OS keyring: {e}"))
    }

    pub fn enable(vault: &Vault) -> Result<(), Error> {
        enable_key(&vault.header().vault_id, &vault.data_key())
    }

    pub fn enable_key(vault_id: &str, data_key: &[u8; 32]) -> Result<(), Error> {
        entry(vault_id)?.set_secret(&data_key[..]).map_err(keyring)
    }

    /// True if a stored key was removed.
    pub fn disable(vault_id: &str) -> Result<bool, Error> {
        match entry(vault_id)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring_core::Error::NoEntry) => Ok(false),
            Err(e) => Err(keyring(e)),
        }
    }

    /// Whether quick unlock is on for this vault here, without reading the key (on phones a read
    /// asks for the fingerprint).
    pub fn is_on(vault_id: &str) -> Result<bool, Error> {
        match entry(vault_id)?.get_credential() {
            Ok(_) => Ok(true),
            Err(keyring_core::Error::NoEntry) => Ok(false),
            Err(e) => Err(keyring(e)),
        }
    }

    /// The stored key, if quick unlock is on for this vault here.
    pub fn key(vault_id: &str) -> Result<Option<Zeroizing<[u8; 32]>>, Error> {
        match entry(vault_id)?.get_secret() {
            Ok(secret) => {
                let secret = Zeroizing::new(secret);
                if secret.len() != 32 {
                    return Err(Error::Invalid("OS keyring: bad stored key".into()));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&secret);
                Ok(Some(key))
            }
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring(e)),
        }
    }

    /// Open with the stored key. None when quick unlock is off or the key no longer fits (the
    /// vault got a new data key): then the caller asks for the password.
    pub fn open(bytes: &[u8], vault_id: &str, me: Device) -> Result<Option<Vault>, Error> {
        let Some(key) = key(vault_id)? else { return Ok(None) };
        match Vault::open(bytes, Unlock::DataKey(&key), me) {
            Ok(v) => Ok(Some(v)),
            Err(Error::WrongSecret) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sbvault::Kdf;
    use serde_json::json;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sb-device-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn vault() -> Vault {
        Vault::create("long enough", None, &Kdf::default(), Device::new("t")).unwrap().0
    }

    #[test]
    fn device_file_and_rollback_memory() {
        let dir = tmp("state");
        let path = dir.join("device.json");
        let mut state = DeviceState::load(&path).unwrap();
        assert_eq!(state.id.len(), 16);
        assert_eq!(DeviceState::load(&path).unwrap().id, state.id); // created once
        let me = state.device("me").unwrap();

        let mut v = vault();
        v.add("host", vec![]).unwrap();
        let old = v.to_bytes().unwrap();
        v.add("host", vec![]).unwrap();
        let new = v.to_bytes().unwrap();
        let mut newer = Vault::open(&new, Unlock::DataKey(&v.data_key()), me.clone()).unwrap();
        assert!(state.check_rollback(&mut newer).is_empty());
        state.save(&path).unwrap();
        let mut state = DeviceState::load(&path).unwrap();
        let mut older = Vault::open(&old, Unlock::DataKey(&v.data_key()), me).unwrap();
        assert_eq!(state.check_rollback(&mut older).len(), 1);
        // Seeing the old copy does not lower what was remembered.
        assert_eq!(state.check_rollback(&mut older).len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_records_stay_local() {
        let dir = tmp("local");
        let v = vault();
        let mut local = open_local(&dir, &v, Device::new("me")).unwrap();
        let key = local.add("key", vec![("private".into(), json!("only here"))]).unwrap();
        local.save(&local_path(&dir, &v)).unwrap();
        let again = open_local(&dir, &v, Device::new("me")).unwrap();
        let all = all_records(&v, Some(&again));
        assert_eq!(all[&key]["private"], json!("only here"));
        assert!(!v.records().contains_key(&key));
        // Another vault cannot open this device's records for `v`.
        let other = vault();
        let bytes = std::fs::read(local_path(&dir, &v)).unwrap();
        assert!(Vault::open(&bytes, Unlock::Linked(&other), Device::new("me")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quick_unlock_round_trip() {
        keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());
        let mut v = vault();
        let bytes = v.to_bytes().unwrap();
        let id = v.header().vault_id.clone();
        assert!(quick_unlock::open(&bytes, &id, Device::new("me")).unwrap().is_none());
        assert!(!quick_unlock::is_on(&id).unwrap());
        quick_unlock::enable(&v).unwrap();
        assert!(quick_unlock::is_on(&id).unwrap());
        assert!(quick_unlock::open(&bytes, &id, Device::new("me")).unwrap().is_some());
        assert!(quick_unlock::disable(&id).unwrap());
        assert!(!quick_unlock::disable(&id).unwrap()); // already off: fine
        assert!(quick_unlock::open(&bytes, &id, Device::new("me")).unwrap().is_none());
    }
}
