//! Crash analyzer against real crash logs (tests/fixtures/crash, sources in the first line).

use cb_mods::*;
use std::io::Write;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/crash/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn entry(slug: &str, title: &str, file: &str) -> LockEntry {
    LockEntry {
        source: SourceId::Modrinth,
        project_id: format!("id-{slug}"),
        version_id: "v".into(),
        version_number: String::new(),
        title: title.into(),
        slug: slug.into(),
        filename: file.into(),
        kind: Kind::Mod,
        hashes: Default::default(),
        url: None,
        enabled: true,
        set: None,
        required_by: vec![],
        dependencies: vec![],
    }
}

fn run(name: &str, lock: &ModsLock) -> CrashAnalysis {
    let a = analyze(&fixture(name), &ModIndex::default(), lock);
    eprintln!(
        "{name}: {:#?}",
        a.suspects
            .iter()
            .map(|s| (&s.name, s.score))
            .collect::<Vec<_>>()
    );
    a
}

fn top(a: &CrashAnalysis) -> &str {
    a.suspects[0].mod_id.as_deref().unwrap()
}

#[test]
fn fabric_mixin_apply() {
    let a = run("fabric_mixin_appleskin.log", &ModsLock::default());
    assert_eq!(top(&a), "appleskin");
    assert_eq!(a.suspects[0].reasons[0].kind, ReasonKind::MixinFailed);

    let a = run("fabric_mixin_spartanshields.log", &ModsLock::default());
    assert_eq!(top(&a), "spartanshields");
}

#[test]
fn fabric_mixin_conflict_names_other_mod() {
    let lock = ModsLock {
        version: 1,
        entries: vec![
            entry("sodium", "Sodium", "sodium.jar"),
            entry("sidebyside", "SideBySide", "sbs.jar"),
        ],
    };
    let a = run("fabric_mixin_sidebyside.log", &lock);
    assert_eq!(top(&a), "sidebyside");
    assert_eq!(a.suspects[0].entry.as_ref().unwrap().filename, "sbs.jar");
    let sodium = a
        .suspects
        .iter()
        .find(|s| s.mod_id.as_deref() == Some("sodium"))
        .expect("sodium involved");
    assert_eq!(sodium.reasons[0].kind, ReasonKind::MixinConflict);
}

#[test]
fn fabric_incompatible_and_missing() {
    let a = run("fabric_incompatible_voxy.log", &ModsLock::default());
    assert_eq!(top(&a), "voxy");
    assert!(a
        .suspects
        .iter()
        .any(|s| s.mod_id.as_deref() == Some("iris")));
    assert!(a
        .suspects
        .iter()
        .all(|s| s.mod_id.as_deref() != Some("fabricloader")));

    let a = run("fabric_missing_deps_aicompanion.log", &ModsLock::default());
    assert_eq!(top(&a), "ai-companion");
    assert_eq!(a.suspects[0].reasons[0].kind, ReasonKind::MissingDependency);
    assert!(
        a.hints.iter().any(|h| h.contains("org_xerial_sqlite-jdbc")),
        "{:?}",
        a.hints
    );
}

#[test]
fn neoforge_dependency_range() {
    let a = run("neoforge_missing_dep_maid.log", &ModsLock::default());
    assert_eq!(top(&a), "touhou_little_maid");
    assert_eq!(a.suspects[0].reasons[0].kind, ReasonKind::WrongVersion);
    assert!(a.hints.iter().any(|h| h.contains("1.21.1")));
}

#[test]
fn forge_mixin_handler_frames() {
    let a = run("forge_cancellation_dragonminez.txt", &ModsLock::default());
    assert_eq!(top(&a), "dragonminezapotheosis");
    assert!(a
        .suspects
        .iter()
        .any(|s| s.mod_id.as_deref() == Some("lore")));
}

#[test]
fn neoforge_plain_stack() {
    let a = run("neoforge_waves_nosuchelement.txt", &ModsLock::default());
    assert_eq!(top(&a), "waves");
    assert_eq!(
        a.suspects[0].filename.as_deref(),
        Some("Waves-1.21.x-1.6.1.jar")
    );
    assert!(a
        .summary
        .as_deref()
        .unwrap()
        .contains("NoSuchElementException"));
}

#[test]
fn forge_crash_report_sections() {
    let a = run("forge_mod_loading_thirdperson.txt", &ModsLock::default());
    assert_eq!(top(&a), "leawind_third_person");
    assert_eq!(
        a.suspects[0].filename.as_deref(),
        Some("leawind_third_person-v2.2.0-mc1.20-1.20.1-forge.jar")
    );
    assert_eq!(a.suspects[0].name, "Leawind's Third Person");
    assert!(a
        .summary
        .as_deref()
        .unwrap()
        .starts_with("Mod loading error has occurred"));
    // modernfix etc. only appear in "{pl:mixin:APP:...}" trailers and must not be suspects
    assert!(a
        .suspects
        .iter()
        .all(|s| s.mod_id.as_deref() != Some("modernfix")));

    let a = run("forge_missing_dep_iceandfire.txt", &ModsLock::default());
    for id in [
        "epic_knights_ice_and_fire",
        "spartanfire",
        "dragonseeker",
        "dragonsteel",
        "iaf_patcher",
    ] {
        assert!(
            a.suspects.iter().any(|s| s.mod_id.as_deref() == Some(id)),
            "{id}"
        );
    }
    assert!(
        a.hints.iter().any(|h| h.contains("iceandfire")),
        "{:?}",
        a.hints
    );

    let a = run("forge_oom_citadel.txt", &ModsLock::default());
    assert_eq!(top(&a), "citadel");
    assert!(a.hints.iter().any(|h| h.contains("memory")));
}

#[test]
fn index_from_jars() {
    let dir = tempfile::tempdir().unwrap();
    let mods = dir.path().join("mods");
    std::fs::create_dir_all(&mods).unwrap();
    let jar = mods.join("coolmod-1.0.jar");
    let f = std::fs::File::create(&jar).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("fabric.mod.json", o).unwrap();
    z.write_all(
        br#"{"schemaVersion":1,"id":"coolmod","name":"Cool Mod","mixins":["coolmod.mixins.json"]}"#,
    )
    .unwrap();
    for c in [
        "dev/cool/mod/CoolMod.class",
        "dev/cool/mod/render/Thing.class",
    ] {
        z.start_file(c, o).unwrap();
        z.write_all(b"\xca\xfe").unwrap();
    }
    z.finish().unwrap();
    let idx = ModIndex::scan(&mods);
    assert_eq!(idx.mods.len(), 1);
    assert_eq!(idx.mods[0].packages, vec!["dev.cool.mod".to_string()]);

    let lock = ModsLock {
        version: 1,
        entries: vec![entry("cool-mod", "Cool Mod", "coolmod-1.0.jar")],
    };
    let log = "java.lang.NullPointerException: boom\n\tat dev.cool.mod.render.Thing.draw(Thing.java:3)\n\tat net.minecraft.client.Minecraft.run(Minecraft.java:1)\n[main/ERROR]: Mixin apply failed coolmod.mixins.json:SomeMixin -> net.minecraft.Foo: InvalidInjectionException\n";
    let a = analyze(log, &idx, &lock);
    assert_eq!(a.suspects.len(), 1);
    let s = &a.suspects[0];
    assert_eq!(s.mod_id.as_deref(), Some("coolmod"));
    assert_eq!(s.name, "Cool Mod");
    assert_eq!(s.entry.as_ref().unwrap().project_id, "id-cool-mod");
    assert!(s.reasons.iter().any(|r| r.kind == ReasonKind::MixinFailed));
    assert!(s.reasons.iter().any(|r| r.kind == ReasonKind::StackFrame));
}
