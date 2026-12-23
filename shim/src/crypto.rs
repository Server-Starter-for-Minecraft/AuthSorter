//! Crypto helpers: Minecraft AES/CFB8 stream cipher, RSA key exchange, server hash, HMAC.
use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use anyhow::{anyhow, Result};
use hmac::{Hmac, Mac};
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use sha1::{Digest, Sha1};
use sha2::Sha256;

/// AES-128/CFB8 as used by the Minecraft protocol (key == IV == shared secret).
pub struct Cfb8 {
    cipher: Aes128,
    iv: [u8; 16],
    decrypt: bool,
}

impl Cfb8 {
    pub fn new(secret: &[u8; 16], decrypt: bool) -> Self {
        Self { cipher: Aes128::new(GenericArray::from_slice(secret)), iv: *secret, decrypt }
    }
    pub fn apply(&mut self, data: &mut [u8]) {
        for b in data.iter_mut() {
            let mut block = GenericArray::clone_from_slice(&self.iv);
            self.cipher.encrypt_block(&mut block);
            let out = *b ^ block[0];
            let feedback = if self.decrypt { *b } else { out };
            self.iv.copy_within(1.., 0);
            self.iv[15] = feedback;
            *b = out;
        }
    }
}

/// RSA/PKCS#1 v1.5 encrypt with the server's DER (SubjectPublicKeyInfo) public key.
pub fn rsa_encrypt(spki_der: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let key = RsaPublicKey::from_public_key_der(spki_der).map_err(|e| anyhow!("bad server key: {e}"))?;
    let mut rng = rand::thread_rng();
    key.encrypt(&mut rng, Pkcs1v15Encrypt, data).map_err(|e| anyhow!("rsa: {e}"))
}

/// Minecraft "server hash": signed two's-complement hex of SHA-1(serverId || secret || pubkey).
pub fn server_hash(server_id: &str, secret: &[u8], pubkey: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(server_id.as_bytes());
    h.update(secret);
    h.update(pubkey);
    let mut d: [u8; 20] = h.finalize().into();
    let negative = d[0] & 0x80 != 0;
    if negative {
        // two's complement negate
        let mut carry = true;
        for b in d.iter_mut().rev() {
            *b = !*b;
            if carry {
                let (v, c) = b.overflowing_add(1);
                *b = v;
                carry = c;
            }
        }
    }
    let hex = hex::encode(d);
    let trimmed = hex.trim_start_matches('0');
    let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
    if negative { format!("-{trimmed}") } else { trimmed.to_string() }
}

pub fn hmac_hex(secret: &[u8], msg: &str) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("hmac key");
    m.update(msg.as_bytes());
    hex::encode(m.finalize().into_bytes())
}

pub fn hmac_verify(secret: &[u8], msg: &str, mac_hex: &str) -> bool {
    let Ok(mac) = hex::decode(mac_hex) else { return false };
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("hmac key");
    m.update(msg.as_bytes());
    m.verify_slice(&mac).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    // Known vectors from wiki.vg
    #[test]
    fn hash_vectors() {
        let h = |s: &str| {
            let mut x = Sha1::new();
            x.update(s.as_bytes());
            let _ = x;
            server_hash(s, b"", b"")
        };
        assert_eq!(h("Notch"), "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48");
        assert_eq!(h("jeb_"), "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1");
        assert_eq!(h("simon"), "88e16a1019277b15d58faf0541e11910eb756f6");
    }
    #[test]
    fn cfb8_roundtrip() {
        let k = [7u8; 16];
        let mut e = Cfb8::new(&k, false);
        let mut d = Cfb8::new(&k, true);
        let mut data = b"hello minecraft protocol".to_vec();
        let orig = data.clone();
        e.apply(&mut data[..5]);
        e.apply(&mut data[5..]);
        assert_ne!(data, orig);
        d.apply(&mut data);
        assert_eq!(data, orig);
    }
}
