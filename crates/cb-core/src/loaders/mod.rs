//! Mod loaders: version lists + install into `meta/versions/<id>/`.

pub mod fabric;
pub mod forge;

use crate::error::{Error, Result};
use crate::instance::{Loader, LoaderKind};
use serde::{Deserialize, Serialize};

/// One installable loader version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoaderVersion {
    pub version: String,
    pub stable: bool,
}

/// Available loader versions for a Minecraft version, newest first.
/// Vanilla returns an empty list.
pub async fn versions(kind: LoaderKind, mc: &str) -> Result<Vec<LoaderVersion>> {
    match kind {
        LoaderKind::Vanilla => Ok(Vec::new()),
        LoaderKind::Fabric => fabric::fabric_versions(mc).await,
        LoaderKind::Quilt => fabric::quilt_versions(mc).await,
        LoaderKind::Forge => forge::forge_versions(mc).await,
        LoaderKind::NeoForge => forge::neoforge_versions(mc).await,
    }
}

/// Newest stable version (falls back to the newest one).
pub async fn latest(kind: LoaderKind, mc: &str) -> Result<String> {
    let v = versions(kind, mc).await?;
    v.iter()
        .find(|v| v.stable)
        .or_else(|| v.first())
        .map(|v| v.version.clone())
        .ok_or_else(|| Error::NoLoaderVersion {
            loader: kind.as_str().into(),
            mc: mc.into(),
        })
}

/// Version id under `meta/versions/` for an instance's mc version + loader.
pub fn version_id(mc: &str, loader: &Loader) -> String {
    let v = &loader.version;
    match loader.kind {
        LoaderKind::Vanilla => mc.to_string(),
        LoaderKind::Fabric => format!("fabric-loader-{v}-{mc}"),
        LoaderKind::Quilt => format!("quilt-loader-{v}-{mc}"),
        LoaderKind::Forge => format!("{mc}-forge-{v}"),
        LoaderKind::NeoForge => format!("neoforge-{v}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(version_id("1.21.4", &Loader::vanilla()), "1.21.4");
        assert_eq!(
            version_id("1.21.4", &Loader::new(LoaderKind::Fabric, "0.16.9")),
            "fabric-loader-0.16.9-1.21.4"
        );
        assert_eq!(version_id("1.21.4", &Loader::new(LoaderKind::NeoForge, "21.4.1")), "neoforge-21.4.1");
    }
}
