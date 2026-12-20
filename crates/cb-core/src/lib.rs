//! cb-core: data folders, instances, Mojang versions, downloads, Java,
//! loaders, launch, time capsule. See docs/PLAN.md and docs/core-NOTES.md.

pub mod error;
pub mod instance;
pub mod java;
pub mod net;
pub mod paths;
pub mod progress;
pub mod util;
pub mod versions;

pub use error::{Error, Result};
pub use instance::{Instance, InstanceStore, Loader, LoaderKind, NewInstance};
pub use paths::Paths;
pub use progress::{Progress, ProgressFn, Stage};
