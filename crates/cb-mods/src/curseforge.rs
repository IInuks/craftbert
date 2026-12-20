//! CurseForge v1 API (https://docs.curseforge.com/rest-api/). Needs an API key
//! (`x-api-key`); without one the source reports `is_enabled() == false` and every
//! call returns `Error::SourceDisabled`.

use crate::error::{Error, Result};
use crate::http::Http;
use crate::source::{LocalHashes, ModSource};
use crate::types::*;
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use tokio::sync::Mutex;

pub const DEFAULT_BASE: &str = "https://api.curseforge.com";
pub const GAME_ID: u32 = 432;
const NAME: &str = "curseforge";

pub mod class_id {
    pub const MODS: u32 = 6;
    pub const RESOURCEPACKS: u32 = 12;
    pub const WORLDS: u32 = 17;
    pub const MODPACKS: u32 = 4471;
    pub const SHADERS: u32 = 6552;
    pub const DATAPACKS: u32 = 6945;
}

pub fn class_for(kind: Kind) -> u32 {
    match kind {
        Kind::Mod => class_id::MODS,
        Kind::Resourcepack => class_id::RESOURCEPACKS,
        Kind::Shader => class_id::SHADERS,
        Kind::Modpack => class_id::MODPACKS,
        Kind::Datapack => class_id::DATAPACKS,
    }
}

pub fn kind_for_class(class: Option<u32>) -> Kind {
    match class {
        Some(class_id::RESOURCEPACKS) => Kind::Resourcepack,
        Some(class_id::SHADERS) => Kind::Shader,
        Some(class_id::MODPACKS) => Kind::Modpack,
        Some(class_id::DATAPACKS) => Kind::Datapack,
        _ => Kind::Mod,
    }
}

fn url_segment(kind: Kind) -> &'static str {
    match kind {
        Kind::Mod => "mc-mods",
        Kind::Resourcepack => "texture-packs",
        Kind::Shader => "shaders",
        Kind::Modpack => "modpacks",
        Kind::Datapack => "data-packs",
    }
}

pub struct CurseForge {
    http: Http,
    base: String,
    key: Option<String>,
    /// classId → (normalized category name → id)
    categories: Mutex<HashMap<u32, HashMap<String, u64>>>,
}

impl CurseForge {
    pub fn new(http: Http, key: Option<String>) -> Self {
        Self::with_base(http, key, DEFAULT_BASE)
    }

    pub fn with_base(http: Http, key: Option<String>, base: impl Into<String>) -> Self {
        CurseForge {
            http,
            base: base.into().trim_end_matches('/').to_string(),
            key: key.filter(|k| !k.trim().is_empty()),
            categories: Mutex::new(HashMap::new()),
        }
    }

    fn key(&self) -> Result<&str> {
        self.key.as_deref().ok_or(Error::SourceDisabled(NAME))
    }

    async fn get<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T> {
        let key = self.key()?;
        let url = format!("{}{}", self.base, path);
        let r: Data<T> = self
            .http
            .json(NAME, |c| c.get(&url).header("x-api-key", key).query(query))
            .await
            .map_err(|e| match e {
                Error::Api { status: 404, .. } => Error::NotFound(format!("curseforge {path}")),
                e => e,
            })?;
        Ok(r.data)
    }

    async fn post<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T> {
        let key = self.key()?;
        let url = format!("{}{}", self.base, path);
        let r: Data<T> = self
            .http
            .json(NAME, |c| c.post(&url).header("x-api-key", key).json(body))
            .await?;
        Ok(r.data)
    }

    async fn category_ids(&self, kind: Kind, names: &[String]) -> Result<Vec<u64>> {
        if names.is_empty() {
            return Ok(vec![]);
        }
        let class = class_for(kind);
        let mut cache = self.categories.lock().await;
        if let std::collections::hash_map::Entry::Vacant(slot) = cache.entry(class) {
            let cats: Vec<CfCategory> = self
                .get(
                    "/v1/categories",
                    &[
                        ("gameId", GAME_ID.to_string()),
                        ("classId", class.to_string()),
                    ],
                )
                .await?;
            let map = cats
                .into_iter()
                .flat_map(|c| [(norm(&c.name), c.id), (norm(&c.slug), c.id)])
                .collect();
            slot.insert(map);
        }
        let map = &cache[&class];
        Ok(names
            .iter()
            .filter_map(|n| map.get(&norm(n)).copied())
            .collect())
    }

    /// Mods by id (bulk).
    pub async fn mods(&self, ids: &[u64]) -> Result<Vec<CfMod>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        self.post("/v1/mods", &json!({ "modIds": ids, "filterPcOnly": true }))
            .await
    }

    /// Files by id (bulk), e.g. for CurseForge modpack manifests.
    pub async fn files(&self, ids: &[u64]) -> Result<Vec<Version>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut out = Vec::new();
        for chunk in ids.chunks(500) {
            let files: Vec<CfFile> = self
                .post("/v1/mods/files", &json!({ "fileIds": chunk }))
                .await?;
            out.extend(files.into_iter().map(CfFile::into_version));
        }
        Ok(out)
    }
}

#[async_trait]
impl ModSource for CurseForge {
    fn id(&self) -> SourceId {
        SourceId::CurseForge
    }

    fn is_enabled(&self) -> bool {
        self.key.is_some()
    }

    async fn search(&self, q: &SearchQuery) -> Result<(Vec<Hit>, u64)> {
        let f = &q.filter;
        let limit = q.effective_limit();
        // CF rejects index + pageSize > 10000.
        if q.offset as u64 + limit as u64 > 10_000 {
            return Ok((vec![], 0));
        }
        let mut query: Vec<(&str, String)> = vec![
            ("gameId", GAME_ID.to_string()),
            ("classId", class_for(f.kind).to_string()),
            ("index", q.offset.to_string()),
            ("pageSize", limit.to_string()),
            ("sortOrder", "desc".into()),
            (
                "sortField",
                match f.sort {
                    Sort::Relevance => 2, // popularity (CF has no pure relevance sort)
                    Sort::Downloads => 6,
                    Sort::Updated => 3,
                    Sort::New => 11,
                }
                .to_string(),
            ),
        ];
        if !q.query.is_empty() {
            query.push(("searchFilter", q.query.clone()));
        }
        if let Some(mc) = &f.mc_version {
            query.push(("gameVersion", mc.clone()));
        }
        if f.kind.uses_loader() {
            if let Some(id) = f.loader.and_then(|l| l.curseforge_id()) {
                query.push(("modLoaderType", id.to_string()));
            }
        }
        let cats = self.category_ids(f.kind, &f.categories).await?;
        if !cats.is_empty() {
            query.push(("categoryIds", serde_json::to_string(&cats)?));
        }
        let key = self.key()?;
        let url = format!("{}/v1/mods/search", self.base);
        let res: CfSearch = self
            .http
            .json(NAME, |c| c.get(&url).header("x-api-key", key).query(&query))
            .await?;
        Ok((
            res.data.into_iter().map(|m| m.into_hit(f.kind)).collect(),
            res.pagination.map(|p| p.total_count).unwrap_or(0),
        ))
    }

    async fn project(&self, id: &str) -> Result<Project> {
        let m: CfMod = if id.chars().all(|c| c.is_ascii_digit()) {
            self.get(&format!("/v1/mods/{id}"), &[]).await?
        } else {
            // slug lookup
            let found: Vec<CfMod> = self
                .get(
                    "/v1/mods/search",
                    &[("gameId", GAME_ID.to_string()), ("slug", id.to_string())],
                )
                .await?;
            found
                .into_iter()
                .next()
                .ok_or_else(|| Error::NotFound(format!("curseforge project {id}")))?
        };
        let body: String = self
            .get(&format!("/v1/mods/{}/description", m.id), &[])
            .await
            .unwrap_or_default();
        Ok(m.into_project(body))
    }

    async fn projects(&self, ids: &[String]) -> Result<Vec<Project>> {
        let ids: Vec<u64> = ids.iter().filter_map(|i| i.parse().ok()).collect();
        Ok(self
            .mods(&ids)
            .await?
            .into_iter()
            .map(|m| m.into_project(String::new()))
            .collect())
    }

    async fn versions(&self, project_id: &str, filter: &VersionFilter) -> Result<Vec<Version>> {
        let mut out = Vec::new();
        let mut index = 0u64;
        loop {
            let mut query: Vec<(&str, String)> =
                vec![("index", index.to_string()), ("pageSize", "50".into())];
            if let Some(mc) = &filter.mc_version {
                query.push(("gameVersion", mc.clone()));
            }
            if filter.kind.is_none_or(|k| k.uses_loader()) {
                if let Some(id) = filter.loader.and_then(|l| l.curseforge_id()) {
                    query.push(("modLoaderType", id.to_string()));
                }
            }
            let key = self.key()?;
            let url = format!("{}/v1/mods/{project_id}/files", self.base);
            let res: CfFiles = self
                .http
                .json(NAME, |c| c.get(&url).header("x-api-key", key).query(&query))
                .await?;
            let n = res.data.len() as u64;
            out.extend(res.data.into_iter().map(CfFile::into_version));
            let total = res.pagination.map(|p| p.total_count).unwrap_or(0);
            index += n;
            if n == 0 || index >= total || index >= 1000 {
                break;
            }
        }
        // modLoaderType filtering on CF is loose (files without loader tag); filter again.
        let mut filter = filter.clone();
        if filter.kind.is_some_and(|k| !k.uses_loader()) {
            filter.loader = None;
        }
        out.retain(|v| v.matches(&filter));
        out.sort_by(|a, b| b.published.cmp(&a.published));
        Ok(out)
    }

    async fn version(&self, project_id: &str, version_id: &str) -> Result<Version> {
        if project_id.is_empty() {
            let id: u64 = version_id
                .parse()
                .map_err(|_| Error::NotFound(format!("curseforge file {version_id}")))?;
            return self
                .files(&[id])
                .await?
                .into_iter()
                .next()
                .ok_or_else(|| Error::NotFound(format!("curseforge file {version_id}")));
        }
        let f: CfFile = self
            .get(&format!("/v1/mods/{project_id}/files/{version_id}"), &[])
            .await?;
        Ok(f.into_version())
    }

    async fn changelog(&self, project_id: &str, version_id: &str) -> Result<String> {
        self.get(
            &format!("/v1/mods/{project_id}/files/{version_id}/changelog"),
            &[],
        )
        .await
    }

    async fn identify(&self, files: &[LocalHashes]) -> Result<Vec<Option<Version>>> {
        if files.is_empty() {
            return Ok(vec![]);
        }
        let fps: Vec<u32> = files.iter().map(|f| f.murmur2).collect();
        let res: CfFingerprints = self
            .post(
                &format!("/v1/fingerprints/{GAME_ID}"),
                &json!({ "fingerprints": fps }),
            )
            .await?;
        let mut by_fp: HashMap<u32, Version> = HashMap::new();
        for m in res.exact_matches {
            if let Some(fp) = m.file.file_fingerprint {
                by_fp.insert(fp, m.file.into_version());
            }
        }
        Ok(files
            .iter()
            .map(|f| by_fp.get(&f.murmur2).cloned())
            .collect())
    }
}

// ---- wire types ----

#[derive(Deserialize)]
struct Data<T> {
    data: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pagination {
    total_count: u64,
}

#[derive(Deserialize)]
struct CfSearch {
    data: Vec<CfMod>,
    pagination: Option<Pagination>,
}

#[derive(Deserialize)]
struct CfFiles {
    data: Vec<CfFile>,
    pagination: Option<Pagination>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFingerprints {
    #[serde(default)]
    exact_matches: Vec<CfMatch>,
}

#[derive(Deserialize)]
struct CfMatch {
    file: CfFile,
}

#[derive(Deserialize)]
struct CfCategory {
    id: u64,
    name: String,
    #[serde(default)]
    slug: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CfLinks {
    website_url: Option<String>,
    wiki_url: Option<String>,
    issues_url: Option<String>,
    source_url: Option<String>,
}

#[derive(Deserialize)]
struct CfAuthor {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfLogo {
    url: Option<String>,
    thumbnail_url: Option<String>,
}

#[derive(Deserialize)]
struct CfScreenshot {
    url: String,
    title: Option<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfIndex {
    game_version: String,
    mod_loader: Option<u32>,
}

/// A CurseForge mod (project).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CfMod {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    links: Option<CfLinks>,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    download_count: f64,
    #[serde(default)]
    thumbs_up_count: u64,
    #[serde(default)]
    categories: Vec<CfCategory>,
    pub class_id: Option<u32>,
    #[serde(default)]
    authors: Vec<CfAuthor>,
    logo: Option<CfLogo>,
    #[serde(default)]
    screenshots: Vec<CfScreenshot>,
    #[serde(default)]
    latest_files_indexes: Vec<CfIndex>,
    #[serde(default)]
    date_created: String,
    #[serde(default)]
    date_modified: String,
}

fn cf_loader_name(id: u32) -> Option<&'static str> {
    Some(match id {
        1 => "forge",
        4 => "fabric",
        5 => "quilt",
        6 => "neoforge",
        _ => return None,
    })
}

impl CfMod {
    fn kind(&self, fallback: Kind) -> Kind {
        if self.class_id.is_some() {
            kind_for_class(self.class_id)
        } else {
            fallback
        }
    }

    fn url(&self, kind: Kind) -> String {
        self.links
            .as_ref()
            .and_then(|l| l.website_url.clone())
            .unwrap_or_else(|| {
                format!(
                    "https://www.curseforge.com/minecraft/{}/{}",
                    url_segment(kind),
                    self.slug
                )
            })
    }

    fn mc_versions(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .latest_files_indexes
            .iter()
            .map(|i| i.game_version.clone())
            .collect();
        v.sort();
        v.dedup();
        v
    }

    pub(crate) fn into_hit(self, fallback: Kind) -> Hit {
        let kind = self.kind(fallback);
        let downloads = self.download_count as u64;
        Hit {
            sources: vec![SourceRef {
                source: SourceId::CurseForge,
                project_id: self.id.to_string(),
                slug: self.slug.clone(),
                url: self.url(kind),
                downloads,
            }],
            mc_versions: self.mc_versions(),
            title: self.name,
            slug: self.slug,
            author: self
                .authors
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default(),
            description: self.summary,
            icon_url: self.logo.and_then(|l| l.thumbnail_url.or(l.url)),
            downloads,
            follows: self.thumbs_up_count,
            categories: self.categories.into_iter().map(|c| c.name).collect(),
            kind,
            updated: self.date_modified,
            created: self.date_created,
        }
    }

    pub(crate) fn into_project(self, body: String) -> Project {
        let kind = self.kind(Kind::Mod);
        let mut loaders: Vec<String> = self
            .latest_files_indexes
            .iter()
            .filter_map(|i| i.mod_loader.and_then(cf_loader_name).map(String::from))
            .collect();
        loaders.sort();
        loaders.dedup();
        let links = self.links.as_ref();
        Project {
            source: SourceId::CurseForge,
            url: self.url(kind),
            source_url: links
                .and_then(|l| l.source_url.clone())
                .filter(|s| !s.is_empty()),
            issues_url: links
                .and_then(|l| l.issues_url.clone())
                .filter(|s| !s.is_empty()),
            wiki_url: links
                .and_then(|l| l.wiki_url.clone())
                .filter(|s| !s.is_empty()),
            mc_versions: self.mc_versions(),
            loaders,
            id: self.id.to_string(),
            slug: self.slug,
            title: self.name,
            description: self.summary,
            body,
            body_format: BodyFormat::Html,
            author: self
                .authors
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default(),
            icon_url: self.logo.and_then(|l| l.url.or(l.thumbnail_url)),
            downloads: self.download_count as u64,
            follows: self.thumbs_up_count,
            categories: self.categories.into_iter().map(|c| c.name).collect(),
            kind,
            gallery: self
                .screenshots
                .into_iter()
                .map(|s| GalleryImage {
                    url: s.url,
                    full_url: None,
                    title: s.title,
                    description: s.description,
                })
                .collect(),
            license: None,
            updated: self.date_modified,
            created: self.date_created,
        }
    }
}

#[derive(Deserialize)]
struct CfHash {
    value: String,
    algo: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfDep {
    mod_id: u64,
    relation_type: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CfFile {
    id: u64,
    mod_id: u64,
    #[serde(default)]
    display_name: String,
    file_name: String,
    #[serde(default)]
    release_type: u32,
    #[serde(default)]
    hashes: Vec<CfHash>,
    #[serde(default)]
    file_date: String,
    #[serde(default)]
    file_length: u64,
    #[serde(default)]
    download_count: u64,
    download_url: Option<String>,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    dependencies: Vec<CfDep>,
    file_fingerprint: Option<u32>,
}

impl CfFile {
    pub(crate) fn into_version(self) -> Version {
        let mut mc = Vec::new();
        let mut loaders = Vec::new();
        for g in &self.game_versions {
            let lower = g.to_ascii_lowercase();
            if g.starts_with(|c: char| c.is_ascii_digit()) {
                mc.push(g.clone());
            } else if matches!(lower.as_str(), "forge" | "fabric" | "quilt" | "neoforge") {
                loaders.push(lower);
            }
        }
        let sha1 = self
            .hashes
            .iter()
            .find(|h| h.algo == 1)
            .map(|h| h.value.clone());
        Version {
            source: SourceId::CurseForge,
            project_id: self.mod_id.to_string(),
            id: self.id.to_string(),
            version_number: self.display_name.clone(),
            name: self.display_name,
            changelog: None,
            mc_versions: mc,
            loaders,
            release_type: match self.release_type {
                2 => ReleaseType::Beta,
                3 => ReleaseType::Alpha,
                _ => ReleaseType::Release,
            },
            published: self.file_date,
            downloads: self.download_count,
            files: vec![VersionFile {
                url: self.download_url.filter(|u| !u.is_empty()),
                filename: self.file_name,
                size: self.file_length,
                hashes: Hashes {
                    sha1,
                    sha512: None,
                    murmur2: self.file_fingerprint,
                },
                primary: true,
            }],
            dependencies: self
                .dependencies
                .into_iter()
                .filter_map(|d| {
                    let kind = match d.relation_type {
                        1 | 6 => DependencyKind::Embedded,
                        2 | 4 => DependencyKind::Optional,
                        3 => DependencyKind::Required,
                        5 => DependencyKind::Incompatible,
                        _ => return None,
                    };
                    Some(Dependency {
                        project_id: Some(d.mod_id.to_string()),
                        version_id: None,
                        kind,
                    })
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_search_fixture() {
        let s: CfSearch =
            serde_json::from_str(include_str!("../tests/fixtures/curseforge_search.json")).unwrap();
        let hits: Vec<Hit> = s.data.into_iter().map(|m| m.into_hit(Kind::Mod)).collect();
        assert_eq!(hits[0].slug, "sodium");
        assert_eq!(hits[0].sources[0].source, SourceId::CurseForge);
        assert!(hits[0].downloads > 0);
    }

    #[test]
    fn parse_file_fixture() {
        let f: Data<CfFile> =
            serde_json::from_str(include_str!("../tests/fixtures/curseforge_file.json")).unwrap();
        let v = f.data.into_version();
        assert_eq!(v.loaders, vec!["fabric"]);
        assert_eq!(v.mc_versions, vec!["1.21.4"]);
        assert_eq!(v.dependencies[0].kind, DependencyKind::Required);
        assert!(v.files[0].hashes.sha1.is_some());
        assert!(v.files[0].hashes.murmur2.is_some());
    }

    #[test]
    fn disabled_without_key() {
        let cf = CurseForge::new(Http::new("t"), Some("  ".into()));
        assert!(!cf.is_enabled());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt.block_on(cf.search(&SearchQuery::new("x"))).unwrap_err();
        assert!(matches!(err, Error::SourceDisabled(_)));
    }
}
