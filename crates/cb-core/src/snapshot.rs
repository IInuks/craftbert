//! Time capsule: snapshots of an instance's mods/, config/, instance.toml and
//! mods.lock.toml (no worlds). Files are stored once by content hash under
//! `snapshots/<instance-id>/objects/`, each snapshot is a small JSON manifest.

use crate::error::{Error, IoCtx, Result};
use crate::instance::{Instance, INSTANCE_FILE};
use crate::paths::Paths;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Paths (relative to the instance dir) captured by a snapshot.
pub const CAPTURED: &[&str] = &[
    INSTANCE_FILE,
    "mods.lock.toml",
    "minecraft/mods.lock.toml",
    "minecraft/mods",
    "minecraft/config",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    /// sha256 of the content.
    pub hash: String,
    pub size: u64,
}

/// Summary shown in lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub id: String,
    /// Unix seconds.
    pub created: i64,
    pub label: String,
    pub file_count: usize,
    pub total_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(flatten)]
    pub info: SnapshotInfo,
    /// Relative path (with `/`) → content.
    pub files: BTreeMap<String, FileRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Added,
    Removed,
    Changed,
}

/// One difference between two states (`from` → `to`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffEntry {
    pub path: String,
    pub change: Change,
    pub old_size: Option<u64>,
    pub new_size: Option<u64>,
}

fn objects_dir(paths: &Paths, inst: &str) -> PathBuf {
    paths.snapshots(inst).join("objects")
}

fn object_path(paths: &Paths, inst: &str, hash: &str) -> PathBuf {
    objects_dir(paths, inst).join(&hash[..2]).join(hash)
}

fn manifest_path(paths: &Paths, inst: &str, id: &str) -> PathBuf {
    paths.snapshots(inst).join(format!("{id}.json"))
}

fn walk(base: &Path, rel: &str, out: &mut Vec<String>) -> Result<()> {
    let p = base.join(rel);
    let Ok(meta) = std::fs::symlink_metadata(&p) else {
        return Ok(());
    };
    if meta.is_file() || (meta.file_type().is_symlink() && p.is_file()) {
        out.push(rel.to_string());
    } else if meta.is_dir() {
        for e in std::fs::read_dir(&p).at(&p)? {
            let e = e.at(&p)?;
            walk(base, &format!("{rel}/{}", e.file_name().to_string_lossy()), out)?;
        }
    }
    Ok(())
}

/// Files currently present in the captured areas.
fn current_files(paths: &Paths, inst: &str) -> Result<Vec<String>> {
    let base = paths.instance_dir(inst);
    let mut out = Vec::new();
    for r in CAPTURED {
        walk(&base, r, &mut out)?;
    }
    out.sort();
    Ok(out)
}

fn current_state(paths: &Paths, inst: &str) -> Result<BTreeMap<String, FileRef>> {
    let base = paths.instance_dir(inst);
    let mut map = BTreeMap::new();
    for rel in current_files(paths, inst)? {
        let p = base.join(&rel);
        let size = std::fs::metadata(&p).at(&p)?.len();
        map.insert(rel, FileRef { hash: util::sha256_file(&p)?, size });
    }
    Ok(map)
}

/// Take a snapshot. `label` describes why (e.g. "vor Update: Sodium").
pub fn create(paths: &Paths, inst: &str, label: &str) -> Result<SnapshotInfo> {
    let base = paths.instance_dir(inst);
    if !base.join(INSTANCE_FILE).is_file() {
        return Err(Error::InstanceNotFound(inst.into()));
    }
    let files = current_state(paths, inst)?;
    for (rel, f) in &files {
        let obj = object_path(paths, inst, &f.hash);
        if !obj.is_file() {
            let src = base.join(rel);
            util::ensure_parent(&obj)?;
            let tmp = obj.with_extension("tmp");
            std::fs::copy(&src, &tmp).at(&src)?;
            std::fs::rename(&tmp, &obj).at(&obj)?;
        }
    }
    let mut id = util::now_millis().to_string();
    while manifest_path(paths, inst, &id).exists() {
        id = (id.parse::<u128>().unwrap_or(0) + 1).to_string();
    }
    let info = SnapshotInfo {
        id: id.clone(),
        created: util::now_unix(),
        label: label.to_string(),
        file_count: files.len(),
        total_size: files.values().map(|f| f.size).sum(),
    };
    let snap = Snapshot {
        info: info.clone(),
        files,
    };
    util::write_atomic(&manifest_path(paths, inst, &id), &serde_json::to_vec_pretty(&snap)?)?;
    Ok(info)
}

pub fn load(paths: &Paths, inst: &str, id: &str) -> Result<Snapshot> {
    let p = manifest_path(paths, inst, id);
    let b = std::fs::read(&p).map_err(|_| Error::SnapshotNotFound(id.into()))?;
    Ok(serde_json::from_slice(&b)?)
}

/// All snapshots of an instance, newest first.
pub fn list(paths: &Paths, inst: &str) -> Result<Vec<SnapshotInfo>> {
    let dir = paths.snapshots(inst);
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Ok(out);
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "json") {
            match std::fs::read(&p).map_err(Error::from).and_then(|b| Ok(serde_json::from_slice::<Snapshot>(&b)?)) {
                Ok(s) => out.push(s.info),
                Err(err) => tracing::warn!("bad snapshot {}: {err}", p.display()),
            }
        }
    }
    out.sort_by(|a, b| {
        b.id.parse::<u128>()
            .unwrap_or(0)
            .cmp(&a.id.parse::<u128>().unwrap_or(0))
    });
    Ok(out)
}

/// Restore a snapshot: captured areas end up exactly as in the snapshot.
/// Playtime/last_played in instance.toml are kept from the current state.
pub fn restore(paths: &Paths, inst: &str, id: &str) -> Result<()> {
    let snap = load(paths, inst, id)?;
    let base = paths.instance_dir(inst);
    let current = Instance::load(&base.join(INSTANCE_FILE)).ok();
    // Verify all objects first so a broken snapshot changes nothing.
    for f in snap.files.values() {
        let o = object_path(paths, inst, &f.hash);
        if !o.is_file() {
            return Err(Error::Other(format!("snapshot object missing: {}", o.display())));
        }
    }
    for rel in current_files(paths, inst)? {
        if !snap.files.contains_key(&rel) {
            let p = base.join(&rel);
            std::fs::remove_file(&p).at(&p)?;
        }
    }
    for (rel, f) in &snap.files {
        let dst = base.join(rel);
        let same = dst.metadata().map(|m| m.len() == f.size).unwrap_or(false)
            && util::sha256_file(&dst).map(|h| h == f.hash).unwrap_or(false);
        if same {
            continue;
        }
        util::ensure_parent(&dst)?;
        let src = object_path(paths, inst, &f.hash);
        let tmp = dst.with_extension("cbtmp");
        std::fs::copy(&src, &tmp).at(&src)?;
        std::fs::rename(&tmp, &dst).at(&dst)?;
    }
    if let Some(cur) = current {
        if let Ok(mut restored) = Instance::load(&base.join(INSTANCE_FILE)) {
            restored.id = inst.to_string();
            restored.playtime_s = cur.playtime_s;
            restored.last_played = cur.last_played;
            restored.save(paths)?;
        }
    }
    Ok(())
}

/// Differences from snapshot `from` to snapshot `to` (`None` = current state).
pub fn diff(paths: &Paths, inst: &str, from: &str, to: Option<&str>) -> Result<Vec<DiffEntry>> {
    let a = load(paths, inst, from)?.files;
    let b = match to {
        Some(id) => load(paths, inst, id)?.files,
        None => current_state(paths, inst)?,
    };
    Ok(diff_maps(&a, &b))
}

pub fn diff_maps(a: &BTreeMap<String, FileRef>, b: &BTreeMap<String, FileRef>) -> Vec<DiffEntry> {
    let mut out = Vec::new();
    for (p, fa) in a {
        match b.get(p) {
            None => out.push(DiffEntry {
                path: p.clone(),
                change: Change::Removed,
                old_size: Some(fa.size),
                new_size: None,
            }),
            Some(fb) if fb.hash != fa.hash => out.push(DiffEntry {
                path: p.clone(),
                change: Change::Changed,
                old_size: Some(fa.size),
                new_size: Some(fb.size),
            }),
            _ => {}
        }
    }
    for (p, fb) in b {
        if !a.contains_key(p) {
            out.push(DiffEntry {
                path: p.clone(),
                change: Change::Added,
                old_size: None,
                new_size: Some(fb.size),
            });
        }
    }
    out.sort_by(|x, y| x.path.cmp(&y.path));
    out
}

/// Delete a snapshot and objects no other snapshot uses.
pub fn delete(paths: &Paths, inst: &str, id: &str) -> Result<()> {
    let p = manifest_path(paths, inst, id);
    if !p.is_file() {
        return Err(Error::SnapshotNotFound(id.into()));
    }
    std::fs::remove_file(&p).at(&p)?;
    gc(paths, inst)
}

/// Remove objects not referenced by any snapshot.
pub fn gc(paths: &Paths, inst: &str) -> Result<()> {
    let mut used = HashSet::new();
    for s in list(paths, inst)? {
        used.extend(load(paths, inst, &s.id)?.files.into_values().map(|f| f.hash));
    }
    let dir = objects_dir(paths, inst);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Ok(());
    };
    for sub in rd.flatten() {
        for f in std::fs::read_dir(sub.path()).at(sub.path())?.flatten() {
            if !used.contains(&f.file_name().to_string_lossy().into_owned()) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::{InstanceStore, Loader, NewInstance};

    fn setup() -> (tempfile::TempDir, Paths, String) {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path());
        let s = InstanceStore::new(paths.clone());
        let i = s
            .create(NewInstance {
                name: "Snap".into(),
                mc_version: "1.21.4".into(),
                loader: Loader::vanilla(),
                group: None,
                icon: None,
            })
            .unwrap();
        let g = paths.game_dir(&i.id);
        std::fs::create_dir_all(g.join("mods")).unwrap();
        std::fs::create_dir_all(g.join("config/sub")).unwrap();
        std::fs::create_dir_all(g.join("saves/world")).unwrap();
        std::fs::write(g.join("mods/a.jar"), b"A1").unwrap();
        std::fs::write(g.join("mods/b.jar"), b"same").unwrap();
        std::fs::write(g.join("config/sub/c.toml"), b"same").unwrap();
        std::fs::write(g.join("saves/world/level.dat"), b"W").unwrap();
        (d, paths, i.id)
    }

    #[test]
    fn create_diff_restore() {
        let (_d, paths, id) = setup();
        let s1 = create(&paths, &id, "erster").unwrap();
        assert_eq!(s1.file_count, 4); // instance.toml, 2 mods, 1 config
        // Dedup: "same" stored once.
        let objs: usize = std::fs::read_dir(objects_dir(&paths, &id))
            .unwrap()
            .map(|d| std::fs::read_dir(d.unwrap().path()).unwrap().count())
            .sum();
        assert_eq!(objs, 3);

        let g = paths.game_dir(&id);
        std::fs::write(g.join("mods/a.jar"), b"A2").unwrap();
        std::fs::remove_file(g.join("mods/b.jar")).unwrap();
        std::fs::write(g.join("mods/new.jar"), b"N").unwrap();
        std::fs::write(g.join("saves/world/level.dat"), b"W2").unwrap();
        InstanceStore::new(paths.clone()).add_playtime(&id, 99, 1).unwrap();

        let d = diff(&paths, &id, &s1.id, None).unwrap();
        let summary: Vec<_> = d.iter().map(|e| (e.path.as_str(), e.change)).collect();
        assert!(summary.contains(&("minecraft/mods/a.jar", Change::Changed)));
        assert!(summary.contains(&("minecraft/mods/b.jar", Change::Removed)));
        assert!(summary.contains(&("minecraft/mods/new.jar", Change::Added)));
        assert!(summary.contains(&("instance.toml", Change::Changed)));
        assert!(!summary.iter().any(|(p, _)| p.contains("saves")));

        let s2 = create(&paths, &id, "zweiter").unwrap();
        assert_eq!(list(&paths, &id).unwrap()[0].id, s2.id);
        assert_eq!(diff(&paths, &id, &s1.id, Some(&s2.id)).unwrap().len(), 4);

        restore(&paths, &id, &s1.id).unwrap();
        assert_eq!(std::fs::read(g.join("mods/a.jar")).unwrap(), b"A1");
        assert_eq!(std::fs::read(g.join("mods/b.jar")).unwrap(), b"same");
        assert!(!g.join("mods/new.jar").exists());
        // Worlds untouched, playtime kept.
        assert_eq!(std::fs::read(g.join("saves/world/level.dat")).unwrap(), b"W2");
        assert_eq!(InstanceStore::new(paths.clone()).get(&id).unwrap().playtime_s, 99);

        delete(&paths, &id, &s2.id).unwrap();
        assert_eq!(list(&paths, &id).unwrap().len(), 1);
        // new.jar ("N") only lived in s2 → collected.
        let n_hash = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"N"));
        assert!(!object_path(&paths, &id, &n_hash).exists());
    }
}
