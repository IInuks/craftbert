//! cb-mods: Modrinth + CurseForge, unified search, dependency resolution,
//! installation (`mods.lock.toml`), updates, modpacks, mod sets and a crash analyzer.
//! See docs/mods-NOTES.md for the public API.

pub mod crash;
pub mod curseforge;
pub mod error;
pub mod hash;
pub mod install;
pub mod resolve;
pub mod http;
pub mod lock;
pub mod modpack;
pub mod modrinth;
pub mod mods;
pub mod sets;
pub mod source;
pub mod types;
pub mod updates;

pub use error::{Error, Result};
pub use lock::{LockDep, LockEntry, ModsLock};
pub use mods::{Mods, ModsConfig};
pub use source::{LocalHashes, ModSource, UpdateQuery};
pub use types::*;
pub use install::{no_progress, remove, set_enabled, ApplyReport, Progress, RemoveReport};
pub use resolve::{InstallPlan, PlanAction, PlanItem, ResolveRequest};
pub use updates::{Identified, Update};
pub use modpack::{export_mrpack, inspect_pack, ExportOptions, ImportOptions, ImportReport, PackFormat, PackInfo};
pub use sets::{sets_in_lock, ModSet, SetItem, SetStore};
pub use crash::{analyze, analyze_instance, CrashAnalysis, ModIndex, ModInfo, Reason, ReasonKind, Suspect};
