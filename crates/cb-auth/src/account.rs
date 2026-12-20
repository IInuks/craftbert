//! Account model, offline accounts and the conversion to launch arguments.

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{AuthError, Result};

/// Seconds before `mc_expires` at which a token already counts as expired.
pub const EXPIRY_MARGIN_S: i64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    /// Microsoft account (real login).
    Msa,
    /// Offline account: only for development / launch tests.
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkinVariant {
    #[default]
    Classic,
    Slim,
}

impl SkinVariant {
    pub fn as_api_str(self) -> &'static str {
        match self {
            SkinVariant::Classic => "classic",
            SkinVariant::Slim => "slim",
        }
    }
    pub(crate) fn from_api_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("slim") {
            SkinVariant::Slim
        } else {
            SkinVariant::Classic
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cape {
    pub id: String,
    /// Display name from Mojang (e.g. "Migrator").
    pub alias: String,
    pub url: String,
    /// Currently worn.
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Minecraft profile UUID.
    pub id: Uuid,
    pub name: String,
    pub kind: AccountKind,
    /// Minecraft access token (empty for offline accounts).
    #[serde(default)]
    pub mc_token: String,
    /// Expiry of `mc_token`, unix seconds (0 for offline accounts).
    #[serde(default)]
    pub mc_expires: i64,
    #[serde(default)]
    pub msa_refresh_token: Option<String>,
    #[serde(default)]
    pub xuid: Option<String>,
    #[serde(default)]
    pub skin_url: Option<String>,
    #[serde(default)]
    pub skin_variant: SkinVariant,
    /// Active cape, if any.
    #[serde(default)]
    pub cape: Option<Cape>,
    /// All capes the account owns (for cape selection).
    #[serde(default)]
    pub capes: Vec<Cape>,
    /// Dev-only account (offline test account).
    #[serde(default)]
    pub dev: bool,
}

/// Values for the game's launch arguments (`--username`, `--uuid`, `--accessToken`,
/// `--userType`, `--xuid`, `--clientId`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchAuth {
    pub name: String,
    /// UUID without dashes, as the vanilla launcher passes it.
    pub uuid: String,
    pub access_token: String,
    /// "msa" or "legacy".
    pub user_type: String,
    /// Xbox user id ("0" if unknown, like the vanilla launcher).
    pub xuid: String,
    /// Client id (base64 of the MSA client id; empty for offline accounts).
    pub client_id: String,
}

/// UUID the vanilla server/client uses for an offline player:
/// Java's `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)` (MD5, version 3).
pub fn offline_uuid(name: &str) -> Uuid {
    let digest: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}").as_bytes()).into();
    uuid::Builder::from_md5_bytes(digest).into_uuid()
}

/// Valid Minecraft player name: 3–16 chars of `[A-Za-z0-9_]`.
pub fn is_valid_name(name: &str) -> bool {
    (3..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Account {
    /// Offline test account (dev only). The UUID matches vanilla's offline UUID.
    pub fn offline(name: &str) -> Result<Account> {
        if !is_valid_name(name) {
            return Err(AuthError::InvalidName(name.to_string()));
        }
        Ok(Account {
            id: offline_uuid(name),
            name: name.to_string(),
            kind: AccountKind::Offline,
            mc_token: String::new(),
            mc_expires: 0,
            msa_refresh_token: None,
            xuid: None,
            skin_url: None,
            skin_variant: SkinVariant::Classic,
            cape: None,
            capes: Vec::new(),
            dev: true,
        })
    }

    /// True if the Minecraft token is expired (or expires within `EXPIRY_MARGIN_S`).
    /// Offline accounts never expire.
    pub fn is_expired(&self) -> bool {
        self.is_expired_at(now_unix())
    }

    pub fn is_expired_at(&self, now: i64) -> bool {
        match self.kind {
            AccountKind::Offline => false,
            AccountKind::Msa => self.mc_token.is_empty() || now + EXPIRY_MARGIN_S >= self.mc_expires,
        }
    }

    /// Values for the launch arguments. `msa_client_id` is the Azure client id from
    /// settings (only used for MSA accounts; it is passed base64-encoded like the vanilla launcher).
    pub fn launch_auth(&self, msa_client_id: Option<&str>) -> LaunchAuth {
        use base64::Engine;
        match self.kind {
            AccountKind::Msa => LaunchAuth {
                name: self.name.clone(),
                uuid: self.id.simple().to_string(),
                access_token: self.mc_token.clone(),
                user_type: "msa".into(),
                xuid: self.xuid.clone().unwrap_or_else(|| "0".into()),
                client_id: msa_client_id
                    .filter(|s| !s.is_empty())
                    .map(|id| base64::engine::general_purpose::STANDARD.encode(id))
                    .unwrap_or_default(),
            },
            AccountKind::Offline => LaunchAuth {
                name: self.name.clone(),
                uuid: self.id.simple().to_string(),
                // Any non-empty token works offline; "0" like other launchers.
                access_token: "0".into(),
                user_type: "legacy".into(),
                xuid: "0".into(),
                client_id: String::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_vanilla() {
        // Known values (Java UUID.nameUUIDFromBytes("OfflinePlayer:Notch")).
        assert_eq!(
            offline_uuid("Notch").to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
        let u = offline_uuid("Steve");
        assert_eq!(u.get_version_num(), 3);
    }

    #[test]
    fn offline_account_and_launch_auth() {
        let a = Account::offline("Tester_1").unwrap();
        assert!(a.dev);
        assert!(!a.is_expired());
        let la = a.launch_auth(Some("abc"));
        assert_eq!(la.user_type, "legacy");
        assert_eq!(la.uuid.len(), 32);
        assert_eq!(la.client_id, "");
        assert!(Account::offline("a b").is_err());
        assert!(Account::offline("ab").is_err());
        assert!(Account::offline("abcdefghijklmnopq").is_err());
    }

    #[test]
    fn msa_launch_auth_and_expiry() {
        let mut a = Account::offline("Tester").unwrap();
        a.kind = AccountKind::Msa;
        a.mc_token = "tok".into();
        a.mc_expires = 1000;
        a.xuid = Some("123".into());
        assert!(a.is_expired_at(1000 - EXPIRY_MARGIN_S));
        assert!(!a.is_expired_at(1000 - EXPIRY_MARGIN_S - 1));
        let la = a.launch_auth(Some("my-client"));
        assert_eq!(la.user_type, "msa");
        assert_eq!(la.access_token, "tok");
        assert_eq!(la.xuid, "123");
        assert_eq!(la.client_id, "bXktY2xpZW50");
    }
}
