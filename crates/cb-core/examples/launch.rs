//! Prepare and start an instance with an offline account in a separate data folder.
//!
//! cargo run -p cb-core --example launch -- <data-dir> <mc-version> [vanilla|fabric|quilt|forge|neoforge[:version]] [--kill-on-ready] [--no-launch]
//!
//! `--kill-on-ready` stops the game as soon as the log shows it loading
//! ("Setting user:" / "Backend library: LWJGL").

use cb_core::{
    check, install, launch, progress, InstanceStore, LaunchAuth, LaunchOptions, Loader, LoaderKind, LogStream,
    NewInstance, Paths,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flags: Vec<&str> = args.iter().filter(|a| a.starts_with("--")).map(|s| s.as_str()).collect();
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 2 {
        eprintln!("usage: launch <data-dir> <mc-version> [loader[:version]] [--kill-on-ready] [--no-launch]");
        std::process::exit(2);
    }
    let paths = Paths::new(pos[0]);
    let mc = pos[1].clone();
    let (kind, lv) = match pos.get(2) {
        Some(s) => match s.split_once(':') {
            Some((k, v)) => (k.parse::<LoaderKind>()?, v.to_string()),
            None => (s.parse::<LoaderKind>()?, String::new()),
        },
        None => (LoaderKind::Vanilla, String::new()),
    };
    let store = InstanceStore::new(paths.clone());
    let name = format!("test-{}-{mc}", kind.as_str());
    let mut inst = match store.list()?.into_iter().find(|i| i.name == name) {
        Some(i) => i,
        None => store.create(NewInstance {
            name: name.clone(),
            mc_version: mc.clone(),
            loader: Loader::new(kind, lv),
            group: None,
            icon: None,
        })?,
    };
    println!("instance {} ({})", inst.id, inst.game_dir(&paths).display());

    let before = check::check(&paths, &inst).await;
    println!("pre-launch check: {} problem(s)", before.len());
    for p in &before {
        println!("  {:?} {:?}: {}", p.severity, p.kind, p.message);
    }

    let (cb, mut rx) = progress::progress_channel();
    let printer = tokio::spawn(async move {
        let mut last = None;
        while let Some(p) = rx.recv().await {
            let line = format!(
                "[{:?}] files {}/{} bytes {}/{} {}",
                p.stage,
                p.files_done,
                p.files_total,
                p.bytes_done,
                p.bytes_total,
                p.message.clone().unwrap_or_default()
            );
            // Print stage changes and completed stages only.
            if last != Some(p.stage) || p.files_done == p.files_total {
                println!("{line}");
            }
            last = Some(p.stage);
        }
    });
    let t = std::time::Instant::now();
    let prepared = install::prepare(&paths, &mut inst, &cb).await?;
    drop(cb);
    let _ = printer.await;
    println!(
        "prepared {} in {:.1}s, java {}",
        prepared.version_id,
        t.elapsed().as_secs_f32(),
        prepared.java.display()
    );
    let after = check::check(&paths, &inst).await;
    println!("pre-launch check after prepare: {:?}", after);
    if flags.contains(&"--no-launch") {
        return Ok(());
    }

    let ready = Arc::new(AtomicBool::new(false));
    let (ready_tx, mut ready_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let r2 = ready.clone();
    let log: launch::LogFn = Arc::new(move |l| {
        let tag = if l.stream == LogStream::Stderr { "ERR" } else { "OUT" };
        println!("[{tag}] {}", l.line);
        if (l.line.contains("Setting user:") || l.line.contains("Backend library: LWJGL")) && !r2.swap(true, Ordering::SeqCst)
        {
            let _ = ready_tx.send(());
        }
    });
    let auth = LaunchAuth::offline("craftbert_test");
    let game = launch::launch(&paths, &inst, &prepared, &auth, &LaunchOptions::default(), log).await?;
    println!("started pid {:?}", game.pid());
    let kill = game.kill_handle();
    if flags.contains(&"--kill-on-ready") {
        tokio::spawn(async move {
            if ready_rx.recv().await.is_some() {
                // Give it a moment so a couple more lines show up.
                tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                println!("game is loading -> killing it");
                kill.kill();
            }
        });
    }
    let exit = game.wait().await?;
    println!("exit: {exit:?}, loaded: {}", ready.load(Ordering::SeqCst));
    if flags.contains(&"--kill-on-ready") && !ready.load(Ordering::SeqCst) {
        std::process::exit(1);
    }
    Ok(())
}
