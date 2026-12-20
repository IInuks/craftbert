//! File hashing: sha1, sha512 and the CurseForge fingerprint (murmur2).

use crate::error::{IoCtx, Result};
use crate::source::LocalHashes;
use sha1::Digest;
use std::path::Path;

/// CurseForge fingerprint: MurmurHash2 (32 bit, seed 1) over the file with all
/// whitespace bytes (9, 10, 13, 32) removed.
pub fn cf_fingerprint(data: &[u8]) -> u32 {
    let stripped: Vec<u8> = data
        .iter()
        .copied()
        .filter(|b| !matches!(b, 9 | 10 | 13 | 32))
        .collect();
    murmur2(&stripped, 1)
}

/// MurmurHash2, 32 bit.
pub fn murmur2(data: &[u8], seed: u32) -> u32 {
    const M: u32 = 0x5bd1_e995;
    const R: u32 = 24;
    let len = data.len();
    let mut h: u32 = seed ^ (len as u32);
    let mut chunks = data.chunks_exact(4);
    for c in &mut chunks {
        let mut k = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
    }
    let rem = chunks.remainder();
    if rem.len() >= 3 {
        h ^= (rem[2] as u32) << 16;
    }
    if rem.len() >= 2 {
        h ^= (rem[1] as u32) << 8;
    }
    if !rem.is_empty() {
        h ^= rem[0] as u32;
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

pub fn sha1_hex(data: &[u8]) -> String {
    hex::encode(sha1::Sha1::digest(data))
}

pub fn sha512_hex(data: &[u8]) -> String {
    hex::encode(sha2::Sha512::digest(data))
}

pub fn hash_bytes(data: &[u8]) -> LocalHashes {
    LocalHashes {
        sha1: sha1_hex(data),
        sha512: sha512_hex(data),
        murmur2: cf_fingerprint(data),
    }
}

pub fn hash_file(path: &Path) -> Result<LocalHashes> {
    let data = std::fs::read(path).ctx(path)?;
    Ok(hash_bytes(&data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn murmur2_known_values() {
        // Values from Austin Appleby's reference C implementation, seed 1.
        assert_eq!(murmur2(b"", 1), 1540447798);
        assert_eq!(murmur2(b"a", 1), 626045324);
        assert_eq!(murmur2(b"abc", 1), 1621425345);
        assert_eq!(murmur2(b"Hello, world!", 1), 1671593801);
        assert_eq!(murmur2(b"The quick brown fox", 1), 370101961);
    }

    #[test]
    fn fingerprint_ignores_whitespace() {
        assert_eq!(cf_fingerprint(b"a b\tc\r\nd"), cf_fingerprint(b"abcd"));
        assert_ne!(cf_fingerprint(b"abcd"), cf_fingerprint(b"abce"));
    }

    #[test]
    fn sha_hex() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }
}
