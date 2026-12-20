//! Forge + NeoForge: download the installer, read `install_profile.json`,
//! fetch its libraries, run the client processors with the given Java and
//! store the installer's `version.json` under our version id.
//!
//! Supported: installer profile spec 0/1 with `processors` (Forge 1.12.2
//! late builds and newer, all NeoForge). The legacy pre-1.13 format
//! (`install` + `versionInfo`) is not supported.

use super::LoaderVersion;
use crate::error::{Error, IoCtx, Result};
use crate::net::{self, DownloadTask, Verify};
use crate::paths::Paths;
use crate::progress::{Progress, ProgressFn, Stage};
use crate::util;
use crate::versions::{Features, Library, MavenCoord, VersionJson};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const FORGE_MAVEN: &str = "https://maven.minecraftforge.net";
pub const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases";
const FORGE_META: &str = "https://files.minecraftforge.net/net/minecraftforge/forge";
const NEOFORGE_VERSIONS: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";
const MARKER: &str = ".craftbert-installed";

/// Forge versions for `mc` (just the forge part, e.g. `47.2.0`), newest first.
/// `stable` marks the promoted "recommended" build.
pub async fn forge_versions(mc: &str) -> Result<Vec<LoaderVersion>> {
    let meta: HashMap<String, Vec<String>> = net::get_json(&format!("{FORGE_META}/maven-metadata.json")).await?;
    #[derive(Deserialize)]
    struct Promos {
        promos: HashMap<String, String>,
    }
    let rec = net::get_json::<Promos>(&format!("{FORGE_META}/promotions_slim.json"))
        .await
        .ok()
        .and_then(|p| p.promos.get(&format!("{mc}-recommended")).cloned());
    let prefix = format!("{mc}-");
    let mut out: Vec<LoaderVersion> = meta
        .get(mc)
        .map(|v| {
            v.iter()
                .filter_map(|full| full.strip_prefix(&prefix))
                .map(|v| LoaderVersion {
                    version: v.to_string(),
                    stable: rec.as_deref() == Some(v),
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| util::compare_versions(&b.version, &a.version));
    if rec.is_none() {
        // No recommended build: treat the newest as stable.
        if let Some(f) = out.first_mut() {
            f.stable = true;
        }
    }
    Ok(out)
}

/// NeoForge version prefix for a Minecraft version:
/// `1.21.4` → `21.4.`, `1.21` → `21.0.`, `26.4.1` → `26.4.1.`, `26.4` → `26.4.0.`.
pub fn neoforge_prefix(mc: &str) -> String {
    let parts: Vec<&str> = mc.split('.').collect();
    if parts.first() == Some(&"1") {
        let minor = parts.get(1).copied().unwrap_or("0");
        let patch = parts.get(2).copied().unwrap_or("0");
        format!("{minor}.{patch}.")
    } else {
        let major = parts.first().copied().unwrap_or("0");
        let minor = parts.get(1).copied().unwrap_or("0");
        let patch = parts.get(2).copied().unwrap_or("0");
        format!("{major}.{minor}.{patch}.")
    }
}

pub async fn neoforge_versions(mc: &str) -> Result<Vec<LoaderVersion>> {
    #[derive(Deserialize)]
    struct Resp {
        versions: Vec<String>,
    }
    let r: Resp = net::get_json(NEOFORGE_VERSIONS).await?;
    let prefix = neoforge_prefix(mc);
    let mut out: Vec<LoaderVersion> = r
        .versions
        .into_iter()
        .filter(|v| v.starts_with(&prefix))
        .map(|v| LoaderVersion {
            stable: !v.contains("beta") && !v.contains("alpha"),
            version: v,
        })
        .collect();
    out.sort_by(|a, b| util::compare_versions(&b.version, &a.version));
    Ok(out)
}

fn installer_coord(neo: bool, mc: &str, version: &str) -> (String, MavenCoord) {
    if neo {
        (
            NEOFORGE_MAVEN.into(),
            MavenCoord::parse(&format!("net.neoforged:neoforge:{version}:installer")).unwrap(),
        )
    } else {
        (
            FORGE_MAVEN.into(),
            MavenCoord::parse(&format!("net.minecraftforge:forge:{mc}-{version}:installer")).unwrap(),
        )
    }
}

#[derive(Debug, Deserialize)]
struct InstallProfile {
    #[serde(default)]
    json: Option<String>,
    #[serde(default)]
    data: HashMap<String, SidedValue>,
    #[serde(default)]
    processors: Vec<Processor>,
    #[serde(default)]
    libraries: Vec<Library>,
    /// Legacy format marker.
    #[serde(default)]
    install: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct SidedValue {
    #[serde(default)]
    client: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Processor {
    #[serde(default)]
    sides: Option<Vec<String>>,
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    outputs: HashMap<String, String>,
}

fn read_zip_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<Option<Vec<u8>>> {
    let name = name.trim_start_matches('/');
    let mut f = match zip.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    Ok(Some(buf))
}

/// `Main-Class` from a jar's manifest.
pub fn jar_main_class(jar: &Path) -> Result<String> {
    let file = std::fs::File::open(jar).at(jar)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mf = read_zip_entry(&mut zip, "META-INF/MANIFEST.MF")?
        .ok_or_else(|| Error::Loader(format!("{} has no manifest", jar.display())))?;
    let text = String::from_utf8_lossy(&mf).replace("\r\n", "\n").replace("\n ", "");
    text.lines()
        .find_map(|l| l.strip_prefix("Main-Class:").map(|v| v.trim().to_string()))
        .ok_or_else(|| Error::Loader(format!("{} has no Main-Class", jar.display())))
}

fn lib_path(paths: &Paths, coord: &str) -> Result<PathBuf> {
    let c = MavenCoord::parse(coord).ok_or_else(|| Error::Loader(format!("bad maven coordinate {coord}")))?;
    Ok(paths.libraries().join(c.path()))
}

/// Resolve a data/arg value: `[coord]` → library path, `'lit'` → literal,
/// `{KEY}` → data lookup (also inside longer strings).
fn resolve_value(paths: &Paths, data: &HashMap<String, String>, v: &str) -> Result<String> {
    if let Some(inner) = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return Ok(lib_path(paths, inner)?.to_string_lossy().into_owned());
    }
    if let Some(inner) = v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return Ok(inner.to_string());
    }
    let mut out = v.to_string();
    for (k, val) in data {
        let key = format!("{{{k}}}");
        if out.contains(&key) {
            out = out.replace(&key, val);
        }
    }
    Ok(out)
}

/// Install Forge (`neo = false`) or NeoForge (`neo = true`) as version `id`.
/// The vanilla version `mc` (json + client jar) must already be prepared.
pub async fn install(
    paths: &Paths,
    neo: bool,
    mc: &str,
    version: &str,
    id: &str,
    java: &Path,
    progress: &ProgressFn,
) -> Result<()> {
    let marker = paths.version_dir(id).join(MARKER);
    if marker.is_file() && paths.version_json(id).is_file() {
        return Ok(());
    }
    let name = if neo { "NeoForge" } else { "Forge" };
    progress(Progress::stage(Stage::Loader, Some(format!("{name} {version}: installer"))));
    let (repo, coord) = installer_coord(neo, mc, version);
    let installer = paths.libraries().join(coord.path());
    let task = DownloadTask::new(format!("{repo}/{}", coord.path()), &installer);
    net::download_file(&task, progress, Stage::Loader).await?;

    // Read everything we need from the installer.
    let work = paths.tmp().join(format!("{id}-{}", util::now_millis()));
    std::fs::create_dir_all(&work).at(&work)?;
    let result = install_inner(paths, neo, mc, id, java, &installer, &work, progress).await;
    let _ = std::fs::remove_dir_all(&work);
    result?;
    util::write_atomic(&marker, b"ok")?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn install_inner(
    paths: &Paths,
    neo: bool,
    mc: &str,
    id: &str,
    java: &Path,
    installer: &Path,
    work: &Path,
    progress: &ProgressFn,
) -> Result<()> {
    let file = std::fs::File::open(installer).at(installer)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let profile_bytes = read_zip_entry(&mut zip, "install_profile.json")?
        .ok_or_else(|| Error::Loader("installer has no install_profile.json".into()))?;
    let profile: InstallProfile = serde_json::from_slice(&profile_bytes)?;
    if profile.install.is_some() {
        return Err(Error::Loader(
            "this Forge version uses the legacy installer format (pre 1.13), not supported".into(),
        ));
    }
    let json_name = profile.json.clone().unwrap_or_else(|| "/version.json".into());
    let version_bytes = read_zip_entry(&mut zip, &json_name)?
        .ok_or_else(|| Error::Loader(format!("installer has no {json_name}")))?;
    let mut version_value: serde_json::Value = serde_json::from_slice(&version_bytes)?;
    let version: VersionJson = serde_json::from_value(version_value.clone())?;

    // Libraries of the installer profile and of the version.
    let features = Features::default();
    let mut all_libs = Vec::new();
    for l in profile.libraries.iter().chain(version.libraries.iter()) {
        all_libs.extend(l.resolve(&features));
    }
    let mut tasks = Vec::new();
    for l in &all_libs {
        let path = l.full_path(paths);
        match &l.url {
            Some(url) => tasks.push(DownloadTask::new(url, path).sha1(l.sha1.clone()).size(l.size)),
            None => {
                // Bundled in the installer (maven/<path>) or produced by a processor.
                if !path.is_file() {
                    if let Some(b) = read_zip_entry(&mut zip, &format!("maven/{}", l.path))? {
                        util::write_atomic(&path, &b)?;
                    }
                }
            }
        }
    }
    net::download_all(tasks, Stage::Loader, Verify::Hash, progress).await?;

    // Data map.
    let mc_jar = paths.version_jar(mc);
    let mut data: HashMap<String, String> = HashMap::new();
    data.insert("SIDE".into(), "client".into());
    data.insert("MINECRAFT_JAR".into(), mc_jar.to_string_lossy().into_owned());
    data.insert("MINECRAFT_VERSION".into(), mc.into());
    data.insert("ROOT".into(), paths.meta().to_string_lossy().into_owned());
    data.insert("INSTALLER".into(), installer.to_string_lossy().into_owned());
    data.insert("LIBRARY_DIR".into(), paths.libraries().to_string_lossy().into_owned());
    let empty = HashMap::new();
    for (k, v) in &profile.data {
        let Some(c) = &v.client else { continue };
        let val = if c.starts_with('/') {
            // A file inside the installer: extract it.
            let bytes = read_zip_entry(&mut zip, c)?.ok_or_else(|| Error::Loader(format!("installer misses {c}")))?;
            let out = work.join(c.trim_start_matches('/'));
            util::write_atomic(&out, &bytes)?;
            out.to_string_lossy().into_owned()
        } else {
            resolve_value(paths, &empty, c)?
        };
        data.insert(k.clone(), val);
    }
    drop(zip);

    // Run the client processors.
    let procs: Vec<&Processor> = profile
        .processors
        .iter()
        .filter(|p| p.sides.as_ref().is_none_or(|s| s.iter().any(|s| s == "client")))
        .collect();
    let total = procs.len() as u64;
    for (i, p) in procs.iter().enumerate() {
        (progress)(Progress {
            stage: Stage::Processors,
            files_done: i as u64,
            files_total: total,
            bytes_done: 0,
            bytes_total: 0,
            message: Some(p.jar.clone()),
        });
        run_processor(paths, &data, java, p).await?;
    }
    (progress)(Progress {
        stage: Stage::Processors,
        files_done: total,
        files_total: total,
        bytes_done: 0,
        bytes_total: 0,
        message: None,
    });

    // Store version.json under our id; the client jar is linked next to it,
    // because Forge's `-DignoreList` refers to `${version_name}.jar`.
    let obj = version_value
        .as_object_mut()
        .ok_or_else(|| Error::Loader("version.json is not an object".into()))?;
    obj.insert("id".into(), id.into());
    obj.insert("inheritsFrom".into(), mc.into());
    util::write_atomic(&paths.version_json(id), &serde_json::to_vec_pretty(&version_value)?)?;
    let jar = paths.version_jar(id);
    let _ = std::fs::remove_file(&jar);
    if std::fs::hard_link(&mc_jar, &jar).is_err() {
        std::fs::copy(&mc_jar, &jar).at(&jar)?;
    }
    let _ = neo;
    Ok(())
}

async fn run_processor(paths: &Paths, data: &HashMap<String, String>, java: &Path, p: &Processor) -> Result<()> {
    // Skip when all outputs exist with the expected hashes.
    let mut outputs = Vec::new();
    for (k, v) in &p.outputs {
        outputs.push((resolve_value(paths, data, k)?, resolve_value(paths, data, v)?));
    }
    if !outputs.is_empty()
        && outputs.iter().all(|(f, sha)| {
            util::sha1_file(Path::new(f))
                .map(|h| h.eq_ignore_ascii_case(sha))
                .unwrap_or(false)
        })
    {
        return Ok(());
    }
    let jar = lib_path(paths, &p.jar)?;
    let main = jar_main_class(&jar)?;
    let mut cp = vec![jar.clone()];
    for c in &p.classpath {
        let path = lib_path(paths, c)?;
        if !cp.contains(&path) {
            cp.push(path);
        }
    }
    let sep = if cfg!(windows) { ";" } else { ":" };
    let cp = cp.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join(sep);
    let mut args = Vec::new();
    for a in &p.args {
        args.push(resolve_value(paths, data, a)?);
    }
    tracing::info!("forge processor {main}");
    let out = tokio::process::Command::new(java)
        .arg("-cp")
        .arg(&cp)
        .arg(&main)
        .args(&args)
        .current_dir(paths.meta())
        .output()
        .await
        .map_err(|e| Error::Loader(format!("cannot run java for processor {}: {e}", p.jar)))?;
    if !out.status.success() {
        let mut log = String::from_utf8_lossy(&out.stdout).into_owned();
        log.push_str(&String::from_utf8_lossy(&out.stderr));
        let tail: Vec<&str> = log.lines().rev().take(25).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(Error::Loader(format!(
            "processor {} failed ({}):\n{}",
            p.jar,
            out.status,
            tail.join("\n")
        )));
    }
    for (f, sha) in &outputs {
        let actual = util::sha1_file(Path::new(f))?;
        if !actual.eq_ignore_ascii_case(sha) {
            return Err(Error::HashMismatch {
                path: f.into(),
                expected: sha.clone(),
                actual,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes() {
        assert_eq!(neoforge_prefix("1.21.4"), "21.4.");
        assert_eq!(neoforge_prefix("1.21"), "21.0.");
        assert_eq!(neoforge_prefix("26.4.1"), "26.4.1.");
        assert_eq!(neoforge_prefix("26.4"), "26.4.0.");
    }

    #[test]
    fn values() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let mut data = HashMap::new();
        data.insert("SIDE".to_string(), "client".to_string());
        assert_eq!(resolve_value(&paths, &data, "'abc'").unwrap(), "abc");
        assert_eq!(resolve_value(&paths, &data, "--{SIDE}").unwrap(), "--client");
        let p = resolve_value(&paths, &data, "[a.b:c:1@txt]").unwrap();
        assert!(p.ends_with("libraries/a/b/c/1/c-1.txt"));
    }

    #[test]
    fn main_class() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("x.jar");
        let f = std::fs::File::create(&jar).unwrap();
        let mut w = zip::ZipWriter::new(f);
        w.start_file("META-INF/MANIFEST.MF", zip::write::SimpleFileOptions::default())
            .unwrap();
        use std::io::Write;
        w.write_all(b"Manifest-Version: 1.0\r\nMain-Class: net.minecraftforge.installe\r\n rtools.Main\r\n")
            .unwrap();
        w.finish().unwrap();
        assert_eq!(jar_main_class(&jar).unwrap(), "net.minecraftforge.installertools.Main");
    }
}
