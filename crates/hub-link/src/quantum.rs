// SPDX-License-Identifier: Apache-2.0
//! X25519MLKEM768, the key exchange of TLS 1.3 that a quantum computer does not open either: who keeps today's traffic to read it
//! later gets nothing. Both exchanges go into one key, so it is at least as good as X25519 alone if ML-KEM or its program,
//! which nobody independent has reviewed yet, turns out to be weak. X25519 is ring's, ML-KEM-768 (FIPS 203) RustCrypto's.
//!
//! What goes over the wire: from us the ML-KEM key and the X25519 key, back the ciphertext and the X25519 key.
use ml_kem::{DecapsulationKey, EncapsulationKey, MlKem768, kem::{Decapsulate, Encapsulate, Kem, KeyExport, TryKeyInit}};
use rustls::{Error, NamedGroup, PeerMisbehaved, ProtocolVersion, crypto::{ActiveKeyExchange, CompletedKeyExchange, CryptoProvider, SharedSecret, SupportedKxGroup, ring}, ffdhe_groups::FfdheGroup};

const KEY: usize = 1184;
const CIPHERTEXT: usize = 1088;
const BAD: Error = Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare);

#[derive(Debug)]
struct Hybrid;
struct Started { ml: DecapsulationKey<MlKem768>, x: Box<dyn ActiveKeyExchange>, both: Vec<u8> }

/// ring, with this exchange before its own: a server that does not know it asks for X25519, at the cost of one more round.
#[allow(deprecated)] // what ring lacks is added here
pub fn provider() -> CryptoProvider {
    let mut p = ring::default_provider();
    p.kx_groups.insert(0, &Hybrid);
    p
}
fn x25519() -> &'static dyn SupportedKxGroup { ring::kx_group::X25519 }

impl SupportedKxGroup for Hybrid {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let (ml, key) = MlKem768::generate_keypair();
        let x = x25519().start()?;
        let both = [&key.to_bytes()[..], x.pub_key()].concat();
        Ok(Box::new(Started { ml, x, both }))
    }
    /// The server's side; here for the tests.
    fn start_and_complete(&self, theirs: &[u8]) -> Result<CompletedKeyExchange, Error> {
        let (key, x) = theirs.split_at_checked(KEY).ok_or(BAD)?;
        let key = EncapsulationKey::<MlKem768>::new_from_slice(key).map_err(|_| BAD)?;
        let x = x25519().start_and_complete(x)?;
        let (ciphertext, secret) = key.encapsulate();
        Ok(CompletedKeyExchange { group: self.name(), pub_key: [&ciphertext[..], &x.pub_key].concat(), secret: join(&secret, &x.secret) })
    }
    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> { None }
    fn name(&self) -> NamedGroup { NamedGroup::X25519MLKEM768 }
    fn usable_for_version(&self, v: ProtocolVersion) -> bool { v == ProtocolVersion::TLSv1_3 }
}
fn join(ml: &[u8], x: &SharedSecret) -> SharedSecret { SharedSecret::from([ml, x.secret_bytes()].concat()) }

impl ActiveKeyExchange for Started {
    fn complete(self: Box<Self>, theirs: &[u8]) -> Result<SharedSecret, Error> {
        let (ciphertext, x) = theirs.split_at_checked(CIPHERTEXT).ok_or(BAD)?;
        let x = self.x.complete(x)?;
        Ok(join(&self.ml.decapsulate_slice(ciphertext).map_err(|_| BAD)?, &x))
    }
    /// The same X25519 key can be offered alone too, when rustls is told to offer both at once.
    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> { Some((self.x.group(), self.x.pub_key())) }
    fn complete_hybrid_component(self: Box<Self>, theirs: &[u8]) -> Result<SharedSecret, Error> { self.x.complete(theirs) }
    fn pub_key(&self) -> &[u8] { &self.both }
    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> { None }
    fn group(&self) -> NamedGroup { NamedGroup::X25519MLKEM768 }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn both_ends_get_the_same_key() {
        let a = Hybrid.start().unwrap();
        assert_eq!(a.pub_key().len(), KEY + 32);
        let b = Hybrid.start_and_complete(a.pub_key()).unwrap();
        assert_eq!((b.pub_key.len(), b.secret.secret_bytes().len()), (CIPHERTEXT + 32, 64));
        assert_eq!(a.complete(&b.pub_key).unwrap().secret_bytes(), b.secret.secret_bytes());
    }
    #[test] fn both_parts_count() {
        for i in [0, CIPHERTEXT + 3] {
            let a = Hybrid.start().unwrap();
            let mut b = Hybrid.start_and_complete(a.pub_key()).unwrap();
            b.pub_key[i] ^= 1;
            // ML-KEM answers a false ciphertext with another key, not with an error
            assert!(a.complete(&b.pub_key).map_or(true, |s| s.secret_bytes() != b.secret.secret_bytes()));
        }
    }
    #[test] fn an_older_server_takes_the_x25519_part() {
        let a = Hybrid.start().unwrap();
        let (group, key) = a.hybrid_component().unwrap();
        assert_eq!(group, NamedGroup::X25519);
        let b = x25519().start_and_complete(key).unwrap();
        assert_eq!(a.complete_hybrid_component(&b.pub_key).unwrap().secret_bytes(), b.secret.secret_bytes());
    }
    #[test] fn what_has_a_wrong_length_is_refused() {
        for n in [0, 31, 32, CIPHERTEXT, CIPHERTEXT + 31, CIPHERTEXT + 33, 4000] {
            assert!(Hybrid.start().unwrap().complete(&vec![1; n]).is_err());
            assert!(Hybrid.start_and_complete(&vec![1; n]).is_err());
        }
    }
}
