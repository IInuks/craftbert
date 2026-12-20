//! Modrinth v2 API (https://docs.modrinth.com/api/).

use crate::error::{Error, Result};
use crate::http::Http;
use crate::source::{LocalHashes, ModSource, UpdateQuery};
use crate::types::*;
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

pub const DEFAULT_BASE: &str = "https://api.modrinth.com/v2";
const NAME: &str = "modrinth";

pub struct Modrinth {
    http: Http,
    base: String,
}

impl Modrinth {
    pub fn new(http: Http) -> Self {
        Self::with_base(http, DEFAULT_BASE)
    }
    pub fn with_base(http: Http, base: impl Into<String>) -> Self {
        Modrinth {
            http,
            base: base.into().trim_end_matches('/').to_string(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    async fn get<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T> {
        let url = self.url(path);
        self.http
            .json(NAME, |c| c.get(&url).query(query))
            .await
            .map_err(|e| not_found(e, path))
    }

    async fn post<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T> {
        let url = self.url(path);
        self.http.json(NAME, |c| c.post(&url).json(body)).await
    }

    /// Several versions by id.
    pub async fn versions_by_id(&self, ids: &[String]) -> Result<Vec<Version>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut out = Vec::new();
        for chunk in ids.chunks(100) {
            let raw: Vec<MrVersion> = self
                .get("/versions", &[("ids", serde_json::to_string(chunk)?)])
                .await?;
            out.extend(raw.into_iter().map(MrVersion::into_version));
        }
        Ok(out)
    }

    async fn author_of(&self, project_id: &str) -> String {
        let members: Result<Vec<MrMember>> = self
            .get(&format!("/project/{project_id}/members"), &[])
            .await;
        match members {
            Ok(m) => m
                .iter()
                .find(|m| m.is_owner.unwrap_or(false) || m.role.eq_ignore_ascii_case("owner"))
                .or(m.first())
                .map(|m| m.user.username.clone())
                .unwrap_or_default(),
            Err(_) => String::new(),
        }
    }
}

fn not_found(e: Error, what: &str) -> Error {
    match e {
        Error::Api { status: 404, .. } => Error::NotFound(format!("modrinth {what}")),
        e => e,
    }
}

pub(crate) fn facets(q: &SearchQuery) -> String {
    let f = &q.filter;
    let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{}", kind_name(f.kind))]];
    if let Some(mc) = &f.mc_version {
        facets.push(vec![format!("versions:{mc}")]);
    }
    if f.kind.uses_loader() {
        if let Some(l) = f.loader {
            let names = l.compatible_names();
            if !names.is_empty() {
                facets.push(names.iter().map(|n| format!("categories:{n}")).collect());
            }
        }
    }
    for c in &f.categories {
        facets.push(vec![format!("categories:{c}")]);
    }
    serde_json::to_string(&facets).unwrap()
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Mod => "mod",
        Kind::Resourcepack => "resourcepack",
        Kind::Shader => "shader",
        Kind::Modpack => "modpack",
        Kind::Datapack => "datapack",
    }
}

fn kind_from(s: &str) -> Kind {
    match s {
        "resourcepack" => Kind::Resourcepack,
        "shader" => Kind::Shader,
        "modpack" => Kind::Modpack,
        "datapack" => Kind::Datapack,
        _ => Kind::Mod,
    }
}

/// Loader names that are "categories" on Modrinth; removed from display categories.
const LOADER_CATS: &[&str] = &[
    "fabric",
    "quilt",
    "forge",
    "neoforge",
    "liteloader",
    "rift",
    "modloader",
    "minecraft",
    "iris",
    "optifine",
    "canvas",
    "vanilla",
    "datapack",
    "bukkit",
    "spigot",
    "paper",
    "purpur",
    "folia",
    "sponge",
    "bungeecord",
    "velocity",
    "waterfall",
];

fn loader_query(filter: &VersionFilter) -> Option<Vec<&'static str>> {
    match filter.kind {
        Some(Kind::Datapack) => Some(vec!["datapack"]),
        Some(Kind::Resourcepack) | Some(Kind::Shader) => None,
        _ => filter
            .loader
            .map(|l| l.compatible_names())
            .filter(|v| !v.is_empty()),
    }
}

#[async_trait]
impl ModSource for Modrinth {
    fn id(&self) -> SourceId {
        SourceId::Modrinth
    }

    async fn search(&self, q: &SearchQuery) -> Result<(Vec<Hit>, u64)> {
        let index = match q.filter.sort {
            Sort::Relevance => "relevance",
            Sort::Downloads => "downloads",
            Sort::Updated => "updated",
            Sort::New => "newest",
        };
        let res: MrSearch = self
            .get(
                "/search",
                &[
                    ("query", q.query.clone()),
                    ("facets", facets(q)),
                    ("index", index.into()),
                    ("offset", q.offset.to_string()),
                    ("limit", q.effective_limit().to_string()),
                ],
            )
            .await?;
        let kind = q.filter.kind;
        Ok((
            res.hits.into_iter().map(|h| h.into_hit(kind)).collect(),
            res.total_hits,
        ))
    }

    async fn project(&self, id: &str) -> Result<Project> {
        let p: MrProject = self.get(&format!("/project/{id}"), &[]).await?;
        let author = self.author_of(&p.id).await;
        Ok(p.into_project(author))
    }

    async fn projects(&self, ids: &[String]) -> Result<Vec<Project>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut out = Vec::new();
        for chunk in ids.chunks(100) {
            let raw: Vec<MrProject> = self
                .get("/projects", &[("ids", serde_json::to_string(chunk)?)])
                .await?;
            out.extend(raw.into_iter().map(|p| p.into_project(String::new())));
        }
        Ok(out)
    }

    async fn versions(&self, project_id: &str, filter: &VersionFilter) -> Result<Vec<Version>> {
        let mut query = Vec::new();
        if let Some(l) = loader_query(filter) {
            query.push(("loaders", serde_json::to_string(&l)?));
        }
        if let Some(mc) = &filter.mc_version {
            query.push(("game_versions", serde_json::to_string(&[mc])?));
        }
        let raw: Vec<MrVersion> = self
            .get(&format!("/project/{project_id}/version"), &query)
            .await?;
        Ok(raw.into_iter().map(MrVersion::into_version).collect())
    }

    async fn version(&self, _project_id: &str, version_id: &str) -> Result<Version> {
        let v: MrVersion = self.get(&format!("/version/{version_id}"), &[]).await?;
        Ok(v.into_version())
    }

    async fn identify(&self, files: &[LocalHashes]) -> Result<Vec<Option<Version>>> {
        if files.is_empty() {
            return Ok(vec![]);
        }
        let hashes: Vec<&str> = files.iter().map(|f| f.sha512.as_str()).collect();
        let map: HashMap<String, MrVersion> = self
            .post(
                "/version_files",
                &json!({"hashes": hashes, "algorithm": "sha512"}),
            )
            .await?;
        Ok(files
            .iter()
            .map(|f| map.get(&f.sha512).cloned().map(MrVersion::into_version))
            .collect())
    }

    async fn latest(&self, items: &[UpdateQuery], target: &Target) -> Result<Vec<Option<Version>>> {
        let mut out: Vec<Option<Version>> = vec![None; items.len()];
        // Group by kind because the loader filter differs per kind.
        let mut groups: HashMap<Kind, Vec<usize>> = HashMap::new();
        for (i, it) in items.iter().enumerate() {
            groups.entry(it.kind).or_default().push(i);
        }
        for (kind, idxs) in groups {
            let filter = target.filter(kind);
            let (with_hash, without): (Vec<usize>, Vec<usize>) =
                idxs.into_iter().partition(|&i| items[i].sha1.is_some());
            if !with_hash.is_empty() {
                let hashes: Vec<&str> = with_hash
                    .iter()
                    .map(|&i| items[i].sha1.as_deref().unwrap())
                    .collect();
                let mut body = json!({
                    "hashes": hashes,
                    "algorithm": "sha1",
                    "game_versions": [target.mc_version],
                });
                if let Some(l) = loader_query(&filter) {
                    body["loaders"] = json!(l);
                }
                let map: HashMap<String, MrVersion> =
                    self.post("/version_files/update", &body).await?;
                for &i in &with_hash {
                    out[i] = map
                        .get(items[i].sha1.as_deref().unwrap())
                        .cloned()
                        .map(MrVersion::into_version);
                }
            }
            for i in without {
                let vs = self.versions(&items[i].project_id, &filter).await?;
                out[i] = pick_best(&vs, &filter).cloned();
            }
        }
        Ok(out)
    }
}

// ---- wire types ----

#[derive(Deserialize)]
struct MrSearch {
    hits: Vec<MrHit>,
    total_hits: u64,
}

#[derive(Deserialize)]
pub(crate) struct MrHit {
    project_id: String,
    #[serde(default)]
    project_type: String,
    slug: Option<String>,
    #[serde(default)]
    author: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    display_categories: Vec<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    follows: u64,
    icon_url: Option<String>,
    #[serde(default)]
    date_created: String,
    #[serde(default)]
    date_modified: String,
}

impl MrHit {
    pub(crate) fn into_hit(self, filter_kind: Kind) -> Hit {
        let slug = self.slug.unwrap_or_else(|| self.project_id.clone());
        // Datapacks are returned with project_type "mod".
        let kind = if filter_kind == Kind::Datapack {
            Kind::Datapack
        } else {
            kind_from(&self.project_type)
        };
        let cats = if self.display_categories.is_empty() {
            self.categories
        } else {
            self.display_categories
        };
        {
            Hit {
                title: self.title,
                slug: slug.clone(),
                author: self.author,
                description: self.description,
                icon_url: self.icon_url.filter(|s| !s.is_empty()),
                downloads: self.downloads,
                follows: self.follows,
                categories: cats
                    .into_iter()
                    .filter(|c| !LOADER_CATS.contains(&c.as_str()))
                    .collect(),
                kind,
                sources: vec![SourceRef {
                    source: SourceId::Modrinth,
                    url: format!("https://modrinth.com/{}/{}", kind_name(kind), slug),
                    project_id: self.project_id,
                    slug,
                    downloads: self.downloads,
                }],
                updated: self.date_modified,
                created: self.date_created,
                mc_versions: self.versions,
            }
        }
    }
}

#[derive(Deserialize)]
struct MrGallery {
    url: String,
    #[serde(default)]
    raw_url: Option<String>,
    title: Option<String>,
    description: Option<String>,
    #[serde(default)]
    ordering: i64,
}

#[derive(Deserialize)]
struct MrLicense {
    id: String,
}

#[derive(Deserialize)]
pub(crate) struct MrProject {
    id: String,
    slug: Option<String>,
    #[serde(default)]
    project_type: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    followers: u64,
    icon_url: Option<String>,
    #[serde(default)]
    gallery: Vec<MrGallery>,
    source_url: Option<String>,
    issues_url: Option<String>,
    wiki_url: Option<String>,
    license: Option<MrLicense>,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    published: String,
    #[serde(default)]
    updated: String,
}

impl MrProject {
    pub(crate) fn into_project(self, author: String) -> Project {
        let slug = self.slug.unwrap_or_else(|| self.id.clone());
        let kind = if self.project_type == "mod"
            && !self.loaders.is_empty()
            && self.loaders.iter().all(|l| l == "datapack")
        {
            Kind::Datapack
        } else {
            kind_from(&self.project_type)
        };
        let mut gallery = self.gallery;
        gallery.sort_by_key(|g| g.ordering);
        Project {
            source: SourceId::Modrinth,
            url: format!("https://modrinth.com/{}/{}", kind_name(kind), slug),
            id: self.id,
            slug,
            title: self.title,
            description: self.description,
            body: self.body,
            body_format: BodyFormat::Markdown,
            author,
            icon_url: self.icon_url.filter(|s| !s.is_empty()),
            downloads: self.downloads,
            follows: self.followers,
            categories: self.categories,
            kind,
            gallery: gallery
                .into_iter()
                .map(|g| GalleryImage {
                    url: g.url,
                    full_url: g.raw_url,
                    title: g.title,
                    description: g.description,
                })
                .collect(),
            source_url: self.source_url,
            issues_url: self.issues_url,
            wiki_url: self.wiki_url,
            license: self.license.map(|l| l.id),
            mc_versions: self.game_versions,
            loaders: self.loaders,
            updated: self.updated,
            created: self.published,
        }
    }
}

#[derive(Deserialize)]
struct MrUser {
    username: String,
}

#[derive(Deserialize)]
struct MrMember {
    #[serde(default)]
    role: String,
    is_owner: Option<bool>,
    user: MrUser,
}

#[derive(Deserialize, Clone)]
struct MrHashes {
    sha1: Option<String>,
    sha512: Option<String>,
}

#[derive(Deserialize, Clone)]
struct MrFile {
    hashes: MrHashes,
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize, Clone)]
struct MrDep {
    version_id: Option<String>,
    project_id: Option<String>,
    dependency_type: String,
}

#[derive(Deserialize, Clone)]
pub(crate) struct MrVersion {
    id: String,
    project_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version_number: String,
    changelog: Option<String>,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    version_type: String,
    #[serde(default)]
    date_published: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    files: Vec<MrFile>,
    #[serde(default)]
    dependencies: Vec<MrDep>,
}

impl MrVersion {
    pub(crate) fn into_version(self) -> Version {
        Version {
            source: SourceId::Modrinth,
            project_id: self.project_id,
            id: self.id,
            name: self.name,
            version_number: self.version_number,
            changelog: self.changelog,
            mc_versions: self.game_versions,
            loaders: self.loaders,
            release_type: match self.version_type.as_str() {
                "alpha" => ReleaseType::Alpha,
                "beta" => ReleaseType::Beta,
                _ => ReleaseType::Release,
            },
            published: self.date_published,
            downloads: self.downloads,
            files: self
                .files
                .into_iter()
                .map(|f| VersionFile {
                    url: Some(f.url),
                    filename: f.filename,
                    size: f.size,
                    hashes: Hashes {
                        sha1: f.hashes.sha1,
                        sha512: f.hashes.sha512,
                        murmur2: None,
                    },
                    primary: f.primary,
                })
                .collect(),
            dependencies: self
                .dependencies
                .into_iter()
                .map(|d| Dependency {
                    project_id: d.project_id,
                    version_id: d.version_id,
                    kind: match d.dependency_type.as_str() {
                        "required" => DependencyKind::Required,
                        "incompatible" => DependencyKind::Incompatible,
                        "embedded" => DependencyKind::Embedded,
                        _ => DependencyKind::Optional,
                    },
                })
                .collect(),
        }
    }
}

/// Parses a Modrinth CDN url `https://cdn.modrinth.com/data/<project>/versions/<version>/<file>`.
pub fn parse_cdn_url(url: &str) -> Option<(String, String)> {
    let rest = url
        .strip_prefix("https://cdn.modrinth.com/data/")
        .or_else(|| url.strip_prefix("http://cdn.modrinth.com/data/"))?;
    let mut parts = rest.split('/');
    let project = parts.next()?;
    if parts.next()? != "versions" {
        return None;
    }
    let version = parts.next()?;
    parts.next()?;
    Some((project.to_string(), version.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facets_build() {
        let mut q = SearchQuery::new("sodium");
        q.filter.mc_version = Some("1.21.4".into());
        q.filter.loader = Some(LoaderKind::Quilt);
        q.filter.categories = vec!["optimization".into()];
        assert_eq!(
            facets(&q),
            r#"[["project_type:mod"],["versions:1.21.4"],["categories:quilt","categories:fabric"],["categories:optimization"]]"#
        );
    }

    #[test]
    fn cdn_url() {
        assert_eq!(
            parse_cdn_url("https://cdn.modrinth.com/data/AANobbMI/versions/c3YkZvne/sodium-fabric-0.6.13%2Bmc1.21.4.jar"),
            Some(("AANobbMI".into(), "c3YkZvne".into()))
        );
        assert_eq!(parse_cdn_url("https://example.com/a.jar"), None);
    }

    #[test]
    fn parse_fixture_version() {
        let raw: Vec<MrVersion> =
            serde_json::from_str(include_str!("../tests/fixtures/modrinth_versions.json")).unwrap();
        let v = raw.into_iter().next().unwrap().into_version();
        assert_eq!(v.source, SourceId::Modrinth);
        assert!(v.primary_file().unwrap().hashes.sha512.is_some());
    }

    #[test]
    fn parse_fixture_search() {
        #[derive(Deserialize)]
        struct S {
            hits: Vec<MrHit>,
        }
        let s: S =
            serde_json::from_str(include_str!("../tests/fixtures/modrinth_search.json")).unwrap();
        let h = s.hits.into_iter().next().unwrap().into_hit(Kind::Mod);
        assert_eq!(h.slug, "sodium");
        assert!(!h.categories.contains(&"fabric".to_string()));
    }
}
