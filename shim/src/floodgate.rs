//! Decoding of the Floodgate data that Geyser (auth-type: floodgate) appends to the
//! handshake hostname. Format (see GeyserMC common/.../floodgate/crypto, MIT):
//!
//!   hostname '\0' "^Floodgate^" '>' base64(iv[12]) '!' base64(AES-128-GCM(ciphertext||tag))
//!
//! The plaintext is BedrockData: 12 fields joined by '\0'.
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::RngCore;

pub const IDENTIFIER: &str = "^Floodgate^";
pub const HEADER: &str = "^Floodgate^>"; // version 0 => (char)(0 + 0x3E)

#[derive(Debug, Clone)]
pub struct BedrockData {
    pub version: String,
    pub username: String,
    pub xuid: String,
    pub device_os: i32,
    pub language_code: String,
    pub ui_profile: i32,
    pub input_mode: i32,
    pub ip: String,
    pub linked_player: Option<String>,
    pub from_proxy: bool,
    pub subscribe_id: i32,
    pub verify_code: String,
}

impl BedrockData {
    pub fn parse(s: &str) -> Result<Self> {
        let f: Vec<&str> = s.split('\0').collect();
        if f.len() != 12 {
            bail!("BedrockData: expected 12 fields, got {}", f.len());
        }
        Ok(Self {
            version: f[0].into(),
            username: f[1].into(),
            xuid: f[2].into(),
            device_os: f[3].parse()?,
            language_code: f[4].into(),
            ui_profile: f[5].parse()?,
            input_mode: f[6].parse()?,
            ip: f[7].into(),
            linked_player: if f[8] == "null" { None } else { Some(f[8].into()) },
            from_proxy: f[9] == "1",
            subscribe_id: f[10].parse()?,
            verify_code: f[11].into(),
        })
    }
    pub fn encode(&self) -> String {
        [
            self.version.clone(),
            self.username.clone(),
            self.xuid.clone(),
            self.device_os.to_string(),
            self.language_code.clone(),
            self.ui_profile.to_string(),
            self.input_mode.to_string(),
            self.ip.clone(),
            self.linked_player.clone().unwrap_or_else(|| "null".into()),
            if self.from_proxy { "1".into() } else { "0".into() },
            self.subscribe_id.to_string(),
            self.verify_code.clone(),
        ]
        .join("\0")
    }
    /// XUID as u64 (Floodgate UUID = 00000000-0000-0000-<xuid as 64-bit hex>).
    pub fn xuid_u64(&self) -> Result<u64> {
        let v: i64 = self.xuid.parse().context("xuid")?;
        Ok(v as u64)
    }
}

pub fn floodgate_uuid(xuid: u64) -> [u8; 16] {
    let mut u = [0u8; 16];
    u[8..].copy_from_slice(&xuid.to_be_bytes());
    u
}

pub fn decrypt(key: &[u8], data: &str) -> Result<String> {
    let rest = data.strip_prefix(HEADER).ok_or_else(|| anyhow!("missing Floodgate header/unsupported version"))?;
    let (iv_b64, ct_b64) = rest.split_once('!').ok_or_else(|| anyhow!("missing splitter"))?;
    let iv = B64.decode(iv_b64)?;
    let ct = B64.decode(ct_b64)?;
    if iv.len() != 12 {
        bail!("bad iv length");
    }
    let cipher = Aes128Gcm::new_from_slice(key).map_err(|_| anyhow!("key must be 16 bytes"))?;
    let pt = cipher.decrypt(Nonce::from_slice(&iv), ct.as_ref()).map_err(|_| anyhow!("Floodgate data authentication failed (wrong key?)"))?;
    Ok(String::from_utf8(pt)?)
}

pub fn encrypt(key: &[u8], plaintext: &str) -> Result<String> {
    let cipher = Aes128Gcm::new_from_slice(key).map_err(|_| anyhow!("key must be 16 bytes"))?;
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let ct = cipher.encrypt(Nonce::from_slice(&iv), plaintext.as_bytes()).map_err(|_| anyhow!("encrypt"))?;
    Ok(format!("{HEADER}{}!{}", B64.encode(iv), B64.encode(ct)))
}

/// Splits a handshake hostname into (real host, floodgate blob if any).
/// Any other '\0'-separated parts are dropped.
pub fn split_host(host: &str) -> (String, Option<String>) {
    let mut parts = host.split('\0');
    let real = parts.next().unwrap_or("").to_string();
    let fg = parts.find(|p| p.starts_with(IDENTIFIER)).map(|s| s.to_string());
    (real, fg)
}

pub fn generate_key() -> [u8; 16] {
    let mut k = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut k);
    k
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let key = generate_key();
        let bd = BedrockData {
            version: "1.26.0".into(),
            username: "Some Gamer".into(),
            xuid: "2535400000000010".into(),
            device_os: 7,
            language_code: "ja_JP".into(),
            ui_profile: 0,
            input_mode: 1,
            ip: "192.168.0.5".into(),
            linked_player: None,
            from_proxy: false,
            subscribe_id: -1,
            verify_code: "null".into(),
        };
        let enc = encrypt(&key, &bd.encode()).unwrap();
        let host = format!("127.0.0.1\0{enc}");
        let (real, fg) = split_host(&host);
        assert_eq!(real, "127.0.0.1");
        let dec = BedrockData::parse(&decrypt(&key, &fg.unwrap()).unwrap()).unwrap();
        assert_eq!(dec.username, "Some Gamer");
        assert_eq!(dec.xuid_u64().unwrap(), 2535400000000010);
        assert!(decrypt(&generate_key(), &enc).is_err());
    }
}
