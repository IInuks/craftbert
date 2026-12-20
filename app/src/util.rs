//! Small helpers: time formatting, JSON files, ids.

use crate::error::{ApiError, ApiResult};
use serde_json::Value;
use std::path::Path;

/// Unix seconds → ISO-8601 UTC (`2026-12-20T09:14:02Z`).
pub fn iso(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

pub fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn now_iso() -> String {
    iso(now_unix())
}

/// Ids used as file names (themes, layouts, plugins): `[A-Za-z0-9_.-]`, no leading dot.
pub fn safe_id(id: &str) -> ApiResult<String> {
    let ok = !id.is_empty()
        && id.len() <= 80
        && !id.starts_with('.')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if ok {
        Ok(id.to_string())
    } else {
        Err(ApiError::invalid(format!("Ungültige Kennung: „{id}“")))
    }
}

/// Write a file atomically (tmp + rename), creating parent folders.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> ApiResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn read_json(path: &Path) -> ApiResult<Option<Value>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(serde_json::from_slice(&b)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn write_json(path: &Path, v: &Value) -> ApiResult<()> {
    write_atomic(path, &serde_json::to_vec_pretty(v)?)
}

/// Shallow merge of `patch` (object) into `base` (object).
pub fn merge(base: &mut Value, patch: &Value) {
    if !base.is_object() {
        *base = Value::Object(Default::default());
    }
    if let (Some(b), Some(p)) = (base.as_object_mut(), patch.as_object()) {
        for (k, v) in p {
            b.insert(k.clone(), v.clone());
        }
    }
}

/// Split JVM args like a (very small) shell: whitespace, with "…" / '…' quoting.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                has = true;
            }
            None if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            None => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| if a.contains(char::is_whitespace) { format!("\"{a}\"") } else { a.clone() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// German byte size (`1,2 MB`).
pub fn fmt_bytes(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", units[i]).replace('.', ",")
    }
}

/// Runs a future that the compiler cannot prove `Send` (cb-mods' download streams hit
/// rustc's higher-ranked lifetime limitation) on a blocking thread of the current runtime.
pub async fn run_unsend<T, F, Fut>(f: F) -> ApiResult<T>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ApiResult<T>>,
    T: Send + 'static,
{
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || handle.block_on(f()))
        .await
        .map_err(|e| if e.is_cancelled() { ApiError::cancelled() } else { ApiError::internal(format!("Interner Fehler: {e}")) })?
}

pub fn random_id(prefix: &str) -> String {
    format!("{prefix}-{}", &uuid::Uuid::new_v4().simple().to_string()[..10])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_format() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn args_roundtrip() {
        let a = split_args(r#"-Xss2M  -Dfoo="a b" -XX:+UseG1GC"#);
        assert_eq!(a, ["-Xss2M", "-Dfoo=a b", "-XX:+UseG1GC"]);
        assert_eq!(split_args("   "), Vec::<String>::new());
        assert_eq!(join_args(&["-a".into(), "b c".into()]), "-a \"b c\"");
    }

    #[test]
    fn ids() {
        assert!(safe_id("kork-2").is_ok());
        assert!(safe_id("../x").is_err());
        assert!(safe_id(".hidden").is_err());
    }

    #[test]
    fn bytes() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1536), "1,5 KB");
    }
}
