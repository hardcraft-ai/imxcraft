// SPDX-License-Identifier: Apache-2.0
//! A program for a sensor or a radio board, as a file: [`Head`], its Ed25519 signature, then the program.
//!
//! The head says for which kind of board the program is and holds its length and SHA-256, so the signature covers all of it.
//! Everybody on the way can look: the hub before it begins, the sensor's boot loader at every start. No heap, no `std`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"IMXFW1\0\0";
/// Goes before the head when signing: a signature made for something else is not good here.
const CONTEXT: &[u8; 20] = b"imxcraft firmware 1\0";
const SIGNED: usize = 84;
/// Head and signature.
pub const HEAD: usize = SIGNED + 64;
pub const TARGET: usize = 24;
pub const VERSION: usize = 16;

/// `target`: the kind of board, for example `pico-w-sensor`. Both names are plain: letters, digits, `-` and `.`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Head { target: [u8; TARGET], version: [u8; VERSION], pub size: u32, pub sha256: [u8; 32] }

fn name<const N: usize>(s: &str) -> Option<[u8; N]> {
    let mut out = [0; N];
    if !plain(s) { return None; }
    out.get_mut(..s.len())?.copy_from_slice(s.as_bytes());
    Some(out)
}
fn text(b: &[u8]) -> &str { let n = b.iter().position(|c| *c == 0).unwrap_or(b.len()); core::str::from_utf8(&b[..n]).unwrap_or("") }
/// Never something that leads elsewhere as a file's name.
pub fn plain(s: &str) -> bool { !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b)) }

impl Head {
    pub fn new(target: &str, version: &str, program: &[u8]) -> Option<Head> {
        Some(Head { target: name(target)?, version: name(version)?, size: program.len().try_into().ok()?, sha256: Sha256::digest(program).into() })
    }
    pub fn target(&self) -> &str { text(&self.target) }
    pub fn version(&self) -> &str { text(&self.version) }
    pub fn bytes(&self) -> [u8; SIGNED] {
        let mut b = [0; SIGNED];
        b[..8].copy_from_slice(MAGIC); b[8..32].copy_from_slice(&self.target); b[32..48].copy_from_slice(&self.version);
        b[48..52].copy_from_slice(&self.size.to_le_bytes()); b[52..].copy_from_slice(&self.sha256);
        b
    }
    /// What is signed with the secret key.
    pub fn to_sign(&self) -> [u8; CONTEXT.len() + SIGNED] {
        let mut b = [0; CONTEXT.len() + SIGNED];
        b[..CONTEXT.len()].copy_from_slice(CONTEXT); b[CONTEXT.len()..].copy_from_slice(&self.bytes());
        b
    }
    /// Without looking at the signature: for telling what is there, not for believing it.
    pub fn read(b: &[u8]) -> Option<Head> {
        let b: &[u8; SIGNED] = b.get(..SIGNED)?.try_into().ok()?;
        let h = Head { target: b[8..32].try_into().ok()?, version: b[32..48].try_into().ok()?, size: u32::from_le_bytes(b[48..52].try_into().ok()?), sha256: b[52..].try_into().ok()? };
        (b.starts_with(MAGIC) && plain(h.target()) && plain(h.version()) && h.bytes() == *b).then_some(h)
    }
    /// The head of a file or a slot, if the holder of the key made it. The program itself is looked at with [`Head::fits`].
    pub fn open(b: &[u8], public: &[u8; 32]) -> Option<Head> {
        let h = Head::read(b)?;
        let sign = ed25519_dalek::Signature::from_bytes(b.get(SIGNED..HEAD)?.try_into().ok()?);
        ed25519_dalek::VerifyingKey::from_bytes(public).ok()?.verify_strict(&h.to_sign(), &sign).ok()?;
        Some(h)
    }
    pub fn fits(&self, program: &[u8]) -> bool { program.len() == self.size as usize && Sha256::digest(program)[..] == self.sha256 }
}
/// A whole file: the head and the program, both looked at.
pub fn file<'a>(b: &'a [u8], public: &[u8; 32]) -> Option<(Head, &'a [u8])> {
    let h = Head::open(b, public)?;
    let program = &b[HEAD..];
    h.fits(program).then_some((h, program))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    fn made(key: &SigningKey, target: &str, program: &[u8]) -> Vec<u8> {
        let h = Head::new(target, "1.0", program).unwrap();
        [&h.bytes()[..], &key.sign(&h.to_sign()).to_bytes(), program].concat()
    }
    #[test] fn only_an_untouched_file_of_ours_is_taken() {
        let (key, other) = (SigningKey::from_bytes(&[3; 32]), SigningKey::from_bytes(&[4; 32]));
        let (public, f) = (key.verifying_key().to_bytes(), made(&key, "board-1", b"program"));
        let (h, p) = file(&f, &public).unwrap();
        assert_eq!((h.target(), h.version(), p), ("board-1", "1.0", &b"program"[..]));
        for i in 0..f.len() { let mut g = f.clone(); g[i] ^= 1; assert!(file(&g, &public).is_none(), "byte {i}"); }
        for n in 0..f.len() { assert!(file(&f[..n], &public).is_none()); }
        assert!(file(&f, &other.verifying_key().to_bytes()).is_none());
    }
    #[test] fn a_name_leads_nowhere_else() {
        for bad in ["", "..", ".x", "a/b", "a b", "ä", "0123456789012345678901234"] { assert!(Head::new(bad, "1", b"").is_none(), "{bad}"); }
    }
}
