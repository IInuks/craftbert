//! Shared data types of cb-mods (source independent).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where a project / file comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum SourceId {
    Modrinth,
    #[serde(rename = "curseforge")]
    CurseForge,
    /// Unknown origin (local jar, pack override, plain URL).
    Local,
}

impl SourceId {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceId::Modrinth => "modrinth",
            SourceId::CurseForge => "curseforge",
            SourceId::Local => "local",
        }
    }
}

/// Project kind. Decides the target folder in the game dir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Mod,
    Resourcepack,
    Shader,
    Modpack,
    Datapack,
}

impl Kind {
    /// Folder (relative to the game dir) where files of this kind are installed.
    /// Modpacks are not installed as files (see `modpack`).
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Mod => "mods",
            Kind::Resourcepack => "resourcepacks",
            Kind::Shader => "shaderpacks",
            Kind::Datapack => "datapacks",
            Kind::Modpack => "modpacks",
        }
    }

    pub fn from_folder(path: &str) -> Option<Kind> {
        let first = path.split('/').next()?;
        Some(match first {
            "mods" => Kind::Mod,
            "resourcepacks" => Kind::Resourcepack,
            "shaderpacks" => Kind::Shader,
            "datapacks" => Kind::Datapack,
            _ => return None,
        })
    }

    /// Whether the mod loader matters for picking a file of this kind.
    pub fn uses_loader(self) -> bool {
        matches!(self, Kind::Mod | Kind::Modpack)
    }
}

/// Mod loader of an instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    #[default]
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    #[serde(rename = "neoforge")]
    NeoForge,
}

impl LoaderKind {
    /// Modrinth loader name.
    pub fn modrinth_name(self) -> Option<&'static str> {
        Some(match self {
            LoaderKind::Vanilla => return None,
            LoaderKind::Fabric => "fabric",
            LoaderKind::Quilt => "quilt",
            LoaderKind::Forge => "forge",
            LoaderKind::NeoForge => "neoforge",
        })
    }

    /// Loader names whose mods run on this loader (Quilt also loads Fabric mods).
    pub fn compatible_names(self) -> Vec<&'static str> {
        match self {
            LoaderKind::Vanilla => vec![],
            LoaderKind::Quilt => vec!["quilt", "fabric"],
            other => vec![other.modrinth_name().unwrap()],
        }
    }

    /// CurseForge `modLoaderType`.
    pub fn curseforge_id(self) -> Option<u32> {
        Some(match self {
            LoaderKind::Vanilla => return None,
            LoaderKind::Forge => 1,
            LoaderKind::Fabric => 4,
            LoaderKind::Quilt => 5,
            LoaderKind::NeoForge => 6,
        })
    }

    pub fn from_name(s: &str) -> Option<LoaderKind> {
        Some(match s.to_ascii_lowercase().as_str() {
            "vanilla" | "minecraft" => LoaderKind::Vanilla,
            "fabric" | "fabric-loader" => LoaderKind::Fabric,
            "quilt" | "quilt-loader" => LoaderKind::Quilt,
            "forge" => LoaderKind::Forge,
            "neoforge" | "neoforged" => LoaderKind::NeoForge,
            _ => return None,
        })
    }
}

/// The instance cb-mods works on. Built by the app from a cb-core `Instance`
/// (cb-mods does not depend on cb-core).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Game directory (contains mods/, resourcepacks/, ...).
    pub game_dir: PathBuf,
    /// Location of `mods.lock.toml`.
    pub lock_path: PathBuf,
    pub mc_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
}

impl Target {
    /// Layout of a craftbert instance: `<instance_dir>/minecraft` is the game dir,
    /// `<instance_dir>/mods.lock.toml` the lock file.
    pub fn new(
        instance_dir: impl AsRef<Path>,
        mc_version: impl Into<String>,
        loader: LoaderKind,
        loader_version: Option<String>,
    ) -> Self {
        let dir = instance_dir.as_ref();
        Target {
            game_dir: dir.join("minecraft"),
            lock_path: dir.join("mods.lock.toml"),
            mc_version: mc_version.into(),
            loader,
            loader_version,
        }
    }

    /// Explicit game dir + lock path.
    pub fn with_paths(
        game_dir: impl Into<PathBuf>,
        lock_path: impl Into<PathBuf>,
        mc_version: impl Into<String>,
        loader: LoaderKind,
        loader_version: Option<String>,
    ) -> Self {
        Target {
            game_dir: game_dir.into(),
            lock_path: lock_path.into(),
            mc_version: mc_version.into(),
            loader,
            loader_version,
        }
    }

    pub fn folder(&self, kind: Kind) -> PathBuf {
        self.game_dir.join(kind.folder())
    }

    pub fn filter(&self, kind: Kind) -> VersionFilter {
        VersionFilter {
            mc_version: Some(self.mc_version.clone()),
            loader: if kind.uses_loader() {
                Some(self.loader).filter(|l| *l != LoaderKind::Vanilla)
            } else {
                None
            },
            kind: Some(kind),
        }
    }
}

/// Reference to a project on one source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceRef {
    pub source: SourceId,
    pub project_id: String,
    pub slug: String,
    pub url: String,
    pub downloads: u64,
}

/// One (merged) search hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub title: String,
    pub slug: String,
    pub author: String,
    pub description: String,
    pub icon_url: Option<String>,
    /// Sum over all sources.
    pub downloads: u64,
    /// Modrinth follows + CurseForge thumbs-up.
    pub follows: u64,
    pub categories: Vec<String>,
    pub kind: Kind,
    /// One entry per source this project was found on (first = preferred).
    pub sources: Vec<SourceRef>,
    /// RFC 3339 timestamps.
    pub updated: String,
    pub created: String,
    /// Supported game versions if the source lists them in search results.
    pub mc_versions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Relevance,
    Downloads,
    Updated,
    New,
}

/// Search filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SearchFilter {
    pub mc_version: Option<String>,
    pub loader: Option<LoaderKind>,
    pub kind: Kind,
    /// Category names (Modrinth names, e.g. "optimization"; CurseForge matches by name).
    pub categories: Vec<String>,
    pub sort: Sort,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SearchQuery {
    pub query: String,
    pub filter: SearchFilter,
    pub offset: u32,
    /// Per source; 0 means 20.
    pub limit: u32,
}

impl SearchQuery {
    pub fn new(query: impl Into<String>) -> Self {
        SearchQuery {
            query: query.into(),
            ..Default::default()
        }
    }
    pub fn effective_limit(&self) -> u32 {
        if self.limit == 0 {
            20
        } else {
            self.limit.min(50)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SearchPage {
    pub hits: Vec<Hit>,
    /// Sum of totals of all sources (duplicates counted twice).
    pub total: u64,
    /// Largest total of a single source: pages = ceil(max_source_total / limit),
    /// because every source is asked for the same `offset..offset+limit`.
    #[serde(default)]
    pub max_source_total: u64,
    pub offset: u32,
    pub limit: u32,
    /// Sources that failed (name + message); the page still holds the others' hits.
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GalleryImage {
    /// Display-size image (Modrinth: compressed copy).
    pub url: String,
    /// Original upload when the source has a separate one (Modrinth `raw_url`).
    #[serde(default)]
    pub full_url: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
}

/// Full project details.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub source: SourceId,
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    /// Long description (Modrinth: markdown, CurseForge: HTML).
    pub body: String,
    pub body_format: BodyFormat,
    pub author: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub follows: u64,
    pub categories: Vec<String>,
    pub kind: Kind,
    pub gallery: Vec<GalleryImage>,
    pub url: String,
    pub source_url: Option<String>,
    pub issues_url: Option<String>,
    pub wiki_url: Option<String>,
    pub license: Option<String>,
    pub mc_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub updated: String,
    pub created: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyFormat {
    Markdown,
    Html,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseType {
    Alpha,
    Beta,
    #[default]
    Release,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hashes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha512: Option<String>,
    /// CurseForge fingerprint (murmur2, whitespace stripped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub murmur2: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VersionFile {
    /// None when the author forbids third-party downloads (CurseForge) → manual download.
    pub url: Option<String>,
    pub filename: String,
    pub size: u64,
    pub hashes: Hashes,
    pub primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyKind {
    Required,
    Optional,
    Incompatible,
    Embedded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dependency {
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub kind: DependencyKind,
}

/// One version (Modrinth version / CurseForge file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub source: SourceId,
    pub project_id: String,
    pub id: String,
    pub name: String,
    pub version_number: String,
    /// Modrinth delivers it inline; for CurseForge use `Mods::changelog`.
    pub changelog: Option<String>,
    pub mc_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub release_type: ReleaseType,
    pub published: String,
    pub downloads: u64,
    pub files: Vec<VersionFile>,
    pub dependencies: Vec<Dependency>,
}

impl Version {
    /// The primary file (or the first one).
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.primary)
            .or_else(|| self.files.first())
    }

    /// Whether this version runs on the given filter.
    pub fn matches(&self, filter: &VersionFilter) -> bool {
        if let Some(mc) = &filter.mc_version {
            if !self.mc_versions.is_empty() && !self.mc_versions.iter().any(|v| v == mc) {
                return false;
            }
        }
        if let Some(loader) = filter.loader {
            let names = loader.compatible_names();
            if !self.loaders.is_empty()
                && !self
                    .loaders
                    .iter()
                    .any(|l| names.contains(&l.to_ascii_lowercase().as_str()))
            {
                return false;
            }
        }
        true
    }
}

/// Filter for version lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct VersionFilter {
    pub mc_version: Option<String>,
    pub loader: Option<LoaderKind>,
    pub kind: Option<Kind>,
}

/// Picks the best version: newest release, else newest beta, else newest alpha.
pub fn pick_best<'a>(versions: &'a [Version], filter: &VersionFilter) -> Option<&'a Version> {
    versions
        .iter()
        .filter(|v| v.matches(filter) && !v.files.is_empty())
        .max_by(|a, b| {
            a.release_type
                .cmp(&b.release_type)
                .then_with(|| a.published.cmp(&b.published))
        })
}

/// Normalize a name for duplicate detection: lowercase ASCII alphanumerics only.
pub fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}
