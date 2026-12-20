//! Modpacks: import `.mrpack` and CurseForge zips, export `.mrpack`.

use crate::curseforge::kind_for_class;
use crate::error::{Error, IoCtx, Result};
use crate::hash::hash_bytes;
use crate::install::{download_verified, Progress, ProgressFn};
use crate::lock::{LockEntry, ModsLock};
use crate::modrinth::parse_cdn_url;
use crate::mods::Mods;
use crate::resolve::ManualDownload;
use crate::source::ModSource;
use crate::types::*;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackFormat {
    Mrpack,
    #[serde(rename = "curseforge")]
    CurseForge,
}

/// What the manager needs to create the instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackInfo {
    pub format: PackFormat,
    pub name: String,
    pub version: String,
    pub summary: Option<String>,
    pub author: Option<String>,
    pub mc_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    /// Number of files to download.
    pub file_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportOptions {
    /// Install files marked optional for the client (mrpack `env.client = optional`).
    pub include_optional: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions {
            include_optional: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub info: PackInfo,
    pub downloaded: usize,
    pub overrides: usize,
    /// CurseForge files that must be downloaded by hand.
    pub manual: Vec<ManualDownload>,
    /// Skipped files (server-only / optional not chosen).
    pub skipped: Vec<String>,
}

// ---- mrpack format ----

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrIndex {
    pub format_version: u32,
    pub game: String,
    pub version_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub files: Vec<MrIndexFile>,
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrIndexFile {
    pub path: String,
    pub hashes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<MrEnv>,
    pub downloads: Vec<String>,
    pub file_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MrEnv {
    pub client: String,
    pub server: String,
}

// ---- CurseForge manifest ----

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfManifest {
    minecraft: CfMinecraft,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    files: Vec<CfManifestFile>,
    #[serde(default = "default_overrides")]
    overrides: String,
}

fn default_overrides() -> String {
    "overrides".into()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfMinecraft {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<CfModLoader>,
}

#[derive(Debug, Deserialize)]
struct CfModLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfManifestFile {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
    #[serde(default = "yes")]
    required: bool,
}

fn yes() -> bool {
    true
}

/// Validates a relative archive path (no absolute paths, no `..`).
pub fn safe_rel_path(p: &str) -> Result<PathBuf> {
    let path = Path::new(p);
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return Err(Error::UnsafePath(p.to_string())),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(Error::UnsafePath(p.to_string()));
    }
    Ok(out)
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>> {
    let f = std::fs::File::open(path).ctx(path)?;
    Ok(zip::ZipArchive::new(f)?)
}

fn read_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<Option<Vec<u8>>> {
    match zip.by_name(name) {
        Ok(mut f) => {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).ctx(name)?;
            Ok(Some(buf))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

enum Parsed {
    Mr(MrIndex),
    Cf(CfManifest),
}

fn parse_pack(path: &Path) -> Result<Parsed> {
    let mut zip = open_zip(path)?;
    if let Some(b) = read_entry(&mut zip, "modrinth.index.json")? {
        return Ok(Parsed::Mr(serde_json::from_slice(&b)?));
    }
    if let Some(b) = read_entry(&mut zip, "manifest.json")? {
        return Ok(Parsed::Cf(serde_json::from_slice(&b)?));
    }
    Err(Error::InvalidPack(
        "neither modrinth.index.json nor manifest.json found".into(),
    ))
}

fn mr_info(idx: &MrIndex) -> Result<PackInfo> {
    let mc = idx
        .dependencies
        .get("minecraft")
        .ok_or_else(|| Error::InvalidPack("no minecraft dependency".into()))?;
    let mut loader = LoaderKind::Vanilla;
    let mut loader_version = None;
    for (k, l) in [
        ("fabric-loader", LoaderKind::Fabric),
        ("quilt-loader", LoaderKind::Quilt),
        ("neoforge", LoaderKind::NeoForge),
        ("forge", LoaderKind::Forge),
    ] {
        if let Some(v) = idx.dependencies.get(k) {
            loader = l;
            loader_version = Some(v.clone());
            break;
        }
    }
    Ok(PackInfo {
        format: PackFormat::Mrpack,
        name: idx.name.clone(),
        version: idx.version_id.clone(),
        summary: idx.summary.clone(),
        author: None,
        mc_version: mc.clone(),
        loader,
        loader_version,
        file_count: idx.files.len(),
    })
}

fn cf_info(m: &CfManifest) -> PackInfo {
    let ml = m
        .minecraft
        .mod_loaders
        .iter()
        .find(|l| l.primary)
        .or(m.minecraft.mod_loaders.first());
    let (loader, loader_version) = match ml.and_then(|l| l.id.split_once('-')) {
        Some((name, ver)) => (
            LoaderKind::from_name(name).unwrap_or_default(),
            Some(ver.to_string()),
        ),
        None => (LoaderKind::Vanilla, None),
    };
    PackInfo {
        format: PackFormat::CurseForge,
        name: m.name.clone(),
        version: m.version.clone(),
        summary: None,
        author: m.author.clone(),
        mc_version: m.minecraft.version.clone(),
        loader,
        loader_version,
        file_count: m.files.len(),
    }
}

/// Reads pack metadata without installing anything.
pub fn inspect_pack(path: &Path) -> Result<PackInfo> {
    Ok(match parse_pack(path)? {
        Parsed::Mr(i) => mr_info(&i)?,
        Parsed::Cf(m) => cf_info(&m),
    })
}

/// Extracts `<prefix>/...` entries into the game dir. Returns (count, lock entries for
/// files in content folders).
fn extract_overrides(
    pack: &Path,
    prefixes: &[String],
    game_dir: &Path,
) -> Result<(usize, Vec<LockEntry>)> {
    let mut zip = open_zip(pack)?;
    let mut count = 0;
    let mut entries = Vec::new();
    for prefix in prefixes {
        let pre = format!("{}/", prefix.trim_end_matches('/'));
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            let name = f.name().to_string();
            let Some(rel) = name.strip_prefix(&pre) else {
                continue;
            };
            if rel.is_empty() || f.is_dir() {
                continue;
            }
            let rel_path = safe_rel_path(rel)?;
            let dest = game_dir.join(&rel_path);
            if let Some(d) = dest.parent() {
                std::fs::create_dir_all(d).ctx(d)?;
            }
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).ctx(&dest)?;
            std::fs::write(&dest, &buf).ctx(&dest)?;
            count += 1;
            let rel_s = rel_path.to_string_lossy().replace('\\', "/");
            if let Some(kind) = Kind::from_folder(&rel_s) {
                if rel_path.components().count() == 2 {
                    let h = hash_bytes(&buf);
                    let filename = rel_path.file_name().unwrap().to_string_lossy().to_string();
                    let (filename, enabled) =
                        match filename.strip_suffix(crate::lock::DISABLED_SUFFIX) {
                            Some(b) => (b.to_string(), false),
                            None => (filename, true),
                        };
                    entries.push(local_entry(filename, kind, h, enabled));
                }
            }
        }
    }
    Ok((count, entries))
}

fn local_entry(
    filename: String,
    kind: Kind,
    h: crate::source::LocalHashes,
    enabled: bool,
) -> LockEntry {
    LockEntry {
        source: SourceId::Local,
        project_id: String::new(),
        version_id: String::new(),
        version_number: String::new(),
        title: String::new(),
        slug: String::new(),
        filename,
        kind,
        hashes: Hashes {
            sha1: Some(h.sha1),
            sha512: Some(h.sha512),
            murmur2: Some(h.murmur2),
        },
        url: None,
        enabled,
        set: None,
        required_by: vec![],
        dependencies: vec![],
    }
}

impl Mods {
    /// Downloads the primary file of a (modpack) version into `dir` and returns its path.
    /// Use it before `inspect_pack` / `import_pack` for packs picked in the search.
    pub async fn download_pack(&self, version: &Version, dir: &Path) -> Result<PathBuf> {
        let file = version
            .primary_file()
            .ok_or_else(|| Error::NotFound(format!("file of version {}", version.id)))?;
        let url = file
            .url
            .as_deref()
            .ok_or_else(|| Error::Other(format!("{} needs a manual download", file.filename)))?;
        let dest = dir.join(crate::install::safe_name(&file.filename)?);
        download_verified(&self.http, url, &dest, &file.hashes).await?;
        Ok(dest)
    }

    /// Installs a pack into `target.game_dir` (mc version/loader of `target` are ignored —
    /// create the instance from `inspect_pack` first). Writes `mods.lock.toml`.
    pub async fn import_pack(
        &self,
        pack: &Path,
        target: &Target,
        opts: &ImportOptions,
        progress: ProgressFn<'_>,
    ) -> Result<ImportReport> {
        match parse_pack(pack)? {
            Parsed::Mr(idx) => self.import_mrpack(pack, idx, target, opts, progress).await,
            Parsed::Cf(m) => self.import_cf(pack, m, target, progress).await,
        }
    }

    async fn import_mrpack(
        &self,
        pack: &Path,
        idx: MrIndex,
        target: &Target,
        opts: &ImportOptions,
        progress: ProgressFn<'_>,
    ) -> Result<ImportReport> {
        let info = mr_info(&idx)?;
        let mut skipped = Vec::new();
        let mut jobs = Vec::new();
        let mut seen_paths = std::collections::HashSet::new();
        for f in &idx.files {
            let rel = safe_rel_path(&f.path)?;
            // real packs sometimes list a file twice
            if !seen_paths.insert(rel.clone()) {
                continue;
            }
            let client = f
                .env
                .as_ref()
                .map(|e| e.client.as_str())
                .unwrap_or("required");
            if client == "unsupported" || (client == "optional" && !opts.include_optional) {
                skipped.push(f.path.clone());
                continue;
            }
            if f.downloads.is_empty() {
                return Err(Error::InvalidPack(format!("{} has no download", f.path)));
            }
            jobs.push((f, rel));
        }
        let total = jobs.len();
        let http = &self.http;
        let mut stream = futures::stream::iter(jobs.into_iter().map(|(f, rel)| async move {
            let hashes = Hashes {
                sha1: f.hashes.get("sha1").cloned(),
                sha512: f.hashes.get("sha512").cloned(),
                murmur2: None,
            };
            let dest = target.game_dir.join(&rel);
            let mut last = None;
            for url in &f.downloads {
                match download_verified(http, url, &dest, &hashes).await {
                    Ok(()) => return Ok((f, rel, hashes, url.clone())),
                    Err(e) => last = Some(e),
                }
            }
            Err(last.unwrap())
        }))
        .buffer_unordered(6);
        let mut lock = ModsLock::load(&target.lock_path)?;
        let mut done = 0;
        let mut mr_ids = Vec::new();
        while let Some(r) = stream.next().await {
            let (f, rel, hashes, url) = r?;
            done += 1;
            progress(Progress {
                done,
                total,
                current: f.path.clone(),
            });
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            let Some(kind) = Kind::from_folder(&rel_s) else {
                continue;
            };
            if rel.components().count() != 2 {
                continue;
            }
            let filename = rel.file_name().unwrap().to_string_lossy().to_string();
            let (source, project_id, version_id) = match parse_cdn_url(&url) {
                Some((p, v)) => {
                    mr_ids.push(p.clone());
                    (SourceId::Modrinth, p, v)
                }
                None => (SourceId::Local, String::new(), String::new()),
            };
            lock.upsert(LockEntry {
                source,
                project_id,
                version_id,
                version_number: String::new(),
                title: String::new(),
                slug: String::new(),
                filename,
                kind,
                hashes,
                url: Some(url),
                enabled: true,
                set: None,
                required_by: vec![],
                dependencies: vec![],
            });
        }
        drop(stream);
        // titles/slugs (best effort)
        if let Ok(projects) = self.modrinth.projects(&mr_ids).await {
            for e in &mut lock.entries {
                if let Some(p) = projects
                    .iter()
                    .find(|p| p.id == e.project_id && e.source == SourceId::Modrinth)
                {
                    e.title = p.title.clone();
                    e.slug = p.slug.clone();
                }
            }
        }
        let pack_owned = pack.to_path_buf();
        let game_dir = target.game_dir.clone();
        let (overrides, local) = tokio::task::spawn_blocking(move || {
            extract_overrides(
                &pack_owned,
                &["overrides".into(), "client-overrides".into()],
                &game_dir,
            )
        })
        .await
        .map_err(|e| Error::Other(e.to_string()))??;
        for e in local {
            if lock.find_file(e.kind, &e.filename).is_none() {
                lock.upsert(e);
            }
        }
        lock.save(&target.lock_path)?;
        Ok(ImportReport {
            info,
            downloaded: done,
            overrides,
            manual: vec![],
            skipped,
        })
    }

    async fn import_cf(
        &self,
        pack: &Path,
        m: CfManifest,
        target: &Target,
        progress: ProgressFn<'_>,
    ) -> Result<ImportReport> {
        let info = cf_info(&m);
        let cf = &self.curseforge;
        if !cf.is_enabled() {
            return Err(Error::SourceDisabled("curseforge"));
        }
        let mut skipped = Vec::new();
        let ids: Vec<u64> = m
            .files
            .iter()
            .filter(|f| {
                if !f.required {
                    skipped.push(format!("{}/{}", f.project_id, f.file_id));
                }
                f.required
            })
            .map(|f| f.file_id)
            .collect();
        let files = cf.files(&ids).await?;
        let project_ids: Vec<u64> = files
            .iter()
            .filter_map(|v| v.project_id.parse().ok())
            .collect();
        let projects: HashMap<String, crate::curseforge::CfMod> = cf
            .mods(&project_ids)
            .await?
            .into_iter()
            .map(|p| (p.id.to_string(), p))
            .collect();
        let mut manual = Vec::new();
        let mut jobs = Vec::new();
        for v in &files {
            let Some(file) = v.primary_file() else {
                continue;
            };
            let proj = projects.get(&v.project_id);
            let kind = kind_for_class(proj.and_then(|p| p.class_id));
            let title = proj.map(|p| p.name.clone()).unwrap_or_default();
            if file.url.is_none() {
                manual.push(ManualDownload {
                    source: SourceId::CurseForge,
                    project_id: v.project_id.clone(),
                    title,
                    filename: file.filename.clone(),
                    kind,
                    page_url: proj
                        .map(|p| {
                            format!(
                                "https://www.curseforge.com/minecraft/mc-mods/{}/files/{}",
                                p.slug, v.id
                            )
                        })
                        .unwrap_or_default(),
                });
                continue;
            }
            jobs.push((
                v,
                file,
                kind,
                title,
                proj.map(|p| p.slug.clone()).unwrap_or_default(),
            ));
        }
        let total = jobs.len();
        let http = &self.http;
        let mut stream = futures::stream::iter(jobs.into_iter().map(
            |(v, file, kind, title, slug)| async move {
                let name = crate::install::safe_name(&file.filename)?;
                let dest = target.folder(kind).join(name);
                download_verified(http, file.url.as_deref().unwrap(), &dest, &file.hashes).await?;
                Ok::<_, Error>(LockEntry {
                    source: SourceId::CurseForge,
                    project_id: v.project_id.clone(),
                    version_id: v.id.clone(),
                    version_number: v.version_number.clone(),
                    title,
                    slug,
                    filename: file.filename.clone(),
                    kind,
                    hashes: file.hashes.clone(),
                    url: file.url.clone(),
                    enabled: true,
                    set: None,
                    required_by: vec![],
                    dependencies: vec![],
                })
            },
        ))
        .buffer_unordered(6);
        let mut lock = ModsLock::load(&target.lock_path)?;
        let mut done = 0;
        while let Some(r) = stream.next().await {
            let e = r?;
            done += 1;
            progress(Progress {
                done,
                total,
                current: e.filename.clone(),
            });
            lock.upsert(e);
        }
        drop(stream);
        let pack_owned = pack.to_path_buf();
        let game_dir = target.game_dir.clone();
        let prefix = m.overrides.clone();
        let (overrides, local) = tokio::task::spawn_blocking(move || {
            extract_overrides(&pack_owned, &[prefix], &game_dir)
        })
        .await
        .map_err(|e| Error::Other(e.to_string()))??;
        for e in local {
            if lock.find_file(e.kind, &e.filename).is_none() {
                lock.upsert(e);
            }
        }
        lock.save(&target.lock_path)?;
        Ok(ImportReport {
            info,
            downloaded: done,
            overrides,
            manual,
            skipped,
        })
    }
}

// ---- export ----

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ExportOptions {
    pub name: String,
    pub version: String,
    pub summary: Option<String>,
    /// Paths relative to the game dir to include as overrides (e.g. "config", "options.txt").
    pub include: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ExportReport {
    /// Files referenced by download URL.
    pub linked: usize,
    /// Content files that had to be embedded (no allowed download URL, e.g. CurseForge/local).
    pub embedded: Vec<String>,
    pub warnings: Vec<String>,
}

/// Domains allowed for mrpack downloads by the Modrinth spec.
const ALLOWED_HOSTS: &[&str] = &[
    "https://cdn.modrinth.com/",
    "https://github.com/",
    "https://raw.githubusercontent.com/",
    "https://gitlab.com/",
];

/// Exports the target (enabled lock entries + chosen overrides) as `.mrpack`.
pub fn export_mrpack(target: &Target, out: &Path, opts: &ExportOptions) -> Result<ExportReport> {
    let lock = ModsLock::load(&target.lock_path)?;
    let mut report = ExportReport::default();
    let mut deps = BTreeMap::new();
    deps.insert("minecraft".to_string(), target.mc_version.clone());
    let loader_key = match target.loader {
        LoaderKind::Vanilla => None,
        LoaderKind::Fabric => Some("fabric-loader"),
        LoaderKind::Quilt => Some("quilt-loader"),
        LoaderKind::Forge => Some("forge"),
        LoaderKind::NeoForge => Some("neoforge"),
    };
    if let Some(k) = loader_key {
        match &target.loader_version {
            Some(v) => {
                deps.insert(k.to_string(), v.clone());
            }
            None => report
                .warnings
                .push(format!("no loader version known for {k}")),
        }
    }
    let file = std::fs::File::create(out).ctx(out)?;
    let mut zip = zip::ZipWriter::new(file);
    let zopts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut files = Vec::new();
    for e in lock.entries.iter().filter(|e| e.enabled) {
        let path = target.game_dir.join(e.rel_path());
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(_) => {
                report
                    .warnings
                    .push(format!("{} is missing on disk", e.filename));
                continue;
            }
        };
        let rel = format!("{}/{}", e.kind.folder(), e.filename);
        let url = e
            .url
            .as_ref()
            .filter(|u| ALLOWED_HOSTS.iter().any(|h| u.starts_with(h)));
        match url {
            Some(u) => {
                let h = hash_bytes(&data);
                let mut hashes = BTreeMap::new();
                hashes.insert("sha1".to_string(), h.sha1);
                hashes.insert("sha512".to_string(), h.sha512);
                files.push(MrIndexFile {
                    path: rel,
                    hashes,
                    env: Some(MrEnv {
                        client: "required".into(),
                        server: "required".into(),
                    }),
                    downloads: vec![u.clone()],
                    file_size: data.len() as u64,
                });
                report.linked += 1;
            }
            None => {
                zip.start_file(format!("overrides/{rel}"), zopts)?;
                zip.write_all(&data).ctx(&path)?;
                report.embedded.push(rel);
            }
        }
    }
    for inc in &opts.include {
        let rel = safe_rel_path(inc)?;
        let src = target.game_dir.join(&rel);
        add_tree(
            &mut zip,
            &src,
            &format!("overrides/{}", rel.to_string_lossy()),
            zopts,
        )?;
    }
    let index = MrIndex {
        format_version: 1,
        game: "minecraft".into(),
        version_id: opts.version.clone(),
        name: opts.name.clone(),
        summary: opts.summary.clone(),
        files,
        dependencies: deps,
    };
    zip.start_file("modrinth.index.json", zopts)?;
    zip.write_all(&serde_json::to_vec_pretty(&index)?)
        .ctx(out)?;
    zip.finish()?;
    Ok(report)
}

fn add_tree(
    zip: &mut zip::ZipWriter<std::fs::File>,
    src: &Path,
    name: &str,
    opts: zip::write::SimpleFileOptions,
) -> Result<()> {
    let meta = match std::fs::metadata(src) {
        Ok(m) => m,
        Err(_) => return Ok(()),
    };
    if meta.is_dir() {
        let mut ents: Vec<_> = std::fs::read_dir(src)
            .ctx(src)?
            .collect::<std::io::Result<_>>()
            .ctx(src)?;
        ents.sort_by_key(|e| e.file_name());
        for e in ents {
            add_tree(
                zip,
                &e.path(),
                &format!("{name}/{}", e.file_name().to_string_lossy()),
                opts,
            )?;
        }
    } else {
        zip.start_file(name.replace('\\', "/"), opts)?;
        let data = std::fs::read(src).ctx(src)?;
        zip.write_all(&data).ctx(src)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        for (n, d) in entries {
            z.start_file(*n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn safe_paths() {
        assert!(safe_rel_path("mods/a.jar").is_ok());
        assert!(safe_rel_path("../a").is_err());
        assert!(safe_rel_path("/etc/passwd").is_err());
        assert!(safe_rel_path("mods/../../x").is_err());
    }

    #[test]
    fn inspect_cf_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("pack.zip");
        write_zip(
            &p,
            &[(
                "manifest.json",
                br#"{"minecraft":{"version":"1.20.1","modLoaders":[{"id":"forge-47.2.0","primary":true}]},
                "manifestType":"minecraftModpack","manifestVersion":1,"name":"Test","version":"1.0","author":"me",
                "files":[{"projectID":238222,"fileID":4712866,"required":true}],"overrides":"overrides"}"#,
            )],
        );
        let info = inspect_pack(&p).unwrap();
        assert_eq!(info.format, PackFormat::CurseForge);
        assert_eq!(info.mc_version, "1.20.1");
        assert_eq!(info.loader, LoaderKind::Forge);
        assert_eq!(info.loader_version.as_deref(), Some("47.2.0"));
        assert_eq!(info.file_count, 1);
    }

    #[tokio::test]
    async fn import_mrpack_overrides_only_and_zip_slip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("p.mrpack");
        let index =
            br#"{"formatVersion":1,"game":"minecraft","versionId":"1","name":"T","files":[],
            "dependencies":{"minecraft":"1.21.4","fabric-loader":"0.16.10"}}"#;
        write_zip(
            &p,
            &[
                ("modrinth.index.json", index),
                ("overrides/config/a.txt", b"a"),
                ("overrides/mods/local.jar", b"jar"),
                ("client-overrides/options.txt", b"o"),
            ],
        );
        let t = Target::new(dir.path().join("inst"), "", LoaderKind::Vanilla, None);
        let m = Mods::new(Default::default());
        let r = m
            .import_pack(&p, &t, &Default::default(), &crate::install::no_progress)
            .await
            .unwrap();
        assert_eq!(r.info.loader, LoaderKind::Fabric);
        assert_eq!(r.overrides, 3);
        assert_eq!(
            std::fs::read(t.game_dir.join("config/a.txt")).unwrap(),
            b"a"
        );
        assert!(t.game_dir.join("options.txt").is_file());
        let lock = ModsLock::load(&t.lock_path).unwrap();
        assert_eq!(lock.entries.len(), 1);
        assert_eq!(lock.entries[0].source, SourceId::Local);

        // export → re-inspect; local jar embedded, config included
        let out = dir.path().join("out.mrpack");
        let t2 = Target {
            mc_version: "1.21.4".into(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".into()),
            ..t.clone()
        };
        let rep = export_mrpack(
            &t2,
            &out,
            &ExportOptions {
                name: "X".into(),
                version: "2".into(),
                summary: None,
                include: vec!["config".into()],
            },
        )
        .unwrap();
        assert_eq!(rep.embedded, vec!["mods/local.jar".to_string()]);
        let info = inspect_pack(&out).unwrap();
        assert_eq!(info.name, "X");
        assert_eq!(info.loader_version.as_deref(), Some("0.16.10"));
        let mut z = open_zip(&out).unwrap();
        assert!(read_entry(&mut z, "overrides/config/a.txt")
            .unwrap()
            .is_some());

        let evil = dir.path().join("evil.mrpack");
        write_zip(
            &evil,
            &[
                ("modrinth.index.json", index),
                ("overrides/../../escape.txt", b"x"),
            ],
        );
        let t3 = Target::new(dir.path().join("inst3"), "", LoaderKind::Vanilla, None);
        let err = m
            .import_pack(
                &evil,
                &t3,
                &Default::default(),
                &crate::install::no_progress,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, Error::UnsafePath(_)), "{err}");
        assert!(!dir.path().join("escape.txt").exists());
    }
}
