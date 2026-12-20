//! Fabric + Quilt: the meta API serves a ready launcher profile
//! (version JSON with `inheritsFrom`), we only store it.

use super::LoaderVersion;
use crate::error::{Error, Result};
use crate::net;
use crate::paths::Paths;
use crate::util;
use serde::Deserialize;

pub const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
pub const QUILT_META: &str = "https://meta.quiltmc.org/v3";

#[derive(Deserialize)]
struct Entry {
    loader: LoaderInfo,
}

#[derive(Deserialize)]
struct LoaderInfo {
    version: String,
    #[serde(default)]
    stable: Option<bool>,
}

fn convert(entries: Vec<Entry>) -> Vec<LoaderVersion> {
    let mut out: Vec<LoaderVersion> = entries
        .into_iter()
        .map(|e| {
            let stable = e.loader.stable.unwrap_or_else(|| {
                let v = e.loader.version.to_ascii_lowercase();
                !(v.contains("beta") || v.contains("alpha") || v.contains("pre") || v.contains("rc"))
            });
            LoaderVersion {
                version: e.loader.version,
                stable,
            }
        })
        .collect();
    // Quilt's meta is not sorted; sort newest first for both.
    out.sort_by(|a, b| util::compare_versions(&b.version, &a.version));
    out
}

pub async fn fabric_versions(mc: &str) -> Result<Vec<LoaderVersion>> {
    Ok(convert(net::get_json(&format!("{FABRIC_META}/versions/loader/{mc}")).await?))
}

pub async fn quilt_versions(mc: &str) -> Result<Vec<LoaderVersion>> {
    Ok(convert(net::get_json(&format!("{QUILT_META}/versions/loader/{mc}")).await?))
}

/// Fetch the profile JSON and store it as `meta/versions/<id>/<id>.json`.
/// Skips the download when the file already exists.
pub async fn install(paths: &Paths, quilt: bool, mc: &str, loader_version: &str, id: &str) -> Result<()> {
    let path = paths.version_json(id);
    if path.is_file() {
        return Ok(());
    }
    let base = if quilt { QUILT_META } else { FABRIC_META };
    let url = format!("{base}/versions/loader/{mc}/{loader_version}/profile/json");
    let mut v: serde_json::Value = net::get_json(&url).await?;
    let obj = v
        .as_object_mut()
        .ok_or_else(|| Error::Loader(format!("bad profile from {url}")))?;
    obj.insert("id".into(), id.into());
    obj.insert("inheritsFrom".into(), mc.into());
    util::write_atomic(&path, &serde_json::to_vec_pretty(&v)?)?;
    Ok(())
}
