//! The login flow: Microsoft device code → Xbox Live → XSTS → Minecraft.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::{debug, warn};

use crate::account::{now_unix, Account, AccountKind, Cape, SkinVariant};
use crate::cancel::CancelToken;
use crate::endpoints::Endpoints;
use crate::error::{AuthError, Result};

pub const SCOPE: &str = "XboxLive.signin offline_access";
const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const MC_RELYING_PARTY: &str = "rp://api.minecraftservices.com/";

/// What the user has to see to log in: go to `verification_uri`, enter `user_code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    /// Seconds until the code expires.
    pub expires_in: u64,
    /// Poll interval in seconds.
    pub interval: u64,
    /// Ready-made (English) message from Microsoft.
    #[serde(default)]
    pub message: String,
    /// Secret for polling; not for display.
    pub device_code: String,
}

/// Microsoft OAuth tokens.
#[derive(Debug, Clone, Deserialize)]
pub struct MsaTokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: u64,
}

/// Minecraft profile as returned by `/minecraft/profile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// UUID without dashes.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub skins: Vec<ProfileSkin>,
    #[serde(default)]
    pub capes: Vec<ProfileCape>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSkin {
    pub id: String,
    pub state: String,
    pub url: String,
    #[serde(default)]
    pub variant: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileCape {
    pub id: String,
    pub state: String,
    pub url: String,
    #[serde(default)]
    pub alias: String,
}

impl Profile {
    fn active_skin(&self) -> Option<&ProfileSkin> {
        self.skins
            .iter()
            .find(|s| s.state.eq_ignore_ascii_case("ACTIVE"))
            .or(self.skins.first())
    }

    fn capes(&self) -> Vec<Cape> {
        self.capes
            .iter()
            .map(|c| Cape {
                id: c.id.clone(),
                alias: c.alias.clone(),
                url: c.url.clone(),
                active: c.state.eq_ignore_ascii_case("ACTIVE"),
            })
            .collect()
    }

    /// Copies name, skin and capes into an account.
    pub fn apply_to(&self, acc: &mut Account) {
        acc.name = self.name.clone();
        if let Some(s) = self.active_skin() {
            acc.skin_url = Some(s.url.clone());
            acc.skin_variant = SkinVariant::from_api_str(&s.variant);
        } else {
            acc.skin_url = None;
            acc.skin_variant = SkinVariant::Classic;
        }
        acc.capes = self.capes();
        acc.cape = acc.capes.iter().find(|c| c.active).cloned();
    }
}

/// Result of the Xbox/Minecraft part of the chain.
#[derive(Debug, Clone)]
struct McLogin {
    access_token: String,
    expires_at: i64,
    xuid: Option<String>,
}

/// Performs logins and refreshes. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Authenticator {
    client_id: String,
    endpoints: Endpoints,
    http: reqwest::Client,
}

impl Authenticator {
    /// `client_id` is `msa_client_id` from settings.toml. `None`/empty → `AuthError::NoClientId`.
    pub fn new(client_id: Option<&str>) -> Result<Self> {
        Self::with_endpoints(client_id, Endpoints::default())
    }

    pub fn with_endpoints(client_id: Option<&str>, endpoints: Endpoints) -> Result<Self> {
        let client_id = client_id.map(str::trim).filter(|s| !s.is_empty()).ok_or(AuthError::NoClientId)?;
        let http = reqwest::Client::builder()
            .user_agent(concat!("craftbert/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Authenticator { client_id: client_id.to_string(), endpoints, http })
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    // ---------------------------------------------------------------- MSA

    /// Starts the device code flow. Show `user_code` + `verification_uri` to the user,
    /// then call [`poll_login`](Self::poll_login).
    pub async fn start_login(&self) -> Result<DeviceCode> {
        let resp = self
            .http
            .post(format!("{}/devicecode", self.endpoints.msa))
            .form(&[("client_id", self.client_id.as_str()), ("scope", SCOPE)])
            .send()
            .await?;
        let status = resp.status();
        let body: Value = parse_body(resp).await;
        if !status.is_success() {
            return Err(msa_error(status.as_u16(), &body, false));
        }
        Ok(serde_json::from_value(body)?)
    }

    /// Polls until the user has logged in, then runs the whole chain and returns the account.
    /// Ends with `DeviceCodeExpired`, `LoginDeclined` or `Cancelled` otherwise.
    pub async fn poll_login(&self, code: &DeviceCode, cancel: &CancelToken) -> Result<Account> {
        let tokens = self.poll_msa_token(code, cancel).await?;
        self.login_with_msa(tokens).await
    }

    /// Only the polling part: waits for the Microsoft tokens.
    pub async fn poll_msa_token(&self, code: &DeviceCode, cancel: &CancelToken) -> Result<MsaTokens> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(code.expires_in);
        let mut interval = Duration::from_secs(code.interval);
        loop {
            if cancel.is_cancelled() {
                return Err(AuthError::Cancelled);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(AuthError::DeviceCodeExpired);
            }
            let resp = tokio::select! {
                _ = cancel.cancelled() => return Err(AuthError::Cancelled),
                r = self
                    .http
                    .post(format!("{}/token", self.endpoints.msa))
                    .form(&[
                        ("grant_type", DEVICE_CODE_GRANT),
                        ("client_id", self.client_id.as_str()),
                        ("device_code", code.device_code.as_str()),
                    ])
                    .send() => r?,
            };
            let status = resp.status();
            let body: Value = parse_body(resp).await;
            if status.is_success() {
                return Ok(serde_json::from_value(body)?);
            }
            match body.get("error").and_then(Value::as_str).unwrap_or("") {
                "authorization_pending" => {}
                "slow_down" => interval += Duration::from_secs(5),
                "authorization_declined" | "access_denied" => return Err(AuthError::LoginDeclined),
                "expired_token" | "code_expired" => return Err(AuthError::DeviceCodeExpired),
                _ => return Err(msa_error(status.as_u16(), &body, false)),
            }
            let wait = interval.min(deadline.saturating_duration_since(tokio::time::Instant::now()));
            tokio::select! {
                _ = cancel.cancelled() => return Err(AuthError::Cancelled),
                _ = tokio::time::sleep(wait) => {}
            }
        }
    }

    /// Exchanges a refresh token for new Microsoft tokens.
    pub async fn refresh_msa(&self, refresh_token: &str) -> Result<MsaTokens> {
        let resp = self
            .http
            .post(format!("{}/token", self.endpoints.msa))
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", self.client_id.as_str()),
                ("refresh_token", refresh_token),
                ("scope", SCOPE),
            ])
            .send()
            .await?;
        let status = resp.status();
        let body: Value = parse_body(resp).await;
        if !status.is_success() {
            return Err(msa_error(status.as_u16(), &body, true));
        }
        Ok(serde_json::from_value(body)?)
    }

    /// Refreshes an MSA account (new Minecraft token, profile, rotated refresh token).
    pub async fn refresh(&self, account: &Account) -> Result<Account> {
        if account.kind != AccountKind::Msa {
            return Err(AuthError::NotMsa);
        }
        let rt = account
            .msa_refresh_token
            .as_deref()
            .ok_or_else(|| AuthError::RefreshTokenInvalid("no refresh token stored".into()))?;
        let mut tokens = self.refresh_msa(rt).await?;
        if tokens.refresh_token.is_none() {
            tokens.refresh_token = Some(rt.to_string());
        }
        let mut fresh = self.login_with_msa(tokens).await?;
        // Keep local-only fields.
        fresh.dev = account.dev;
        Ok(fresh)
    }

    /// Xbox → XSTS → Minecraft → entitlements → profile, from Microsoft tokens.
    pub async fn login_with_msa(&self, tokens: MsaTokens) -> Result<Account> {
        let mc = self.minecraft_login(&tokens.access_token).await?;
        let owned = self.owns_game(&mc.access_token).await?;
        let profile = match self.profile(&mc.access_token).await {
            Ok(p) => p,
            Err(AuthError::NoProfile) if !owned => return Err(AuthError::GameNotOwned),
            Err(e) => return Err(e),
        };
        if !owned {
            // Game Pass accounts can have an empty mcstore list but a valid profile.
            warn!("entitlements empty but profile exists; continuing");
        }
        let id = uuid::Uuid::parse_str(&profile.id).map_err(|e| AuthError::Unexpected {
            service: "Minecraft".into(),
            status: 200,
            body: format!("invalid profile id {}: {e}", profile.id),
        })?;
        let mut acc = Account {
            id,
            name: String::new(),
            kind: AccountKind::Msa,
            mc_token: mc.access_token,
            mc_expires: mc.expires_at,
            msa_refresh_token: tokens.refresh_token,
            xuid: mc.xuid,
            skin_url: None,
            skin_variant: SkinVariant::Classic,
            cape: None,
            capes: Vec::new(),
            dev: false,
        };
        profile.apply_to(&mut acc);
        Ok(acc)
    }

    // ---------------------------------------------------------------- Xbox

    async fn minecraft_login(&self, msa_access_token: &str) -> Result<McLogin> {
        // 1. Xbox Live user token
        let resp = self
            .http
            .post(format!("{}/user/authenticate", self.endpoints.xbl))
            .header("Accept", "application/json")
            .json(&json!({
                "Properties": {
                    "AuthMethod": "RPS",
                    "SiteName": "user.auth.xboxlive.com",
                    "RpsTicket": format!("d={msa_access_token}"),
                },
                "RelyingParty": "http://auth.xboxlive.com",
                "TokenType": "JWT",
            }))
            .send()
            .await?;
        let status = resp.status();
        let body: Value = parse_body(resp).await;
        if !status.is_success() {
            if let Some(code) = body.get("XErr").and_then(Value::as_u64) {
                return Err(AuthError::from_xerr(code, message_of(&body)));
            }
            return Err(unexpected("Xbox Live", status.as_u16(), &body));
        }
        let xbl_token = str_at(&body, &["Token"]).ok_or_else(|| unexpected("Xbox Live", 200, &body))?;
        debug!("xbox live token ok");

        // 2. XSTS token for the Minecraft relying party
        let resp = self
            .http
            .post(format!("{}/xsts/authorize", self.endpoints.xsts))
            .header("Accept", "application/json")
            .json(&json!({
                "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl_token] },
                "RelyingParty": MC_RELYING_PARTY,
                "TokenType": "JWT",
            }))
            .send()
            .await?;
        let status = resp.status();
        let body: Value = parse_body(resp).await;
        if !status.is_success() {
            if let Some(code) = body.get("XErr").and_then(Value::as_u64) {
                return Err(AuthError::from_xerr(code, message_of(&body)));
            }
            return Err(unexpected("XSTS", status.as_u16(), &body));
        }
        let xsts_token = str_at(&body, &["Token"]).ok_or_else(|| unexpected("XSTS", 200, &body))?;
        let xui = body.pointer("/DisplayClaims/xui/0").cloned().unwrap_or(Value::Null);
        let uhs = xui.get("uhs").and_then(Value::as_str).ok_or_else(|| unexpected("XSTS", 200, &body))?;
        let xid = xui.get("xid").and_then(Value::as_str).map(str::to_string);
        debug!("xsts token ok");

        // 3. Minecraft login
        let resp = self
            .http
            .post(format!("{}/authentication/login_with_xbox", self.endpoints.minecraft))
            .header("Accept", "application/json")
            .json(&json!({ "identityToken": format!("XBL3.0 x={uhs};{xsts_token}") }))
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            if status.as_u16() == 403 || text.contains("Invalid app registration") {
                return Err(AuthError::AppNotApproved(truncate(&text)));
            }
            if status.as_u16() == 429 {
                return Err(AuthError::RateLimited("Minecraft".into()));
            }
            return Err(AuthError::Unexpected {
                service: "Minecraft login".into(),
                status: status.as_u16(),
                body: truncate(&text),
            });
        }
        if text.contains("Invalid app registration") {
            return Err(AuthError::AppNotApproved(truncate(&text)));
        }
        let body: Value = serde_json::from_str(&text)?;
        let access_token = str_at(&body, &["access_token"])
            .ok_or_else(|| unexpected("Minecraft login", 200, &body))?
            .to_string();
        let expires_in = body.get("expires_in").and_then(Value::as_i64).unwrap_or(86400);
        let xuid = xid.or_else(|| jwt_claim(&access_token, "xuid"));
        Ok(McLogin { access_token, expires_at: now_unix() + expires_in, xuid })
    }

    // ---------------------------------------------------------------- Minecraft services

    /// True if `/entitlements/mcstore` lists the game (`game_minecraft` / `product_minecraft`).
    pub async fn owns_game(&self, mc_token: &str) -> Result<bool> {
        let resp = self
            .http
            .get(format!("{}/entitlements/mcstore", self.endpoints.minecraft))
            .bearer_auth(mc_token)
            .send()
            .await?;
        let status = resp.status();
        let body: Value = parse_body(resp).await;
        if !status.is_success() {
            return Err(mc_error("Minecraft entitlements", status.as_u16(), &body));
        }
        let items = body.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        Ok(items.iter().any(|i| {
            matches!(
                i.get("name").and_then(Value::as_str),
                Some("game_minecraft") | Some("product_minecraft")
            )
        }))
    }

    /// `/minecraft/profile`. 404 → `NoProfile`.
    pub async fn profile(&self, mc_token: &str) -> Result<Profile> {
        let resp = self
            .http
            .get(format!("{}/minecraft/profile", self.endpoints.minecraft))
            .bearer_auth(mc_token)
            .send()
            .await?;
        profile_response(resp).await
    }

    /// Uploads a new skin (PNG, 64×64 or 64×32) and returns the updated profile.
    pub async fn upload_skin(&self, mc_token: &str, png: Vec<u8>, variant: SkinVariant) -> Result<Profile> {
        check_skin_png(&png)?;
        let part = reqwest::multipart::Part::bytes(png)
            .file_name("skin.png")
            .mime_str("image/png")
            .map_err(|e| AuthError::InvalidSkin(e.to_string()))?;
        let form = reqwest::multipart::Form::new()
            .text("variant", variant.as_api_str())
            .part("file", part);
        let resp = self
            .http
            .post(format!("{}/minecraft/profile/skins", self.endpoints.minecraft))
            .bearer_auth(mc_token)
            .multipart(form)
            .send()
            .await?;
        profile_response(resp).await
    }

    /// Sets the skin from a public URL.
    pub async fn set_skin_url(&self, mc_token: &str, url: &str, variant: SkinVariant) -> Result<Profile> {
        let resp = self
            .http
            .post(format!("{}/minecraft/profile/skins", self.endpoints.minecraft))
            .bearer_auth(mc_token)
            .json(&json!({ "variant": variant.as_api_str(), "url": url }))
            .send()
            .await?;
        profile_response(resp).await
    }

    /// Resets to the default skin.
    pub async fn reset_skin(&self, mc_token: &str) -> Result<Profile> {
        let resp = self
            .http
            .delete(format!("{}/minecraft/profile/skins/active", self.endpoints.minecraft))
            .bearer_auth(mc_token)
            .send()
            .await?;
        profile_response(resp).await
    }

    /// Shows the cape with `cape_id`, or hides the cape with `None`.
    pub async fn set_cape(&self, mc_token: &str, cape_id: Option<&str>) -> Result<Profile> {
        let url = format!("{}/minecraft/profile/capes/active", self.endpoints.minecraft);
        let req = match cape_id {
            Some(id) => self.http.put(url).json(&json!({ "capeId": id })),
            None => self.http.delete(url),
        };
        let resp = req.bearer_auth(mc_token).send().await?;
        profile_response(resp).await
    }
}

// -------------------------------------------------------------------- helpers

async fn parse_body(resp: reqwest::Response) -> Value {
    let text = resp.text().await.unwrap_or_default();
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

async fn profile_response(resp: reqwest::Response) -> Result<Profile> {
    let status = resp.status();
    let body: Value = parse_body(resp).await;
    if status.as_u16() == 404 {
        return Err(AuthError::NoProfile);
    }
    if !status.is_success() {
        return Err(mc_error("Minecraft profile", status.as_u16(), &body));
    }
    Ok(serde_json::from_value(body)?)
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p)?;
    }
    cur.as_str()
}

fn message_of(body: &Value) -> String {
    body.get("Message")
        .or_else(|| body.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn truncate(s: &str) -> String {
    let mut out: String = s.chars().take(500).collect();
    if out.len() < s.len() {
        out.push('…');
    }
    out
}

fn unexpected(service: &str, status: u16, body: &Value) -> AuthError {
    let body = match body {
        Value::String(s) => truncate(s),
        other => truncate(&other.to_string()),
    };
    AuthError::Unexpected { service: service.into(), status, body }
}

fn mc_error(service: &str, status: u16, body: &Value) -> AuthError {
    match status {
        401 => AuthError::Unexpected {
            service: service.into(),
            status,
            body: "Minecraft token rejected (expired?)".into(),
        },
        429 => AuthError::RateLimited("Minecraft".into()),
        400 if body.to_string().to_lowercase().contains("skin") => {
            AuthError::InvalidSkin(truncate(&message_of(body)))
        }
        _ => unexpected(service, status, body),
    }
}

/// Maps an OAuth error response from Microsoft.
fn msa_error(status: u16, body: &Value, refreshing: bool) -> AuthError {
    let err = body.get("error").and_then(Value::as_str).unwrap_or("");
    let desc = body
        .get("error_description")
        .and_then(Value::as_str)
        .map(|d| d.lines().next().unwrap_or("").to_string())
        .unwrap_or_default();
    match err {
        "invalid_client" | "unauthorized_client" => AuthError::AppRegistrationInvalid(if desc.is_empty() {
            err.to_string()
        } else {
            desc
        }),
        "invalid_grant" if refreshing => AuthError::RefreshTokenInvalid(desc),
        "expired_token" => AuthError::DeviceCodeExpired,
        _ if status == 429 => AuthError::RateLimited("Microsoft".into()),
        _ => unexpected("Microsoft", status, body),
    }
}

/// Reads a claim from a JWT payload without verifying it.
fn jwt_claim(token: &str, claim: &str) -> Option<String> {
    use base64::Engine;
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    match v.get(claim)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Minimal PNG check: signature + IHDR size 64×64 or 64×32.
fn check_skin_png(png: &[u8]) -> Result<()> {
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if png.len() < 24 || &png[..8] != SIG || &png[12..16] != b"IHDR" {
        return Err(AuthError::InvalidSkin("keine PNG-Datei".into()));
    }
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    if w != 64 || (h != 64 && h != 32) {
        return Err(AuthError::InvalidSkin(format!("{w}×{h} Pixel, erlaubt sind 64×64 oder 64×32")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwt_xuid_claim() {
        use base64::Engine;
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"xuid":"2535","sub":"x"}"#);
        let tok = format!("aGVhZA.{payload}.c2ln");
        assert_eq!(jwt_claim(&tok, "xuid").as_deref(), Some("2535"));
        assert_eq!(jwt_claim("notajwt", "xuid"), None);
    }

    #[test]
    fn skin_png_check() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&64u32.to_be_bytes());
        png.extend_from_slice(&64u32.to_be_bytes());
        assert!(check_skin_png(&png).is_ok());
        png[23] = 32;
        assert!(check_skin_png(&png).is_ok());
        png[23] = 16;
        assert!(check_skin_png(&png).is_err());
        assert!(check_skin_png(b"hello").is_err());
    }
}
