//! Frame-level I/O after encryption/compression is negotiated (used by the split login).
use crate::crypto::Cfb8;
use crate::proto::write_varint;
use anyhow::{bail, Context, Result};
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::{Read, Write};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Largest frame accepted (3-byte VarInt length).
pub const MAX_FRAME: usize = 2 * 1024 * 1024;
/// Largest decompressed packet accepted (vanilla: 8 MiB).
pub const MAX_PACKET: usize = 8 * 1024 * 1024;

/// Reads length-prefixed frames, decrypting on the fly when a cipher is set.
pub struct FrameReader<R> {
    r: R,
    cipher: Option<Cfb8>,
    buf: Vec<u8>,
    pos: usize,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    pub fn new(r: R, cipher: Option<Cfb8>) -> Self {
        Self { r, cipher, buf: Vec::new(), pos: 0 }
    }
    /// Continues reading where an earlier reader stopped (`leftover` is already decrypted).
    pub fn with_leftover(r: R, cipher: Option<Cfb8>, leftover: Vec<u8>) -> Self {
        Self { r, cipher, buf: leftover, pos: 0 }
    }

    async fn fill(&mut self) -> Result<()> {
        if self.pos > 0 && self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
        let mut tmp = vec![0u8; 32 * 1024];
        let n = self.r.read(&mut tmp).await?;
        if n == 0 {
            bail!("connection closed");
        }
        if let Some(c) = &mut self.cipher {
            c.apply(&mut tmp[..n]);
        }
        self.buf.extend_from_slice(&tmp[..n]);
        Ok(())
    }

    pub async fn frame(&mut self) -> Result<Vec<u8>> {
        loop {
            let avail = &self.buf[self.pos..];
            let mut len: u32 = 0;
            let mut hdr = 0usize;
            let mut complete = false;
            for (i, b) in avail.iter().take(3).enumerate() {
                len |= ((b & 0x7F) as u32) << (7 * i);
                if b & 0x80 == 0 {
                    hdr = i + 1;
                    complete = true;
                    break;
                }
            }
            if !complete && avail.len() >= 3 {
                bail!("frame length VarInt too long");
            }
            if complete {
                let len = len as usize;
                if len > MAX_FRAME {
                    bail!("frame too large ({len})");
                }
                if avail.len() >= hdr + len {
                    let out = avail[hdr..hdr + len].to_vec();
                    self.pos += hdr + len;
                    return Ok(out);
                }
            }
            self.fill().await?;
        }
    }

    /// Bytes already read (and decrypted) but not consumed, plus the reader and cipher state.
    pub fn into_parts(self) -> (R, Option<Cfb8>, Vec<u8>) {
        (self.r, self.cipher, self.buf[self.pos..].to_vec())
    }
}

/// Writes frames, encrypting when a cipher is set.
pub struct FrameWriter<W> {
    pub w: W,
    pub cipher: Option<Cfb8>,
}

impl<W: AsyncWrite + Unpin> FrameWriter<W> {
    pub fn new(w: W, cipher: Option<Cfb8>) -> Self {
        Self { w, cipher }
    }
    pub async fn frame(&mut self, body: &[u8]) -> Result<()> {
        let mut out = Vec::with_capacity(body.len() + 3);
        write_varint(&mut out, body.len() as i32);
        out.extend_from_slice(body);
        self.raw(out).await
    }
    pub async fn raw(&mut self, mut bytes: Vec<u8>) -> Result<()> {
        if let Some(c) = &mut self.cipher {
            c.apply(&mut bytes);
        }
        self.w.write_all(&bytes).await?;
        self.w.flush().await?;
        Ok(())
    }
}

/// Frame body -> packet (id + data) for the given compression threshold (-1 = off).
pub fn decode_body(frame: &[u8], threshold: i32) -> Result<Vec<u8>> {
    if threshold < 0 {
        return Ok(frame.to_vec());
    }
    let mut r = crate::proto::Reader::new(frame);
    let data_len = r.varint()?;
    if data_len == 0 {
        return Ok(r.remaining().to_vec());
    }
    if data_len < 0 || data_len as usize > MAX_PACKET {
        bail!("bad decompressed length {data_len}");
    }
    let mut out = Vec::with_capacity(data_len as usize);
    ZlibDecoder::new(r.remaining()).take(MAX_PACKET as u64 + 1).read_to_end(&mut out).context("inflate")?;
    if out.len() != data_len as usize {
        bail!("decompressed length mismatch ({} != {data_len})", out.len());
    }
    Ok(out)
}

/// Packet (id + data) -> frame body for the given compression threshold (-1 = off).
pub fn encode_body(packet: &[u8], threshold: i32) -> Vec<u8> {
    if threshold < 0 {
        return packet.to_vec();
    }
    let mut out = Vec::with_capacity(packet.len() + 5);
    if (packet.len() as i64) < threshold as i64 {
        write_varint(&mut out, 0);
        out.extend_from_slice(packet);
    } else {
        write_varint(&mut out, packet.len() as i32);
        let mut z = ZlibEncoder::new(out, Compression::default());
        z.write_all(packet).expect("in-memory zlib");
        out = z.finish().expect("in-memory zlib");
    }
    out
}

/// JSON text component (login-state Disconnect) -> network NBT (configuration-state Disconnect).
pub fn json_text_to_nbt(json: &str) -> Vec<u8> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or(serde_json::Value::String(json.to_string()));
    let mut out = Vec::new();
    match &v {
        serde_json::Value::Object(_) => {
            out.push(10);
            write_compound_body(&mut out, &v);
        }
        serde_json::Value::String(s) => {
            out.push(8);
            write_nbt_string(&mut out, s);
        }
        other => {
            out.push(8);
            write_nbt_string(&mut out, &other.to_string());
        }
    }
    out
}

fn write_nbt_string(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let n = b.len().min(u16::MAX as usize);
    out.extend_from_slice(&(n as u16).to_be_bytes());
    out.extend_from_slice(&b[..n]);
}

fn as_compound(v: &serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Object(_) => v.clone(),
        serde_json::Value::String(s) => serde_json::json!({ "text": s }),
        other => serde_json::json!({ "text": other.to_string() }),
    }
}

fn write_compound_body(out: &mut Vec<u8>, v: &serde_json::Value) {
    if let serde_json::Value::Object(m) = v {
        for (k, val) in m {
            match val {
                serde_json::Value::Null => continue,
                serde_json::Value::Bool(b) => {
                    out.push(1);
                    write_nbt_string(out, k);
                    out.push(*b as u8);
                }
                serde_json::Value::Number(n) => {
                    if let Some(i) = n.as_i64().filter(|i| i32::try_from(*i).is_ok()) {
                        out.push(3);
                        write_nbt_string(out, k);
                        out.extend_from_slice(&(i as i32).to_be_bytes());
                    } else {
                        out.push(6);
                        write_nbt_string(out, k);
                        out.extend_from_slice(&n.as_f64().unwrap_or(0.0).to_be_bytes());
                    }
                }
                serde_json::Value::String(s) => {
                    out.push(8);
                    write_nbt_string(out, k);
                    write_nbt_string(out, s);
                }
                serde_json::Value::Object(_) => {
                    out.push(10);
                    write_nbt_string(out, k);
                    write_compound_body(out, val);
                }
                serde_json::Value::Array(items) => {
                    out.push(9);
                    write_nbt_string(out, k);
                    if items.iter().all(|i| i.is_string()) {
                        out.push(8);
                        out.extend_from_slice(&(items.len() as i32).to_be_bytes());
                        for i in items {
                            write_nbt_string(out, i.as_str().unwrap());
                        }
                    } else {
                        out.push(10);
                        out.extend_from_slice(&(items.len() as i32).to_be_bytes());
                        for i in items {
                            write_compound_body(out, &as_compound(i));
                        }
                    }
                }
            }
        }
    }
    out.push(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compression_roundtrip() {
        for t in [-1, 0, 64, 256] {
            for len in [1usize, 63, 64, 300, 100_000] {
                let p: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
                assert_eq!(decode_body(&encode_body(&p, t), t).unwrap(), p, "t={t} len={len}");
            }
        }
    }

    #[test]
    fn nbt_from_json() {
        // {"text":"hi"} -> TAG_Compound { "text": TAG_String "hi" } END
        assert_eq!(json_text_to_nbt(r#"{"text":"hi"}"#), vec![10, 8, 0, 4, b't', b'e', b'x', b't', 0, 2, b'h', b'i', 0]);
        assert_eq!(json_text_to_nbt(r#""plain""#), vec![8, 0, 5, b'p', b'l', b'a', b'i', b'n']);
        let n = json_text_to_nbt(r#"{"translate":"multiplayer.disconnect.not_whitelisted","with":["a",{"text":"b"}]}"#);
        assert_eq!(n[0], 10);
        assert_eq!(*n.last().unwrap(), 0);
    }

    #[tokio::test]
    async fn reader_handles_split_and_leftover() {
        let mut wire = Vec::new();
        for body in [vec![1u8, 2, 3], vec![9u8; 200]] {
            write_varint(&mut wire, body.len() as i32);
            wire.extend_from_slice(&body);
        }
        wire.extend_from_slice(&[7, 7]);
        let mut fr = FrameReader::new(&wire[..], None);
        assert_eq!(fr.frame().await.unwrap(), vec![1, 2, 3]);
        assert_eq!(fr.frame().await.unwrap(), vec![9u8; 200]);
        let (_, _, left) = fr.into_parts();
        assert_eq!(left, vec![7, 7]);
    }
}
