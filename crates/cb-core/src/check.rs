//! Pre-launch check: what is missing or wrong before starting an instance.
//! Works offline (only looks at local files + runs `java -version`).

use crate::install;
use crate::instance::{Instance, LoaderKind};
use crate::java;
use crate::paths::Paths;
use crate::versions::{self, Features};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Launch will fail.
    Error,
    /// Launch may work, but something is off.
    Warning,
    /// `prepare` will fix it (downloads).
    Info,
}

/// Machine readable problem kind (the UI translates these).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    NotPrepared,
    JavaMissing,
    JavaBroken,
    JavaWrongVersion,
    ClientJarMissing,
    LibrariesMissing,
    AssetsMissing,
    LoaderVersionUnset,
    GameDirMissing,
    LowMemory,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub kind: ProblemKind,
    pub severity: Severity,
    /// English detail text.
    pub message: String,
}

impl Problem {
    fn new(kind: ProblemKind, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            kind,
            severity,
            message: message.into(),
        }
    }
}

/// Check an instance. Empty list = ready to launch.
pub async fn check(paths: &Paths, inst: &Instance) -> Vec<Problem> {
    let mut out = Vec::new();
    if inst.loader.kind != LoaderKind::Vanilla && inst.loader.version.is_empty() {
        out.push(Problem::new(
            ProblemKind::LoaderVersionUnset,
            Severity::Info,
            "loader version will be resolved on prepare",
        ));
        return out;
    }
    if !inst.game_dir(paths).is_dir() {
        out.push(Problem::new(ProblemKind::GameDirMissing, Severity::Info, "game directory will be created"));
    }
    if inst.memory_mb < 1024 {
        out.push(Problem::new(
            ProblemKind::LowMemory,
            Severity::Warning,
            format!("only {} MB memory assigned", inst.memory_mb),
        ));
    }
    let id = install::version_id(inst);
    let v = match versions::load_version(paths, &id) {
        Ok(v) => v,
        Err(_) => {
            out.push(Problem::new(
                ProblemKind::NotPrepared,
                Severity::Info,
                format!("version {id} is not installed yet"),
            ));
            return out;
        }
    };

    // Java.
    let (component, major) = java::requirement(&v);
    let java_path = match &inst.java {
        Some(p) => Some(p.clone()),
        None => java::installed_runtime(paths, &component),
    };
    match java_path {
        None => out.push(Problem::new(
            ProblemKind::JavaMissing,
            Severity::Info,
            format!("Java runtime {component} (Java {major}) will be downloaded"),
        )),
        Some(p) if !p.is_file() => out.push(Problem::new(
            ProblemKind::JavaMissing,
            Severity::Error,
            format!("custom Java not found: {}", p.display()),
        )),
        Some(p) => match java::java_major_version(&p).await {
            Err(e) => out.push(Problem::new(ProblemKind::JavaBroken, Severity::Error, e.to_string())),
            Ok(found) if major > 0 && found < major => out.push(Problem::new(
                ProblemKind::JavaWrongVersion,
                Severity::Error,
                format!("Minecraft {} needs Java {major}, {} is Java {found}", inst.mc_version, p.display()),
            )),
            Ok(found) if major > 0 && major <= 8 && found > 8 => out.push(Problem::new(
                ProblemKind::JavaWrongVersion,
                Severity::Warning,
                format!("Minecraft {} expects Java 8, {} is Java {found}", inst.mc_version, p.display()),
            )),
            Ok(_) => {}
        },
    }

    // Files.
    let jar = paths.version_jar(v.client_jar_id());
    if !jar.is_file() {
        out.push(Problem::new(
            ProblemKind::ClientJarMissing,
            Severity::Info,
            format!("client jar missing: {}", jar.display()),
        ));
    }
    let missing: Vec<String> = v
        .resolved_libraries(&Features::default())
        .into_iter()
        .filter(|l| !l.full_path(paths).is_file())
        .map(|l| l.name)
        .collect();
    if !missing.is_empty() {
        out.push(Problem::new(
            ProblemKind::LibrariesMissing,
            Severity::Info,
            format!("{} libraries missing (e.g. {})", missing.len(), missing[0]),
        ));
    }
    let asset_id = v.asset_index_id();
    match install::load_asset_index(paths, &asset_id) {
        Err(_) => out.push(Problem::new(ProblemKind::AssetsMissing, Severity::Info, "asset index missing")),
        Ok(index) => {
            let n = index
                .objects
                .values()
                .filter(|o| !install::asset_object_path(paths, &o.hash).is_file())
                .count();
            if n > 0 {
                out.push(Problem::new(
                    ProblemKind::AssetsMissing,
                    Severity::Info,
                    format!("{n} asset files missing"),
                ));
            }
        }
    }
    out
}

/// True when no problem blocks the launch without a `prepare`.
pub fn ready(problems: &[Problem]) -> bool {
    problems.is_empty() || problems.iter().all(|p| p.severity == Severity::Warning)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Loader;
    use crate::util;

    #[tokio::test]
    async fn unprepared_and_missing() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path());
        let mut inst = Instance::new("i", "I", "1.21.4", Loader::vanilla());
        let p = check(&paths, &inst).await;
        assert!(p.iter().any(|p| p.kind == ProblemKind::NotPrepared));

        util::write_atomic(
            &paths.version_json("1.21.4"),
            br#"{"id":"1.21.4","mainClass":"M","javaVersion":{"component":"java-runtime-delta","majorVersion":21},
               "libraries":[{"name":"a:b:1","downloads":{"artifact":{"path":"a/b.jar","url":"u"}}}],
               "assetIndex":{"id":"19","url":"x"}}"#,
        )
        .unwrap();
        inst.java = Some(d.path().join("nojava"));
        let p = check(&paths, &inst).await;
        let kinds: Vec<_> = p.iter().map(|p| p.kind).collect();
        assert!(kinds.contains(&ProblemKind::JavaMissing));
        assert!(kinds.contains(&ProblemKind::ClientJarMissing));
        assert!(kinds.contains(&ProblemKind::LibrariesMissing));
        assert!(kinds.contains(&ProblemKind::AssetsMissing));
        assert!(!ready(&p));
    }
}
