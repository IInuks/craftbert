//! Real login test:
//!   cargo run -p cb-auth --example login -- <client-id> [--save <dir>]
//! Prints the code + URL, waits for the login (Ctrl+C cancels) and shows the profile.
//! With `--save <dir>` the account is written to `<dir>/accounts.json` (never a default
//! location, so the real data folder is not touched by accident). With `--refresh <dir>`
//! the active account in `<dir>/accounts.json` is refreshed instead.

use cb_auth::{AccountStore, AuthError, Authenticator, CancelToken};

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("\nFehler [{}]: {}\n({e})", e.code(), e.user_message());
        std::process::exit(1);
    }
}

async fn run() -> Result<(), AuthError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let client_id = args.first().filter(|a| !a.starts_with("--")).cloned();
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let auth = Authenticator::new(client_id.as_deref())?;

    if let Some(dir) = opt("--refresh") {
        let mut store = AccountStore::load(&dir)?;
        let before = store.active().cloned().ok_or_else(|| AuthError::AccountNotFound("aktiv".into()))?;
        let mut forced = before.clone();
        forced.mc_expires = 0;
        store.upsert(forced);
        let acc = store.ensure_active_fresh(&auth).await?;
        println!("Aufgefrischt: {} ({}), gültig bis {}", acc.name, acc.id, acc.mc_expires);
        return Ok(());
    }

    let code = auth.start_login().await?;
    println!("Öffne {} und gib diesen Code ein:\n\n    {}\n", code.verification_uri, code.user_code);
    println!("(gültig {} s, Strg+C bricht ab)", code.expires_in);

    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            c2.cancel();
        }
    });
    let acc = auth.poll_login(&code, &cancel).await?;
    println!("\nAngemeldet als {} ({})", acc.name, acc.id);
    println!("  xuid:  {}", acc.xuid.as_deref().unwrap_or("-"));
    println!("  Skin:  {} ({:?})", acc.skin_url.as_deref().unwrap_or("-"), acc.skin_variant);
    println!("  Umhang: {}", acc.cape.as_ref().map(|c| c.alias.as_str()).unwrap_or("-"));
    println!("  Umhänge: {}", acc.capes.iter().map(|c| c.alias.as_str()).collect::<Vec<_>>().join(", "));
    println!("  Token gültig bis (unix): {}", acc.mc_expires);

    if let Some(dir) = opt("--save") {
        let mut store = AccountStore::load(&dir)?;
        let id = acc.id;
        store.upsert(acc);
        store.set_active(id)?;
        store.save()?;
        println!("Gespeichert in {}", store.path().display());
    }
    Ok(())
}
