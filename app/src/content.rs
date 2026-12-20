//! News (Mojang's launcher patch notes) and play statistics.

use crate::backend::Backend;
use crate::error::ApiResult;
use crate::game::load_sessions;
use crate::util;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const NEWS_URL: &str = "https://launchercontent.mojang.com/v2/javaPatchNotes.json";
const NEWS_TTL: Duration = Duration::from_secs(30 * 60);

/// Mojang patch notes JSON → `news_list` items (newest 15).
pub fn news_from_patch_notes(v: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for e in v["entries"].as_array().into_iter().flatten().take(15) {
        let kind = match e["type"].as_str() {
            Some("release") => "release",
            _ => "snapshot",
        };
        let version = e["version"].as_str().unwrap_or_default();
        let body = e["shortText"].as_str().unwrap_or_default().replace("\r\n", "\n");
        out.push(json!({
            "id": e["id"].as_str().unwrap_or(version),
            "kind": kind,
            "version": version,
            "title": e["title"].as_str().unwrap_or(version),
            "date": e["date"].as_str().unwrap_or_default(),
            "body": body.trim(),
            "url": if kind == "release" && !version.is_empty() {
                Some(format!("https://minecraft.wiki/w/Java_Edition_{version}"))
            } else {
                None
            },
        }));
    }
    out
}

impl Backend {
    pub async fn news_list(&self) -> ApiResult<Value> {
        let mut cache = self.news_cache.lock().await;
        if let Some((t, v)) = cache.as_ref() {
            if t.elapsed() < NEWS_TTL {
                return Ok(v.clone());
            }
        }
        let cache_file = self.paths.meta().join("news.json");
        let fetched = async {
            let r = reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .user_agent(concat!("craftbert/", env!("CARGO_PKG_VERSION")))
                .build()?
                .get(NEWS_URL)
                .send()
                .await?
                .error_for_status()?;
            r.json::<Value>().await
        }
        .await;
        let raw = match fetched {
            Ok(v) => {
                let _ = util::write_json(&cache_file, &v);
                v
            }
            Err(e) => {
                tracing::warn!("news: {e}");
                util::read_json(&cache_file).ok().flatten().unwrap_or(json!({}))
            }
        };
        let list = Value::Array(news_from_patch_notes(&raw));
        *cache = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    pub fn stats_get(&self) -> ApiResult<Value> {
        let instances = self.store().list()?;
        let sessions = load_sessions(self.root());
        let mut count: HashMap<&str, usize> = HashMap::new();
        for (id, _, _) in &sessions {
            *count.entry(id.as_str()).or_default() += 1;
        }
        let today = chrono::Local::now().date_naive();
        let mut days: Vec<(chrono::NaiveDate, u64)> = (0..14).rev().map(|i| (today - chrono::Days::new(i), 0)).collect();
        for (_, start, secs) in &sessions {
            if let Some(t) = chrono::DateTime::from_timestamp(*start, 0) {
                let d = t.with_timezone(&chrono::Local).date_naive();
                if let Some(slot) = days.iter_mut().find(|(x, _)| *x == d) {
                    slot.1 += secs;
                }
            }
        }
        Ok(json!({
            "total_playtime_s": instances.iter().map(|i| i.playtime_s).sum::<u64>(),
            "instances": instances.iter().map(|i| json!({
                "id": i.id, "name": i.name, "playtime_s": i.playtime_s,
                "sessions": count.get(i.id.as_str()).copied().unwrap_or(0),
                "last_played": i.last_played.map(util::iso),
            })).collect::<Vec<_>>(),
            "days": days.iter().map(|(d, s)| json!({"date": d.format("%Y-%m-%d").to_string(), "seconds": s})).collect::<Vec<_>>(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testutil::backend;

    #[test]
    fn patch_notes_mapping() {
        let v = json!({"version": 1, "entries": [
            {"title": "Minecraft: Java Edition 26.4.1", "version": "26.4.1", "type": "release", "id": "26-4-1", "date": "2026-12-17T14:36:40.000Z", "shortText": "a\r\nb"},
            {"title": "RC 4", "version": "26.4.1-rc-4", "type": "snapshot", "id": "rc4", "date": "2026-12-16T13:12:00.000Z", "shortText": "x"}
        ]});
        let n = news_from_patch_notes(&v);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0]["kind"], "release");
        assert_eq!(n[0]["body"], "a\nb");
        assert_eq!(n[0]["url"], "https://minecraft.wiki/w/Java_Edition_26.4.1");
        assert_eq!(n[1]["kind"], "snapshot");
        assert_eq!(n[1]["url"], Value::Null);
    }

    #[test]
    fn stats_from_sessions() {
        let (_d, _h, b) = backend();
        let i = b
            .instance_create(serde_json::from_value(json!({"name": "S", "mc_version": "1.21.4", "loader": {"kind": "vanilla"}})).unwrap())
            .unwrap();
        let id = i["id"].as_str().unwrap();
        b.store().add_playtime(id, 120, util::now_unix()).unwrap();
        crate::game::record_session(b.root(), id, util::now_unix(), 120).unwrap();
        let s = b.stats_get().unwrap();
        assert_eq!(s["total_playtime_s"], 120);
        assert_eq!(s["instances"][0]["sessions"], 1);
        let days = s["days"].as_array().unwrap();
        assert_eq!(days.len(), 14);
        assert_eq!(days[13]["seconds"], 120);
    }
}
