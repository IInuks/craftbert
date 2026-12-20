//! Crash analyzer: reads a crash report / latest.log and names the suspected mods.
//!
//! Evidence used (strongest first): Fabric/Forge dependency errors, "Mixin apply for mod
//! X failed", Forge's "Suspected Mods" and "-- MOD x --" sections, mod ids encoded in
//! mixin handler names (`handler$abc000$modid$name`), `TRANSFORMER/modid@version/` frames,
//! jar names in frames, and stack-frame packages mapped to mods (via the jars in mods/ or
//! lock slugs).

use crate::error::Result;
use crate::lock::{LockEntry, ModsLock};
use crate::types::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Metadata of one mod jar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ModInfo {
    pub mod_id: String,
    pub name: String,
    pub filename: String,
    /// Package prefixes (dotted) of the classes in the jar.
    pub packages: Vec<String>,
    /// Mixin config file names (e.g. `sodium.mixins.json`).
    pub mixin_configs: Vec<String>,
}

/// Index of the mods in a mods/ folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModIndex {
    pub mods: Vec<ModInfo>,
}

impl ModIndex {
    pub fn from_mods(mods: Vec<ModInfo>) -> Self {
        ModIndex { mods }
    }

    /// Reads all enabled jars of a mods folder (fabric.mod.json, quilt.mod.json,
    /// META-INF/mods.toml, META-INF/neoforge.mods.toml, class packages).
    pub fn scan(mods_dir: &Path) -> ModIndex {
        let mut mods = Vec::new();
        let Ok(rd) = std::fs::read_dir(mods_dir) else {
            return ModIndex::default();
        };
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if !name.ends_with(".jar") {
                continue;
            }
            if let Ok(infos) = read_jar(&ent.path(), &name) {
                mods.extend(infos);
            }
        }
        ModIndex { mods }
    }

    fn by_id(&self, id: &str) -> Option<&ModInfo> {
        let n = norm(id);
        self.mods.iter().find(|m| norm(&m.mod_id) == n)
    }

    fn by_file(&self, file: &str) -> Option<&ModInfo> {
        self.mods.iter().find(|m| m.filename == file)
    }

    fn by_mixin_config(&self, cfg: &str) -> Option<&ModInfo> {
        self.mods
            .iter()
            .find(|m| m.mixin_configs.iter().any(|c| c == cfg))
    }

    /// Mod owning a class, by longest unique package prefix.
    fn by_class(&self, class: &str) -> Option<&ModInfo> {
        let mut best: Option<(&ModInfo, usize)> = None;
        let mut tie = false;
        for m in &self.mods {
            for p in &m.packages {
                if class.starts_with(p.as_str()) && class.as_bytes().get(p.len()) == Some(&b'.') {
                    match best {
                        Some((b, l)) if p.len() == l && b.mod_id != m.mod_id => tie = true,
                        Some((_, l)) if p.len() <= l => {}
                        _ => {
                            best = Some((m, p.len()));
                            tie = false;
                        }
                    }
                }
            }
        }
        if tie {
            None
        } else {
            best.map(|b| b.0)
        }
    }
}

fn read_jar(path: &Path, filename: &str) -> Result<Vec<ModInfo>> {
    let f = std::fs::File::open(path).map_err(|e| crate::Error::Io {
        path: path.into(),
        err: e,
    })?;
    let mut zip = zip::ZipArchive::new(f)?;
    let mut read = |name: &str| -> Option<String> {
        let mut e = zip.by_name(name).ok()?;
        let mut s = String::new();
        e.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let mut infos: Vec<ModInfo> = Vec::new();
    if let Some(s) = read("fabric.mod.json") {
        if let Some(i) = parse_fabric(&s) {
            infos.push(i);
        }
    }
    if infos.is_empty() {
        if let Some(s) = read("quilt.mod.json") {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                let ql = &v["quilt_loader"];
                if let Some(id) = ql["id"].as_str() {
                    infos.push(ModInfo {
                        mod_id: id.into(),
                        name: ql["metadata"]["name"].as_str().unwrap_or(id).into(),
                        mixin_configs: str_or_list(&v["mixin"]),
                        ..Default::default()
                    });
                }
            }
        }
    }
    if infos.is_empty() {
        for f in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
            if let Some(s) = read(f) {
                infos.extend(parse_mods_toml(&s));
                break;
            }
        }
        // Forge mixin configs live in the manifest.
        if let Some(mf) = read("META-INF/MANIFEST.MF") {
            if let Some(line) = mf.lines().find(|l| l.starts_with("MixinConfigs:")) {
                let cfgs: Vec<String> = line["MixinConfigs:".len()..]
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if let Some(first) = infos.first_mut() {
                    first.mixin_configs.extend(cfgs);
                }
            }
        }
    }
    if infos.is_empty() {
        return Ok(vec![]);
    }
    // packages (up to 4 segments deep; directories that contain classes)
    let mut pk: Vec<String> = Vec::new();
    for i in 0..zip.len() {
        let Ok(e) = zip.by_index_raw(i) else { continue };
        let n = e.name();
        if !n.ends_with(".class") || n.starts_with("META-INF/") {
            continue;
        }
        let segs: Vec<&str> = n.split('/').collect();
        if segs.len() < 2 {
            continue;
        }
        let depth = (segs.len() - 1).min(4);
        let p = segs[..depth].join(".");
        if !pk.contains(&p) {
            pk.push(p);
        }
    }
    // keep only the shortest prefixes that still have ≥2 segments
    pk.sort_by_key(|p| p.len());
    let mut packages: Vec<String> = Vec::new();
    for p in pk {
        if packages
            .iter()
            .any(|q| p.starts_with(q.as_str()) && p.as_bytes().get(q.len()) == Some(&b'.'))
        {
            continue;
        }
        let segs = p.split('.').count();
        if segs >= 2 || !p.contains('.') {
            packages.push(p);
        }
    }
    for i in &mut infos {
        i.filename = filename.into();
        i.packages = packages.clone();
    }
    Ok(infos)
}

fn str_or_list(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(a) => a
            .iter()
            .filter_map(|x| {
                x.as_str()
                    .map(String::from)
                    .or_else(|| x["config"].as_str().map(String::from))
            })
            .collect(),
        _ => vec![],
    }
}

fn parse_fabric(s: &str) -> Option<ModInfo> {
    // fabric.mod.json is often lenient JSON (raw newlines in strings)
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let v: serde_json::Value = serde_json::from_str(&cleaned).ok()?;
    let id = v["id"].as_str()?;
    Some(ModInfo {
        mod_id: id.into(),
        name: v["name"].as_str().unwrap_or(id).into(),
        mixin_configs: str_or_list(&v["mixins"]),
        ..Default::default()
    })
}

fn parse_mods_toml(s: &str) -> Vec<ModInfo> {
    let Ok(v) = s.parse::<toml::Table>() else {
        return vec![];
    };
    let mixins: Vec<String> = v
        .get("mixins")
        .and_then(|m| m.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("config")?.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let mut out: Vec<ModInfo> = v
        .get("mods")
        .and_then(|m| m.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    let id = m.get("modId")?.as_str()?;
                    Some(ModInfo {
                        mod_id: id.into(),
                        name: m
                            .get("displayName")
                            .and_then(|d| d.as_str())
                            .unwrap_or(id)
                            .into(),
                        ..Default::default()
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(first) = out.first_mut() {
        first.mixin_configs = mixins;
    }
    out
}

// ---- analysis ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ReasonKind {
    /// Mod is missing a dependency.
    MissingDependency,
    /// Dependency present in a wrong version / Minecraft version mismatch.
    WrongVersion,
    /// Declared incompatibility with another mod.
    Incompatible,
    /// A mixin of this mod failed to apply.
    MixinFailed,
    /// Loader named it (Forge "Suspected Mods", "-- MOD x --" failure section).
    NamedByLoader,
    /// Code of this mod is in the crashing stack trace.
    StackFrame,
    /// Involved in a mixin conflict (e.g. target method rewritten by this mod).
    MixinConflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    pub kind: ReasonKind,
    /// Evidence (the relevant log line, trimmed).
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suspect {
    pub mod_id: Option<String>,
    pub name: String,
    /// Jar in mods/ if known.
    pub filename: Option<String>,
    /// Matching lock entry (source + project) if known, e.g. to disable it.
    pub entry: Option<LockEntry>,
    pub score: u32,
    pub reasons: Vec<Reason>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CrashAnalysis {
    /// Most suspicious first.
    pub suspects: Vec<Suspect>,
    /// Crash description / first exception line.
    pub summary: Option<String>,
    /// General hints (out of memory, missing class, ...).
    pub hints: Vec<String>,
}

/// Mod ids that are never suspects (game, loaders, libraries of the loader).
const CORE_IDS: &[&str] = &[
    "minecraft",
    "java",
    "fabricloader",
    "fabric-loader",
    "forge",
    "neoforge",
    "fml",
    "mixin",
    "mixinextras",
    "quilt_loader",
    "quilt-loader",
    "mcp",
    "javafml",
    "lowcodefml",
];

/// Packages that never belong to a content mod.
const CORE_PACKAGES: &[&str] = &[
    "java.",
    "javax.",
    "jdk.",
    "sun.",
    "com.sun.",
    "net.minecraft.",
    "com.mojang.",
    "org.lwjgl.",
    "net.fabricmc.",
    "net.minecraftforge.",
    "net.neoforged.",
    "cpw.mods.",
    "org.spongepowered.",
    "io.netty.",
    "com.google.",
    "org.apache.",
    "it.unimi.",
    "oshi.",
    "com.llamalad7.",
    "org.objectweb.",
    "org.quiltmc.loader.",
    "kotlin.",
    "kotlinx.",
    "scala.",
    "com.modrinth.",
    "org.prismlauncher.",
    "org.multimc.",
    "org.slf4j.",
    "ca.weblite.",
    "net.optifine.",
];

/// Package segments that never name a mod.
const GENERIC_SEGMENTS: &[&str] = &[
    "com",
    "net",
    "org",
    "dev",
    "io",
    "me",
    "de",
    "fr",
    "xyz",
    "top",
    "cn",
    "ru",
    "uk",
    "eu",
    "info",
    "earth",
    "tech",
    "gg",
    "pl",
    "nl",
    "it",
    "es",
    "br",
    "jp",
    "kr",
    "github",
    "gitlab",
    "mods",
    "mod",
    "minecraft",
    "mc",
    "client",
    "common",
    "server",
    "api",
    "core",
    "main",
    "impl",
    "util",
    "mixin",
    "mixins",
];

macro_rules! re {
    ($name:ident, $re:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).unwrap());
    };
}

re!(
    MIXIN_APPLY,
    r"Mixin apply for mod ([\w\-.]+) failed(?: ([\w\-.]+\.json))?"
);
re!(MIXIN_CFG, r"([\w\-.]+\.json):[\w.$]+");
re!(MIXIN_MERGED, r"merged by ([\w.$]+) with priority");
re!(MIXIN_FROM_MOD, r"from mod ([\w\-.]+)");
re!(
    FABRIC_MOD_LINE,
    r"^\s*- Mod '([^']+)' \(([\w\-.]+)\) (\S+) (.*)$"
);
re!(
    FABRIC_REPLACE,
    r"^\s*- (?:Replace|Remove) mod '([^']+)' \(([\w\-.]+)\)"
);
re!(QUOTED_ID, r"'([^']+)' \(([\w\-.]+)\)");
re!(
    MISSING_OF,
    r"(?:any version|version \S+(?: or later| or earlier)?) of ([\w\-.]+), which is missing"
);
re!(
    FORGE_DEP,
    r"Mod ID: '([^']+)', Requested by: '([^']+)', Expected range: '([^']+)', Actual version: '([^']+)'"
);
re!(FML_REQUIRES, r"Mod ([\w\-.]+) requires ([\w\-.]+) (.+)");
re!(
    SUSPECTED_INLINE,
    r"Suspected Mods?:\s*(.+?) \(([\w\-.]+)\)(?:, Version: \S+)?"
);
re!(SUSPECTED_ENTRY, r"^\t([^\t].*?) \(([\w\-.]+)\), Version: ");
re!(MOD_SECTION, r"^-- MOD ([\w\-.]+) --");
re!(MOD_FILE, r"Mod File: (.+)$");
re!(
    FRAME,
    r"^\s*at (?:[\w\-./]+@[\w\-.+]+/)?([\w$.]+)\.([\w$<>]+)\("
);
re!(
    TRANSFORMER,
    r"at (?:TRANSFORMER|MC-BOOTSTRAP|SECURE-BOOTSTRAP|LAYER [A-Z]+)/([\w\-.]+)@"
);
re!(JAR_IN_FRAME, r"~\[([^\]%!/:]+\.jar)");
re!(
    MIXIN_HANDLER,
    r"[.$](?:handler|redirect|modify\w*|wrapOperation|wrapWithCondition|localvar|inject\w*)\$[0-9a-z]{3,}\$([a-z]\w*)\$"
);
re!(
    CLASS_NOT_FOUND,
    r"(?:ClassNotFoundException|NoClassDefFoundError): ([\w./$]+)"
);
re!(MOD_TABLE, r"^\s*(\S+\.jar)\s*\|([^|]+)\|([\w\-.]+)\s*\|");

struct Acc<'a> {
    index: &'a ModIndex,
    lock: &'a ModsLock,
    map: HashMap<String, Suspect>,
    /// mod id → jar from the crash report's mod table / "-- MOD" sections
    files: HashMap<String, String>,
}

impl<'a> Acc<'a> {
    fn is_core(id: &str) -> bool {
        let l = id.to_ascii_lowercase();
        CORE_IDS.contains(&l.as_str())
    }

    fn lock_entry_for(&self, id: Option<&str>, file: Option<&str>) -> Option<LockEntry> {
        if let Some(f) = file {
            if let Some(e) = self.lock.find_file(Kind::Mod, f) {
                return Some(e.clone());
            }
        }
        let n = norm(id?);
        if n.is_empty() {
            return None;
        }
        self.lock
            .entries
            .iter()
            .find(|e| e.kind == Kind::Mod && (norm(&e.slug) == n || norm(&e.title) == n))
            .cloned()
    }

    fn add(
        &mut self,
        id: Option<&str>,
        name: Option<&str>,
        file: Option<&str>,
        kind: ReasonKind,
        score: u32,
        detail: &str,
    ) {
        if id.is_some_and(Self::is_core) {
            return;
        }
        let info = id
            .and_then(|i| self.index.by_id(i))
            .or_else(|| file.and_then(|f| self.index.by_file(f)));
        let mod_id = info.map(|i| i.mod_id.clone()).or(id.map(String::from));
        let filename = file
            .map(String::from)
            .or_else(|| info.map(|i| i.filename.clone()))
            .or_else(|| mod_id.as_ref().and_then(|m| self.files.get(m).cloned()));
        let key = mod_id
            .as_deref()
            .map(norm)
            .or_else(|| filename.clone())
            .unwrap_or_default();
        if key.is_empty() {
            return;
        }
        let entry = self.lock_entry_for(mod_id.as_deref(), filename.as_deref());
        let display = info
            .map(|i| i.name.clone())
            .or(name.map(String::from))
            .or_else(|| entry.as_ref().map(|e| e.display_name().to_string()))
            .or(mod_id.clone())
            .or(filename.clone())
            .unwrap_or_default();
        let s = self.map.entry(key).or_insert_with(|| Suspect {
            mod_id: mod_id.clone(),
            name: display.clone(),
            filename: filename.clone(),
            entry: entry.clone(),
            score: 0,
            reasons: vec![],
        });
        if s.filename.is_none() {
            s.filename = filename;
        }
        if s.entry.is_none() {
            s.entry = entry;
        }
        if name.is_some() && s.name == s.mod_id.clone().unwrap_or_default() {
            s.name = display;
        }
        let detail: String = detail.trim().chars().take(300).collect();
        if !s
            .reasons
            .iter()
            .any(|r| r.kind == kind && r.detail == detail)
        {
            s.score += score;
            // repeated evidence of the same kind counts less
            if s.reasons.iter().any(|r| r.kind == kind) {
                s.score -= score / 2;
            }
            s.reasons.push(Reason { kind, detail });
        }
    }

    /// Map a class name to a mod via the index, else via lock slugs in the package path.
    fn class_owner(&self, class: &str, allow_guess: bool) -> Option<String> {
        if CORE_PACKAGES.iter().any(|p| class.starts_with(p)) {
            return None;
        }
        if let Some(m) = self.index.by_class(class) {
            return Some(m.mod_id.clone());
        }
        let segs: Vec<&str> = class.split('.').collect();
        // only package segments, not the class name
        for seg in segs.iter().take(segs.len().saturating_sub(1)).take(5) {
            let n = norm(seg);
            if n.len() < 3
                || matches!(
                    n.as_str(),
                    "com"
                        | "net"
                        | "org"
                        | "dev"
                        | "mods"
                        | "mod"
                        | "client"
                        | "common"
                        | "server"
                        | "github"
                        | "mixin"
                        | "util"
                        | "api"
                        | "core"
                        | "main"
                )
            {
                continue;
            }
            if let Some(e) = self
                .lock
                .entries
                .iter()
                .find(|e| e.kind == Kind::Mod && norm(&e.slug) == n)
            {
                return Some(e.slug.clone());
            }
            if let Some(m) = self.index.by_id(seg) {
                return Some(m.mod_id.clone());
            }
        }
        // no index, no lock: the first non-generic package segment (e.g. "waves", "dragonminez")
        if allow_guess && self.index.mods.is_empty() && segs.len() > 2 {
            return segs[..segs.len() - 1]
                .iter()
                .find(|s| !GENERIC_SEGMENTS.contains(s) && s.len() > 2)
                .map(|s| s.to_string());
        }
        None
    }
}

/// Analyzes crash-report / log text.
pub fn analyze(text: &str, index: &ModIndex, lock: &ModsLock) -> CrashAnalysis {
    let mut acc = Acc {
        index,
        lock,
        map: HashMap::new(),
        files: HashMap::new(),
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut out = CrashAnalysis::default();

    // pass 0: mod tables ("file.jar |Name |id |version")
    for l in &lines {
        if let Some(c) = MOD_TABLE.captures(l) {
            acc.files
                .insert(c[3].trim().to_string(), c[1].trim().to_string());
        }
    }

    // summary
    if let Some(i) = lines.iter().position(|l| l.starts_with("Description: ")) {
        let desc = lines[i]["Description: ".len()..].trim();
        let exc = lines[i + 1..]
            .iter()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.trim());
        out.summary = Some(match exc {
            Some(e) => format!("{desc}: {e}"),
            None => desc.to_string(),
        });
    } else if let Some(l) = lines.iter().find(|l| {
        let t = l.trim_start();
        !t.starts_with("at ")
            && (t.contains("Exception") || t.contains("Error:") || t.contains("incompatible"))
    }) {
        out.summary = Some(l.trim().chars().take(300).collect());
    }

    let mut in_suspected = false;
    let mut cur_mod_section: Option<String> = None;
    let mut frame_count = 0usize;
    let mut stack_frames_seen = 0usize;
    for (i, raw) in lines.iter().enumerate() {
        // drop Forge's "{re:mixin,pl:mixin:APP:...}" trailers: they list every mixin
        // applied to a class, not culprits
        let line = match raw.find(" {") {
            Some(p) if raw.trim_start().starts_with("at ") => &raw[..p],
            _ => raw,
        };
        let t = line.trim();

        // --- Fabric resolution errors
        if let Some(c) = FABRIC_MOD_LINE.captures(line) {
            let (name, id, rest) = (&c[1], &c[2], &c[4]);
            let (kind, score) = if rest.contains("which is missing") {
                (ReasonKind::MissingDependency, 60)
            } else if rest.contains("is incompatible") {
                (ReasonKind::Incompatible, 50)
            } else if rest.contains("requires")
                || rest.contains("wrong version")
                || rest.contains("conflicting version")
            {
                (ReasonKind::WrongVersion, 50)
            } else {
                (ReasonKind::NamedByLoader, 30)
            };
            acc.add(Some(id), Some(name), None, kind, score, t);
            if kind == ReasonKind::MissingDependency {
                if let Some(m) = MISSING_OF
                    .captures(rest)
                    .or_else(|| QUOTED_ID.captures(rest))
                {
                    let dep = m.get(m.len() - 1).unwrap().as_str();
                    if !Acc::is_core(dep) {
                        out.hints
                            .push(format!("{name} needs {dep}, which is not installed"));
                    }
                }
            }
            // the other side of an incompatibility is involved too
            if kind == ReasonKind::Incompatible {
                if let Some(o) = QUOTED_ID.captures(rest) {
                    acc.add(
                        Some(&o[2]),
                        Some(&o[1]),
                        None,
                        ReasonKind::Incompatible,
                        25,
                        t,
                    );
                }
            }
            continue;
        }
        if let Some(c) = FABRIC_REPLACE.captures(line) {
            acc.add(
                Some(&c[2]),
                Some(&c[1]),
                None,
                ReasonKind::NamedByLoader,
                20,
                t,
            );
            continue;
        }

        // --- Forge / NeoForge dependency errors
        if let Some(c) = FORGE_DEP.captures(line) {
            let (dep, by, range, actual) = (&c[1], &c[2], &c[3], &c[4]);
            if actual.contains("MISSING") {
                acc.add(Some(by), None, None, ReasonKind::MissingDependency, 60, t);
                if !Acc::is_core(dep) {
                    out.hints
                        .push(format!("{by} needs {dep} {range}, which is not installed"));
                }
            } else {
                acc.add(Some(by), None, None, ReasonKind::WrongVersion, 50, t);
                out.hints
                    .push(format!("{by} needs {dep} {range}, found {actual}"));
            }
            continue;
        }
        if let Some(c) = FML_REQUIRES.captures(line) {
            if line.contains("Failure message")
                || line.contains("Error during pre-loading")
                || line.contains("requires")
            {
                let kind = if lines
                    .get(i + 1)
                    .is_some_and(|n| n.contains("not installed"))
                {
                    ReasonKind::MissingDependency
                } else {
                    ReasonKind::WrongVersion
                };
                acc.add(Some(&c[1]), None, None, kind, 50, t);
                if let Some(n) = lines.get(i + 1) {
                    if n.contains("Currently,") {
                        out.hints.push(format!(
                            "{} {} {}",
                            &c[1],
                            "requires",
                            c[2].to_string() + " " + &c[3]
                        ));
                    }
                }
            }
        }

        // --- Mixin failures
        if let Some(c) = MIXIN_APPLY.captures(line) {
            acc.add(Some(&c[1]), None, None, ReasonKind::MixinFailed, 70, t);
        } else if (t.contains("Mixin") || t.contains("mixin"))
            && (t.contains("fail")
                || t.contains("Invalid")
                || t.contains("cannot inject")
                || t.contains("FAILED")
                || t.contains("Critical injection failure"))
            && !t.starts_with("at ")
        {
            if let Some(c) = MIXIN_FROM_MOD.captures(line) {
                acc.add(Some(&c[1]), None, None, ReasonKind::MixinFailed, 50, t);
            } else if let Some(c) = MIXIN_CFG.captures(line) {
                let cfg = &c[1];
                let owner = index
                    .by_mixin_config(cfg)
                    .map(|m| m.mod_id.clone())
                    .unwrap_or_else(|| cfg.split(['.', '-']).next().unwrap_or(cfg).to_string());
                acc.add(Some(&owner), None, None, ReasonKind::MixinFailed, 40, t);
            }
        }
        if let Some(c) = MIXIN_MERGED.captures(line) {
            if let Some(owner) = acc.class_owner(&c[1], true) {
                acc.add(Some(&owner), None, None, ReasonKind::MixinConflict, 20, t);
            }
        }

        // --- Forge crash report sections
        if t.starts_with("Suspected Mod") {
            in_suspected = !t.ends_with("NONE");
            if let Some(c) = SUSPECTED_INLINE.captures(t) {
                acc.add(
                    Some(&c[2]),
                    Some(&c[1]),
                    None,
                    ReasonKind::NamedByLoader,
                    45,
                    t,
                );
            }
            continue;
        }
        if in_suspected {
            if t.starts_with("Stacktrace:") || t.starts_with("--") {
                in_suspected = false;
            } else if let Some(c) = SUSPECTED_ENTRY.captures(line) {
                acc.add(
                    Some(&c[2]),
                    Some(&c[1]),
                    None,
                    ReasonKind::NamedByLoader,
                    45,
                    t,
                );
                continue;
            } else {
                continue; // detail lines of the suspected list
            }
        }
        if let Some(c) = MOD_SECTION.captures(line) {
            cur_mod_section = Some(c[1].to_string());
            continue;
        }
        if let Some(id) = &cur_mod_section {
            if let Some(c) = MOD_FILE.captures(t) {
                let file = c[1]
                    .trim()
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("")
                    .to_string();
                acc.files.insert(id.clone(), file);
            }
            if t.starts_with("Failure message:") {
                let id = id.clone();
                let file = acc.files.get(&id).cloned();
                acc.add(
                    Some(&id),
                    None,
                    file.as_deref(),
                    ReasonKind::NamedByLoader,
                    50,
                    t,
                );
                if t.contains("requires") {
                    if let Some(n) = lines.get(i + 1) {
                        out.hints.push(format!(
                            "{} — {}",
                            t.trim_start_matches("Failure message:").trim(),
                            n.trim()
                        ));
                    }
                }
            }
            if t.starts_with("Stacktrace:") || t.is_empty() {
                cur_mod_section = None;
            }
        }

        // --- Missing classes
        if let Some(c) = CLASS_NOT_FOUND.captures(line) {
            let class = c[1].replace('/', ".");
            let h = format!("missing class {class} (a dependency is probably missing or outdated)");
            if !out.hints.contains(&h) {
                out.hints.push(h);
            }
        }
        if t.contains("OutOfMemoryError") {
            let h = "Java ran out of memory: give the instance more RAM".to_string();
            if !out.hints.contains(&h) {
                out.hints.push(h);
            }
        }

        // --- Stack frames
        if t.starts_with("at ") {
            stack_frames_seen += 1;
            // the first stack trace matters most
            let weight = match stack_frames_seen {
                0..=3 => 4,
                4..=8 => 3,
                9..=40 => 1,
                _ => 0,
            };
            let prev_is_frame = i > 0 && lines[i - 1].trim_start().starts_with("at ");
            if !prev_is_frame {
                frame_count = 0;
            }
            frame_count += 1;
            if weight == 0 || frame_count > 25 {
                continue;
            }
            if let Some(c) = MIXIN_HANDLER.captures(t) {
                acc.add(
                    Some(&c[1]),
                    None,
                    None,
                    ReasonKind::StackFrame,
                    15 * weight,
                    t,
                );
            }
            if let Some(c) = TRANSFORMER.captures(t) {
                acc.add(
                    Some(&c[1]),
                    None,
                    None,
                    ReasonKind::StackFrame,
                    6 * weight,
                    t,
                );
                continue;
            }
            let Some(fc) = FRAME.captures(t) else {
                continue;
            };
            let class = fc[1].to_string();
            // "at ...callback.X" (elided package) or core code
            if class.starts_with('.') || CORE_PACKAGES.iter().any(|p| class.starts_with(p)) {
                continue;
            }
            if let Some(c) = JAR_IN_FRAME.captures(t) {
                let jar = c[1].to_string();
                let id = index
                    .by_file(&jar)
                    .map(|m| m.mod_id.clone())
                    .or_else(|| lock.find_file(Kind::Mod, &jar).map(|e| e.slug.clone()))
                    .or_else(|| {
                        acc.files
                            .iter()
                            .find(|(_, f)| **f == jar)
                            .map(|(id, _)| id.clone())
                    })
                    .or_else(|| acc.class_owner(&class, false))
                    .unwrap_or_else(|| id_from_jar(&jar));
                acc.add(
                    Some(&id),
                    None,
                    Some(&jar),
                    ReasonKind::StackFrame,
                    6 * weight,
                    t,
                );
                continue;
            }
            if let Some(owner) = acc.class_owner(&class, true) {
                acc.add(
                    Some(&owner),
                    None,
                    None,
                    ReasonKind::StackFrame,
                    5 * weight,
                    t,
                );
            }
        }
    }

    let mut suspects: Vec<Suspect> = acc.map.into_values().collect();
    suspects.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
    out.suspects = suspects;
    out.hints.dedup();
    out
}

/// Guess a mod id from a jar name: `citadel-2.6.1-1.20.1.jar` → `citadel`.
fn id_from_jar(jar: &str) -> String {
    let base = jar.trim_end_matches(".jar");
    let b = base.as_bytes();
    for i in 0..b.len() {
        if (b[i] == b'-' || b[i] == b'_' || b[i] == b'+')
            && b.get(i + 1).is_some_and(|c| {
                c.is_ascii_digit()
                    || (*c == b'v' && b.get(i + 2).is_some_and(|d| d.is_ascii_digit()))
                    || *c == b'['
                    || *c == b'('
            })
        {
            return base[..i].to_string();
        }
    }
    base.to_string()
}

/// Newest crash report in `<game_dir>/crash-reports` (if any).
pub fn latest_crash_report(game_dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(game_dir.join("crash-reports"))
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// Analyzes an instance: newest crash report (optional) + logs/latest.log, jars in mods/,
/// and the lock.
pub fn analyze_instance(target: &Target, include_crash_report: bool) -> Result<CrashAnalysis> {
    let mut text = String::new();
    if include_crash_report {
        if let Some(p) = latest_crash_report(&target.game_dir) {
            text.push_str(&String::from_utf8_lossy(
                &std::fs::read(&p).unwrap_or_default(),
            ));
            text.push('\n');
        }
    }
    let log = target.game_dir.join("logs").join("latest.log");
    if let Ok(b) = std::fs::read(&log) {
        text.push_str(&String::from_utf8_lossy(&b));
    }
    let index = ModIndex::scan(&target.folder(Kind::Mod));
    let lock = ModsLock::load(&target.lock_path)?;
    Ok(analyze(&text, &index, &lock))
}
