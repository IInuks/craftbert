//! cb-auth: Microsoft device-code login → Xbox Live → XSTS → Minecraft, accounts.
//! See docs/PLAN.md and docs/auth-NOTES.md.
//!
//! ```no_run
//! # async fn demo() -> cb_auth::Result<()> {
//! use cb_auth::{Authenticator, AccountStore, CancelToken};
//! let auth = Authenticator::new(Some("<msa_client_id from settings.toml>"))?;
//! let code = auth.start_login().await?;
//! println!("Öffne {} und gib {} ein", code.verification_uri, code.user_code);
//! let account = auth.poll_login(&code, &CancelToken::new()).await?;
//! let mut store = AccountStore::load("/path/to/data")?;
//! store.upsert(account);
//! store.save()?;
//! # Ok(()) }
//! ```

mod account;
mod auth;
mod cancel;
mod endpoints;
mod error;
mod store;

pub use account::{
    is_valid_name, offline_uuid, Account, AccountKind, Cape, LaunchAuth, SkinVariant, EXPIRY_MARGIN_S,
};
pub use auth::{Authenticator, DeviceCode, MsaTokens, Profile, ProfileCape, ProfileSkin, SCOPE};
pub use cancel::CancelToken;
pub use endpoints::Endpoints;
pub use error::{xerr, AuthError, Result, NO_CLIENT_ID_HELP};
pub use store::{AccountStore, ACCOUNTS_FILE};
