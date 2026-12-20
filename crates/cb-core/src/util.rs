//! Small helpers: hashing, time, file ops.

use crate::error::{IoCtx, Result};
use sha1::{Digest, Sha1};
use std::io::Read;
use std::path::Path;

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn hash_file<D: Digest>(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path).at(path)?;
    let mut h = D::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).at(path)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn sha1_file(path: &Path) -> Result<String> {
    hash_file::<Sha1>(path)
}

pub fn sha256_file(path: &Path) -> Result<String> {
    hash_file::<sha2::Sha256>(path)
}

pub fn sha1_bytes(b: &[u8]) -> String {
    hex::encode(Sha1::digest(b))
}

pub fn ensure_parent(path: &Path) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).at(p)?;
    }
    Ok(())
}

/// Write via temp file + rename so readers never see half a file.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    ensure_parent(path)?;
    let tmp = path.with_extension(format!(
        "{}tmp",
        path.extension().map(|e| format!("{}.", e.to_string_lossy())).unwrap_or_default()
    ));
    std::fs::write(&tmp, data).at(&tmp)?;
    std::fs::rename(&tmp, path).at(path)?;
    Ok(())
}

/// Recursively copy `src` into `dst`. With `hardlink_in`, files whose path
/// (relative to `src`) starts with one of those prefixes are hard-linked
/// when possible (falls back to copy).
pub fn copy_dir(src: &Path, dst: &Path, hardlink_in: &[&str]) -> Result<()> {
    copy_dir_inner(src, dst, Path::new(""), hardlink_in)
}

fn copy_dir_inner(src: &Path, dst: &Path, rel: &Path, hardlink_in: &[&str]) -> Result<()> {
    std::fs::create_dir_all(dst).at(dst)?;
    for entry in std::fs::read_dir(src).at(src)? {
        let entry = entry.at(src)?;
        let ft = entry.file_type().at(entry.path())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let rel = rel.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_inner(&from, &to, &rel, hardlink_in)?;
        } else if ft.is_symlink() {
            let target = std::fs::read_link(&from).at(&from)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &to).at(&to)?;
            #[cfg(not(unix))]
            std::fs::copy(&from, &to).at(&to).map(|_| ())?;
        } else {
            let link = hardlink_in.iter().any(|p| rel.starts_with(p));
            if !(link && std::fs::hard_link(&from, &to).is_ok()) {
                std::fs::copy(&from, &to).at(&to)?;
            }
        }
    }
    Ok(())
}

/// Turn a display name into a filesystem-safe id part.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        let c = match c {
            'ä' | 'Ä' => Some("ae"),
            'ö' | 'Ö' => Some("oe"),
            'ü' | 'Ü' => Some("ue"),
            'ß' => Some("ss"),
            _ => None,
        }
        .map(str::to_string)
        .unwrap_or_else(|| c.to_lowercase().to_string());
        for c in c.chars() {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
                out.push(c);
                dash = false;
            } else if !dash && !out.is_empty() {
                out.push('-');
                dash = true;
            }
        }
    }
    let out = out.trim_end_matches('-').trim_start_matches('.').to_string();
    if out.is_empty() {
        "instanz".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug() {
        assert_eq!(slugify("Mein Größtes  Modpack!"), "mein-groesstes-modpack");
        assert_eq!(slugify("..."), "instanz");
        assert_eq!(slugify("Fabric 1.21.4"), "fabric-1.21.4");
    }

    #[test]
    fn hashes() {
        assert_eq!(sha1_bytes(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }
}
