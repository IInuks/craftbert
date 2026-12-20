//! Mojang version manifest + version JSON model (rules, features,
//! `inheritsFrom` merging, libraries).

use crate::error::{Error, IoCtx, Result};
use crate::net;
use crate::paths::Paths;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const LIBRARIES_URL: &str = "https://libraries.minecraft.net/";

// ---------------------------------------------------------------- manifest

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifest {
    pub latest: Latest,
    pub versions: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Latest {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub id: String,
    /// "release", "snapshot", "old_beta", "old_alpha"
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub time: String,
    #[serde(rename = "releaseTime")]
    pub release_time: String,
    #[serde(default)]
    pub sha1: Option<String>,
}

impl VersionManifest {
    pub fn find(&self, id: &str) -> Option<&ManifestEntry> {
        self.versions.iter().find(|v| v.id == id)
    }
}

/// Fetch the version manifest from piston-meta (no caching).
pub async fn manifest() -> Result<VersionManifest> {
    net::get_json(MANIFEST_URL).await
}

/// Fetch the manifest and cache it in `meta/version_manifest_v2.json`;
/// when offline, the cached copy is returned.
pub async fn manifest_cached(paths: &Paths) -> Result<VersionManifest> {
    let cache = paths.meta().join("version_manifest_v2.json");
    match net::get_bytes(MANIFEST_URL).await {
        Ok(bytes) => {
            let m: VersionManifest = serde_json::from_slice(&bytes)?;
            let _ = util::write_atomic(&cache, &bytes);
            Ok(m)
        }
        Err(e) => match std::fs::read(&cache) {
            Ok(b) => {
                tracing::warn!("manifest fetch failed ({e}), using cache");
                Ok(serde_json::from_slice(&b)?)
            }
            Err(_) => Err(e),
        },
    }
}

/// Make sure `meta/versions/<id>/<id>.json` exists and is current.
/// `manifest` may be `None` when offline (then the local file must exist).
pub async fn fetch_version_json(paths: &Paths, manifest: Option<&VersionManifest>, id: &str) -> Result<PathBuf> {
    let path = paths.version_json(id);
    let entry = manifest.and_then(|m| m.find(id));
    match entry {
        Some(e) => {
            let task = net::DownloadTask::new(&e.url, &path).sha1(e.sha1.clone());
            if !net::is_valid(&task, net::Verify::Hash) {
                let bytes = net::get_bytes(&e.url).await?;
                util::write_atomic(&path, &bytes)?;
            }
            Ok(path)
        }
        None if path.is_file() => Ok(path),
        None => Err(Error::UnknownVersion(id.into())),
    }
}

// ---------------------------------------------------------------- rules

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    Allow,
    Disallow,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OsRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub action: RuleAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<OsRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub features: Option<HashMap<String, bool>>,
}

/// Launcher features that rules may test (`features` in rules).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Features(pub HashSet<String>);

impl Features {
    pub fn with(mut self, name: &str, on: bool) -> Self {
        if on {
            self.0.insert(name.to_string());
        } else {
            self.0.remove(name);
        }
        self
    }
    pub fn has(&self, name: &str) -> bool {
        self.0.contains(name)
    }
}

pub fn os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

pub fn os_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86" => "x86",
        "aarch64" => "arm64",
        "arm" => "arm32",
        a => a,
    }
}

fn rule_matches(rule: &Rule, features: &Features) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if name != os_name() {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            if arch != os_arch() {
                return false;
            }
        }
        // `version` (regex on the OS version) and `versionRange` are ignored.
    }
    if let Some(fs) = &rule.features {
        for (k, v) in fs {
            if features.has(k) != *v {
                return false;
            }
        }
    }
    true
}

/// Mojang semantics: no rules = allowed; otherwise the last matching rule wins
/// and nothing matching means disallowed.
pub fn rules_allow(rules: &[Rule], features: &Features) -> bool {
    if rules.is_empty() {
        return true;
    }
    let mut allow = false;
    for r in rules {
        if rule_matches(r, features) {
            allow = r.action == RuleAction::Allow;
        }
    }
    allow
}

// ---------------------------------------------------------------- arguments

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StrOrVec {
    One(String),
    Many(Vec<String>),
}

impl StrOrVec {
    pub fn to_vec(&self) -> Vec<String> {
        match self {
            StrOrVec::One(s) => vec![s.clone()],
            StrOrVec::Many(v) => v.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Argument {
    Plain(String),
    Ruled {
        #[serde(default)]
        rules: Vec<Rule>,
        value: StrOrVec,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<Argument>,
    #[serde(default)]
    pub jvm: Vec<Argument>,
    /// Since 26.x: default JVM tuning, replaced by user JVM args.
    #[serde(default, rename = "default-user-jvm", skip_serializing_if = "Vec::is_empty")]
    pub default_user_jvm: Vec<Argument>,
}

/// Flatten arguments that pass their rules.
pub fn eval_args(args: &[Argument], features: &Features) -> Vec<String> {
    let mut out = Vec::new();
    for a in args {
        match a {
            Argument::Plain(s) => out.push(s.clone()),
            Argument::Ruled { rules, value } => {
                if rules_allow(rules, features) {
                    out.extend(value.to_vec());
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- libraries

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Artifact {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LibDownloads {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<Artifact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classifiers: Option<HashMap<String, Artifact>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Extract {
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<LibDownloads>,
    /// Maven repository base (Fabric/Quilt/Forge style).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub natives: Option<HashMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract: Option<Extract>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<Rule>>,
}

/// Parsed maven coordinate `group:artifact:version[:classifier][@ext]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MavenCoord {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub classifier: Option<String>,
    pub ext: String,
}

impl MavenCoord {
    pub fn parse(name: &str) -> Option<Self> {
        let (name, ext) = match name.split_once('@') {
            Some((n, e)) => (n, e.to_string()),
            None => (name, "jar".to_string()),
        };
        let mut parts = name.split(':');
        let group = parts.next()?.to_string();
        let artifact = parts.next()?.to_string();
        let version = parts.next()?.to_string();
        let classifier = parts.next().map(str::to_string);
        Some(Self {
            group,
            artifact,
            version,
            classifier,
            ext,
        })
    }

    pub fn with_classifier(&self, classifier: &str) -> Self {
        Self {
            classifier: Some(classifier.to_string()),
            ..self.clone()
        }
    }

    /// Relative repository path, e.g. `org/ow2/asm/asm/9.6/asm-9.6.jar`.
    pub fn path(&self) -> String {
        let cls = self.classifier.as_ref().map(|c| format!("-{c}")).unwrap_or_default();
        format!(
            "{}/{}/{}/{}-{}{}.{}",
            self.group.replace('.', "/"),
            self.artifact,
            self.version,
            self.artifact,
            self.version,
            cls,
            self.ext
        )
    }

    /// Identity for de-duplication (`group:artifact[:classifier]`).
    pub fn key(&self) -> String {
        match &self.classifier {
            Some(c) => format!("{}:{}:{}", self.group, self.artifact, c),
            None => format!("{}:{}", self.group, self.artifact),
        }
    }
}

/// A library file after rule evaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedLib {
    pub name: String,
    /// Path relative to `meta/libraries`.
    pub path: String,
    /// `None` when the file is produced locally (Forge processors).
    pub url: Option<String>,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    /// Legacy natives jar: extract instead of putting it on the classpath.
    pub native: bool,
    pub exclude: Vec<String>,
}

impl ResolvedLib {
    pub fn full_path(&self, paths: &Paths) -> PathBuf {
        paths.libraries().join(&self.path)
    }
}

fn join_url(base: &str, path: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

impl Library {
    /// Classifier of the legacy natives for this OS, if any.
    pub fn native_classifier(&self) -> Option<String> {
        let n = self.natives.as_ref()?.get(os_name())?;
        let bits = if cfg!(target_pointer_width = "64") { "64" } else { "32" };
        Some(n.replace("${arch}", bits))
    }

    /// Files of this library for this OS (artifact and/or natives).
    pub fn resolve(&self, features: &Features) -> Vec<ResolvedLib> {
        if let Some(rules) = &self.rules {
            if !rules_allow(rules, features) {
                return Vec::new();
            }
        }
        let Some(coord) = MavenCoord::parse(&self.name) else {
            tracing::warn!("bad library name {}", self.name);
            return Vec::new();
        };
        let mut out = Vec::new();
        let exclude = self.extract.as_ref().map(|e| e.exclude.clone()).unwrap_or_default();
        let native_cls = self.native_classifier();
        match &self.downloads {
            Some(dl) => {
                if let Some(a) = &dl.artifact {
                    out.push(self.resolve_artifact(a, &coord, false, &exclude));
                }
                if let (Some(cls), Some(map)) = (&native_cls, &dl.classifiers) {
                    if let Some(a) = map.get(cls) {
                        out.push(self.resolve_artifact(a, &coord.with_classifier(cls), true, &exclude));
                    }
                }
            }
            None => {
                let base = self.url.clone().unwrap_or_else(|| LIBRARIES_URL.to_string());
                let coord = match &native_cls {
                    Some(cls) => coord.with_classifier(cls),
                    None => coord,
                };
                let path = coord.path();
                out.push(ResolvedLib {
                    name: self.name.clone(),
                    url: if base.is_empty() { None } else { Some(join_url(&base, &path)) },
                    path,
                    sha1: self.sha1.clone(),
                    size: self.size,
                    native: native_cls.is_some(),
                    exclude,
                });
            }
        }
        out
    }

    fn resolve_artifact(&self, a: &Artifact, coord: &MavenCoord, native: bool, exclude: &[String]) -> ResolvedLib {
        let path = a.path.clone().filter(|p| !p.is_empty()).unwrap_or_else(|| coord.path());
        ResolvedLib {
            name: self.name.clone(),
            path,
            url: if a.url.is_empty() { None } else { Some(a.url.clone()) },
            sha1: a.sha1.clone(),
            size: a.size,
            native,
            exclude: exclude.to_vec(),
        }
    }
}

// ---------------------------------------------------------------- version json

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssetIndexRef {
    pub id: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default, rename = "totalSize")]
    pub total_size: Option<u64>,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct JavaVersion {
    #[serde(default)]
    pub component: String,
    #[serde(default, rename = "majorVersion")]
    pub major_version: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VersionJson {
    pub id: String,
    #[serde(default, rename = "inheritsFrom", skip_serializing_if = "Option::is_none")]
    pub inherits_from: Option<String>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, rename = "mainClass", skip_serializing_if = "Option::is_none")]
    pub main_class: Option<String>,
    #[serde(default, rename = "minecraftArguments", skip_serializing_if = "Option::is_none")]
    pub minecraft_arguments: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Arguments>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(default, rename = "assetIndex", skip_serializing_if = "Option::is_none")]
    pub asset_index: Option<AssetIndexRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<HashMap<String, Artifact>>,
    #[serde(default, rename = "javaVersion", skip_serializing_if = "Option::is_none")]
    pub java_version: Option<JavaVersion>,
    /// Version whose client jar is used (root of the inheritance chain).
    /// Filled in by [`load_version`]; may also come from the JSON (`jar`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jar: Option<String>,
}

impl VersionJson {
    pub fn from_file(path: &Path) -> Result<Self> {
        let b = std::fs::read(path).at(path)?;
        Ok(serde_json::from_slice(&b)?)
    }

    /// Merge `self` (child) on top of `parent`.
    pub fn merge_onto(self, parent: VersionJson) -> VersionJson {
        let mut libs = self.libraries;
        libs.extend(parent.libraries);
        let arguments = match (parent.arguments, self.arguments) {
            (None, c) => c,
            (p, None) => p,
            (Some(mut p), Some(c)) => {
                p.game.extend(c.game);
                p.jvm.extend(c.jvm);
                if !c.default_user_jvm.is_empty() {
                    p.default_user_jvm = c.default_user_jvm;
                }
                Some(p)
            }
        };
        VersionJson {
            id: self.id,
            inherits_from: None,
            kind: self.kind.or(parent.kind),
            main_class: self.main_class.or(parent.main_class),
            minecraft_arguments: self.minecraft_arguments.or(parent.minecraft_arguments),
            arguments,
            libraries: dedup_libraries(libs),
            asset_index: self.asset_index.or(parent.asset_index),
            assets: self.assets.or(parent.assets),
            downloads: self.downloads.or(parent.downloads),
            java_version: self.java_version.or(parent.java_version),
            jar: self.jar.or(parent.jar).or(Some(parent.id)),
        }
    }

    /// All library files for this OS (rules applied, deduplicated).
    pub fn resolved_libraries(&self, features: &Features) -> Vec<ResolvedLib> {
        let mut seen = HashSet::new();
        self.libraries
            .iter()
            .flat_map(|l| l.resolve(features))
            .filter(|r| seen.insert(r.path.clone()))
            .collect()
    }

    /// The version id whose `.jar` is the client jar.
    pub fn client_jar_id(&self) -> &str {
        self.jar.as_deref().unwrap_or(&self.id)
    }

    pub fn asset_index_id(&self) -> String {
        self.asset_index
            .as_ref()
            .map(|a| a.id.clone())
            .or_else(|| self.assets.clone())
            .unwrap_or_else(|| "legacy".into())
    }
}

/// Keep the first library per `group:artifact[:classifier]` (children come first).
/// Libraries with legacy natives keep their own key so the natives survive.
pub fn dedup_libraries(libs: Vec<Library>) -> Vec<Library> {
    let mut seen = HashSet::new();
    libs.into_iter()
        .filter(|l| {
            let key = MavenCoord::parse(&l.name)
                .map(|c| c.key())
                .unwrap_or_else(|| l.name.clone());
            let key = if l.natives.is_some() { format!("{key}#natives") } else { key };
            // Libraries with OS rules (e.g. natives-linux vs natives-macos) only
            // collide with an identical rule set.
            let key = match &l.rules {
                Some(r) => format!("{key}#{}", serde_json::to_string(r).unwrap_or_default()),
                None => key,
            };
            seen.insert(key)
        })
        .collect()
}

/// Load `meta/versions/<id>/<id>.json` and merge its `inheritsFrom` chain.
pub fn load_version(paths: &Paths, id: &str) -> Result<VersionJson> {
    let mut chain = vec![VersionJson::from_file(&paths.version_json(id))?];
    while let Some(parent) = chain.last().unwrap().inherits_from.clone() {
        if chain.len() > 8 {
            return Err(Error::Other(format!("inheritsFrom loop at {parent}")));
        }
        chain.push(VersionJson::from_file(&paths.version_json(&parent))?);
    }
    let mut merged = chain.pop().unwrap();
    while let Some(child) = chain.pop() {
        merged = child.merge_onto(merged);
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maven() {
        let c = MavenCoord::parse("net.fabricmc:fabric-loader:0.16.9").unwrap();
        assert_eq!(c.path(), "net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar");
        let c = MavenCoord::parse("de.oceanlabs.mcp:mcp_config:1.20.1-2023@zip").unwrap();
        assert_eq!(c.path(), "de/oceanlabs/mcp/mcp_config/1.20.1-2023/mcp_config-1.20.1-2023.zip");
        let c = MavenCoord::parse("org.lwjgl:lwjgl:3.3.3:natives-linux").unwrap();
        assert_eq!(c.path(), "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar");
        assert_eq!(c.key(), "org.lwjgl:lwjgl:natives-linux");
    }

    fn rule(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn rules() {
        let f = Features::default();
        assert!(rules_allow(&[], &f));
        assert!(!rules_allow(&rule(r#"[{"action":"allow","os":{"name":"osx"}}]"#), &f));
        assert_eq!(
            rules_allow(&rule(r#"[{"action":"allow","os":{"name":"linux"}}]"#), &f),
            os_name() == "linux"
        );
        // allow all except osx
        assert!(rules_allow(
            &rule(r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx"}}]"#),
            &f
        ));
        let demo = rule(r#"[{"action":"allow","features":{"is_demo_user":true}}]"#);
        assert!(!rules_allow(&demo, &f));
        assert!(rules_allow(&demo, &Features::default().with("is_demo_user", true)));
    }

    #[test]
    fn args() {
        let a: Vec<Argument> = serde_json::from_str(
            r#"["--a", {"rules":[{"action":"allow","features":{"has_custom_resolution":true}}],"value":["--w","1"]},
               {"rules":[{"action":"allow","os":{"name":"windows"}}],"value":"-Xwin"}]"#,
        )
        .unwrap();
        let f = Features::default().with("has_custom_resolution", true);
        let out = eval_args(&a, &f);
        if os_name() == "windows" {
            assert_eq!(out, ["--a", "--w", "1", "-Xwin"]);
        } else {
            assert_eq!(out, ["--a", "--w", "1"]);
        }
    }

    #[test]
    fn legacy_natives() {
        let l: Library = serde_json::from_str(
            r#"{"name":"org.lwjgl.lwjgl:lwjgl-platform:2.9.4","natives":{"linux":"natives-linux","windows":"natives-windows-${arch}"},
               "extract":{"exclude":["META-INF/"]},
               "downloads":{"classifiers":{"natives-linux":{"path":"p/linux.jar","sha1":"aa","size":3,"url":"https://x/linux.jar"},
                                           "natives-windows-64":{"path":"p/w.jar","url":"https://x/w.jar"}}}}"#,
        )
        .unwrap();
        let r = l.resolve(&Features::default());
        if os_name() == "linux" {
            assert_eq!(r.len(), 1);
            assert!(r[0].native);
            assert_eq!(r[0].path, "p/linux.jar");
            assert_eq!(r[0].exclude, ["META-INF/"]);
        }
    }

    #[test]
    fn maven_url_library() {
        let l: Library = serde_json::from_str(
            r#"{"name":"net.fabricmc:intermediary:1.21.4","url":"https://maven.fabricmc.net/"}"#,
        )
        .unwrap();
        let r = l.resolve(&Features::default());
        assert_eq!(
            r[0].url.as_deref(),
            Some("https://maven.fabricmc.net/net/fabricmc/intermediary/1.21.4/intermediary-1.21.4.jar")
        );
        let forge: Library =
            serde_json::from_str(r#"{"name":"net.minecraftforge:forge:1.20.1-47.2.0:client","downloads":{"artifact":{"path":"a/b.jar","url":""}}}"#)
                .unwrap();
        assert_eq!(forge.resolve(&Features::default())[0].url, None);
    }

    #[test]
    fn merge_inherits() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let parent = r#"{"id":"1.21.4","type":"release","mainClass":"net.minecraft.client.main.Main",
            "arguments":{"game":["--username","${auth_player_name}"],"jvm":["-cp","${classpath}"]},
            "libraries":[{"name":"org.ow2.asm:asm:9.0","downloads":{"artifact":{"path":"asm-9.0.jar","url":"u"}}},
                         {"name":"com.google:gson:2.0","downloads":{"artifact":{"path":"gson.jar","url":"u"}}}],
            "assetIndex":{"id":"19","url":"x"},"javaVersion":{"component":"java-runtime-delta","majorVersion":21}}"#;
        let child = r#"{"id":"fabric-loader-0.16.9-1.21.4","inheritsFrom":"1.21.4","mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments":{"game":[],"jvm":["-DFabricMcEmu= net.minecraft.client.main.Main "]},
            "libraries":[{"name":"org.ow2.asm:asm:9.7","url":"https://maven.fabricmc.net/"}]}"#;
        for (id, s) in [("1.21.4", parent), ("fabric-loader-0.16.9-1.21.4", child)] {
            util::write_atomic(&paths.version_json(id), s.as_bytes()).unwrap();
        }
        let v = load_version(&paths, "fabric-loader-0.16.9-1.21.4").unwrap();
        assert_eq!(v.id, "fabric-loader-0.16.9-1.21.4");
        assert_eq!(v.main_class.as_deref(), Some("net.fabricmc.loader.impl.launch.knot.KnotClient"));
        assert_eq!(v.client_jar_id(), "1.21.4");
        assert_eq!(v.asset_index_id(), "19");
        assert_eq!(v.java_version.as_ref().unwrap().major_version, 21);
        let names: Vec<_> = v.libraries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["org.ow2.asm:asm:9.7", "com.google:gson:2.0"]);
        let a = v.arguments.unwrap();
        assert_eq!(a.jvm.len(), 3);
    }
}
