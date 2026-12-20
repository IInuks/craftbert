//! The `ModSource` trait implemented by Modrinth and CurseForge.

use crate::error::Result;
use crate::types::*;
use async_trait::async_trait;

/// Hashes of a local file, used to identify it on a source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalHashes {
    pub sha1: String,
    pub sha512: String,
    pub murmur2: u32,
}

/// Input for update checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateQuery {
    pub project_id: String,
    pub version_id: String,
    pub sha1: Option<String>,
    pub kind: Kind,
}

#[async_trait]
pub trait ModSource: Send + Sync {
    fn id(&self) -> SourceId;
    fn name(&self) -> &'static str {
        self.id().as_str()
    }
    /// False when the source cannot be used (e.g. CurseForge without API key).
    fn is_enabled(&self) -> bool {
        true
    }

    /// One page of search results (hits have exactly one source) + total count.
    async fn search(&self, q: &SearchQuery) -> Result<(Vec<Hit>, u64)>;

    async fn project(&self, id_or_slug: &str) -> Result<Project>;

    /// Several projects at once (missing ones are skipped).
    async fn projects(&self, ids: &[String]) -> Result<Vec<Project>> {
        let mut out = Vec::new();
        for id in ids {
            if let Ok(p) = self.project(id).await {
                out.push(p);
            }
        }
        Ok(out)
    }

    /// All versions of a project matching the filter, newest first.
    async fn versions(&self, project_id: &str, filter: &VersionFilter) -> Result<Vec<Version>>;

    /// One version. `project_id` may be empty if the source does not need it.
    async fn version(&self, project_id: &str, version_id: &str) -> Result<Version>;

    /// Changelog of a version (may be empty).
    async fn changelog(&self, project_id: &str, version_id: &str) -> Result<String> {
        Ok(self
            .version(project_id, version_id)
            .await?
            .changelog
            .unwrap_or_default())
    }

    /// Identify local files by their hashes. Result is parallel to `files`.
    async fn identify(&self, files: &[LocalHashes]) -> Result<Vec<Option<Version>>>;

    /// Newest version for each item that matches `target`; parallel to `items`.
    async fn latest(&self, items: &[UpdateQuery], target: &Target) -> Result<Vec<Option<Version>>> {
        let mut out = Vec::with_capacity(items.len());
        for it in items {
            let filter = target.filter(it.kind);
            let vs = self.versions(&it.project_id, &filter).await?;
            out.push(pick_best(&vs, &filter).cloned());
        }
        Ok(out)
    }
}
