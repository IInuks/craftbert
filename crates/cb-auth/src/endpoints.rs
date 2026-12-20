//! Base URLs of all services (configurable so tests can point them at a mock server).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// Microsoft identity platform, `…/consumers/oauth2/v2.0` (has `/devicecode` and `/token`).
    pub msa: String,
    /// Xbox user authentication (`/user/authenticate`).
    pub xbl: String,
    /// XSTS (`/xsts/authorize`).
    pub xsts: String,
    /// Minecraft services (`/authentication/login_with_xbox`, `/entitlements/mcstore`,
    /// `/minecraft/profile`).
    pub minecraft: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            msa: "https://login.microsoftonline.com/consumers/oauth2/v2.0".into(),
            xbl: "https://user.auth.xboxlive.com".into(),
            xsts: "https://xsts.auth.xboxlive.com".into(),
            minecraft: "https://api.minecraftservices.com".into(),
        }
    }
}

impl Endpoints {
    /// All services under one base URL (for tests with a single mock server):
    /// `{base}/msa`, `{base}/xbl`, `{base}/xsts`, `{base}/mc`.
    pub fn single(base: &str) -> Self {
        let b = base.trim_end_matches('/');
        Endpoints {
            msa: format!("{b}/msa"),
            xbl: format!("{b}/xbl"),
            xsts: format!("{b}/xsts"),
            minecraft: format!("{b}/mc"),
        }
    }
}
