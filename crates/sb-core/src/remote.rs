//! A copy of the vault kept somewhere that is read and written whole, each write guarded by the
//! version it replaces: a WebDAV server (`webdav`), later a phone's document provider. One pass
//! pulls the copy in and pushes back what it lacks (docs/sbvault-format.md, section 9: copies
//! merge in any order, so a write lost to a race comes back with the other device's next pass).

use sbvault::{Error, Vault};

/// Where a remote copy lives. `get` and `put` are blocking (the app runs them off the UI).
pub trait Remote {
    /// The file and its version tag (an ETag); None when there is no file yet.
    fn get(&self) -> Result<Option<(Vec<u8>, String)>, Error>;
    /// Write `bytes` if the file is still at `tag` (None: only if there is no file). Returns the
    /// new tag, or None when someone else wrote meanwhile (nothing was written).
    fn put(&self, bytes: &[u8], tag: Option<&str>) -> Result<Option<String>, Error>;
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// There was a remote copy before this pass, and it was merged in.
    pub merged: bool,
    /// The remote copy was written.
    pub wrote: bool,
}

/// Writes that lose a race are retried this many times before giving up for this pass.
const TRIES: usize = 5;

/// Merge the remote copy into `vault`, write it back if it lacks anything, and read it again
/// until it has everything. A copy that cannot be merged (damaged, another vault) is an error
/// and is never written over.
pub fn sync(vault: &mut Vault, remote: &dyn Remote) -> Result<Report, Error> {
    sync_with(remote, |got| step(vault, got))
}

/// The same pass with the vault reached only for each `step` (`merge` runs it), so whatever lock
/// guards the vault is not held while the network is waited on.
pub fn sync_with(
    remote: &dyn Remote,
    mut merge: impl FnMut(Option<&[u8]>) -> Result<Option<Vec<u8>>, Error>,
) -> Result<Report, Error> {
    let mut report = Report::default();
    for round in 0..TRIES {
        let got = remote.get()?;
        report.merged |= round == 0 && got.is_some();
        let Some(bytes) = merge(got.as_ref().map(|(b, _)| b.as_slice()))? else { return Ok(report) };
        // Written: the next round reads it back. Some servers (rclone) ignore If-Match, so a
        // racing writer may have replaced it; then what it lacks goes up again.
        if remote.put(&bytes, got.as_ref().map(|(_, t)| t.as_str()))?.is_some() {
            report.wrote = true;
        }
    }
    Err(Error::Invalid("the remote copy kept changing during sync; it is merged again next time".into()))
}

/// One step: merge what was read (if anything); the bytes to write when that copy lacks something.
/// A copy sealed with the vault's previous data key that has changes is written over: its writer
/// missed the new key (or was revoked) and learns of it only so; a device still trusted gets its
/// changes back from its own replica (spec section 10). So is one the user said is not theirs.
pub fn step(vault: &mut Vault, got: Option<&[u8]>) -> Result<Option<Vec<u8>>, Error> {
    if let Some(bytes) = got {
        match vault.merge_bytes(bytes) {
            Err(Error::OldKey | Error::NotMine) => return Ok(Some(vault.to_bytes()?)),
            r => r?,
        }
    }
    if !vault.needs_write(got) {
        return Ok(None);
    }
    Ok(Some(vault.to_bytes()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sbvault::{Device, Kdf, Unlock};
    use std::cell::RefCell;

    /// A remote in memory; `race` writes another device's copy just before our next put.
    #[derive(Default)]
    struct Mem {
        file: RefCell<Option<(Vec<u8>, u32)>>,
        race: RefCell<Option<Vec<u8>>>,
        puts: RefCell<u32>,
    }
    impl Remote for Mem {
        fn get(&self) -> Result<Option<(Vec<u8>, String)>, Error> {
            Ok(self.file.borrow().clone().map(|(b, v)| (b, v.to_string())))
        }
        fn put(&self, bytes: &[u8], tag: Option<&str>) -> Result<Option<String>, Error> {
            if let Some(other) = self.race.borrow_mut().take() {
                let v = self.file.borrow().as_ref().map_or(1, |f| f.1 + 1);
                *self.file.borrow_mut() = Some((other, v));
            }
            let now = self.file.borrow().as_ref().map(|f| f.1.to_string());
            if now.as_deref() != tag {
                return Ok(None);
            }
            let v = now.map_or(1, |t| t.parse::<u32>().unwrap() + 1);
            *self.file.borrow_mut() = Some((bytes.to_vec(), v));
            *self.puts.borrow_mut() += 1;
            Ok(Some(v.to_string()))
        }
    }

    // The smallest a new vault may have (outside sbvault's own tests).
    fn kdf() -> Kdf {
        Kdf { m_kib: 19456, t: 2, p: 1, ..Kdf::default() }
    }
    fn dev(n: u8) -> Device {
        Device::new(&format!("d{n}"))
    }
    fn pw() -> Unlock<'static> {
        Unlock::Password { password: "password one", keyfile: None }
    }

    #[test]
    fn pulls_pushes_and_survives_a_race() {
        let (mut a, _) = Vault::create("password one", None, &kdf(), dev(1)).unwrap();
        let remote = Mem::default();
        // First pass: nothing there, our copy is written.
        assert_eq!(sync(&mut a, &remote).unwrap(), Report { merged: false, wrote: true });
        // Another device opens the remote copy and adds a record.
        let bytes = remote.get().unwrap().unwrap().0;
        let mut b = Vault::open(&bytes, pw(), dev(2)).unwrap();
        let from_b = b.add("host", vec![("name".into(), "nas".into())]).unwrap();
        assert!(sync(&mut b, &remote).unwrap().wrote);
        // We add ours, and b writes again just before our put: we pull again and both survive.
        let from_a = a.add("host", vec![("name".into(), "router".into())]).unwrap();
        let mut b2 = b;
        let late = b2.add("host", vec![("name".into(), "late".into())]).unwrap();
        *remote.race.borrow_mut() = Some(b2.to_bytes().unwrap());
        assert_eq!(sync(&mut a, &remote).unwrap(), Report { merged: true, wrote: true });
        let final_bytes = remote.get().unwrap().unwrap().0;
        let check = Vault::open(&final_bytes, pw(), dev(3)).unwrap();
        for id in [&from_a, &from_b, &late] {
            assert!(check.records().contains_key(id), "{id} kept");
        }
        // Nothing new: nothing written.
        let puts = *remote.puts.borrow();
        assert_eq!(sync(&mut a, &remote).unwrap(), Report { merged: true, wrote: false });
        assert_eq!(*remote.puts.borrow(), puts);
    }

    #[test]
    fn a_copy_that_does_not_merge_is_not_written_over() {
        let (mut a, _) = Vault::create("password one", None, &kdf(), dev(1)).unwrap();
        let (mut other, _) = Vault::create("password two", None, &kdf(), dev(2)).unwrap();
        let remote = Mem::default();
        let foreign = other.to_bytes().unwrap();
        *remote.file.borrow_mut() = Some((foreign.clone(), 1));
        assert!(sync(&mut a, &remote).is_err(), "another vault there");
        *remote.file.borrow_mut() = Some((b"garbage".to_vec(), 2));
        assert!(sync(&mut a, &remote).is_err(), "a damaged file there");
        assert_eq!(remote.file.borrow().as_ref().unwrap().0, b"garbage", "left as it was");
        assert_eq!(*remote.puts.borrow(), 0);
    }

    #[test]
    fn a_copy_under_the_old_key_is_written_over() {
        let (mut a, _) = Vault::create("password one", None, &kdf(), dev(1)).unwrap();
        let mut b = Vault::open(&a.to_bytes().unwrap(), pw(), dev(2)).unwrap();
        a.rekey("password new", None, &kdf(), &[]).unwrap();
        b.add("host", vec![("name".into(), "from b".into())]).unwrap();
        let remote = Mem::default();
        *remote.file.borrow_mut() = Some((b.to_bytes().unwrap(), 1));
        assert!(sync(&mut a, &remote).unwrap().wrote);
        let bytes = remote.get().unwrap().unwrap().0;
        Vault::open(&bytes, Unlock::Password { password: "password new", keyfile: None }, dev(3)).unwrap();
        assert!(matches!(b.merge_bytes(&bytes), Err(Error::Rekeyed)), "b learns of the new key");
    }
}
