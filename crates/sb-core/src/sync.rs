//! Sync through a folder that some other program keeps in sync (Dropbox, Syncthing, Nextcloud,
//! a USB stick...): merge every copy of the vault found there, write only when something is
//! missing, and remove the conflicted copies once they are safely merged
//! (docs/sbvault-format.md, section 9).

use sbvault::{Error, Vault};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Same limit as the vault reader: a bigger file in the folder is not read into memory.
const MAX_FILE: u64 = 256 << 20;

#[derive(Debug, Default)]
pub struct Report {
    /// Copies merged in.
    pub merged: Vec<PathBuf>,
    /// Conflicted copies removed after merging.
    pub removed: Vec<PathBuf>,
    /// Copies left in place, with the reason (a backup or duplicate the user may want to keep,
    /// another data key, damaged, changed meanwhile...).
    pub kept: Vec<(PathBuf, String)>,
    /// The main file was written.
    pub wrote: bool,
    /// The main file could not be read or merged; it was not written over.
    pub main_error: Option<String>,
}

/// Same file, whatever the path looks like (`./v` vs `v`, symlinks, letter case, Unicode forms).
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
    }
}

/// Names sync programs give to conflicted copies of `main`: Dropbox, Nextcloud, ownCloud
/// ("v (conflicted copy ...)"), Syncthing ("v.sync-conflict-..."), Resilio, Russian Dropbox.
/// Only these are removed after merging; other copies may be the user's own backups.
fn is_conflicted_copy(main: &Path, copy: &Path) -> bool {
    let stem = main.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let name = copy.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    name.starts_with(&stem) && (name.contains("conflict") || name.contains("конфликт"))
}

/// A vault file by its name: `.omnimea`, or `.sbvault` from before the app was renamed.
pub fn is_vault_file(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "omnimea" || e == "sbvault") && p.is_file()
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    match std::fs::metadata(path) {
        Ok(m) if m.len() > MAX_FILE => Err(Error::Format(format!("{} is larger than 256 MiB", path.display()))),
        Ok(_) => Ok(Some(std::fs::read(path)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    crate::sftp::content_hash(bytes)
}

/// A free name beside `main` for a file that is not written over (`why`: "previous key", "not
/// mine"); not a conflicted copy's name, so it is never removed.
fn aside_name(main: &Path, why: &str) -> PathBuf {
    let stem = main.file_stem().unwrap_or_default().to_string_lossy();
    let ext = main.extension().unwrap_or_default().to_string_lossy();
    (1..).map(|n| main.with_file_name(format!("{stem} ({why} {n}).{ext}"))).find(|p| !p.exists()).expect("a free name")
}

/// Other copies of `vault` in the folder of `main`: any vault file with the same vault ID,
/// whatever the sync program named it. Never `main` itself, under any spelling.
pub fn copies(vault: &Vault, main: &Path) -> Vec<PathBuf> {
    let main = std::fs::canonicalize(main).unwrap_or_else(|_| main.to_path_buf());
    let dir = main.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let id = &vault.header().vault_id;
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_vault_file(p) && *p != main && !same_file(p, &main))
        .filter(|p| {
            read(p).ok().flatten().and_then(|b| sbvault::inspect(&b).ok()).is_some_and(|(h, _)| &h.vault_id == id)
        })
        .collect();
    found.sort();
    found
}

/// One pass. Merges the main file, its other copies in the same folder and the device's local
/// replica (so the app keeps working while the folder is unavailable). Writes the replica, then
/// the main file, each only if it lacks something; the main file is never written over if it
/// could not be merged. Finally removes conflicted copies whose content is now in the main file:
/// only those that merged without any warning and did not change during the pass.
pub fn sync(vault: &mut Vault, main: &Path, replica: Option<&Path>) -> Result<Report, Error> {
    let mut report = Report::default();
    // A damaged replica is set aside, not lost, and rebuilt from the vault. Only this device
    // writes it, so after a new data key it still merges whole (`merge_own`).
    if let Some(r) = replica {
        match read(r).and_then(|b| b.map_or(Ok(()), |b| vault.merge_own(&b))) {
            Ok(()) => {}
            Err(e) => {
                let aside = r.with_extension("sbvault.broken");
                std::fs::rename(r, &aside)?;
                report.kept.push((aside, format!("local replica set aside: {e}")));
            }
        }
    }
    match read(main).and_then(|b| b.map_or(Ok(()), |b| vault.merge_bytes(&b))) {
        Ok(()) => {}
        // Written by a device that missed the new data key (or a revoked one): kept beside under
        // another name, and the main file is written anew, so that device learns of the new key.
        // Its own changes come back from its replica once it opens the new key (spec section 10).
        Err(Error::OldKey) => {
            std::fs::rename(main, aside_name(main, "previous key"))?; // listed in `kept` by the loop below
        }
        // The user said that file is forged: aside too, and the vault is written in its place.
        Err(Error::NotMine) => std::fs::rename(main, aside_name(main, "not mine"))?,
        Err(e) => report.main_error = Some(e.to_string()),
    }
    let mut removable = Vec::new();
    for copy in copies(vault, main) {
        let bytes = match read(&copy) {
            Ok(Some(b)) => b,
            Ok(None) => continue,
            Err(e) => {
                report.kept.push((copy, e.to_string()));
                continue;
            }
        };
        let warnings = vault.warnings().len();
        match vault.merge_bytes(&bytes) {
            Ok(()) => {
                report.merged.push(copy.clone());
                if vault.warnings().len() > warnings {
                    report.kept.push((copy, vault.warnings()[warnings..].join("; ")));
                } else if is_conflicted_copy(main, &copy) {
                    removable.push((copy, hash(&bytes)));
                } else {
                    report.kept.push((
                        copy,
                        "merged; not a conflicted copy, so it stays (remove it if it is a duplicate)".into(),
                    ));
                }
            }
            Err(e) => report.kept.push((copy, e.to_string())),
        }
    }

    if let Some(r) = replica
        && vault.needs_write(read(r)?.as_deref())
    {
        if let Some(d) = r.parent() {
            std::fs::create_dir_all(d)?;
        }
        sbvault::write_atomic(r, &vault.to_bytes()?)?;
    }
    if report.main_error.is_some() {
        return Ok(report); // nothing removed either: the copies may be all that is left
    }
    if vault.needs_write(read(main)?.as_deref()) {
        vault.save(main)?;
        report.wrote = true;
    }

    // Set each copy aside under a name no pass picks up, check it is still what was merged,
    // then delete it; anything else goes back.
    for (copy, merged) in removable {
        let aside = copy.with_file_name(format!(".{}.merged", copy.file_name().unwrap_or_default().to_string_lossy()));
        if same_file(&copy, main) || std::fs::rename(&copy, &aside).is_err() {
            continue;
        }
        match read(&aside) {
            Ok(Some(bytes)) if hash(&bytes) == merged => match std::fs::remove_file(&aside) {
                Ok(()) => report.removed.push(copy),
                Err(e) => report.kept.push((copy, e.to_string())),
            },
            _ => {
                let _ = std::fs::rename(&aside, &copy);
                report.kept.push((copy, "changed during sync; merged again next time".into()));
            }
        }
    }
    Ok(report)
}

/// Notices changes of vault files in a folder by polling (works on network and cloud folders,
/// where change notifications are unreliable). Follows symlinks.
// shortcut: compares mtime, size and (on Unix) inode; a same-size replacement within the
// timestamp granularity of FAT/exFAT (2 s) can be missed until the next change.
pub struct Watcher {
    dir: PathBuf,
    seen: BTreeMap<PathBuf, (Option<SystemTime>, u64, u64)>,
}

impl Watcher {
    pub fn new(dir: &Path) -> Watcher {
        let mut w = Watcher { dir: dir.to_path_buf(), seen: BTreeMap::new() };
        w.changed();
        w
    }

    /// True if a vault file appeared, disappeared or changed since the last call.
    pub fn changed(&mut self) -> bool {
        let now: BTreeMap<_, _> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_vault_file(p))
            .filter_map(|p| {
                let m = std::fs::metadata(&p).ok()?;
                #[cfg(unix)]
                let ino = std::os::unix::fs::MetadataExt::ino(&m);
                #[cfg(not(unix))]
                let ino = 0;
                Some((p, (m.modified().ok(), m.len(), ino)))
            })
            .collect();
        let changed = now != self.seen;
        self.seen = now;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicted_copy_names() {
        let main = Path::new("/x/Vault.sbvault");
        for name in [
            "Vault (conflicted copy 2026-11-29).sbvault",
            "Vault (Anna's conflicted copy 2026-11-29).sbvault",
            "Vault (conflicted copy 2026-11-29 120000).sbvault",
            "Vault.sync-conflict-20261129-120000-ABCDEFG.sbvault",
            "vault (конфликтующая копия 2026-11-29).sbvault",
        ] {
            assert!(is_conflicted_copy(main, Path::new(name)), "{name}");
        }
        for name in
            ["Vault backup.sbvault", "Vault copy.sbvault", "Vault (1).sbvault", "Other (conflicted copy).sbvault"]
        {
            assert!(!is_conflicted_copy(main, Path::new(name)), "{name}");
        }
    }
}
