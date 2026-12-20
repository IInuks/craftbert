//! `mods.lock.toml`: the list of installed content of an instance.

use crate::error::{IoCtx, Result};
use crate::types::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DISABLED_SUFFIX: &str = ".disabled";

/// Dependency recorded for pre-launch checks (missing deps / incompatibilities).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockDep {
    pub project_id: String,
    pub kind: DependencyKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockEntry {
    pub source: SourceId,
    /// Empty for `Local` entries.
    #[serde(default)]
    pub project_id: String,
    /// Modrinth version id / CurseForge file id; empty for `Local`.
    #[serde(default)]
    pub version_id: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub slug: String,
    /// File name without `.disabled`.
    pub filename: String,
    pub kind: Kind,
    #[serde(default)]
    pub hashes: Hashes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Name of the building block (mod set) this entry came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    /// Project ids that pulled this entry in as a dependency (empty = chosen by the user).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_by: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<LockDep>,
}

fn yes() -> bool {
    true
}

impl LockEntry {
    /// Path of the file relative to the game dir, honouring `enabled`.
    pub fn rel_path(&self) -> PathBuf {
        let name = if self.enabled {
            self.filename.clone()
        } else {
            format!("{}{DISABLED_SUFFIX}", self.filename)
        };
        Path::new(self.kind.folder()).join(name)
    }

    pub fn same_project(&self, source: SourceId, project_id: &str) -> bool {
        source != SourceId::Local && self.source == source && self.project_id == project_id
    }

    pub fn display_name(&self) -> &str {
        if self.title.is_empty() {
            &self.filename
        } else {
            &self.title
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModsLock {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default, rename = "entry")]
    pub entries: Vec<LockEntry>,
}

fn one() -> u32 {
    1
}

impl Default for ModsLock {
    fn default() -> Self {
        ModsLock {
            version: 1,
            entries: vec![],
        }
    }
}

impl ModsLock {
    /// Loads the lock; a missing file is an empty lock.
    pub fn load(path: &Path) -> Result<ModsLock> {
        match std::fs::read_to_string(path) {
            Ok(s) => Ok(toml::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ModsLock::default()),
            Err(e) => Err(e).ctx(path),
        }
    }

    /// Atomic save (write temp file + rename).
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ctx(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?).ctx(&tmp)?;
        std::fs::rename(&tmp, path).ctx(path)
    }

    pub fn find(&self, source: SourceId, project_id: &str) -> Option<&LockEntry> {
        self.entries
            .iter()
            .find(|e| e.same_project(source, project_id))
    }

    pub fn find_mut(&mut self, source: SourceId, project_id: &str) -> Option<&mut LockEntry> {
        self.entries
            .iter_mut()
            .find(|e| e.same_project(source, project_id))
    }

    pub fn find_file(&self, kind: Kind, filename: &str) -> Option<&LockEntry> {
        let base = filename.strip_suffix(DISABLED_SUFFIX).unwrap_or(filename);
        self.entries
            .iter()
            .find(|e| e.kind == kind && e.filename == base)
    }

    /// Cross-source lookup by slug / normalized title (e.g. fabric-api on CF vs Modrinth).
    pub fn find_similar(&self, slug: &str, title: &str) -> Option<&LockEntry> {
        let (ns, nt) = (norm(slug), norm(title));
        self.entries.iter().find(|e| {
            (!ns.is_empty() && norm(&e.slug) == ns) || (!nt.is_empty() && norm(&e.title) == nt)
        })
    }

    /// Inserts or replaces (same project, or same file name).
    pub fn upsert(&mut self, entry: LockEntry) {
        if let Some(pos) = self.entries.iter().position(|e| {
            (entry.source != SourceId::Local && e.same_project(entry.source, &entry.project_id))
                || (e.kind == entry.kind && e.filename == entry.filename)
        }) {
            self.entries[pos] = entry;
        } else {
            self.entries.push(entry);
        }
    }

    pub fn remove_file(&mut self, kind: Kind, filename: &str) -> Option<LockEntry> {
        let pos = self
            .entries
            .iter()
            .position(|e| e.kind == kind && e.filename == filename)?;
        Some(self.entries.remove(pos))
    }
}

/// Problem found by `ModsLock::problems` (pre-launch check).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LockProblem {
    /// `mod_` requires a project that is not installed or disabled.
    MissingDependency {
        mod_: String,
        dependency: String,
        disabled: bool,
    },
    /// Two enabled entries are declared incompatible.
    Incompatible { mod_: String, other: String },
    /// File listed in the lock is missing on disk.
    FileMissing { filename: String },
}

impl ModsLock {
    /// Pre-launch check using the recorded dependencies (same source only) and files on disk.
    pub fn problems(&self, game_dir: &Path) -> Vec<LockProblem> {
        let mut out = Vec::new();
        for e in &self.entries {
            if !game_dir.join(e.rel_path()).is_file() {
                out.push(LockProblem::FileMissing {
                    filename: e.filename.clone(),
                });
            }
            if !e.enabled {
                continue;
            }
            for d in &e.dependencies {
                let dep = self.find(e.source, &d.project_id);
                match d.kind {
                    DependencyKind::Required => match dep {
                        Some(x) if x.enabled => {}
                        other => out.push(LockProblem::MissingDependency {
                            mod_: e.display_name().to_string(),
                            dependency: other
                                .map(|x| x.display_name().to_string())
                                .unwrap_or_else(|| d.project_id.clone()),
                            disabled: other.is_some(),
                        }),
                    },
                    DependencyKind::Incompatible => {
                        if let Some(x) = dep.filter(|x| x.enabled) {
                            out.push(LockProblem::Incompatible {
                                mod_: e.display_name().to_string(),
                                other: x.display_name().to_string(),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pid: &str, file: &str) -> LockEntry {
        LockEntry {
            source: SourceId::Modrinth,
            project_id: pid.into(),
            version_id: "v1".into(),
            version_number: "1.0".into(),
            title: "Thing".into(),
            slug: "thing".into(),
            filename: file.into(),
            kind: Kind::Mod,
            hashes: Hashes {
                sha1: Some("aa".into()),
                ..Default::default()
            },
            url: None,
            enabled: true,
            set: Some("performance".into()),
            required_by: vec![],
            dependencies: vec![LockDep {
                project_id: "P7dR8mSH".into(),
                kind: DependencyKind::Required,
            }],
        }
    }

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("mods.lock.toml");
        assert!(ModsLock::load(&p).unwrap().entries.is_empty());
        let mut l = ModsLock::default();
        l.upsert(entry("a", "a.jar"));
        l.upsert(entry("b", "b.jar"));
        l.upsert(entry("a", "a2.jar"));
        assert_eq!(l.entries.len(), 2);
        l.save(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("[[entry]]"), "{text}");
        let back = ModsLock::load(&p).unwrap();
        assert_eq!(back, l);
        assert_eq!(
            back.find(SourceId::Modrinth, "a").unwrap().filename,
            "a2.jar"
        );
        assert!(back.find_file(Kind::Mod, "b.jar.disabled").is_some());
    }

    #[test]
    fn problems() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = ModsLock::default();
        l.upsert(entry("a", "a.jar")); // requires P7dR8mSH (missing)
        let mut b = entry("P7dR8mSH", "fapi.jar");
        b.dependencies = vec![LockDep {
            project_id: "a".into(),
            kind: DependencyKind::Incompatible,
        }];
        b.enabled = false;
        l.upsert(b);
        std::fs::create_dir_all(dir.path().join("mods")).unwrap();
        std::fs::write(dir.path().join("mods/a.jar"), b"x").unwrap();
        let p = l.problems(dir.path());
        assert!(p.contains(&LockProblem::FileMissing {
            filename: "fapi.jar".into()
        }));
        assert!(p.contains(&LockProblem::MissingDependency {
            mod_: "Thing".into(),
            dependency: "Thing".into(),
            disabled: true
        }));
        assert_eq!(p.len(), 2, "{p:?}");
    }
}
