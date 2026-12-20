//! Building the java command line and running the game.

use crate::error::{Error, IoCtx, Result};
use crate::install::{self, Prepared};
use crate::instance::{Instance, InstanceStore};
use crate::paths::Paths;
use crate::util;
use crate::versions::{eval_args, Features, VersionJson};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};

pub const LAUNCHER_NAME: &str = "craftbert";

/// Account data handed to the game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchAuth {
    pub name: String,
    /// UUID without or with dashes (passed through as given).
    pub uuid: String,
    pub access_token: String,
    /// `"msa"` for Microsoft accounts, `"legacy"` for offline.
    pub user_type: String,
    #[serde(default)]
    pub xuid: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
}

impl LaunchAuth {
    /// Offline account (dev/testing): UUID v3 of `OfflinePlayer:<name>` like vanilla.
    pub fn offline(name: &str) -> Self {
        Self {
            name: name.to_string(),
            uuid: offline_uuid(name),
            access_token: "0".into(),
            user_type: "legacy".into(),
            xuid: None,
            client_id: None,
        }
    }
}

/// Vanilla's offline UUID (name-based v3, no dashes).
pub fn offline_uuid(name: &str) -> String {
    use md5::{Digest, Md5};
    let mut h: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}").as_bytes()).into();
    h[6] = (h[6] & 0x0f) | 0x30;
    h[8] = (h[8] & 0x3f) | 0x80;
    hex::encode(h)
}

/// Optional launch settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LaunchOptions {
    #[serde(default)]
    pub resolution: Option<(u32, u32)>,
    #[serde(default)]
    pub demo: bool,
    /// Join a world directly (world folder name).
    #[serde(default)]
    pub quick_play_singleplayer: Option<String>,
    /// Join a server directly (`host[:port]`).
    #[serde(default)]
    pub quick_play_multiplayer: Option<String>,
}

/// Fully built command (inspectable for the UI / tests).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchCommand {
    pub java: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

impl LaunchCommand {
    /// Args with the access token masked (for logs).
    pub fn redacted_args(&self, auth: &LaunchAuth) -> Vec<String> {
        self.args
            .iter()
            .map(|a| if a == &auth.access_token && a.len() > 4 { "<token>".to_string() } else { a.clone() })
            .collect()
    }
}

/// Replace every `${key}` with its value; unknown keys stay as they are.
pub fn substitute(s: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                let key = &after[..end];
                match vars.get(key) {
                    Some(v) => out.push_str(v),
                    None => {
                        out.push_str("${");
                        out.push_str(key);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn classpath(paths: &Paths, v: &VersionJson) -> Vec<PathBuf> {
    let mut cp: Vec<PathBuf> = v
        .resolved_libraries(&Features::default())
        .into_iter()
        .filter(|l| !l.native)
        .map(|l| l.full_path(paths))
        .collect();
    let own = paths.version_jar(&v.id);
    cp.push(if own.is_file() { own } else { paths.version_jar(v.client_jar_id()) });
    cp
}

/// Build the java command line for a prepared instance.
pub fn build_command(
    paths: &Paths,
    inst: &Instance,
    prepared: &Prepared,
    auth: &LaunchAuth,
    opts: &LaunchOptions,
) -> Result<LaunchCommand> {
    let v = &prepared.version;
    let game_dir = inst.game_dir(paths);
    let natives = paths.natives(&v.id);
    let asset_id = v.asset_index_id();
    let sep = if cfg!(windows) { ";" } else { ":" };
    let cp = classpath(paths, v)
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(sep);

    // Legacy asset layouts.
    let mut game_assets = paths.assets();
    if let Ok(index) = install::load_asset_index(paths, &asset_id) {
        if index.map_to_resources {
            game_assets = game_dir.join("resources");
            install::copy_assets_to(paths, &index, &game_assets)?;
        } else if index.is_virtual {
            game_assets = paths.assets().join("virtual").join(&asset_id);
        }
    }

    let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("auth_player_name", auth.name.clone());
    vars.insert("version_name", v.id.clone());
    vars.insert("game_directory", s(&game_dir));
    vars.insert("assets_root", s(&paths.assets()));
    vars.insert("game_assets", s(&game_assets));
    vars.insert("assets_index_name", asset_id.clone());
    vars.insert("auth_uuid", auth.uuid.clone());
    vars.insert("auth_access_token", auth.access_token.clone());
    vars.insert("auth_session", format!("token:{}:{}", auth.access_token, auth.uuid));
    vars.insert("clientid", auth.client_id.clone().unwrap_or_default());
    vars.insert("auth_xuid", auth.xuid.clone().unwrap_or_else(|| "0".into()));
    vars.insert("user_type", auth.user_type.clone());
    vars.insert("user_properties", "{}".into());
    vars.insert("version_type", v.kind.clone().unwrap_or_else(|| "release".into()));
    vars.insert("natives_directory", s(&natives));
    vars.insert("launcher_name", LAUNCHER_NAME.into());
    vars.insert("launcher_version", env!("CARGO_PKG_VERSION").into());
    vars.insert("classpath", cp);
    vars.insert("classpath_separator", sep.into());
    vars.insert("library_directory", s(&paths.libraries()));
    let (w, h) = opts.resolution.unwrap_or((854, 480));
    vars.insert("resolution_width", w.to_string());
    vars.insert("resolution_height", h.to_string());
    vars.insert("quickPlaySingleplayer", opts.quick_play_singleplayer.clone().unwrap_or_default());
    vars.insert("quickPlayMultiplayer", opts.quick_play_multiplayer.clone().unwrap_or_default());
    vars.insert("quickPlayPath", s(&game_dir.join("quickPlay/log.json")));

    let features = Features::default()
        .with("is_demo_user", opts.demo)
        .with("has_custom_resolution", opts.resolution.is_some())
        .with("is_quick_play_singleplayer", opts.quick_play_singleplayer.is_some())
        .with("is_quick_play_multiplayer", opts.quick_play_multiplayer.is_some());

    let mut args = vec![format!("-Xmx{}M", inst.memory_mb.max(256))];
    if inst.jvm_args.is_empty() {
        if let Some(a) = &v.arguments {
            args.extend(eval_args(&a.default_user_jvm, &features));
        }
    } else {
        args.extend(inst.jvm_args.iter().cloned());
    }
    args.push("-Dlog4j2.formatMsgNoLookups=true".into());
    let (jvm, game) = match &v.arguments {
        Some(a) if !a.jvm.is_empty() || v.minecraft_arguments.is_none() => {
            let mut game = eval_args(&a.game, &features);
            if let Some(legacy) = &v.minecraft_arguments {
                if a.game.is_empty() {
                    game = legacy.split_whitespace().map(str::to_string).collect();
                }
            }
            (eval_args(&a.jvm, &features), game)
        }
        _ => (
            vec![
                "-Djava.library.path=${natives_directory}".to_string(),
                "-cp".to_string(),
                "${classpath}".to_string(),
            ],
            v.minecraft_arguments
                .as_deref()
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_string)
                .collect(),
        ),
    };
    args.extend(jvm);
    args.push(
        v.main_class
            .clone()
            .ok_or_else(|| Error::Launch(format!("version {} has no mainClass", v.id)))?,
    );
    args.extend(game);
    if v.arguments.is_none() || v.minecraft_arguments.is_some() {
        // Legacy versions: features via extra args.
        if let Some((w, h)) = opts.resolution {
            args.extend(["--width".into(), w.to_string(), "--height".into(), h.to_string()]);
        }
        if opts.demo {
            args.push("--demo".into());
        }
    }
    args.extend(inst.game_args.iter().cloned());
    let args = args.iter().map(|a| substitute(a, &vars)).collect();
    Ok(LaunchCommand {
        java: prepared.java.clone(),
        args,
        cwd: game_dir,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogStream {
    Stdout,
    Stderr,
}

/// One line of game output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub stream: LogStream,
    pub line: String,
}

pub type LogFn = Arc<dyn Fn(LogLine) + Send + Sync>;

/// Result of a finished game session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitInfo {
    /// `None` when killed by a signal.
    pub code: Option<i32>,
    pub playtime_s: u64,
    /// True when stopped through [`KillHandle`].
    pub killed: bool,
}

/// Lets another task stop the game while [`GameProcess::wait`] runs.
#[derive(Debug, Clone)]
pub struct KillHandle(tokio::sync::watch::Sender<bool>);

impl KillHandle {
    pub fn kill(&self) {
        let _ = self.0.send(true);
    }
}

/// A running game.
pub struct GameProcess {
    child: tokio::process::Child,
    pid: Option<u32>,
    instance_id: String,
    paths: Paths,
    started: std::time::Instant,
    started_unix: i64,
    readers: Vec<tokio::task::JoinHandle<()>>,
    kill_tx: tokio::sync::watch::Sender<bool>,
    kill_rx: tokio::sync::watch::Receiver<bool>,
}

impl GameProcess {
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn kill_handle(&self) -> KillHandle {
        KillHandle(self.kill_tx.clone())
    }

    /// Wait for exit, then add the playtime + last_played to instance.toml.
    pub async fn wait(mut self) -> Result<ExitInfo> {
        let mut killed = false;
        let status = loop {
            tokio::select! {
                s = self.child.wait() => break s?,
                r = self.kill_rx.changed() => {
                    if r.is_ok() && *self.kill_rx.borrow() {
                        killed = true;
                        let _ = self.child.start_kill();
                    } else if r.is_err() {
                        // All handles dropped: just wait.
                        break self.child.wait().await?;
                    }
                }
            }
        };
        for r in self.readers.drain(..) {
            let _ = r.await;
        }
        let playtime_s = self.started.elapsed().as_secs();
        let store = InstanceStore::new(self.paths.clone());
        if let Err(e) = store.add_playtime(&self.instance_id, playtime_s, self.started_unix) {
            tracing::warn!("cannot record playtime: {e}");
        }
        Ok(ExitInfo {
            code: status.code(),
            playtime_s,
            killed,
        })
    }
}

fn spawn_reader<R>(r: R, stream: LogStream, log: LogFn) -> tokio::task::JoinHandle<()>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut reader = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r']).to_string();
                    log(LogLine { stream, line });
                }
            }
        }
    })
}

/// Start the game. Output lines go to `log`; call [`GameProcess::wait`] to get
/// the exit code (and record playtime).
pub async fn launch(
    paths: &Paths,
    inst: &Instance,
    prepared: &Prepared,
    auth: &LaunchAuth,
    opts: &LaunchOptions,
    log: LogFn,
) -> Result<GameProcess> {
    let cmd = build_command(paths, inst, prepared, auth, opts)?;
    std::fs::create_dir_all(&cmd.cwd).at(&cmd.cwd)?;
    tracing::info!("launching {} {:?}", cmd.java.display(), cmd.redacted_args(auth));
    let mut child = tokio::process::Command::new(&cmd.java)
        .args(&cmd.args)
        .current_dir(&cmd.cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(false)
        .spawn()
        .map_err(|e| Error::Launch(format!("cannot start {}: {e}", cmd.java.display())))?;
    let mut readers = Vec::new();
    if let Some(out) = child.stdout.take() {
        readers.push(spawn_reader(out, LogStream::Stdout, log.clone()));
    }
    if let Some(err) = child.stderr.take() {
        readers.push(spawn_reader(err, LogStream::Stderr, log));
    }
    let started_unix = util::now_unix();
    if let Err(e) = InstanceStore::new(paths.clone()).touch_last_played(&inst.id) {
        tracing::debug!("cannot update last_played: {e}");
    }
    let (kill_tx, kill_rx) = tokio::sync::watch::channel(false);
    Ok(GameProcess {
        pid: child.id(),
        child,
        instance_id: inst.id.clone(),
        paths: paths.clone(),
        started: std::time::Instant::now(),
        started_unix,
        readers,
        kill_tx,
        kill_rx,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Loader;

    #[test]
    fn subst() {
        let mut v = HashMap::new();
        v.insert("a", "1".to_string());
        assert_eq!(substitute("x${a}y${b}z${", &v), "x1y${b}z${");
        assert_eq!(substitute("${a}${a}", &v), "11");
    }

    #[test]
    fn offline_uuid_matches_vanilla() {
        // Known value: offline UUID of "Notch".
        assert_eq!(offline_uuid("Notch"), "b50ad385829d3141a2167e7d7539ba7f");
    }

    fn prepared(json: &str) -> Prepared {
        Prepared {
            version_id: "v".into(),
            version: serde_json::from_str(json).unwrap(),
            java: "/usr/bin/java".into(),
        }
    }

    #[test]
    fn modern_args() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path());
        let mut inst = Instance::new("i", "I", "1.21.4", Loader::vanilla());
        inst.memory_mb = 2048;
        inst.game_args = vec!["--extra".into()];
        let p = prepared(
            r#"{"id":"1.21.4","type":"release","mainClass":"net.minecraft.client.main.Main",
            "arguments":{"game":["--username","${auth_player_name}","--uuid","${auth_uuid}",
              {"rules":[{"action":"allow","features":{"has_custom_resolution":true}}],"value":["--width","${resolution_width}"]}],
              "jvm":["-Djava.library.path=${natives_directory}","-cp","${classpath}"],
              "default-user-jvm":[{"value":["-XX:+UseZGC"]}]},
            "libraries":[{"name":"a:b:1","downloads":{"artifact":{"path":"a/b.jar","url":"u"}}}],
            "assetIndex":{"id":"19","url":"x"}}"#,
        );
        let auth = LaunchAuth::offline("Tester");
        let cmd = build_command(&paths, &inst, &p, &auth, &LaunchOptions::default()).unwrap();
        let a = &cmd.args;
        assert_eq!(a[0], "-Xmx2048M");
        assert_eq!(a[1], "-XX:+UseZGC");
        let main = a.iter().position(|x| x == "net.minecraft.client.main.Main").unwrap();
        assert_eq!(a[main + 1..], ["--username", "Tester", "--uuid", &auth.uuid, "--extra"]);
        let cp = &a[a.iter().position(|x| x == "-cp").unwrap() + 1];
        assert!(cp.contains("libraries/a/b.jar"));
        assert!(cp.ends_with("versions/1.21.4/1.21.4.jar"));
        assert!(!a.iter().any(|x| x.contains("${")));
        assert_eq!(cmd.cwd, paths.game_dir("i"));
        // Custom JVM args replace default-user-jvm.
        inst.jvm_args = vec!["-XX:+UseG1GC".into()];
        let opts = LaunchOptions {
            resolution: Some((1280, 720)),
            ..Default::default()
        };
        let cmd = build_command(&paths, &inst, &p, &auth, &opts).unwrap();
        assert_eq!(cmd.args[1], "-XX:+UseG1GC");
        assert!(cmd.args.windows(2).any(|w| w == ["--width", "1280"]));
    }

    #[test]
    fn legacy_args() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path());
        let inst = Instance::new("i", "I", "1.8.9", Loader::vanilla());
        let p = prepared(
            r#"{"id":"1.8.9","mainClass":"net.minecraft.client.main.Main",
            "minecraftArguments":"--username ${auth_player_name} --session ${auth_session} --userProperties ${user_properties}"}"#,
        );
        let auth = LaunchAuth::offline("Old");
        let cmd = build_command(&paths, &inst, &p, &auth, &LaunchOptions::default()).unwrap();
        let a = &cmd.args;
        assert!(a.iter().any(|x| x.starts_with("-Djava.library.path=")));
        assert!(a.contains(&"-cp".to_string()));
        assert!(a.windows(2).any(|w| w == ["--userProperties", "{}"]));
        assert!(a.windows(2).any(|w| w[0] == "--session" && w[1].starts_with("token:0:")));
    }
}
