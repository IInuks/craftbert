//! `Mods`: the entry point combining all sources (unified search, details, versions).

use crate::curseforge::CurseForge;
use crate::error::{Error, Result};
use crate::http::{Http, USER_AGENT};
use crate::modrinth::Modrinth;
use crate::source::ModSource;
use crate::types::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Configuration of cb-mods (taken from the app's settings.toml).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModsConfig {
    /// CurseForge API key; None/empty → CurseForge disabled.
    pub curseforge_key: Option<String>,
    pub user_agent: String,
    pub modrinth_base: String,
    pub curseforge_base: String,
}

impl Default for ModsConfig {
    fn default() -> Self {
        ModsConfig {
            curseforge_key: None,
            user_agent: USER_AGENT.into(),
            modrinth_base: crate::modrinth::DEFAULT_BASE.into(),
            curseforge_base: crate::curseforge::DEFAULT_BASE.into(),
        }
    }
}

impl ModsConfig {
    /// Default config; CurseForge key from `CB_CURSEFORGE_KEY` if set.
    pub fn from_env() -> Self {
        ModsConfig {
            curseforge_key: std::env::var("CB_CURSEFORGE_KEY")
                .ok()
                .filter(|k| !k.is_empty()),
            ..Default::default()
        }
    }
}

#[derive(Clone)]
pub struct Mods {
    pub(crate) http: Http,
    pub(crate) modrinth: Arc<Modrinth>,
    pub(crate) curseforge: Arc<CurseForge>,
}

impl Mods {
    pub fn new(cfg: ModsConfig) -> Self {
        let http = Http::new(&cfg.user_agent);
        Mods {
            modrinth: Arc::new(Modrinth::with_base(http.clone(), &cfg.modrinth_base)),
            curseforge: Arc::new(CurseForge::with_base(
                http.clone(),
                cfg.curseforge_key.clone(),
                &cfg.curseforge_base,
            )),
            http,
        }
    }

    pub fn modrinth(&self) -> &Modrinth {
        &self.modrinth
    }

    pub fn curseforge(&self) -> &CurseForge {
        &self.curseforge
    }

    pub fn curseforge_enabled(&self) -> bool {
        self.curseforge.is_enabled()
    }

    /// The source for an id (`Local` has none).
    pub fn source(&self, id: SourceId) -> Result<&dyn ModSource> {
        match id {
            SourceId::Modrinth => Ok(&*self.modrinth),
            SourceId::CurseForge if self.curseforge.is_enabled() => Ok(&*self.curseforge),
            SourceId::CurseForge => Err(Error::SourceDisabled("curseforge")),
            SourceId::Local => Err(Error::Other("local entries have no source".into())),
        }
    }

    /// Enabled sources in preference order (Modrinth first).
    pub fn sources(&self) -> Vec<&dyn ModSource> {
        let mut v: Vec<&dyn ModSource> = vec![&*self.modrinth];
        if self.curseforge.is_enabled() {
            v.push(&*self.curseforge);
        }
        v
    }

    /// Unified search over all enabled sources. Each source is asked for
    /// `offset..offset+limit`; duplicates are merged into one hit with several
    /// `sources`. A failing source is reported in `SearchPage::errors`.
    pub async fn search(&self, q: &SearchQuery) -> Result<SearchPage> {
        let sources = self.sources();
        let results = futures::future::join_all(sources.iter().map(|s| s.search(q))).await;
        let mut lists = Vec::new();
        let mut total = 0;
        let mut max_source_total = 0;
        let mut errors = Vec::new();
        for (s, r) in sources.iter().zip(results) {
            match r {
                Ok((hits, t)) => {
                    total += t;
                    max_source_total = max_source_total.max(t);
                    lists.push(hits);
                }
                Err(e) => errors.push(format!("{}: {e}", s.name())),
            }
        }
        if lists.is_empty() {
            return Err(Error::Other(errors.join("; ")));
        }
        Ok(SearchPage {
            hits: merge_hits(lists, q.filter.sort),
            total,
            max_source_total,
            offset: q.offset,
            limit: q.effective_limit(),
            errors,
        })
    }

    pub async fn project(&self, source: SourceId, id_or_slug: &str) -> Result<Project> {
        self.source(source)?.project(id_or_slug).await
    }

    /// Versions of a project, newest first.
    pub async fn versions(
        &self,
        source: SourceId,
        project_id: &str,
        filter: &VersionFilter,
    ) -> Result<Vec<Version>> {
        let mut v = self.source(source)?.versions(project_id, filter).await?;
        v.sort_by(|a, b| b.published.cmp(&a.published));
        Ok(v)
    }

    pub async fn version(
        &self,
        source: SourceId,
        project_id: &str,
        version_id: &str,
    ) -> Result<Version> {
        self.source(source)?.version(project_id, version_id).await
    }

    pub async fn changelog(
        &self,
        source: SourceId,
        project_id: &str,
        version_id: &str,
    ) -> Result<String> {
        self.source(source)?.changelog(project_id, version_id).await
    }
}

fn authors_match(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || (a.len() >= 4 && b.len() >= 4 && (a.contains(&b) || b.contains(&a)))
}

/// Same project on two sources: same slug or same title, and the same author.
pub fn is_duplicate(a: &Hit, b: &Hit) -> bool {
    let same_name =
        (!a.slug.is_empty() && norm(&a.slug) == norm(&b.slug)) || norm(&a.title) == norm(&b.title);
    same_name && authors_match(&a.author, &b.author)
}

/// Merges per-source hit lists (in source preference order) into one list.
pub fn merge_hits(lists: Vec<Vec<Hit>>, sort: Sort) -> Vec<Hit> {
    // (hit, best rank)
    let mut merged: Vec<(Hit, usize)> = Vec::new();
    for list in lists {
        for (rank, hit) in list.into_iter().enumerate() {
            let src = hit.sources.first().map(|s| s.source);
            let dup = merged.iter_mut().find(|(m, _)| {
                !m.sources.iter().any(|s| Some(s.source) == src) && is_duplicate(m, &hit)
            });
            match dup {
                Some((m, r)) => {
                    m.downloads += hit.downloads;
                    m.follows += hit.follows;
                    if hit.updated > m.updated {
                        m.updated = hit.updated.clone();
                    }
                    if m.icon_url.is_none() {
                        m.icon_url = hit.icon_url.clone();
                    }
                    for v in hit.mc_versions {
                        if !m.mc_versions.contains(&v) {
                            m.mc_versions.push(v);
                        }
                    }
                    m.sources.extend(hit.sources);
                    *r = (*r).min(rank);
                }
                None => merged.push((hit, rank)),
            }
        }
    }
    match sort {
        // stable: equal ranks keep source order
        Sort::Relevance => merged.sort_by_key(|(_, r)| *r),
        Sort::Downloads => merged.sort_by_key(|h| std::cmp::Reverse(h.0.downloads)),
        Sort::Updated => merged.sort_by(|a, b| b.0.updated.cmp(&a.0.updated)),
        Sort::New => merged.sort_by(|a, b| b.0.created.cmp(&a.0.created)),
    }
    merged.into_iter().map(|(h, _)| h).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(src: SourceId, slug: &str, title: &str, author: &str, dl: u64) -> Hit {
        Hit {
            title: title.into(),
            slug: slug.into(),
            author: author.into(),
            description: String::new(),
            icon_url: None,
            downloads: dl,
            follows: 1,
            categories: vec![],
            kind: Kind::Mod,
            sources: vec![SourceRef {
                source: src,
                project_id: format!("{slug}-{}", src.as_str()),
                slug: slug.into(),
                url: String::new(),
                downloads: dl,
            }],
            updated: "2025-01-01T00:00:00Z".into(),
            created: "2020-01-01T00:00:00Z".into(),
            mc_versions: vec![],
        }
    }

    #[test]
    fn merges_duplicates() {
        let mr = vec![
            hit(SourceId::Modrinth, "sodium", "Sodium", "jellysquid3", 100),
            hit(SourceId::Modrinth, "lithium", "Lithium", "jellysquid3", 50),
            hit(SourceId::Modrinth, "jei", "JEI", "mezz", 5),
        ];
        let cf = vec![
            hit(
                SourceId::CurseForge,
                "jei",
                "Just Enough Items (JEI)",
                "mezz",
                900,
            ),
            hit(SourceId::CurseForge, "sodium", "Sodium", "jellysquid3_", 80),
            // same name, different author → no merge
            hit(SourceId::CurseForge, "lithium", "Lithium", "someoneelse", 1),
        ];
        let out = merge_hits(vec![mr, cf], Sort::Relevance);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].slug, "sodium");
        assert_eq!(out[0].sources.len(), 2);
        assert_eq!(out[0].downloads, 180);
        let jei = out.iter().find(|h| h.slug == "jei").unwrap();
        assert_eq!(jei.sources.len(), 2);
        assert_eq!(out.iter().filter(|h| h.slug == "lithium").count(), 2);

        let by_dl = merge_hits(
            vec![
                vec![hit(SourceId::Modrinth, "a", "A", "x", 1)],
                vec![hit(SourceId::CurseForge, "b", "B", "y", 9)],
            ],
            Sort::Downloads,
        );
        assert_eq!(by_dl[0].slug, "b");
    }
}
