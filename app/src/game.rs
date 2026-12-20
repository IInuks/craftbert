//! Launch, running games, logs, crash analysis, pre-launch check.

use crate::backend::{Backend, Running};
use crate::error::{ApiError, ApiResult};
use crate::instances::target;
use crate::util;
use cb_core::check::{ProblemKind, Severity};
use cb_core::{Instance, LaunchOptions, Prepared, Progress, ProgressFn, Stage};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Removes the instance from `launching` when the launch attempt ends.
struct LaunchGuard<'a>(&'a Backend, String);

impl Drop for LaunchGuard<'_> {
    fn drop(&mut self) {
        self.0.launching.lock().unwrap().remove(&self.1);
    }
}

pub fn stage_name(s: Stage) -> &'static str {
    match s {
        Stage::Metadata => "Versionsdaten",
        Stage::Java => "Java",
        Stage::Client => "Spieldatei",
        Stage::Libraries => "Bibliotheken",
        Stage::Natives => "Native Bibliotheken",
        Stage::Assets => "Assets",
        Stage::Loader => "Loader",
        Stage::Processors => "Loader einrichten",
        Stage::Done => "Fertig",
    }
}

// ---------------------------------------------------------------- log parsing

fn log_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    // [12:34:56] [Render thread/INFO]: text      (vanilla)
    // [12:34:56] [main/INFO] (Minecraft) text    (Fabric)
    RE.get_or_init(|| {
        regex::Regex::new(r"^\[(?:[^\]]*?)(\d{2}:\d{2}:\d{2})(?:\.\d+)?\] \[([^\]]*?)/(TRACE|DEBUG|INFO|WARN|WARNING|ERROR|FATAL)\]:? ?(?:\(([^)]*)\) )?(.*)$")
            .unwrap()
    })
}

/// One output line → `LogLine` (level/thread parsed from the log4j pattern when possible).
pub fn parse_log_line(instance_id: &str, line: &str, stderr: bool, ts: &str) -> Value {
    if let Some(c) = log_re().captures(line) {
        let level = match &c[3] {
            "TRACE" | "DEBUG" => "DEBUG",
            "WARNING" => "WARN",
            l => l,
        };
        let text = match c.get(4) {
            Some(src) if src.as_str() != "Minecraft" => format!("({}) {}", src.as_str(), &c[5]),
            _ => c[5].to_string(),
        };
        return json!({"instance_id": instance_id, "ts": ts, "level": level, "thread": &c[2], "text": text});
    }
    let level = if line.contains("Exception") || line.trim_start().starts_with("at ") || line.contains("---- Minecraft Crash Report") {
        "ERROR"
    } else if stderr {
        "WARN"
    } else {
        "INFO"
    };
    json!({"instance_id": instance_id, "ts": ts, "level": level, "thread": "", "text": line})
}

// ---------------------------------------------------------------- sessions (stats)

pub const SESSIONS_FILE: &str = "sessions.json";

pub fn record_session(root: &Path, instance_id: &str, start: i64, seconds: u64) -> ApiResult<()> {
    let path = root.join(SESSIONS_FILE);
    let mut list = util::read_json(&path)?.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    list.push(json!({"instance_id": instance_id, "start": start, "seconds": seconds}));
    if list.len() > 5000 {
        list.drain(..list.len() - 5000);
    }
    util::write_json(&path, &Value::Array(list))
}

pub fn load_sessions(root: &Path) -> Vec<(String, i64, u64)> {
    util::read_json(&root.join(SESSIONS_FILE))
        .ok()
        .flatten()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|s| Some((s["instance_id"].as_str()?.to_string(), s["start"].as_i64()?, s["seconds"].as_u64()?)))
        .collect()
}

fn crash_report_mtime(game_dir: &Path) -> Option<std::time::SystemTime> {
    cb_mods::crash::latest_crash_report(game_dir).and_then(|p| p.metadata().ok()?.modified().ok())
}

impl Backend {
    // ------------------------------------------------------------ pre-launch check

    pub async fn prelaunch_check(&self, id: &str) -> ApiResult<Value> {
        let inst = self.instance_get(id)?;
        let mut issues: Vec<Value> = Vec::new();
        for p in cb_core::check::check(&self.paths, &inst).await {
            let level = match p.severity {
                Severity::Error => "error",
                Severity::Warning => "warn",
                Severity::Info => "info",
            };
            let code = serde_json::to_value(p.kind).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
            issues.push(json!({"level": level, "code": code, "text": problem_text(p.kind, p.severity, &p.message)}));
        }
        let t = target(self, &inst);
        let lock = cb_mods::ModsLock::load(&t.lock_path).unwrap_or_default();
        let title_of = |pid: &str| {
            lock.entries
                .iter()
                .find(|e| e.project_id == pid || e.slug == pid)
                .map(|e| e.display_name().to_string())
                .unwrap_or_else(|| pid.to_string())
        };
        for p in lock.problems(&t.game_dir) {
            match p {
                cb_mods::LockProblem::MissingDependency { mod_, dependency, disabled } => issues.push(json!({
                    "level": "warn", "code": "missing_dependency",
                    "text": if disabled {
                        format!("{} braucht {}, das ist aber ausgeschaltet.", title_of(&mod_), title_of(&dependency))
                    } else {
                        format!("{} braucht {}, das fehlt.", title_of(&mod_), title_of(&dependency))
                    },
                })),
                cb_mods::LockProblem::Incompatible { mod_, other } => issues.push(json!({
                    "level": "warn", "code": "incompatible",
                    "text": format!("{} und {} vertragen sich laut Mod-Angaben nicht.", title_of(&mod_), title_of(&other)),
                })),
                cb_mods::LockProblem::FileMissing { filename } => issues.push(json!({
                    "level": "warn", "code": "file_missing", "mod": filename,
                    "text": format!("{filename} steht in der Mod-Liste, fehlt aber im Ordner."),
                })),
            }
        }
        let unknown = crate::modsapi::untracked_files(&t, &lock);
        for (file, _kind) in unknown.iter().filter(|(_, k)| *k == cb_mods::Kind::Mod) {
            issues.push(json!({"level": "info", "code": "unknown_file", "mod": file, "text": format!("{file} hat keine bekannte Herkunft.")}));
        }
        if inst.loader.kind == cb_core::LoaderKind::Vanilla && crate::instances::mod_count(&t.game_dir) > 0 {
            issues.push(json!({"level": "warn", "code": "vanilla_mods", "text": "Vanilla lädt keine Mods: Die Dateien im Mod-Ordner bleiben ungenutzt."}));
        }
        let ok = !issues.iter().any(|i| i["level"] == "error");
        Ok(json!({"ok": ok, "issues": issues}))
    }

    // ------------------------------------------------------------ launch

    /// Account → launch values. Refreshes an expired Microsoft token first.
    pub async fn launch_auth(&self, account_id: Option<&str>) -> ApiResult<cb_core::LaunchAuth> {
        let mut store = self.accounts.lock().await;
        let id = match account_id.filter(|s| !s.is_empty()) {
            Some(s) => Some(uuid::Uuid::parse_str(s).map_err(|_| ApiError::new("no_account", "Dieses Konto gibt es nicht."))?),
            None => store.active_id(),
        };
        let no_account = || ApiError::new("no_account", "Kein Konto ausgewählt. Melde dich im Konto-Panel an.");
        let id = id.ok_or_else(no_account)?;
        let acc = store.get(id).cloned().ok_or_else(no_account)?;
        let client_id = self.settings().client_id();
        let acc = if acc.is_expired() {
            let auth = cb_auth::Authenticator::new(client_id.as_deref()).map_err(|e| ApiError::new("auth_expired", e.user_message()))?;
            let fresh = store.ensure_fresh(&auth, id).await.map_err(|e| {
                let code = if e.code() == "network" { "network" } else { "auth_expired" };
                ApiError::new(code, format!("Die Anmeldung von {} ist abgelaufen. {}", acc.name, e.user_message()))
            })?;
            self.emit("accounts_changed", json!({}));
            fresh
        } else {
            acc
        };
        Ok(core_launch_auth(acc.launch_auth(client_id.as_deref())))
    }

    /// Prepare (download/install) as a visible job; waits for it. Cancel → `cancelled`.
    async fn prepare_job(&self, inst: &Instance) -> ApiResult<Prepared> {
        let (tx, rx) = tokio::sync::oneshot::channel::<ApiResult<Prepared>>();
        let paths = self.paths.clone();
        let mut inst2 = inst.clone();
        self.jobs.spawn(format!("{} vorbereiten", inst.name), Some(inst.id.clone()), "bytes", move |ctx| async move {
            let c2 = ctx.clone();
            let progress: ProgressFn = Arc::new(move |p: Progress| {
                if p.stage == Stage::Done {
                    return;
                }
                let name = match &p.message {
                    Some(m) if p.stage == Stage::Java => format!("Java ({m})"),
                    _ => stage_name(p.stage).to_string(),
                };
                if p.bytes_total > 0 {
                    c2.progress(&name, "bytes", p.bytes_done as f64, p.bytes_total as f64);
                } else {
                    c2.progress(&name, "files", p.files_done as f64, p.files_total.max(1) as f64);
                }
            });
            let r = cb_core::prepare(&paths, &mut inst2, &progress).await.map_err(ApiError::from);
            let out = r.as_ref().map(|_| ()).map_err(Clone::clone);
            let _ = tx.send(r);
            out
        });
        rx.await.map_err(|_| ApiError::cancelled())?
    }

    pub async fn instance_launch(self: &Arc<Self>, id: &str, account_id: Option<&str>) -> ApiResult<Value> {
        let inst = self.instance_get(id)?;
        if self.is_running(id) {
            return Err(ApiError::new("already_running", format!("{} läuft schon.", inst.name)));
        }
        if !self.launching.lock().unwrap().insert(id.to_string()) {
            return Err(ApiError::new("already_running", format!("{} startet gerade.", inst.name)));
        }
        let guard = LaunchGuard(self, id.to_string());
        let auth = self.launch_auth(account_id).await?;

        self.emit("instance_state", json!({"id": id, "status": "preparing"}));
        let mut prepared = match self.prepare_job(&inst).await {
            Ok(p) => p,
            Err(e) => {
                drop(guard);
                self.emit("instance_state", json!({"id": id, "status": self.status(&inst)}));
                return Err(e);
            }
        };
        // prepare may have resolved + saved the loader version
        let inst = self.instance_get(id)?;
        if let Some(w) = self.settings().game_wrapper() {
            prepared.java = write_java_wrapper(&self.paths.meta().join("wrappers"), &w, &prepared.java)?;
        }
        self.crashed.lock().unwrap().remove(id);
        self.crash_results.lock().unwrap().remove(id);

        let me = Arc::downgrade(self);
        let iid = id.to_string();
        // Raw stdout/stderr of this session (GLFW/JVM errors never reach latest.log).
        let out_path = self.paths.game_dir(id).join("logs").join("launcher-output.log");
        let _ = std::fs::create_dir_all(out_path.parent().unwrap_or(Path::new(".")));
        let out_file = std::sync::Mutex::new(std::fs::File::create(&out_path).ok());
        let log: cb_core::launch::LogFn = Arc::new(move |l: cb_core::LogLine| {
            if let Some(f) = out_file.lock().unwrap().as_mut() {
                use std::io::Write;
                let _ = writeln!(f, "{}", l.line);
            }
            if let Some(b) = me.upgrade() {
                let v = parse_log_line(&iid, &l.line, l.stream == cb_core::LogStream::Stderr, &util::now_iso());
                b.emit("log_line", v);
            }
        });
        let game_dir = self.paths.game_dir(id);
        let crash_before = crash_report_mtime(&game_dir);
        let started = util::now_unix();
        let game = match cb_core::launch(&self.paths, &inst, &prepared, &auth, &LaunchOptions::default(), log).await {
            Ok(g) => g,
            Err(e) => {
                drop(guard);
                self.emit("instance_state", json!({"id": id, "status": self.status(&inst)}));
                return Err(e.into());
            }
        };
        let pid = game.pid();
        self.running.lock().unwrap().insert(id.to_string(), Running { kill: game.kill_handle() });
        drop(guard);
        self.emit("instance_state", json!({"id": id, "status": "running"}));
        let hide = self.settings().close_on_launch;
        if hide {
            self.host.set_main_visible(false);
        }

        let me = self.clone();
        let iid = id.to_string();
        tokio::spawn(async move {
            let (code, session_s, killed) = match game.wait().await {
                Ok(e) => (e.code, e.playtime_s, e.killed),
                Err(e) => {
                    tracing::warn!("wait failed: {e}");
                    (None, (util::now_unix() - started).max(0) as u64, false)
                }
            };
            me.on_exit(&iid, code, session_s, killed, started, crash_before).await;
            if hide {
                me.host.set_main_visible(true);
            }
        });
        Ok(json!({"pid": pid}))
    }

    async fn on_exit(&self, id: &str, code: Option<i32>, session_s: u64, killed: bool, started: i64, crash_before: Option<std::time::SystemTime>) {
        self.running.lock().unwrap().remove(id);
        if let Err(e) = record_session(self.root(), id, started, session_s) {
            tracing::warn!("cannot record session: {}", e.message);
        }
        let game_dir = self.paths.game_dir(id);
        let new_report = crash_report_mtime(&game_dir).is_some_and(|t| Some(t) != crash_before);
        let crashed = !killed && (new_report || code.is_some_and(|c| c != 0));
        let mut analysis = Value::Null;
        if crashed {
            self.crashed.lock().unwrap().insert(id.to_string());
            analysis = self.crash_analyze(id).unwrap_or(Value::Null);
            self.crash_results.lock().unwrap().insert(id.to_string(), analysis.clone());
        }
        let status = if crashed { "crashed" } else { "ready" };
        self.emit("instance_state", json!({"id": id, "status": status}));
        self.emit(
            "instance_exit",
            json!({"id": id, "code": code, "crashed": crashed, "session_s": session_s, "analysis": analysis}),
        );
        self.instances_changed();
    }

    pub fn instance_kill(&self, id: &str) -> ApiResult<()> {
        if let Some(r) = self.running.lock().unwrap().get(id) {
            r.kill.kill();
        }
        Ok(())
    }

    /// Tail of logs/latest.log (500 lines).
    pub fn log_read(&self, id: &str) -> ApiResult<Vec<Value>> {
        let inst = self.instance_get(id)?;
        let path = self.paths.game_dir(&inst.id).join("logs").join("latest.log");
        let Ok(bytes) = std::fs::read(&path) else { return Ok(vec![]) };
        let ts = path
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| util::iso(d.as_secs() as i64))
            .unwrap_or_else(util::now_iso);
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(500);
        Ok(lines[start..].iter().map(|l| parse_log_line(id, l, false, &ts)).collect())
    }

    /// cb-mods crash analyzer → `CrashAnalysis` (docs/API.md) or null when there is nothing to analyze.
    pub fn crash_analyze(&self, id: &str) -> ApiResult<Value> {
        let inst = self.instance_get(id)?;
        let t = target(self, &inst);
        let report = cb_mods::crash::latest_crash_report(&t.game_dir);
        let has_log = t.game_dir.join("logs/latest.log").is_file();
        let output = t.game_dir.join("logs").join("launcher-output.log");
        if report.is_none() && !has_log && !output.is_file() {
            return Ok(Value::Null);
        }
        let a = cb_mods::analyze_instance(&t, true)?;
        if a.suspects.is_empty() && a.summary.is_none() {
            // No mod to blame (e.g. GL/driver errors): show the last error lines of the
            // raw game output, which never reach latest.log.
            let text = std::fs::read_to_string(&output).unwrap_or_default();
            return Ok(output_tail_json(&text, &output));
        }
        Ok(crash_json(&a, report.as_deref()))
    }
}

/// Shell script that runs `java` through a command prefix (`strat void java …`).
pub fn write_java_wrapper(dir: &Path, wrapper: &str, java: &Path) -> ApiResult<std::path::PathBuf> {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let script = format!("#!/bin/sh\n# generated by craftbert (setting game_wrapper)\nexec {wrapper} {} \"$@\"\n", quote(&java.display().to_string()));
    let name = format!("java-{:016x}.sh", {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        script.hash(&mut h);
        h.finish()
    });
    let path = dir.join(name);
    if !path.is_file() {
        util::write_atomic(&path, script.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(path)
}

pub fn core_launch_auth(a: cb_auth::LaunchAuth) -> cb_core::LaunchAuth {
    cb_core::LaunchAuth {
        name: a.name,
        uuid: a.uuid,
        access_token: a.access_token,
        user_type: a.user_type,
        xuid: Some(a.xuid).filter(|x| !x.is_empty()),
        client_id: Some(a.client_id).filter(|c| !c.is_empty()),
    }
}

fn problem_text(kind: ProblemKind, sev: Severity, detail: &str) -> String {
    use ProblemKind::*;
    let base = match kind {
        NotPrepared => "Die Spieldateien fehlen noch; sie werden beim Start geladen.",
        JavaMissing if sev == Severity::Info => "Java fehlt noch; es wird beim Start installiert.",
        JavaMissing => "Die eingestellte Java-Installation gibt es nicht.",
        JavaBroken => "Java lässt sich nicht starten.",
        JavaWrongVersion => "Diese Java-Version passt nicht zu dieser Minecraft-Version.",
        ClientJarMissing => "Die Spieldatei fehlt; sie wird beim Start geladen.",
        LibrariesMissing => "Bibliotheken fehlen; sie werden beim Start geladen.",
        AssetsMissing => "Assets fehlen; sie werden beim Start geladen.",
        LoaderVersionUnset => "Die neueste Loader-Version wird beim Start gewählt.",
        GameDirMissing => "Der Spielordner wird beim Start angelegt.",
        LowMemory => "Wenig Arbeitsspeicher für diese Instanz.",
    };
    if sev == Severity::Info || detail.is_empty() {
        base.to_string()
    } else {
        format!("{base} ({detail})")
    }
}

/// Crash info from the raw game output when the analyzer found nothing.
pub fn output_tail_json(text: &str, path: &Path) -> Value {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return Value::Null;
    }
    let is_err = |l: &str| {
        let x = l.to_ascii_lowercase();
        ["error", "exception", "failed", "fatal", "could not", "unable"].iter().any(|k| x.contains(k)) && !x.contains("/info]")
    };
    let errs: Vec<&str> = lines.iter().copied().filter(|l| is_err(l)).collect();
    let pick: Vec<&str> = if errs.is_empty() {
        lines[lines.len().saturating_sub(6)..].to_vec()
    } else {
        errs[errs.len().saturating_sub(8)..].to_vec()
    };
    let mut excerpt = pick.join("\n");
    if excerpt.chars().count() > 800 {
        excerpt = excerpt.chars().take(800).collect::<String>() + " …";
    }
    let gl = excerpt.contains("GLX") || excerpt.contains("GLFW") || excerpt.contains("EGL") || excerpt.contains("swapchain");
    let reason = if gl {
        "Keine Mod ist verdächtig: Das Spiel bekommt keinen OpenGL-Kontext (Grafiktreiber). Unter Bedrock: Einstellung game_wrapper = \"strat void\".".to_string()
    } else {
        "Keine Mod ist eindeutig verdächtig. Die letzten Fehlermeldungen des Spiels stehen unten.".to_string()
    };
    json!({
        "suspect": null, "confidence": "low", "reason": reason, "excerpt": excerpt,
        "report_path": path.display().to_string(),
    })
}

pub fn crash_json(a: &cb_mods::CrashAnalysis, report: Option<&Path>) -> Value {
    use cb_mods::ReasonKind::*;
    let report_path = report.map(|p| p.display().to_string());
    let mut hints = a.hints.join(" ");
    if !hints.is_empty() {
        hints = format!(" Hinweis: {hints}");
    }
    let Some(s) = a.suspects.first() else {
        return json!({
            "suspect": null, "confidence": "low",
            "reason": format!("Keine Mod ist eindeutig verdächtig.{hints}"),
            "excerpt": a.summary.clone().unwrap_or_default(),
            "report_path": report_path,
        });
    };
    let second = a.suspects.get(1).map(|x| x.score).unwrap_or(0);
    let confidence = if s.score >= 60 && second * 2 <= s.score {
        "high"
    } else if s.score >= 30 {
        "medium"
    } else {
        "low"
    };
    let name = &s.name;
    let reason = match s.reasons.first().map(|r| r.kind) {
        Some(MissingDependency) => format!("{name} fehlt eine Abhängigkeit."),
        Some(WrongVersion) => format!("{name} passt nicht zur installierten Version (Minecraft oder eine Abhängigkeit)."),
        Some(Incompatible) => format!("{name} verträgt sich laut Loader nicht mit einer anderen Mod."),
        Some(MixinFailed) => format!("Ein Mixin von {name} ließ sich nicht anwenden."),
        Some(NamedByLoader) => format!("Der Loader nennt {name} als Ursache."),
        Some(StackFrame) => format!("Code von {name} steht im Absturz-Stacktrace."),
        Some(MixinConflict) => format!("{name} ist an einem Mixin-Konflikt beteiligt."),
        None => format!("{name} ist verdächtig."),
    } + &hints;
    let mut excerpt = s.reasons.iter().map(|r| r.detail.as_str()).collect::<Vec<_>>().join(" … ");
    if excerpt.is_empty() {
        excerpt = a.summary.clone().unwrap_or_default();
    }
    if excerpt.chars().count() > 400 {
        excerpt = excerpt.chars().take(400).collect::<String>() + " …";
    }
    let file = s.entry.as_ref().map(|e| e.filename.clone()).or_else(|| s.filename.clone());
    let version = s.entry.as_ref().map(|e| e.version_number.clone()).unwrap_or_default();
    json!({
        "suspect": file.map(|f| json!({"file": f, "name": name, "version": version})),
        "confidence": confidence,
        "reason": reason,
        "excerpt": excerpt,
        "report_path": report_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testutil::backend;

    #[test]
    fn parses_log4j_lines() {
        let v = parse_log_line("i", "[12:34:56] [Render thread/INFO]: Setting user: Dev", false, "t");
        assert_eq!(v["level"], "INFO");
        assert_eq!(v["thread"], "Render thread");
        assert_eq!(v["text"], "Setting user: Dev");
        let f = parse_log_line("i", "[09:01:02] [main/WARN] (FabricLoader) Mod x is old", false, "t");
        assert_eq!(f["level"], "WARN");
        assert_eq!(f["thread"], "main");
        assert_eq!(f["text"], "(FabricLoader) Mod x is old");
        let m = parse_log_line("i", "[09:01:02] [main/INFO] (Minecraft) Setting user: Dev", false, "t");
        assert_eq!(m["text"], "Setting user: Dev");
        let raw = parse_log_line("i", "\tat net.minecraft.Foo.bar(Foo.java:1)", true, "t");
        assert_eq!(raw["level"], "ERROR");
        assert_eq!(parse_log_line("i", "hello", true, "t")["level"], "WARN");
    }

    #[test]
    fn output_tail_for_driver_errors() {
        let t = "[13:33:19] [Render thread/INFO]: Modifying process environment\nfailed to load driver: nvidia-drm\nX Error of failed request:  GLXBadCurrentWindow\n";
        let v = output_tail_json(t, Path::new("/x/launcher-output.log"));
        assert_eq!(v["suspect"], Value::Null);
        assert!(v["excerpt"].as_str().unwrap().contains("GLXBadCurrentWindow"));
        assert!(!v["excerpt"].as_str().unwrap().contains("Modifying"));
        assert!(v["reason"].as_str().unwrap().contains("OpenGL"));
        assert_eq!(output_tail_json("", Path::new("/x")), Value::Null);
    }

    #[test]
    fn java_wrapper_script() {
        let d = tempfile::tempdir().unwrap();
        let p = write_java_wrapper(d.path(), "echo", Path::new("/opt/j a/bin/java")).unwrap();
        let out = std::process::Command::new(&p).arg("-version").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "/opt/j a/bin/java -version");
    }

    #[test]
    fn sessions_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        record_session(d.path(), "a", 100, 30).unwrap();
        record_session(d.path(), "b", 200, 60).unwrap();
        assert_eq!(load_sessions(d.path()), vec![("a".into(), 100, 30), ("b".into(), 200, 60)]);
    }

    #[tokio::test]
    async fn launch_without_account_fails() {
        let (_d, _h, b) = backend();
        let i = b
            .instance_create(serde_json::from_value(json!({"name": "V", "mc_version": "1.21.4", "loader": {"kind": "vanilla"}})).unwrap())
            .unwrap();
        let e = b.instance_launch(i["id"].as_str().unwrap(), None).await.unwrap_err();
        assert_eq!(e.code, "no_account");
        assert!(!b.launching.lock().unwrap().contains("v"));
    }

    #[test]
    fn crash_mapping_uses_lock_entry() {
        let log = "[12:00:00] [main/WARN]: Mixin apply for mod sodium failed sodium.mixins.json:Foo from mod sodium\n";
        let lock: cb_mods::ModsLock = toml::from_str(
            r#"
            [[entry]]
            source = "modrinth"
            project_id = "AANobbMI"
            version_number = "0.6.13"
            title = "Sodium"
            slug = "sodium"
            filename = "sodium-0.6.13.jar"
            kind = "mod"
            "#,
        )
        .unwrap();
        let a = cb_mods::analyze(log, &cb_mods::ModIndex::default(), &lock);
        let v = crash_json(&a, None);
        assert_eq!(v["suspect"]["file"], "sodium-0.6.13.jar");
        assert_eq!(v["suspect"]["version"], "0.6.13");
        assert!(v["reason"].as_str().unwrap().contains("Mixin"));
        assert_eq!(v["confidence"], "high");
    }
}
