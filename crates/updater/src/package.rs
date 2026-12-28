// SPDX-License-Identifier: Apache-2.0
//! One file: `IMXUP1\n`, length of the manifest (u32, big-endian), the manifest (JSON), its Ed25519 signature, then the files one after the
//! other, deflated. The manifest has every file's length and SHA-256, so the signature covers all of it. Nothing of the manifest is
//! believed before the signature has been checked, and nothing of the files before their sums have been.
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use hub_ipc::Text;
use ring::{digest, rand::SystemRandom, signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey}};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::{self, Read, Write}, path::Path};

const MAGIC: &[u8] = b"IMXUP1\n";
/// Goes before the manifest when signing: a signature made for something else is not good here.
const CONTEXT: &[u8] = b"imxcraft update 1\0";
const MANIFEST: usize = 64 * 1024;
/// More than this is not unpacked, whatever the manifest says.
const LARGEST: u64 = 256 << 20;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Item { pub path: String, pub mode: u32, pub size: u64, pub sha256: String }
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Manifest {
    /// What it is for: a board takes only its own.
    pub product: String,
    /// Grows with every package: an older one is never installed over a newer one.
    pub number: u64,
    /// What people read.
    pub version: String, #[serde(default)] pub notes: Text,
    pub files: Vec<Item>,
}
impl Manifest { pub fn size(&self) -> u64 { self.files.iter().map(|f| f.size).sum() } }

pub fn bad(why: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why.into()) }
pub fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
pub fn unhex(t: &str) -> io::Result<Vec<u8>> {
    let t = t.trim();
    if !t.len().is_multiple_of(2) || !t.is_ascii() { return Err(bad("not hexadecimal")); }
    (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).map_err(|_| bad("not hexadecimal"))).collect()
}
/// `bin/hubd`, never something that leads elsewhere.
fn plain(path: &str) -> bool { !path.is_empty() && path.len() < 200 && path.split('/').all(|p| !p.is_empty() && !p.starts_with('.') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))) }

/// A new pair: (secret, public).
pub fn keys() -> io::Result<(Vec<u8>, Vec<u8>)> {
    let secret = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| bad("no random numbers"))?;
    let public = Ed25519KeyPair::from_pkcs8(secret.as_ref()).map_err(|e| bad(e.to_string()))?.public_key().as_ref().to_vec();
    Ok((secret.as_ref().to_vec(), public))
}

/// A program for a sensor or a radio board, signed with the same key: see the crate `firmware`.
pub fn firmware(out: &str, secret: &[u8], target: &str, version: &str, program: &[u8]) -> io::Result<()> {
    let key = Ed25519KeyPair::from_pkcs8(secret).map_err(|e| bad(format!("signing key: {e}")))?;
    let h = firmware::Head::new(target, version, program).ok_or_else(|| bad("--target up to 24 and --version up to 16 letters, digits, - and ."))?;
    let file = [&h.bytes()[..], key.sign(&h.to_sign()).as_ref(), program].concat();
    firmware::file(&file, key.public_key().as_ref().try_into().expect("32 bytes")).ok_or_else(|| bad("the file does not open"))?;
    std::fs::write(out, &file)?;
    println!("{out}: {target} {version}, {} bytes", file.len()); Ok(())
}

/// `files`: (name in the package, where it is now).
pub fn pack(out: impl Write, secret: &[u8], mut m: Manifest, files: &[(String, &Path)]) -> io::Result<Manifest> {
    let key = Ed25519KeyPair::from_pkcs8(secret).map_err(|e| bad(format!("signing key: {e}")))?;
    let all = files.iter().map(|(n, p)| std::fs::read(p).map(|b| (n, b)).map_err(|e| bad(format!("{}: {e}", p.display())))).collect::<io::Result<Vec<_>>>()?;
    m.files = all.iter().map(|(n, b)| Item { path: n.to_string(), mode: 0o755, size: b.len() as u64, sha256: hex(digest::digest(&digest::SHA256, b).as_ref()) }).collect();
    let text = serde_json::to_vec(&m)?;
    if text.len() > MANIFEST { return Err(bad("too many files")); }
    let mut out = out;
    out.write_all(MAGIC)?; out.write_all(&(text.len() as u32).to_be_bytes())?; out.write_all(&text)?;
    out.write_all(key.sign(&[CONTEXT, &text].concat()).as_ref())?;
    let mut z = DeflateEncoder::new(out, Compression::best());
    for (_, b) in &all { z.write_all(b)?; }
    z.finish()?.flush()?;
    Ok(m)
}

/// Reads the manifest and checks who made it; `from` stands at the first file after this.
pub fn open(from: &mut impl Read, public: &[u8]) -> io::Result<Manifest> {
    let mut head = [0; 11];
    from.read_exact(&mut head)?;
    if !head.starts_with(MAGIC) { return Err(bad("not an update package")); }
    let n = u32::from_be_bytes(head[7..].try_into().unwrap()) as usize;
    if n > MANIFEST { return Err(bad("manifest too long")); }
    let (mut text, mut sign) = (vec![0; n], [0; 64]);
    from.read_exact(&mut text)?; from.read_exact(&mut sign)?;
    UnparsedPublicKey::new(&ED25519, public).verify(&[CONTEXT, &text].concat(), &sign).map_err(|_| bad("signature is not ours"))?;
    let m: Manifest = serde_json::from_slice(&text)?;
    if m.files.is_empty() || m.files.iter().any(|f| !plain(&f.path)) { return Err(bad("a file name that is not allowed")); }
    if m.files.iter().try_fold(0u64, |a, f| a.checked_add(f.size)).is_none_or(|s| s > LARGEST) { return Err(bad("too large")); }
    Ok(m)
}

/// Unpacks into the empty directory `dir`. Each file is on the disk and its sum right before the next one; `tell` hears how much is done.
pub fn unpack(from: impl Read, m: &Manifest, dir: &Path, mut tell: impl FnMut(u64)) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let (mut z, mut done, mut buf) = (DeflateDecoder::new(from), 0, vec![0; 64 * 1024]);
    for f in &m.files {
        let to = dir.join(&f.path);
        std::fs::create_dir_all(to.parent().unwrap())?;
        let (mut out, mut sum, mut left) = (File::create_new(&to)?, digest::Context::new(&digest::SHA256), f.size);
        while left > 0 {
            let n = z.read(&mut buf[..left.min(64 * 1024) as usize])?;
            if n == 0 { return Err(bad("the package ends too early")); }
            out.write_all(&buf[..n])?; sum.update(&buf[..n]); left -= n as u64; done += n as u64; tell(done);
        }
        if hex(sum.finish().as_ref()) != f.sha256 { return Err(bad(format!("{}: wrong contents", f.path))); }
        out.set_permissions(std::fs::Permissions::from_mode(f.mode & 0o755))?;
        out.sync_all()?;
    }
    for d in m.files.iter().filter_map(|f| dir.join(&f.path).parent().map(Path::to_path_buf)).chain([dir.to_path_buf()]) { File::open(d)?.sync_all()?; }
    Ok(())
}
