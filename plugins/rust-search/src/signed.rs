//! "Checked by a moderator": `mods/verified.txt` lists the SHA-256 of every reviewed mod file, `mods/verified.sig` is the
//! owner's ed25519 signature of its exact bytes (scripts\sign-mods.ps1, the same key as the update manifests; the first
//! line keeps the two kinds of file apart). Only the public key is built in, so nobody else can mark a mod as checked.
//!
//!   winrust-mods 1
//!   <sha256 hex> <file name>
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

pub const KEY: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../update-key.pub"));

pub fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    (s.len() % 2 == 0).then_some(())?;
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// (sha256, file) pairs of a correctly signed list; None when the signature or the format is wrong.
pub fn verified(text: &[u8], sig_hex: &str, key_hex: &str) -> Option<Vec<(String, String)>> {
    let key = VerifyingKey::from_bytes(&unhex(key_hex)?.try_into().ok()?).ok()?;
    let sig = Signature::from_bytes(&unhex(sig_hex)?.try_into().ok()?);
    key.verify(text, &sig).ok()?;
    let t = std::str::from_utf8(text).ok()?;
    let mut lines = t.lines();
    (lines.next()?.trim() == "winrust-mods 1").then_some(())?;
    Some(lines.filter_map(|l| l.split_once(' ').map(|(h, f)| (h.trim().to_ascii_lowercase(), f.trim().to_string()))).filter(|(h, f)| h.len() == 64 && !f.is_empty()).collect())
}
