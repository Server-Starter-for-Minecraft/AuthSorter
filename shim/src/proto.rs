//! Minimal Minecraft Java protocol framing (uncompressed / unencrypted stage only).
use anyhow::{bail, Context, Result};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Upper bound for a single packet before compression/encryption is negotiated.
pub const MAX_PACKET: usize = 2 * 1024 * 1024;

pub fn write_varint(buf: &mut Vec<u8>, mut v: i32) {
    loop {
        let mut b = (v as u32 & 0x7F) as u8;
        v = ((v as u32) >> 7) as i32;
        if v != 0 {
            b |= 0x80;
        }
        buf.push(b);
        if v == 0 {
            break;
        }
    }
}

pub async fn read_varint_async<R: AsyncRead + Unpin>(r: &mut R) -> Result<i32> {
    let mut out: u32 = 0;
    for i in 0..5 {
        let b = r.read_u8().await?;
        out |= ((b & 0x7F) as u32) << (7 * i);
        if b & 0x80 == 0 {
            return Ok(out as i32);
        }
    }
    bail!("VarInt too long")
}

/// Reads one length-prefixed frame (packet id + payload).
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> Result<Vec<u8>> {
    let len = read_varint_async(r).await?;
    if len < 0 || len as usize > MAX_PACKET {
        bail!("bad frame length {len}");
    }
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf).await?;
    Ok(buf)
}

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, body: &[u8]) -> Result<()> {
    let mut out = Vec::with_capacity(body.len() + 5);
    write_varint(&mut out, body.len() as i32);
    out.extend_from_slice(body);
    w.write_all(&out).await?;
    w.flush().await?;
    Ok(())
}

/// Cursor-style reader over a packet body.
pub struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    pub fn remaining(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }
    pub fn u8(&mut self) -> Result<u8> {
        let b = *self.data.get(self.pos).context("eof")?;
        self.pos += 1;
        Ok(b)
    }
    pub fn varint(&mut self) -> Result<i32> {
        let mut out: u32 = 0;
        for i in 0..5 {
            let b = self.u8()?;
            out |= ((b & 0x7F) as u32) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(out as i32);
            }
        }
        bail!("VarInt too long")
    }
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.pos + n > self.data.len() {
            bail!("eof");
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub fn byte_array(&mut self) -> Result<&'a [u8]> {
        let n = self.varint()?;
        if n < 0 {
            bail!("negative length");
        }
        self.bytes(n as usize)
    }
    /// Reads a protocol string. `max_bytes` bounds the UTF-8 byte length.
    pub fn string(&mut self, max_bytes: usize) -> Result<String> {
        let b = self.byte_array()?;
        if b.len() > max_bytes {
            bail!("string too long ({} > {max_bytes})", b.len());
        }
        Ok(String::from_utf8(b.to_vec())?)
    }
    pub fn u16(&mut self) -> Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }
}

pub fn write_string(buf: &mut Vec<u8>, s: &str) {
    write_varint(buf, s.len() as i32);
    buf.extend_from_slice(s.as_bytes());
}

pub fn write_byte_array(buf: &mut Vec<u8>, b: &[u8]) {
    write_varint(buf, b.len() as i32);
    buf.extend_from_slice(b);
}

#[derive(Debug, Clone)]
pub struct Handshake {
    pub protocol: i32,
    pub host: String,
    pub port: u16,
    pub intent: i32,
}

impl Handshake {
    pub fn parse(body: &[u8]) -> Result<Self> {
        let mut r = Reader::new(body);
        let id = r.varint()?;
        if id != 0 {
            bail!("not a handshake (id {id})");
        }
        let protocol = r.varint()?;
        // Vanilla caps at 255 chars; Floodgate data is far longer, so allow up to 32767 here.
        let host = r.string(32767 * 3)?;
        let port = r.u16()?;
        let intent = r.varint()?;
        Ok(Self { protocol, host, port, intent })
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::new();
        write_varint(&mut b, 0);
        write_varint(&mut b, self.protocol);
        write_string(&mut b, &self.host);
        b.extend_from_slice(&self.port.to_be_bytes());
        write_varint(&mut b, self.intent);
        b
    }
}

/// Login-state Disconnect packet (clientbound 0x00) with a plain-text reason.
pub fn login_disconnect(reason: &str) -> Vec<u8> {
    let mut b = Vec::new();
    write_varint(&mut b, 0);
    let json = format!("{{\"text\":\"{}\"}}", reason.replace('\\', "\\\\").replace('"', "\\\""));
    write_string(&mut b, &json);
    b
}

/// First protocol whose LoginFinished carries a trailing session UUID (Minecraft 26.x; Geyser 2.12.2
/// speaks 777 = 26.3 and its MCProtocolLib reads the field). Checked against MCProtocolLib by
/// scripts/mcpl-test.sh.
pub const PROTOCOL_LOGIN_SESSION_ID: i32 = 777;

/// Login-state LoginFinished (clientbound 0x02): profile (uuid, name, no properties), then the
/// per-version trailer: strictErrorHandling (1.20.5-1.21.1) or session id (26.x).
pub fn login_finished_with_session(uuid: &[u8; 16], name: &str, protocol: i32, session: &[u8; 16]) -> Vec<u8> {
    let mut b = Vec::new();
    write_varint(&mut b, 0x02);
    b.extend_from_slice(uuid);
    write_string(&mut b, name);
    write_varint(&mut b, 0);
    if (766..=767).contains(&protocol) {
        b.push(1);
    } else if protocol >= PROTOCOL_LOGIN_SESSION_ID {
        b.extend_from_slice(session);
    }
    b
}
