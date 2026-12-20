//! Instances (`instances/<id>/instance.toml`) and the store managing them.

use crate::error::{Error, IoCtx, Result};
use crate::paths::Paths;
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const INSTANCE_FILE: &str = "instance.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    #[default]
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl LoaderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LoaderKind::Vanilla => "vanilla",
            LoaderKind::Fabric => "fabric",
            LoaderKind::Quilt => "quilt",
            LoaderKind::Forge => "forge",
            LoaderKind::NeoForge => "neoforge",
        }
    }
}

impl std::str::FromStr for LoaderKind {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "vanilla" | "" => LoaderKind::Vanilla,
            "fabric" => LoaderKind::Fabric,
            "quilt" => LoaderKind::Quilt,
            "forge" => LoaderKind::Forge,
            "neoforge" => LoaderKind::NeoForge,
            o => return Err(Error::Other(format!("unknown loader: {o}"))),
        })
    }
}

/// Mod loader of an instance. `version` empty = "latest stable", resolved
/// (and written back) by `install::prepare`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Loader {
    pub kind: LoaderKind,
    #[serde(default)]
    pub version: String,
}

impl Loader {
    pub fn vanilla() -> Self {
        Self::default()
    }
    pub fn new(kind: LoaderKind, version: impl Into<String>) -> Self {
        Self {
            kind,
            version: version.into(),
        }
    }
}

fn default_memory() -> u32 {
    4096
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    #[serde(default)]
    pub loader: Loader,
    /// Custom java executable; `None` = Mojang runtime matching the version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java: Option<PathBuf>,
    #[serde(default = "default_memory")]
    pub memory_mb: u32,
    /// Extra JVM arguments (replace the version's `default-user-jvm` args).
    #[serde(default)]
    pub jvm_args: Vec<String>,
    /// Extra game arguments appended at the end.
    #[serde(default)]
    pub game_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Theme id ("look") used while this instance is selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    pub created: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_played: Option<i64>,
    #[serde(default)]
    pub playtime_s: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Id of the instance this one was cloned from ("Ableger").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloned_from: Option<String>,
}

impl Instance {
    pub fn new(id: impl Into<String>, name: impl Into<String>, mc_version: impl Into<String>, loader: Loader) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            mc_version: mc_version.into(),
            loader,
            java: None,
            memory_mb: default_memory(),
            jvm_args: Vec::new(),
            game_args: Vec::new(),
            icon: None,
            look: None,
            created: util::now_unix(),
            last_played: None,
            playtime_s: 0,
            group: None,
            cloned_from: None,
        }
    }

    pub fn dir(&self, paths: &Paths) -> PathBuf {
        paths.instance_dir(&self.id)
    }

    pub fn game_dir(&self, paths: &Paths) -> PathBuf {
        paths.game_dir(&self.id)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(path).at(path)?;
        Ok(toml::from_str(&s)?)
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let path = self.dir(paths).join(INSTANCE_FILE);
        util::write_atomic(&path, toml::to_string_pretty(self)?.as_bytes())
    }
}

/// Parameters for a new instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewInstance {
    pub name: String,
    pub mc_version: String,
    #[serde(default)]
    pub loader: Loader,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

/// Manages the instances below `Paths::instances()`.
#[derive(Debug, Clone)]
pub struct InstanceStore {
    paths: Paths,
}

impl InstanceStore {
    pub fn new(paths: Paths) -> Self {
        Self { paths }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// All instances, sorted by last played (newest first), then name.
    /// Broken instance.toml files are skipped (logged).
    pub fn list(&self) -> Result<Vec<Instance>> {
        let dir = self.paths.instances();
        let mut out = Vec::new();
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e).at(&dir),
        };
        for entry in rd {
            let entry = entry.at(&dir)?;
            let f = entry.path().join(INSTANCE_FILE);
            if !f.is_file() {
                continue;
            }
            match Instance::load(&f) {
                Ok(mut i) => {
                    // The folder name is authoritative.
                    i.id = entry.file_name().to_string_lossy().into_owned();
                    out.push(i)
                }
                Err(e) => tracing::warn!("skipping broken instance {}: {e}", f.display()),
            }
        }
        out.sort_by(|a, b| {
            b.last_played
                .cmp(&a.last_played)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(out)
    }

    pub fn get(&self, id: &str) -> Result<Instance> {
        let f = self.paths.instance_dir(id).join(INSTANCE_FILE);
        if !f.is_file() {
            return Err(Error::InstanceNotFound(id.into()));
        }
        let mut i = Instance::load(&f)?;
        i.id = id.to_string();
        Ok(i)
    }

    pub fn save(&self, inst: &Instance) -> Result<()> {
        inst.save(&self.paths)
    }

    fn unique_id(&self, name: &str) -> String {
        let base = util::slugify(name);
        let mut id = base.clone();
        let mut n = 2;
        while self.paths.instance_dir(&id).exists() {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }

    pub fn create(&self, new: NewInstance) -> Result<Instance> {
        let id = self.unique_id(&new.name);
        let mut inst = Instance::new(id, new.name, new.mc_version, new.loader);
        inst.group = new.group;
        inst.icon = new.icon;
        let game = inst.game_dir(&self.paths);
        std::fs::create_dir_all(&game).at(&game)?;
        inst.save(&self.paths)?;
        Ok(inst)
    }

    /// Changes the display name only (the id/folder stays stable).
    pub fn rename(&self, id: &str, new_name: &str) -> Result<Instance> {
        let mut inst = self.get(id)?;
        inst.name = new_name.to_string();
        inst.save(&self.paths)?;
        Ok(inst)
    }

    /// "Ableger": full copy of an instance (mods are hard-linked when
    /// possible, everything else copied). Playtime starts at 0.
    pub fn clone_instance(&self, id: &str, new_name: &str) -> Result<Instance> {
        let src = self.get(id)?;
        let new_id = self.unique_id(new_name);
        let from = self.paths.instance_dir(id);
        let to = self.paths.instance_dir(&new_id);
        util::copy_dir(&from, &to, &["minecraft/mods"])?;
        let mut inst = src.clone();
        inst.id = new_id;
        inst.name = new_name.to_string();
        inst.created = util::now_unix();
        inst.last_played = None;
        inst.playtime_s = 0;
        inst.cloned_from = Some(src.id);
        inst.save(&self.paths)?;
        Ok(inst)
    }

    /// Deletes the instance folder and its snapshots.
    pub fn delete(&self, id: &str) -> Result<()> {
        let dir = self.paths.instance_dir(id);
        if !dir.join(INSTANCE_FILE).is_file() {
            return Err(Error::InstanceNotFound(id.into()));
        }
        std::fs::remove_dir_all(&dir).at(&dir)?;
        let snaps = self.paths.snapshots(id);
        if snaps.exists() {
            std::fs::remove_dir_all(&snaps).at(&snaps)?;
        }
        Ok(())
    }

    /// Import a folder.
    /// - If it contains an `instance.toml` (a craftbert instance), it is copied
    ///   as a whole (new id; `name` overrides the name if given).
    /// - Otherwise it is treated as a `.minecraft`-style game dir and copied
    ///   into `minecraft/` of a new instance built from `new`.
    pub fn import_folder(&self, src: &Path, new: NewInstance) -> Result<Instance> {
        if !src.is_dir() {
            return Err(Error::Other(format!("not a folder: {}", src.display())));
        }
        let own = src.join(INSTANCE_FILE);
        if own.is_file() {
            let mut inst = Instance::load(&own)?;
            if !new.name.is_empty() {
                inst.name = new.name;
            }
            inst.id = self.unique_id(&inst.name);
            util::copy_dir(src, &self.paths.instance_dir(&inst.id), &[])?;
            inst.save(&self.paths)?;
            return Ok(inst);
        }
        let inst = self.create(new)?;
        util::copy_dir(src, &inst.game_dir(&self.paths), &[])?;
        Ok(inst)
    }

    /// Record a finished play session.
    pub fn add_playtime(&self, id: &str, seconds: u64, started_at: i64) -> Result<Instance> {
        let mut inst = self.get(id)?;
        inst.playtime_s += seconds;
        inst.last_played = Some(started_at);
        inst.save(&self.paths)?;
        Ok(inst)
    }

    pub fn touch_last_played(&self, id: &str) -> Result<()> {
        let mut inst = self.get(id)?;
        inst.last_played = Some(util::now_unix());
        inst.save(&self.paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, InstanceStore) {
        let d = tempfile::tempdir().unwrap();
        let s = InstanceStore::new(Paths::new(d.path()));
        (d, s)
    }

    fn new(name: &str) -> NewInstance {
        NewInstance {
            name: name.into(),
            mc_version: "1.21.4".into(),
            loader: Loader::new(LoaderKind::Fabric, "0.16.9"),
            group: None,
            icon: None,
        }
    }

    #[test]
    fn create_list_rename_delete() {
        let (_d, s) = store();
        let a = s.create(new("Mein Test")).unwrap();
        assert_eq!(a.id, "mein-test");
        let b = s.create(new("Mein Test")).unwrap();
        assert_eq!(b.id, "mein-test-2");
        assert!(s.paths().game_dir(&a.id).is_dir());
        assert_eq!(s.list().unwrap().len(), 2);
        let r = s.rename(&a.id, "Neu").unwrap();
        assert_eq!(r.name, "Neu");
        assert_eq!(s.get(&a.id).unwrap().name, "Neu");
        assert_eq!(s.get(&a.id).unwrap().loader, Loader::new(LoaderKind::Fabric, "0.16.9"));
        s.delete(&a.id).unwrap();
        assert!(matches!(s.get(&a.id), Err(Error::InstanceNotFound(_))));
        assert_eq!(s.list().unwrap().len(), 1);
    }

    #[test]
    fn clone_and_playtime() {
        let (_d, s) = store();
        let a = s.create(new("A")).unwrap();
        let mods = s.paths().game_dir(&a.id).join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("x.jar"), b"jar").unwrap();
        s.add_playtime(&a.id, 100, 5).unwrap();
        let c = s.clone_instance(&a.id, "A Ableger").unwrap();
        assert_eq!(c.cloned_from.as_deref(), Some("a"));
        assert_eq!(c.playtime_s, 0);
        assert_eq!(std::fs::read(s.paths().game_dir(&c.id).join("mods/x.jar")).unwrap(), b"jar");
        let a2 = s.add_playtime(&a.id, 50, 7).unwrap();
        assert_eq!(a2.playtime_s, 150);
        assert_eq!(a2.last_played, Some(7));
        // Sorted by last played.
        assert_eq!(s.list().unwrap()[0].id, a.id);
    }

    #[test]
    fn import() {
        let (d, s) = store();
        let src = d.path().join("dotminecraft");
        std::fs::create_dir_all(src.join("saves/w")).unwrap();
        std::fs::write(src.join("options.txt"), b"o").unwrap();
        let i = s.import_folder(&src, new("Import")).unwrap();
        assert!(s.paths().game_dir(&i.id).join("saves/w").is_dir());
        // Re-import a craftbert instance folder.
        let j = s
            .import_folder(&s.paths().instance_dir(&i.id), NewInstance { name: String::new(), ..new("") })
            .unwrap();
        assert_eq!(j.name, "Import");
        assert_ne!(j.id, i.id);
        assert!(s.paths().game_dir(&j.id).join("options.txt").is_file());
    }

    #[test]
    fn toml_roundtrip() {
        let i = Instance::new("x", "X", "1.20.1", Loader::new(LoaderKind::NeoForge, "1"));
        let s = toml::to_string_pretty(&i).unwrap();
        assert!(s.contains("kind = \"neoforge\""));
        let back: Instance = toml::from_str(&s).unwrap();
        assert_eq!(back, i);
        let minimal: Instance = toml::from_str("id='a'\nname='A'\nmc_version='1.21'\n").unwrap();
        assert_eq!(minimal.memory_mb, 4096);
        assert_eq!(minimal.loader.kind, LoaderKind::Vanilla);
    }
}
