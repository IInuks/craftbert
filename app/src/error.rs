//! `{code, message}` errors as the UI expects them (docs/API.md "Errors").
//! Messages are German and shown to the user as they are.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid", message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("not_found", message)
    }
    pub fn cancelled() -> Self {
        Self::new("cancelled", "Abgebrochen.")
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("error", message)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for ApiError {}

impl From<cb_core::Error> for ApiError {
    fn from(e: cb_core::Error) -> Self {
        use cb_core::Error as E;
        match &e {
            E::InstanceNotFound(id) => ApiError::not_found(format!("Die Instanz „{id}“ gibt es nicht.")),
            E::SnapshotNotFound(_) => ApiError::not_found("Diese Sicherung gibt es nicht mehr."),
            E::UnknownVersion(v) => ApiError::invalid(format!("Unbekannte Minecraft-Version: {v}")),
            E::NoLoaderVersion { loader, mc } => {
                ApiError::new("not_found", format!("Für Minecraft {mc} gibt es keine {loader}-Version."))
            }
            E::Http(err) => ApiError::new("network", format!("Netzwerkfehler: {err}")),
            E::Download { url, reason } => {
                ApiError::new("network", format!("Download fehlgeschlagen ({reason}): {url}"))
            }
            E::HashMismatch { path, .. } => ApiError::new(
                "download",
                format!("Prüfsumme falsch bei {} – bitte noch einmal versuchen.", path.display()),
            ),
            E::Java(m) => ApiError::new("java", format!("Java-Problem: {m}")),
            E::Loader(m) => ApiError::new("loader", format!("Loader-Installation fehlgeschlagen: {m}")),
            E::Launch(m) => ApiError::new("launch", format!("Start fehlgeschlagen: {m}")),
            E::Io { path, source } => {
                ApiError::new("io", format!("Dateifehler bei {}: {source}", path.display()))
            }
            _ => ApiError::internal(format!("Fehler: {e}")),
        }
    }
}

impl From<cb_mods::Error> for ApiError {
    fn from(e: cb_mods::Error) -> Self {
        use cb_mods::Error as E;
        match &e {
            E::Http(err) => ApiError::new("network", format!("Netzwerkfehler: {err}")),
            E::Api {
                source_name, status, ..
            } => ApiError::new("network", format!("{source_name} antwortet mit Fehler {status}.")),
            E::SourceDisabled(name) => ApiError::new(
                "source_disabled",
                format!("{name} ist aus: In den Einstellungen fehlt der API-Schlüssel."),
            ),
            E::NotFound(what) => ApiError::not_found(format!("Nicht gefunden: {what}")),
            E::InvalidPack(m) => ApiError::invalid(format!("Kein gültiges Modpack: {m}")),
            E::UnsafePath(p) => ApiError::invalid(format!("Unsicherer Pfad im Archiv: {p}")),
            E::HashMismatch { file, .. } => {
                ApiError::new("download", format!("Prüfsumme falsch bei {file} – bitte noch einmal versuchen."))
            }
            E::Io { path, err } => ApiError::new("io", format!("Dateifehler bei {}: {err}", path.display())),
            _ => ApiError::internal(format!("Fehler: {e}")),
        }
    }
}

impl From<cb_auth::AuthError> for ApiError {
    fn from(e: cb_auth::AuthError) -> Self {
        ApiError::new(e.code(), e.user_message())
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        ApiError::new("io", format!("Dateifehler: {e}"))
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        ApiError::invalid(format!("Ungültige Daten: {e}"))
    }
}

impl From<toml::de::Error> for ApiError {
    fn from(e: toml::de::Error) -> Self {
        ApiError::invalid(format!("Ungültige TOML-Datei: {e}"))
    }
}

impl From<toml::ser::Error> for ApiError {
    fn from(e: toml::ser::Error) -> Self {
        ApiError::internal(format!("TOML-Fehler: {e}"))
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        ApiError::new("network", format!("Netzwerkfehler: {e}"))
    }
}

impl From<zip::result::ZipError> for ApiError {
    fn from(e: zip::result::ZipError) -> Self {
        ApiError::invalid(format!("ZIP-Fehler: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_code_message() {
        let e = ApiError::not_found("weg");
        assert_eq!(serde_json::to_value(&e).unwrap(), serde_json::json!({"code": "not_found", "message": "weg"}));
    }

    #[test]
    fn auth_errors_keep_code_and_german_message() {
        let e: ApiError = cb_auth::AuthError::NoClientId.into();
        assert_eq!(e.code, "no_client_id");
        assert!(e.message.contains("Client-ID"));
    }
}
