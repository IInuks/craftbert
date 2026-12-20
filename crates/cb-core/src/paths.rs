//! Data folder layout.

use std::path::{Path, PathBuf};

/// All locations inside a craftbert data folder. Every API takes a `Paths`,
/// so tests can point it at a tempdir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `$XDG_DATA_HOME/craftbert`, falling back to `~/.local/share/craftbert`.
    pub fn default_root() -> PathBuf {
        if let Some(x) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(x).join("craftbert");
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        home.join(".local/share/craftbert")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn instances(&self) -> PathBuf {
        self.root.join("instances")
    }
    pub fn instance_dir(&self, id: &str) -> PathBuf {
        self.instances().join(id)
    }
    /// Game directory of an instance (`instances/<id>/minecraft`).
    pub fn game_dir(&self, id: &str) -> PathBuf {
        self.instance_dir(id).join("minecraft")
    }
    pub fn meta(&self) -> PathBuf {
        self.root.join("meta")
    }
    pub fn versions(&self) -> PathBuf {
        self.meta().join("versions")
    }
    pub fn version_dir(&self, id: &str) -> PathBuf {
        self.versions().join(id)
    }
    pub fn version_json(&self, id: &str) -> PathBuf {
        self.version_dir(id).join(format!("{id}.json"))
    }
    pub fn version_jar(&self, id: &str) -> PathBuf {
        self.version_dir(id).join(format!("{id}.jar"))
    }
    pub fn libraries(&self) -> PathBuf {
        self.meta().join("libraries")
    }
    pub fn assets(&self) -> PathBuf {
        self.meta().join("assets")
    }
    pub fn java(&self) -> PathBuf {
        self.meta().join("java")
    }
    /// Extracted natives per version (`meta/natives/<version-id>`).
    pub fn natives(&self, version_id: &str) -> PathBuf {
        self.meta().join("natives").join(version_id)
    }
    /// Scratch space for installers etc.
    pub fn tmp(&self) -> PathBuf {
        self.meta().join("tmp")
    }
    pub fn snapshots(&self, instance_id: &str) -> PathBuf {
        self.root.join("snapshots").join(instance_id)
    }
    pub fn accounts(&self) -> PathBuf {
        self.root.join("accounts.json")
    }
    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.toml")
    }
}

impl Default for Paths {
    fn default() -> Self {
        Self::new(Self::default_root())
    }
}
