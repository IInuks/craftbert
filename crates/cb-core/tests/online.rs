//! Network tests against the real Mojang / Fabric / Quilt / Forge APIs.
//! Run manually: `cargo test -p cb-core --test online -- --ignored --nocapture`
//! The full launch test is in `examples/launch.rs` (opens a game window).

use cb_core::{install, loaders, progress, versions, InstanceStore, Loader, LoaderKind, NewInstance, Paths};

#[tokio::test]
#[ignore]
async fn manifest_and_loader_versions() {
    let m = versions::manifest().await.unwrap();
    assert!(m.find("1.21.4").is_some());
    for kind in [LoaderKind::Fabric, LoaderKind::Quilt, LoaderKind::Forge, LoaderKind::NeoForge] {
        let v = loaders::versions(kind, "1.21.4").await.unwrap();
        assert!(!v.is_empty(), "{kind:?}");
        println!("{kind:?}: latest {}", loaders::latest(kind, "1.21.4").await.unwrap());
    }
}

/// Prepares vanilla + Fabric 1.21.4 in a tempdir (downloads ~600 MB, no launch).
#[tokio::test]
#[ignore]
async fn prepare_fabric_in_tempdir() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path());
    let store = InstanceStore::new(paths.clone());
    let mut inst = store
        .create(NewInstance {
            name: "Fabric".into(),
            mc_version: "1.21.4".into(),
            loader: Loader::new(LoaderKind::Fabric, ""),
            group: None,
            icon: None,
        })
        .unwrap();
    let prepared = install::prepare(&paths, &mut inst, &progress::no_progress()).await.unwrap();
    assert!(prepared.version_id.starts_with("fabric-loader-"));
    assert!(!inst.loader.version.is_empty());
    assert_eq!(store.get(&inst.id).unwrap().loader.version, inst.loader.version);
    let problems = cb_core::check::check(&paths, &inst).await;
    assert!(problems.is_empty(), "{problems:?}");
}
