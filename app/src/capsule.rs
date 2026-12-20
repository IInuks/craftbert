//! Time capsule (cb-core snapshots) in the UI's shapes.

use crate::backend::Backend;
use crate::error::ApiResult;
use crate::util;
use cb_core::snapshot::{self, Change, SnapshotInfo};
use serde_json::{json, Value};

fn is_mod_file(path: &str) -> bool {
    path.starts_with("minecraft/mods/") && (path.ends_with(".jar") || path.ends_with(".jar.disabled"))
}

/// Path relative to the instance dir → relative to the game dir (instance files stay as they are).
fn game_rel(path: &str) -> String {
    path.strip_prefix("minecraft/").unwrap_or(path).to_string()
}

impl Backend {
    fn snapshot_json(&self, inst: &str, info: &SnapshotInfo) -> Value {
        let mods = snapshot::load(&self.paths, inst, &info.id)
            .map(|s| s.files.keys().filter(|k| is_mod_file(k)).count())
            .unwrap_or(0);
        json!({
            "id": info.id,
            "created": util::iso(info.created),
            "reason": info.label,
            "mods_count": mods,
            "size": info.total_size,
        })
    }

    /// Automatic snapshot before a change ("Vor Installation: …").
    pub fn capsule(&self, inst: &str, reason: &str) -> ApiResult<Value> {
        let info = snapshot::create(&self.paths, inst, reason)?;
        Ok(self.snapshot_json(inst, &info))
    }

    pub fn snapshot_list(&self, id: &str) -> ApiResult<Vec<Value>> {
        self.instance_get(id)?;
        Ok(snapshot::list(&self.paths, id)?.iter().map(|i| self.snapshot_json(id, i)).collect())
    }

    pub fn snapshot_create(&self, id: &str, label: Option<&str>) -> ApiResult<Value> {
        let label = label.map(str::trim).filter(|l| !l.is_empty()).unwrap_or("Von Hand gesichert");
        self.capsule(id, label)
    }

    pub fn snapshot_restore(&self, id: &str, snap: &str) -> ApiResult<()> {
        self.ensure_not_running(id, "eine Sicherung zurückholst")?;
        let s = snapshot::load(&self.paths, id, snap)?;
        let when = chrono::DateTime::from_timestamp(s.info.created, 0)
            .map(|t| t.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string())
            .unwrap_or_default();
        snapshot::create(&self.paths, id, &format!("Vor Wiederherstellung ({when})"))?;
        snapshot::restore(&self.paths, id, snap)?;
        self.updates.lock().unwrap().remove(id);
        self.emit("mods_changed", json!({"instance_id": id}));
        self.instances_changed();
        Ok(())
    }

    pub fn snapshot_diff(&self, id: &str, from: &str, to: Option<&str>) -> ApiResult<Value> {
        let entries = snapshot::diff(&self.paths, id, from, to)?;
        let (mut added, mut removed, mut changed) = (vec![], vec![], vec![]);
        for e in entries {
            let p = game_rel(&e.path);
            match e.change {
                Change::Added => added.push(Value::String(p)),
                Change::Removed => removed.push(Value::String(p)),
                Change::Changed => {
                    let summary = match (e.old_size, e.new_size) {
                        (Some(a), Some(b)) if a != b => format!("{} → {}", util::fmt_bytes(a), util::fmt_bytes(b)),
                        _ => "Inhalt geändert".to_string(),
                    };
                    changed.push(json!({"path": p, "summary": summary}));
                }
            }
        }
        Ok(json!({"from": from, "to": to, "added": added, "removed": removed, "changed": changed}))
    }
}

#[cfg(test)]
mod tests {
    use crate::backend::testutil::backend;
    use serde_json::json;

    #[test]
    fn create_diff_restore() {
        let (_d, host, b) = backend();
        let i = b
            .instance_create(serde_json::from_value(json!({"name": "F", "mc_version": "1.21.4", "loader": {"kind": "fabric", "version": "0.16.10"}})).unwrap())
            .unwrap();
        let id = i["id"].as_str().unwrap();
        let mods = b.paths.game_dir(id).join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("a.jar"), b"aaaa").unwrap();
        let s = b.snapshot_create(id, None).unwrap();
        assert_eq!(s["reason"], "Von Hand gesichert");
        assert_eq!(s["mods_count"], 1);
        std::fs::write(mods.join("b.jar"), b"b").unwrap();
        std::fs::remove_file(mods.join("a.jar")).unwrap();
        let d = b.snapshot_diff(id, s["id"].as_str().unwrap(), None).unwrap();
        assert_eq!(d["added"], json!(["mods/b.jar"]));
        assert_eq!(d["removed"], json!(["mods/a.jar"]));
        b.snapshot_restore(id, s["id"].as_str().unwrap()).unwrap();
        assert!(mods.join("a.jar").is_file());
        assert!(!mods.join("b.jar").exists());
        let list = b.snapshot_list(id).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0]["reason"].as_str().unwrap().starts_with("Vor Wiederherstellung"));
        assert_eq!(host.events_named("mods_changed").len(), 1);
    }
}
