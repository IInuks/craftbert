//! Building blocks: named, version-independent mod sets (`sets.toml`) that can be
//! applied to several instances. Lock entries remember their set (`LockEntry::set`), so
//! re-applying a changed set adds new members and removes dropped ones.

use crate::error::{Error, IoCtx, Result};
use crate::lock::ModsLock;
use crate::mods::Mods;
use crate::resolve::{InstallPlan, ResolveRequest};
use crate::types::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SETS_FILE: &str = "sets.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetItem {
    pub source: SourceId,
    pub project_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModSet {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "item")]
    pub items: Vec<SetItem>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SetsFile {
    #[serde(default, rename = "set")]
    sets: Vec<ModSet>,
}

/// `sets.toml` in a folder chosen by the app (e.g. the data dir).
#[derive(Debug, Clone)]
pub struct SetStore {
    path: PathBuf,
}

impl SetStore {
    pub fn open(dir: impl AsRef<Path>) -> Self {
        SetStore {
            path: dir.as_ref().join(SETS_FILE),
        }
    }

    fn read(&self) -> Result<SetsFile> {
        match std::fs::read_to_string(&self.path) {
            Ok(s) => Ok(toml::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SetsFile::default()),
            Err(e) => Err(e).ctx(&self.path),
        }
    }

    fn write(&self, f: &SetsFile) -> Result<()> {
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d).ctx(d)?;
        }
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(f)?).ctx(&tmp)?;
        std::fs::rename(&tmp, &self.path).ctx(&self.path)
    }

    pub fn list(&self) -> Result<Vec<ModSet>> {
        Ok(self.read()?.sets)
    }

    pub fn get(&self, name: &str) -> Result<ModSet> {
        self.read()?
            .sets
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| Error::NotFound(format!("set {name}")))
    }

    /// Inserts or replaces (by name).
    pub fn save(&self, set: ModSet) -> Result<()> {
        let mut f = self.read()?;
        match f.sets.iter_mut().find(|s| s.name == set.name) {
            Some(s) => *s = set,
            None => f.sets.push(set),
        }
        self.write(&f)
    }

    pub fn delete(&self, name: &str) -> Result<bool> {
        let mut f = self.read()?;
        let before = f.sets.len();
        f.sets.retain(|s| s.name != name);
        let changed = f.sets.len() != before;
        if changed {
            self.write(&f)?;
        }
        Ok(changed)
    }
}

impl ModSet {
    /// A set from the user-chosen (not dependency) source-backed entries of a lock.
    pub fn from_lock(name: impl Into<String>, lock: &ModsLock) -> ModSet {
        ModSet {
            name: name.into(),
            description: String::new(),
            items: lock
                .entries
                .iter()
                .filter(|e| e.source != SourceId::Local && e.required_by.is_empty())
                .map(|e| SetItem {
                    source: e.source,
                    project_id: e.project_id.clone(),
                    title: e.title.clone(),
                    slug: e.slug.clone(),
                    kind: e.kind,
                })
                .collect(),
        }
    }

    pub fn contains(&self, source: SourceId, project_id: &str) -> bool {
        self.items
            .iter()
            .any(|i| i.source == source && i.project_id == project_id)
    }
}

/// Names of the sets used in a lock (to re-apply them after a set changed).
pub fn sets_in_lock(lock: &ModsLock) -> Vec<String> {
    let mut v: Vec<String> = lock.entries.iter().filter_map(|e| e.set.clone()).collect();
    v.sort();
    v.dedup();
    v
}

impl Mods {
    /// Plan that brings the target in line with the set: installs missing members
    /// (tagged with the set name) and removes entries of this set that are no longer
    /// members. Installed members are not upgraded here (use `check_updates`).
    pub async fn plan_set(&self, target: &Target, set: &ModSet) -> Result<InstallPlan> {
        let lock = ModsLock::load(&target.lock_path)?;
        let reqs: Vec<ResolveRequest> = set
            .items
            .iter()
            .filter(|i| lock.find(i.source, &i.project_id).is_none())
            .map(|i| ResolveRequest::new(i.source, &i.project_id))
            .collect();
        let mut plan = if reqs.is_empty() {
            InstallPlan::default()
        } else {
            self.resolve_with_lock(target, &lock, &reqs).await?
        };
        plan.set = Some(set.name.clone());
        plan.remove = lock
            .entries
            .iter()
            .filter(|e| {
                e.set.as_deref() == Some(set.name.as_str())
                    && !set.contains(e.source, &e.project_id)
            })
            .cloned()
            .collect();
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock::LockEntry;

    #[test]
    fn store_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let st = SetStore::open(dir.path());
        assert!(st.list().unwrap().is_empty());
        let mut s = ModSet {
            name: "performance".into(),
            description: "fast".into(),
            items: vec![SetItem {
                source: SourceId::Modrinth,
                project_id: "AANobbMI".into(),
                title: "Sodium".into(),
                slug: "sodium".into(),
                kind: Kind::Mod,
            }],
        };
        st.save(s.clone()).unwrap();
        s.description = "faster".into();
        st.save(s.clone()).unwrap();
        assert_eq!(st.list().unwrap(), vec![s.clone()]);
        assert_eq!(st.get("performance").unwrap(), s);
        assert!(st.delete("performance").unwrap());
        assert!(st.get("performance").is_err());
    }

    #[tokio::test]
    async fn plan_set_removes_dropped_members() {
        let dir = tempfile::tempdir().unwrap();
        let t = Target::new(dir.path(), "1.21.4", LoaderKind::Fabric, None);
        let mut lock = ModsLock::default();
        for (pid, set) in [("a", Some("perf")), ("b", Some("perf")), ("c", None)] {
            lock.upsert(LockEntry {
                source: SourceId::Modrinth,
                project_id: pid.into(),
                version_id: "v".into(),
                version_number: String::new(),
                title: pid.into(),
                slug: pid.into(),
                filename: format!("{pid}.jar"),
                kind: Kind::Mod,
                hashes: Default::default(),
                url: None,
                enabled: true,
                set: set.map(String::from),
                required_by: vec![],
                dependencies: vec![],
            });
        }
        lock.save(&t.lock_path).unwrap();
        assert_eq!(sets_in_lock(&lock), vec!["perf".to_string()]);
        let set = ModSet {
            name: "perf".into(),
            description: String::new(),
            items: vec![SetItem {
                source: SourceId::Modrinth,
                project_id: "a".into(),
                title: String::new(),
                slug: String::new(),
                kind: Kind::Mod,
            }],
        };
        // all members installed → no network needed
        let plan = Mods::new(Default::default())
            .plan_set(&t, &set)
            .await
            .unwrap();
        assert!(plan.items.is_empty());
        assert_eq!(plan.remove.len(), 1);
        assert_eq!(plan.remove[0].project_id, "b");
        assert_eq!(ModSet::from_lock("x", &lock).items.len(), 3);
    }
}
