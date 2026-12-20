//! `cargo run -p cb-mods --example search -- sodium [mc_version] [loader] [kind]`
//! CurseForge is included when CB_CURSEFORGE_KEY is set.

use cb_mods::*;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut q = SearchQuery::new(args.first().cloned().unwrap_or_default());
    q.filter.mc_version = args.get(1).cloned();
    q.filter.loader = args.get(2).and_then(|l| LoaderKind::from_name(l));
    q.filter.kind = match args.get(3).map(String::as_str) {
        Some("resourcepack") => Kind::Resourcepack,
        Some("shader") => Kind::Shader,
        Some("modpack") => Kind::Modpack,
        Some("datapack") => Kind::Datapack,
        _ => Kind::Mod,
    };
    q.limit = 10;
    let mods = Mods::new(ModsConfig::from_env());
    if !mods.curseforge_enabled() {
        eprintln!("(CurseForge disabled: set CB_CURSEFORGE_KEY)");
    }
    let page = mods.search(&q).await?;
    for e in &page.errors {
        eprintln!("source error: {e}");
    }
    println!("{} results total", page.total);
    for h in page.hits {
        let srcs: Vec<&str> = h.sources.iter().map(|s| s.source.as_str()).collect();
        println!(
            "{:<32} by {:<20} {:>12} dl  [{}]  {}",
            h.title,
            h.author,
            h.downloads,
            srcs.join("+"),
            h.description.chars().take(60).collect::<String>()
        );
    }
    Ok(())
}
