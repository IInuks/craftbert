//! `prepare`: everything needed to start an instance (version JSON, Java,
//! client jar, libraries, natives, assets, loader).

use crate::error::{Error, IoCtx, Result};
use crate::instance::{Instance, LoaderKind};
use crate::java;
use crate::loaders;
use crate::net::{self, DownloadTask, Verify};
use crate::paths::Paths;
use crate::progress::{Progress, ProgressFn, Stage};
use crate::util;
use crate::versions::{self, Features, ResolvedLib, VersionJson};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const RESOURCES_URL: &str = "https://resources.download.minecraft.net";

/// Result of [`prepare`].
#[derive(Debug, Clone)]
pub struct Prepared {
    /// Version id under `meta/versions` (loader profile id or mc version).
    pub version_id: String,
    /// Fully merged version JSON.
    pub version: VersionJson,
    /// Java executable to use.
    pub java: PathBuf,
}

/// Version id of an instance (with its loader).
pub fn version_id(inst: &Instance) -> String {
    loaders::version_id(&inst.mc_version, &inst.loader)
}

/// Resolve an empty loader version to the newest stable one.
/// Returns true when the instance was changed (caller should save it).
pub async fn resolve_loader_version(inst: &mut Instance) -> Result<bool> {
    if inst.loader.kind == LoaderKind::Vanilla || !inst.loader.version.is_empty() {
        return Ok(false);
    }
    inst.loader.version = loaders::latest(inst.loader.kind, &inst.mc_version).await?;
    Ok(true)
}

/// Java to use for a version: the instance's custom path, else the Mojang runtime
/// (installed if needed).
pub async fn ensure_java(paths: &Paths, inst: &Instance, version: &VersionJson, progress: &ProgressFn) -> Result<PathBuf> {
    if let Some(j) = &inst.java {
        if j.is_file() {
            return Ok(j.clone());
        }
        return Err(Error::Java(format!("custom java not found: {}", j.display())));
    }
    let (component, _) = java::requirement(version);
    java::install_runtime(paths, &component, progress).await
}

/// Prepare an instance for launch: downloads/installs everything missing.
/// Saves the instance if its loader version had to be resolved.
pub async fn prepare(paths: &Paths, inst: &mut Instance, progress: &ProgressFn) -> Result<Prepared> {
    progress(Progress::stage(Stage::Metadata, Some(inst.mc_version.clone())));
    if resolve_loader_version(inst).await? {
        inst.save(paths)?;
    }
    let manifest = versions::manifest_cached(paths).await.ok();
    versions::fetch_version_json(paths, manifest.as_ref(), &inst.mc_version).await?;
    let vanilla = versions::load_version(paths, &inst.mc_version)?;
    let java = ensure_java(paths, inst, &vanilla, progress).await?;
    download_version_files(paths, &vanilla, progress).await?;

    let id = version_id(inst);
    let lv = inst.loader.version.clone();
    let mc = inst.mc_version.clone();
    match inst.loader.kind {
        LoaderKind::Vanilla => {}
        LoaderKind::Fabric | LoaderKind::Quilt => {
            progress(Progress::stage(Stage::Loader, Some(id.clone())));
            loaders::fabric::install(paths, inst.loader.kind == LoaderKind::Quilt, &mc, &lv, &id).await?;
        }
        LoaderKind::Forge | LoaderKind::NeoForge => {
            loaders::forge::install(paths, inst.loader.kind == LoaderKind::NeoForge, &mc, &lv, &id, &java, progress)
                .await?;
        }
    }
    let version = versions::load_version(paths, &id)?;
    if id != inst.mc_version {
        download_libraries(paths, &version, progress).await?;
    }
    extract_natives(paths, &version)?;
    progress(Progress::stage(Stage::Done, None));
    Ok(Prepared {
        version_id: id,
        version,
        java,
    })
}

/// Client jar, libraries, natives and assets of a (merged) version.
pub async fn download_version_files(paths: &Paths, v: &VersionJson, progress: &ProgressFn) -> Result<()> {
    if let Some(client) = v.downloads.as_ref().and_then(|d| d.get("client")) {
        let t = DownloadTask::new(&client.url, paths.version_jar(v.client_jar_id()))
            .sha1(client.sha1.clone())
            .size(client.size);
        net::download_all(vec![t], Stage::Client, Verify::Hash, progress).await?;
    }
    download_libraries(paths, v, progress).await?;
    download_assets(paths, v, progress).await?;
    Ok(())
}

fn lib_tasks(paths: &Paths, libs: &[ResolvedLib]) -> Vec<DownloadTask> {
    libs.iter()
        .filter_map(|l| {
            let url = l.url.as_ref()?;
            Some(DownloadTask::new(url, l.full_path(paths)).sha1(l.sha1.clone()).size(l.size))
        })
        .collect()
}

pub async fn download_libraries(paths: &Paths, v: &VersionJson, progress: &ProgressFn) -> Result<()> {
    let libs = v.resolved_libraries(&Features::default());
    net::download_all(lib_tasks(paths, &libs), Stage::Libraries, Verify::Hash, progress).await
}

/// Asset index (`assets/indexes/<id>.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndex {
    pub objects: HashMap<String, AssetObject>,
    #[serde(default, rename = "virtual")]
    pub is_virtual: bool,
    #[serde(default)]
    pub map_to_resources: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetObject {
    pub hash: String,
    pub size: u64,
}

pub fn asset_object_path(paths: &Paths, hash: &str) -> PathBuf {
    paths.assets().join("objects").join(&hash[..2]).join(hash)
}

pub fn load_asset_index(paths: &Paths, id: &str) -> Result<AssetIndex> {
    let p = paths.assets().join("indexes").join(format!("{id}.json"));
    Ok(serde_json::from_slice(&std::fs::read(&p).at(&p)?)?)
}

pub async fn download_assets(paths: &Paths, v: &VersionJson, progress: &ProgressFn) -> Result<()> {
    let Some(ai) = &v.asset_index else {
        return Ok(());
    };
    let index_path = paths.assets().join("indexes").join(format!("{}.json", ai.id));
    let t = DownloadTask::new(&ai.url, &index_path).sha1(ai.sha1.clone()).size(ai.size);
    net::download_all(vec![t], Stage::Assets, Verify::Hash, progress).await?;
    let index = load_asset_index(paths, &ai.id)?;
    let tasks = index
        .objects
        .values()
        .map(|o| {
            DownloadTask::new(
                format!("{RESOURCES_URL}/{}/{}", &o.hash[..2], o.hash),
                asset_object_path(paths, &o.hash),
            )
            .sha1(Some(o.hash.clone()))
            .size(Some(o.size))
        })
        .collect();
    net::download_all(tasks, Stage::Assets, Verify::Size, progress).await?;
    if index.is_virtual {
        let base = paths.assets().join("virtual").join(&ai.id);
        copy_assets_to(paths, &index, &base)?;
    }
    Ok(())
}

/// Copy assets by name into `dir` (legacy virtual / `map_to_resources`).
pub fn copy_assets_to(paths: &Paths, index: &AssetIndex, dir: &Path) -> Result<()> {
    for (name, o) in &index.objects {
        let to = dir.join(name);
        if to.metadata().map(|m| m.len() == o.size).unwrap_or(false) {
            continue;
        }
        util::ensure_parent(&to)?;
        let from = asset_object_path(paths, &o.hash);
        if std::fs::hard_link(&from, &to).is_err() {
            std::fs::copy(&from, &to).at(&to)?;
        }
    }
    Ok(())
}

/// Extract legacy natives (libraries with a `natives` map) into
/// `meta/natives/<version-id>`. Modern versions (LWJGL 3.3+) have none;
/// LWJGL extracts its own natives at runtime into the same dir.
pub fn extract_natives(paths: &Paths, v: &VersionJson) -> Result<PathBuf> {
    let dir = paths.natives(&v.id);
    std::fs::create_dir_all(&dir).at(&dir)?;
    for lib in v.resolved_libraries(&Features::default()).into_iter().filter(|l| l.native) {
        let jar = lib.full_path(paths);
        let file = std::fs::File::open(&jar).at(&jar)?;
        let mut zip = zip::ZipArchive::new(file)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let Some(name) = entry.enclosed_name() else { continue };
            let name_s = name.to_string_lossy().replace('\\', "/");
            if name_s.starts_with("META-INF/") || lib.exclude.iter().any(|e| name_s.starts_with(e.as_str())) {
                continue;
            }
            let out = dir.join(&name);
            if out.metadata().map(|m| m.len() == entry.size()).unwrap_or(false) {
                continue;
            }
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            util::write_atomic(&out, &buf)?;
        }
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Loader;

    #[test]
    fn natives_extraction() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let jar = paths.libraries().join("n/natives.jar");
        util::ensure_parent(&jar).unwrap();
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("liblwjgl.so", o).unwrap();
            w.write_all(b"so").unwrap();
            w.start_file("META-INF/MANIFEST.MF", o).unwrap();
            w.write_all(b"m").unwrap();
            w.start_file("skip/me.txt", o).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        let os = versions::os_name();
        let v: VersionJson = serde_json::from_str(&format!(
            r#"{{"id":"old","libraries":[{{"name":"a:b:1","natives":{{"{os}":"natives-{os}"}},"extract":{{"exclude":["skip/"]}},
               "downloads":{{"classifiers":{{"natives-{os}":{{"path":"n/natives.jar","url":"u"}}}}}}}}]}}"#
        ))
        .unwrap();
        let out = extract_natives(&paths, &v).unwrap();
        assert_eq!(std::fs::read(out.join("liblwjgl.so")).unwrap(), b"so");
        assert!(!out.join("META-INF").exists());
        assert!(!out.join("skip/me.txt").exists());
    }

    #[test]
    fn ids() {
        let i = Instance::new("x", "X", "1.21.4", Loader::new(LoaderKind::Quilt, "0.27.1"));
        assert_eq!(version_id(&i), "quilt-loader-0.27.1-1.21.4");
    }
}
