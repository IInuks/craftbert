//! Integration tests against the real APIs. Run with `CB_NET_TESTS=1 cargo test -p cb-mods --test net`.
//! CurseForge tests additionally need `CB_CURSEFORGE_KEY`.

use cb_mods::*;

fn net() -> bool {
    let on = std::env::var("CB_NET_TESTS").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set CB_NET_TESTS=1");
    }
    on
}

fn mods() -> Mods {
    Mods::new(ModsConfig::from_env())
}

fn target(dir: &std::path::Path) -> Target {
    Target::new(dir, "1.21.4", LoaderKind::Fabric, Some("0.16.10".into()))
}

#[tokio::test]
async fn search_sodium() {
    if !net() {
        return;
    }
    let mut q = SearchQuery::new("sodium");
    q.filter.mc_version = Some("1.21.4".into());
    q.filter.loader = Some(LoaderKind::Fabric);
    let page = mods().search(&q).await.unwrap();
    assert!(page.errors.is_empty(), "{:?}", page.errors);
    let first = &page.hits[0];
    assert_eq!(first.slug, "sodium");
    assert_eq!(first.sources[0].source, SourceId::Modrinth);
    assert!(page.total > 1);
    // paging
    q.offset = 5;
    let p2 = mods().search(&q).await.unwrap();
    assert_ne!(p2.hits[0].slug, "sodium");
}

#[tokio::test]
async fn search_other_kinds() {
    if !net() {
        return;
    }
    for kind in [
        Kind::Resourcepack,
        Kind::Shader,
        Kind::Modpack,
        Kind::Datapack,
    ] {
        let mut q = SearchQuery::new("");
        q.filter.kind = kind;
        q.filter.sort = Sort::Downloads;
        q.limit = 5;
        let page = mods().search(&q).await.unwrap();
        assert!(!page.hits.is_empty(), "{kind:?}");
        assert!(page.hits.iter().all(|h| h.kind == kind), "{kind:?}");
        assert!(page.hits[0].downloads >= page.hits[1].downloads);
    }
}

#[tokio::test]
async fn project_details_and_versions() {
    if !net() {
        return;
    }
    let m = mods();
    let p = m.project(SourceId::Modrinth, "sodium").await.unwrap();
    assert_eq!(p.id, "AANobbMI");
    assert!(!p.author.is_empty());
    assert!(!p.gallery.is_empty());
    let vs = m
        .versions(
            SourceId::Modrinth,
            &p.id,
            &target(std::path::Path::new("/nonexistent")).filter(Kind::Mod),
        )
        .await
        .unwrap();
    assert!(!vs.is_empty());
    assert!(vs
        .iter()
        .all(|v| v.mc_versions.contains(&"1.21.4".to_string())));
    let cl = m
        .changelog(SourceId::Modrinth, &p.id, &vs[0].id)
        .await
        .unwrap();
    assert!(!cl.is_empty());
}

#[tokio::test]
async fn resolve_install_toggle_remove() {
    if !net() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let m = mods();
    // Mod Menu requires Fabric API.
    let plan = m
        .resolve(&t, &[ResolveRequest::new(SourceId::Modrinth, "modmenu")])
        .await
        .unwrap();
    assert!(plan.is_clean(), "{plan:?}");
    let titles: Vec<&str> = plan.items.iter().map(|i| i.title.as_str()).collect();
    assert!(titles.contains(&"Mod Menu"), "{titles:?}");
    assert!(titles.contains(&"Fabric API"), "{titles:?}");
    let fapi = plan.items.iter().find(|i| i.slug == "fabric-api").unwrap();
    assert!(!fapi.required_by.is_empty());

    let report = m.apply(&plan, &t, &install::no_progress).await.unwrap();
    assert_eq!(report.installed.len(), plan.items.len());
    let lock = ModsLock::load(&t.lock_path).unwrap();
    assert_eq!(lock.entries.len(), plan.items.len());
    for e in &lock.entries {
        assert!(t.game_dir.join(e.rel_path()).is_file());
    }

    // Resolving again: nothing to do.
    let again = m
        .resolve(&t, &[ResolveRequest::new(SourceId::Modrinth, "modmenu")])
        .await
        .unwrap();
    assert!(again.items.is_empty(), "{:?}", again.items);
    assert!(!again.already_installed.is_empty());

    // disable / enable
    let mm = lock
        .entries
        .iter()
        .find(|e| e.slug == "modmenu")
        .unwrap()
        .clone();
    set_enabled(&t, Kind::Mod, &mm.filename, false).unwrap();
    assert!(t
        .game_dir
        .join("mods")
        .join(format!("{}.disabled", mm.filename))
        .is_file());
    assert!(
        !ModsLock::load(&t.lock_path)
            .unwrap()
            .find(SourceId::Modrinth, &mm.project_id)
            .unwrap()
            .enabled
    );
    set_enabled(&t, Kind::Mod, &mm.filename, true).unwrap();

    // removing Fabric API breaks Mod Menu
    let fapi_e = lock
        .entries
        .iter()
        .find(|e| e.slug == "fabric-api")
        .unwrap();
    let r = remove(&t, Kind::Mod, &fapi_e.filename).unwrap();
    assert!(r.removed.is_some());
    assert_eq!(r.broken_dependents, vec!["Mod Menu".to_string()]);

    // unknown jar identification: drop the lock, scan
    std::fs::remove_file(&t.lock_path).unwrap();
    let found = m.scan_unknown(&t, true).await.unwrap();
    assert_eq!(found.len(), plan.items.len() - 1, "{found:?}");
    assert!(found.iter().any(|f| f.title.as_deref() == Some("Mod Menu")));
    let lock = ModsLock::load(&t.lock_path).unwrap();
    assert_eq!(lock.entries.len(), found.len());
    assert!(lock.entries.iter().all(|e| e.source == SourceId::Modrinth));
}

#[tokio::test]
async fn updates_old_version() {
    if !net() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let t = target(dir.path());
    let m = mods();
    let all = m
        .versions(SourceId::Modrinth, "AANobbMI", &t.filter(Kind::Mod))
        .await
        .unwrap();
    let oldest = all.last().unwrap().clone();
    assert_ne!(oldest.id, all[0].id);
    let plan = m
        .resolve(
            &t,
            &[ResolveRequest::new(SourceId::Modrinth, "sodium").with_version(&oldest.id)],
        )
        .await
        .unwrap();
    assert_eq!(plan.items[0].version.id, oldest.id);
    m.apply(&plan, &t, &install::no_progress).await.unwrap();

    let ups = m.check_updates(&t).await.unwrap();
    assert_eq!(ups.len(), 1, "{ups:?}");
    let up_plan = m.plan_updates(&t, &ups).await.unwrap();
    assert!(matches!(
        up_plan.items[0].action,
        PlanAction::Upgrade { .. }
    ));
    let rep = m.apply(&up_plan, &t, &install::no_progress).await.unwrap();
    assert_eq!(rep.upgraded.len(), 1);
    let lock = ModsLock::load(&t.lock_path).unwrap();
    assert_eq!(lock.entries.len(), 1);
    assert_eq!(lock.entries[0].version_id, ups[0].new_version.id);
    let files: Vec<_> = std::fs::read_dir(t.game_dir.join("mods"))
        .unwrap()
        .collect();
    assert_eq!(files.len(), 1, "old file must be gone");
    assert!(m.check_updates(&t).await.unwrap().is_empty());
}

#[tokio::test]
async fn curseforge_search() {
    if !net() || std::env::var("CB_CURSEFORGE_KEY").is_err() {
        eprintln!("skipped: needs CB_CURSEFORGE_KEY");
        return;
    }
    let m = mods();
    let mut q = SearchQuery::new("jei");
    q.filter.mc_version = Some("1.20.1".into());
    q.filter.loader = Some(LoaderKind::Forge);
    let page = m.search(&q).await.unwrap();
    assert!(page.errors.is_empty(), "{:?}", page.errors);
    assert!(page
        .hits
        .iter()
        .any(|h| h.sources.iter().any(|s| s.source == SourceId::CurseForge)));
    assert!(
        page.hits.iter().any(|h| h.sources.len() == 2),
        "expected a merged hit"
    );
}

#[tokio::test]
async fn mrpack_import_additive() {
    if !net() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let m = mods();
    let filter = VersionFilter {
        mc_version: Some("1.21.4".into()),
        loader: Some(LoaderKind::Fabric),
        kind: Some(Kind::Modpack),
    };
    let vs = m
        .versions(SourceId::Modrinth, "additive", &filter)
        .await
        .unwrap();
    let v = pick_best(&vs, &filter).unwrap();
    let pack = m.download_pack(v, dir.path()).await.unwrap();
    let info = inspect_pack(&pack).unwrap();
    assert_eq!(info.format, PackFormat::Mrpack);
    assert_eq!(info.mc_version, "1.21.4");
    assert_eq!(info.loader, LoaderKind::Fabric);
    assert!(info.loader_version.is_some());

    let t = Target::new(
        dir.path().join("inst"),
        &info.mc_version,
        info.loader,
        info.loader_version.clone(),
    );
    let counter = std::sync::atomic::AtomicUsize::new(0);
    let rep = m
        .import_pack(&pack, &t, &ImportOptions::default(), &|_p| {
            counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        })
        .await
        .unwrap();
    assert!(rep.downloaded > 5, "{rep:?}");
    assert_eq!(
        counter.load(std::sync::atomic::Ordering::Relaxed),
        rep.downloaded
    );
    let lock = ModsLock::load(&t.lock_path).unwrap();
    let mr = lock
        .entries
        .iter()
        .filter(|e| e.source == SourceId::Modrinth)
        .count();
    assert!(mr > 5);
    assert!(lock
        .entries
        .iter()
        .filter(|e| e.source == SourceId::Modrinth)
        .all(|e| !e.title.is_empty()));
    for e in &lock.entries {
        assert!(t.game_dir.join(e.rel_path()).is_file(), "{}", e.filename);
    }
    // updates work on an imported pack
    let _ = m.check_updates(&t).await.unwrap();

    // export again and compare
    let out = dir.path().join("re.mrpack");
    let rep2 = export_mrpack(
        &t,
        &out,
        &ExportOptions {
            name: info.name.clone(),
            version: "x".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rep2.linked, mr);
    let info2 = inspect_pack(&out).unwrap();
    assert_eq!(info2.mc_version, info.mc_version);
    assert_eq!(info2.loader_version, info.loader_version);
}

#[tokio::test]
async fn mod_set_apply_and_follow_changes() {
    if !net() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let store = SetStore::open(dir.path().join("data"));
    let item = |pid: &str| SetItem {
        source: SourceId::Modrinth,
        project_id: pid.into(),
        title: String::new(),
        slug: String::new(),
        kind: Kind::Mod,
    };
    // sodium + lithium
    store
        .save(ModSet {
            name: "performance".into(),
            description: String::new(),
            items: vec![item("AANobbMI"), item("gvQqBUqZ")],
        })
        .unwrap();
    let m = mods();
    let a = target(&dir.path().join("a"));
    let b = Target::new(dir.path().join("b"), "1.20.1", LoaderKind::Fabric, None);
    for t in [&a, &b] {
        let plan = m
            .plan_set(t, &store.get("performance").unwrap())
            .await
            .unwrap();
        assert_eq!(plan.items.len(), 2, "{plan:?}");
        m.apply(&plan, t, &install::no_progress).await.unwrap();
        let lock = ModsLock::load(&t.lock_path).unwrap();
        assert!(lock
            .entries
            .iter()
            .all(|e| e.set.as_deref() == Some("performance")));
        assert_eq!(sets_in_lock(&lock), vec!["performance".to_string()]);
    }
    // drop lithium from the set → both instances follow
    store
        .save(ModSet {
            name: "performance".into(),
            description: String::new(),
            items: vec![item("AANobbMI")],
        })
        .unwrap();
    for t in [&a, &b] {
        let plan = m
            .plan_set(t, &store.get("performance").unwrap())
            .await
            .unwrap();
        assert!(plan.items.is_empty());
        assert_eq!(plan.remove.len(), 1);
        let rep = m.apply(&plan, t, &install::no_progress).await.unwrap();
        assert_eq!(rep.removed, vec!["Lithium".to_string()]);
        assert_eq!(ModsLock::load(&t.lock_path).unwrap().entries.len(), 1);
        assert_eq!(
            std::fs::read_dir(t.game_dir.join("mods")).unwrap().count(),
            1
        );
    }
}
