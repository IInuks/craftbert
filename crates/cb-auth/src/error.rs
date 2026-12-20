//! Error type of cb-auth. Every variant has a German user message (`user_message`)
//! and a stable machine code (`code`) for the UI.

use thiserror::Error;

/// XSTS `XErr` codes we know about.
pub mod xerr {
    pub const NO_XBOX_ACCOUNT: u64 = 2148916233;
    pub const COUNTRY_BLOCKED: u64 = 2148916235;
    pub const ADULT_VERIFICATION: u64 = 2148916236;
    pub const ADULT_VERIFICATION_2: u64 = 2148916237;
    pub const CHILD_ACCOUNT: u64 = 2148916238;
}

#[derive(Debug, Error)]
pub enum AuthError {
    /// No `msa_client_id` configured in settings.toml.
    #[error("no Microsoft client id configured (msa_client_id)")]
    NoClientId,
    /// Microsoft rejected the client id / app registration (wrong account type,
    /// public client flows disabled, unknown id …).
    #[error("Microsoft rejected the app registration: {0}")]
    AppRegistrationInvalid(String),
    /// Mojang has not (yet) approved the app for the Minecraft API
    /// ("Invalid app registration" / 403 from login_with_xbox).
    #[error("app is not approved for the Minecraft API: {0}")]
    AppNotApproved(String),
    #[error("device code expired")]
    DeviceCodeExpired,
    #[error("login was declined by the user")]
    LoginDeclined,
    #[error("login cancelled")]
    Cancelled,
    /// The refresh token is no longer valid; the user has to log in again.
    #[error("refresh token invalid or expired: {0}")]
    RefreshTokenInvalid(String),
    #[error("the Microsoft account has no Xbox account")]
    NoXboxAccount,
    #[error("Xbox Live is not available in the account's country")]
    XboxCountryBlocked,
    #[error("the account needs adult verification (XErr {0})")]
    AdultVerificationRequired(u64),
    #[error("child account must be added to a family")]
    ChildAccount,
    #[error("XSTS error XErr {code}: {message}")]
    Xsts { code: u64, message: String },
    #[error("the account does not own Minecraft Java Edition")]
    GameNotOwned,
    /// Game owned but no Java profile yet (no name chosen).
    #[error("the account has no Minecraft profile yet")]
    NoProfile,
    #[error("rate limited by {0}")]
    RateLimited(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected response from {service} (HTTP {status}): {body}")]
    Unexpected { service: String, status: u16, body: String },
    #[error("account not found: {0}")]
    AccountNotFound(String),
    #[error("operation not possible for an offline account")]
    NotMsa,
    #[error("invalid offline name: {0}")]
    InvalidName(String),
    #[error("invalid skin: {0}")]
    InvalidSkin(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<reqwest::Error> for AuthError {
    fn from(e: reqwest::Error) -> Self {
        AuthError::Network(e.to_string())
    }
}

/// German setup instructions shown when no client id is configured.
pub const NO_CLIENT_ID_HELP: &str = "\
Für die Microsoft-Anmeldung braucht craftbert eine eigene Client-ID (msa_client_id in settings.toml).
So bekommst du eine:
1. Öffne https://portal.azure.com → „App-Registrierungen“ → „Neue Registrierung“.
2. Name frei wählbar (z. B. „craftbert“), unterstützte Kontotypen: „Nur persönliche Microsoft-Konten“.
3. Umleitungs-URI leer lassen → „Registrieren“.
4. Unter „Authentifizierung“ → „Erweiterte Einstellungen“ „Öffentliche Clientflows zulassen“ auf „Ja“ stellen (für den Gerätecode-Flow) und speichern.
5. Die „Anwendungs-ID (Client)“ von der Übersichtsseite als msa_client_id in settings.toml eintragen.
6. Neue Apps müssen von Mojang für die Minecraft-API freigeschaltet werden: Formular unter https://aka.ms/mce-reviewappid mit dieser Client-ID absenden und auf die Freigabe warten (kann einige Tage dauern).";

impl AuthError {
    /// Stable code for the UI (snake_case).
    pub fn code(&self) -> &'static str {
        use AuthError::*;
        match self {
            NoClientId => "no_client_id",
            AppRegistrationInvalid(_) => "app_registration_invalid",
            AppNotApproved(_) => "app_not_approved",
            DeviceCodeExpired => "device_code_expired",
            LoginDeclined => "login_declined",
            Cancelled => "cancelled",
            RefreshTokenInvalid(_) => "refresh_token_invalid",
            NoXboxAccount => "no_xbox_account",
            XboxCountryBlocked => "xbox_country_blocked",
            AdultVerificationRequired(_) => "adult_verification_required",
            ChildAccount => "child_account",
            Xsts { .. } => "xsts",
            GameNotOwned => "game_not_owned",
            NoProfile => "no_profile",
            RateLimited(_) => "rate_limited",
            Network(_) => "network",
            Unexpected { .. } => "unexpected",
            AccountNotFound(_) => "account_not_found",
            NotMsa => "not_msa",
            InvalidName(_) => "invalid_name",
            InvalidSkin(_) => "invalid_skin",
            Io(_) => "io",
            Json(_) => "json",
        }
    }

    /// German message for the user.
    pub fn user_message(&self) -> String {
        use AuthError::*;
        match self {
            NoClientId => format!("Es ist keine Microsoft-Client-ID eingestellt.\n{NO_CLIENT_ID_HELP}"),
            AppRegistrationInvalid(d) => format!(
                "Microsoft hat die App-Registrierung abgelehnt ({d}). Prüfe im Azure-Portal: \
                 Kontotyp „Nur persönliche Microsoft-Konten“, „Öffentliche Clientflows zulassen“ = Ja, \
                 und dass die Client-ID in settings.toml stimmt."
            ),
            AppNotApproved(_) => "Diese Client-ID ist von Mojang noch nicht für die Minecraft-API freigeschaltet. \
                 Sende das Formular unter https://aka.ms/mce-reviewappid ab und warte auf die Freigabe."
                .into(),
            DeviceCodeExpired => "Der Anmeldecode ist abgelaufen. Bitte starte die Anmeldung neu.".into(),
            LoginDeclined => "Die Anmeldung wurde im Browser abgelehnt.".into(),
            Cancelled => "Die Anmeldung wurde abgebrochen.".into(),
            RefreshTokenInvalid(_) => {
                "Die Anmeldung ist abgelaufen. Bitte melde dich mit diesem Konto erneut an.".into()
            }
            NoXboxAccount => "Dieses Microsoft-Konto hat noch kein Xbox-Profil. Melde dich einmal auf \
                 https://www.xbox.com an, um eines anzulegen, und versuche es dann erneut."
                .into(),
            XboxCountryBlocked => {
                "Xbox Live ist im Land dieses Kontos nicht verfügbar, daher ist keine Anmeldung möglich.".into()
            }
            AdultVerificationRequired(_) => "Das Konto muss auf https://www.xbox.com als volljährig bestätigt \
                 werden (Altersnachweis, z. B. in Südkorea nötig)."
                .into(),
            ChildAccount => "Dies ist ein Kinderkonto. Ein Erwachsener muss es unter \
                 https://account.microsoft.com/family zu einer Microsoft-Familie hinzufügen."
                .into(),
            Xsts { code, message } => format!("Xbox-Anmeldung fehlgeschlagen (Fehler {code}). {message}"),
            GameNotOwned => "Dieses Konto besitzt Minecraft: Java Edition nicht.".into(),
            NoProfile => "Das Konto besitzt Minecraft, hat aber noch keinen Spielernamen. Lege ihn auf \
                 https://www.minecraft.net/msaprofile fest und versuche es erneut."
                .into(),
            RateLimited(s) => format!("Zu viele Anfragen an {s}. Bitte warte kurz und versuche es erneut."),
            Network(e) => format!("Netzwerkfehler: {e}. Bist du mit dem Internet verbunden?"),
            Unexpected { service, status, .. } => {
                format!("Unerwartete Antwort von {service} (HTTP {status}). Bitte später erneut versuchen.")
            }
            AccountNotFound(id) => format!("Konto {id} wurde nicht gefunden."),
            NotMsa => "Das geht nur mit einem Microsoft-Konto, nicht mit einem Offline-Konto.".into(),
            InvalidName(n) => format!(
                "„{n}“ ist kein gültiger Spielername (3–16 Zeichen, nur Buchstaben, Ziffern und _)."
            ),
            InvalidSkin(e) => format!("Der Skin ist ungültig: {e}"),
            Io(e) => format!("Dateifehler: {e}"),
            Json(e) => format!("Fehlerhafte Daten: {e}"),
        }
    }

    /// Maps an XSTS `XErr` code to an error.
    pub fn from_xerr(code: u64, message: String) -> Self {
        match code {
            xerr::NO_XBOX_ACCOUNT => AuthError::NoXboxAccount,
            xerr::COUNTRY_BLOCKED => AuthError::XboxCountryBlocked,
            xerr::ADULT_VERIFICATION | xerr::ADULT_VERIFICATION_2 => {
                AuthError::AdultVerificationRequired(code)
            }
            xerr::CHILD_ACCOUNT => AuthError::ChildAccount,
            _ => AuthError::Xsts { code, message },
        }
    }
}

pub type Result<T> = std::result::Result<T, AuthError>;
