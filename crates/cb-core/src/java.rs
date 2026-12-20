//! Java runtimes from Mojang's java-runtime manifest (the one the official
//! launcher uses), installed into `meta/java/<component>/`.

use crate::error::{Error, IoCtx, Result};
use crate::net::{self, DownloadTask, Verify};
use crate::paths::Paths;
use crate::progress::{Progress, ProgressFn, Stage};
use crate::util;
use crate::versions::VersionJson;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const JAVA_MANIFEST_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const MARKER: &str = ".craftbert-runtime.json";

/// Platform key in the java-runtime manifest.
pub fn platform_key() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86") => "linux-i386",
        ("linux", _) => "linux",
        ("macos", "aarch64") => "mac-os-arm64",
        ("macos", _) => "mac-os",
        ("windows", "x86") => "windows-x86",
        ("windows", "aarch64") => "windows-arm64",
        ("windows", _) => "windows-x64",
        _ => "linux",
    }
}

/// Java component + major version a Minecraft version needs.
/// Versions without `javaVersion` (before 1.17) use `jre-legacy` (Java 8).
pub fn requirement(version: &VersionJson) -> (String, u32) {
    match &version.java_version {
        Some(j) if !j.component.is_empty() => (j.component.clone(), j.major_version),
        Some(j) => ("jre-legacy".into(), j.major_version),
        None => ("jre-legacy".into(), 8),
    }
}

#[derive(Debug, Deserialize)]
struct RuntimeEntry {
    manifest: ManifestRef,
    version: RuntimeVersion,
}

#[derive(Debug, Deserialize)]
struct ManifestRef {
    sha1: String,
    url: String,
}

#[derive(Debug, Deserialize)]
struct RuntimeVersion {
    name: String,
}

#[derive(Debug, Deserialize)]
struct FileManifest {
    files: HashMap<String, FileEntry>,
}

#[derive(Debug, Deserialize)]
struct FileEntry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    executable: bool,
    #[serde(default)]
    downloads: Option<FileDownloads>,
    #[serde(default)]
    target: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FileDownloads {
    raw: RawDownload,
}

#[derive(Debug, Deserialize)]
struct RawDownload {
    sha1: String,
    size: u64,
    url: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    component: String,
    version: String,
    manifest_sha1: String,
}

pub fn runtime_dir(paths: &Paths, component: &str) -> PathBuf {
    paths.java().join(component)
}

fn java_exe(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        dir.join("bin/javaw.exe")
    } else if cfg!(target_os = "macos") {
        dir.join("jre.bundle/Contents/Home/bin/java")
    } else {
        dir.join("bin/java")
    }
}

/// The java executable of an installed runtime, if present.
pub fn installed_runtime(paths: &Paths, component: &str) -> Option<PathBuf> {
    let dir = runtime_dir(paths, component);
    let exe = java_exe(&dir);
    (dir.join(MARKER).is_file() && exe.is_file()).then_some(exe)
}

/// Install (or update) a runtime component and return its java executable.
/// Offline with an existing install: the existing one is used.
pub async fn install_runtime(paths: &Paths, component: &str, progress: &ProgressFn) -> Result<PathBuf> {
    let dir = runtime_dir(paths, component);
    let all: HashMap<String, HashMap<String, Vec<RuntimeEntry>>> = match net::get_json(JAVA_MANIFEST_URL).await {
        Ok(a) => a,
        Err(e) => {
            return installed_runtime(paths, component)
                .ok_or_else(|| Error::Java(format!("cannot fetch java manifest: {e}")));
        }
    };
    let entry = all
        .get(platform_key())
        .and_then(|p| p.get(component))
        .and_then(|v| v.first())
        .ok_or_else(|| Error::Java(format!("component {component} not available for {}", platform_key())))?;
    let marker_path = dir.join(MARKER);
    if let Ok(b) = std::fs::read(&marker_path) {
        if let Ok(m) = serde_json::from_slice::<Marker>(&b) {
            if m.manifest_sha1 == entry.manifest.sha1 && java_exe(&dir).is_file() {
                return Ok(java_exe(&dir));
            }
        }
    }
    progress(Progress::stage(Stage::Java, Some(format!("{component} {}", entry.version.name))));
    let manifest: FileManifest = net::get_json(&entry.manifest.url).await?;
    let mut tasks = Vec::new();
    let mut links = Vec::new();
    for (rel, f) in &manifest.files {
        let path = dir.join(rel);
        match f.kind.as_str() {
            "directory" => std::fs::create_dir_all(&path).at(&path)?,
            "file" => {
                let Some(dl) = &f.downloads else { continue };
                let mut t = DownloadTask::new(&dl.raw.url, &path)
                    .sha1(Some(dl.raw.sha1.clone()))
                    .size(Some(dl.raw.size));
                t.executable = f.executable;
                tasks.push(t);
            }
            "link" => {
                if let Some(target) = &f.target {
                    links.push((path, target.clone()));
                }
            }
            _ => {}
        }
    }
    // Files that already exist may have lost their exec bit; fix after download.
    let execs: Vec<PathBuf> = tasks.iter().filter(|t| t.executable).map(|t| t.path.clone()).collect();
    net::download_all(tasks, Stage::Java, Verify::Hash, progress).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for p in execs {
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).at(&p)?;
        }
        for (path, target) in links {
            util::ensure_parent(&path)?;
            let _ = std::fs::remove_file(&path);
            std::os::unix::fs::symlink(&target, &path).at(&path)?;
        }
    }
    #[cfg(not(unix))]
    let _ = (execs, links);
    let marker = Marker {
        component: component.into(),
        version: entry.version.name.clone(),
        manifest_sha1: entry.manifest.sha1.clone(),
    };
    util::write_atomic(&marker_path, &serde_json::to_vec_pretty(&marker)?)?;
    let exe = java_exe(&dir);
    if !exe.is_file() {
        return Err(Error::Java(format!("runtime installed but {} missing", exe.display())));
    }
    Ok(exe)
}

/// Parse the major version from `java -version` output
/// (`openjdk version "21.0.3"`, `java version "1.8.0_51"`).
pub fn parse_java_version(output: &str) -> Option<u32> {
    let line = output.lines().find(|l| l.contains("version \""))?;
    let v = line.split('"').nth(1)?;
    let mut parts = v.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// Run `<java> -version` and return the major version.
pub async fn java_major_version(java: &Path) -> Result<u32> {
    let out = tokio::process::Command::new(java)
        .arg("-version")
        .output()
        .await
        .map_err(|e| Error::Java(format!("cannot run {}: {e}", java.display())))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    parse_java_version(&text).ok_or_else(|| Error::Java(format!("cannot parse java version of {}", java.display())))
}

/// Java installations found on the system (`/usr/lib/jvm/*`, `$JAVA_HOME`, `PATH`).
pub fn detect_system_javas() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |p: PathBuf| {
        if p.is_file() && !out.contains(&p) {
            out.push(p);
        }
    };
    if let Some(h) = std::env::var_os("JAVA_HOME") {
        push(PathBuf::from(h).join("bin/java"));
    }
    for base in ["/usr/lib/jvm", "/usr/lib64/jvm", "/opt"] {
        if let Ok(rd) = std::fs::read_dir(base) {
            for e in rd.flatten() {
                push(e.path().join("bin/java"));
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            push(d.join("java"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_versions() {
        assert_eq!(parse_java_version("openjdk version \"21.0.3\" 2024-04-16\nOpenJDK Runtime"), Some(21));
        assert_eq!(parse_java_version("java version \"1.8.0_51\"\n"), Some(8));
        assert_eq!(parse_java_version("openjdk version \"17\" 2021-09-14"), Some(17));
        assert_eq!(parse_java_version("nonsense"), None);
    }

    #[test]
    fn requirement_defaults() {
        let v = VersionJson::default();
        assert_eq!(requirement(&v), ("jre-legacy".into(), 8));
    }
}
