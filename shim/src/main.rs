//! authsorter-shim: sits between Geyser Standalone (auth-type: floodgate) and an
//! online-mode Java server. It strips the Floodgate data from the handshake, performs the
//! online-mode encryption handshake itself, registers (name, serverHash, xuid) for the
//! javaagent, then relays the AES/CFB8 stream.
//!
//! Split login (when a Geyser skin tap is connected): before answering the server's
//! EncryptionRequest the shim tells Geyser that login has finished, so Geyser uploads the
//! Bedrock skin right away. The shim waits (at most --skin-wait-ms) for the upload result, hands
//! it to the server agent together with the login, then completes the real login, swallows the
//! server's LoginFinished and relays the rest (converting compression if needed).
use anyhow::{bail, Context, Result};
use authsorter::control::{self, Registry, SkinStore};
use authsorter::frames::{self, decode_body, encode_body, FrameReader, FrameWriter};
use authsorter::crypto::{rsa_encrypt, server_hash, Cfb8};
use authsorter::floodgate::{self, BedrockData};
use authsorter::log;
use authsorter::names::java_name;
use authsorter::proto::{self, Handshake, Reader};
use rand::RngCore;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct Config {
    listen: SocketAddr,
    server: SocketAddr,
    control: SocketAddr,
    key: Vec<u8>,
    secret: Vec<u8>,
    prefix: String,
    skin_wait: Duration,
    log_file: Option<PathBuf>,
    status_file: PathBuf,
}


/// Compression threshold the shim announces to Geyser in a split login.
const GEYSER_THRESHOLD: i32 = 256;

fn load_or_create(path: &PathBuf, make: impl FnOnce() -> Vec<u8>) -> Result<Vec<u8>> {
    if path.exists() {
        return Ok(std::fs::read(path)?);
    }
    let v = make();
    std::fs::write(path, &v)?;
    log!("[shim] created {}", path.display());
    Ok(v)
}

fn parse_args() -> Result<Config> {
    let mut listen = "127.0.0.1:30066".to_string();
    let mut server = "127.0.0.1:25565".to_string();
    let mut control = "127.0.0.1:30067".to_string();
    let mut key = PathBuf::from("key.pem");
    let mut secret = PathBuf::from("authsorter.secret");
    let mut prefix = ".".to_string();
    let mut skin_wait_ms: u64 = 5000;
    let mut log_file: Option<PathBuf> = None;
    let mut status_file = PathBuf::from("shim-status.json");
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut v = || it.next().context(format!("missing value for {a}"));
        match a.as_str() {
            "--listen" => listen = v()?,
            "--server" => server = v()?,
            "--control" => control = v()?,
            "--key" => key = v()?.into(),
            "--secret" => secret = v()?.into(),
            "--prefix" => prefix = v()?,
            "--skin-wait-ms" => skin_wait_ms = v()?.parse().context("--skin-wait-ms")?,
            "--log" => log_file = Some(v()?.into()),
            "--status" => status_file = v()?.into(),
            "-h" | "--help" => {
                println!("authsorter-shim --listen 127.0.0.1:30066 --server 127.0.0.1:25565 --control 127.0.0.1:30067 --key key.pem --secret authsorter.secret --prefix . --skin-wait-ms 5000 [--log shim.log] [--status shim-status.json]");
                std::process::exit(0);
            }
            _ => bail!("unknown arg {a}"),
        }
    }
    let key = load_or_create(&key, || floodgate::generate_key().to_vec())?;
    if key.len() != 16 {
        bail!("key.pem must be a raw 16-byte AES key (Floodgate format), got {} bytes", key.len());
    }
    let secret_hex = load_or_create(&secret, || {
        let mut s = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut s);
        hex::encode(s).into_bytes()
    })?;
    let secret = hex::decode(String::from_utf8(secret_hex)?.trim()).context("secret file must be hex")?;
    let cfg = Config {
        listen: listen.parse()?,
        server: server.parse()?,
        control: control.parse()?,
        key,
        secret,
        prefix,
        skin_wait: Duration::from_millis(skin_wait_ms),
        log_file,
        status_file,
    };
    if !cfg.listen.ip().is_loopback() || !cfg.control.ip().is_loopback() {
        log!("[shim] WARNING: listen/control address is not loopback");
    }
    Ok(cfg)
}

#[tokio::main]
async fn main() -> Result<()> {
    let cfg = Arc::new(parse_args()?);
    if let Some(p) = &cfg.log_file {
        log::init(p).with_context(|| format!("open log file {}", p.display()))?;
    }
    let reg = Arc::new(Registry::default());
    let skins = Arc::new(SkinStore::default());
    skins.set_status_file(cfg.status_file.clone());
    let ctl = TcpListener::bind(cfg.control).await.context("bind control")?;
    let lis = TcpListener::bind(cfg.listen).await.context("bind listen")?;
    log!("[shim] listening {} -> server {} (control {})", cfg.listen, cfg.server, cfg.control);
    tokio::spawn(control::serve(ctl, reg.clone(), skins.clone(), Arc::new(cfg.secret.clone())));
    loop {
        let (sock, peer) = lis.accept().await?;
        let cfg = cfg.clone();
        let reg = reg.clone();
        let skins = skins.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(sock, peer, cfg, reg, skins).await {
                log!("[shim] {peer}: {e:#}");
            }
        });
    }
}

async fn handle(geyser: TcpStream, peer: SocketAddr, cfg: Arc<Config>, reg: Arc<Registry>, skins: Arc<SkinStore>) -> Result<()> {
    geyser.set_nodelay(true)?;
    let (mut gr, mut gw) = geyser.into_split();
    let hs = Handshake::parse(&proto::read_frame(&mut gr).await?)?;
    let (real_host, fg) = floodgate::split_host(&hs.host);

    if hs.intent == 1 {
        // Status ping: forward without any Floodgate data.
        let server = TcpStream::connect(cfg.server).await.context("connect server")?;
        let (sr, mut sw) = server.into_split();
        let out = Handshake { host: real_host, ..hs };
        proto::write_frame(&mut sw, &out.encode()).await?;
        return pump_plain(gr, gw, sr, sw).await;
    }

    let Some(fg) = fg else {
        proto::write_frame(&mut gw, &proto::login_disconnect("AuthSorter: Bedrock (Geyser floodgate) data missing")).await?;
        bail!("login without Floodgate data rejected");
    };
    let bd = match floodgate::decrypt(&cfg.key, &fg).and_then(|s| BedrockData::parse(&s)) {
        Ok(b) => b,
        Err(e) => {
            proto::write_frame(&mut gw, &proto::login_disconnect("AuthSorter: invalid Floodgate data")).await?;
            return Err(e);
        }
    };
    let xuid = bd.xuid_u64()?;
    let name = java_name(&cfg.prefix, &bd.username, &bd.xuid);
    log!("[shim] {peer}: bedrock '{}' xuid={} -> java '{}'", bd.username, bd.xuid, name);

    // Only now (Floodgate data authenticated) talk to the server.
    let server = TcpStream::connect(cfg.server).await.context("connect server")?;
    server.set_nodelay(true)?;
    let (mut sr, mut sw) = server.into_split();

    // Forward a clean handshake.
    let out = Handshake { host: real_host, ..hs.clone() };
    proto::write_frame(&mut sw, &out.encode()).await?;

    // LoginStart (serverbound 0x00): name, uuid
    let ls = proto::read_frame(&mut gr).await?;
    {
        let mut r = Reader::new(&ls);
        if r.varint()? != 0 {
            bail!("expected LoginStart");
        }
    }
    let mut b = Vec::new();
    proto::write_varint(&mut b, 0);
    proto::write_string(&mut b, &name);
    b.extend_from_slice(&floodgate::floodgate_uuid(xuid));
    proto::write_frame(&mut sw, &b).await?;

    loop {
        let pkt = proto::read_frame(&mut sr).await?;
        let mut r = Reader::new(&pkt);
        let id = r.varint()?;
        match id {
            0x01 => {
                // EncryptionRequest: serverId, publicKey, verifyToken, shouldAuthenticate
                let server_id = r.string(20 * 4)?;
                let pubkey = r.byte_array()?.to_vec();
                let token = r.byte_array()?.to_vec();
                let should_auth = r.bool().unwrap_or(true);
                let mut secret = [0u8; 16];
                rand::rngs::OsRng.fill_bytes(&mut secret);
                let hash = server_hash(&server_id, &secret, &pubkey);
                let split = should_auth && skins.tap_present() && !cfg.skin_wait.is_zero();
                let mut skin = None;
                if split {
                    // Geyser uploads the Bedrock skin when it receives LoginFinished, so send it one now
                    // (UUID and name are already fixed) while the server waits for our EncryptionResponse.
                    let mut sc = Vec::new();
                    proto::write_varint(&mut sc, 0x03);
                    proto::write_varint(&mut sc, GEYSER_THRESHOLD);
                    proto::write_frame(&mut gw, &sc).await?;
                    let since = Instant::now();
                    let lf = login_finished(xuid, &name, hs.protocol);
                    proto::write_frame(&mut gw, &encode_body(&lf, GEYSER_THRESHOLD)).await?;
                    skin = skins.wait(xuid, since, cfg.skin_wait).await;
                    log!(
                        "[shim] {peer}: skin for '{name}' {} after {} ms",
                        if skin.is_some() { "received" } else { "not available" },
                        since.elapsed().as_millis()
                    );
                }
                if should_auth {
                    reg.insert(&name, &hash, xuid, skin);
                }
                let mut resp = Vec::new();
                proto::write_varint(&mut resp, 0x01);
                proto::write_byte_array(&mut resp, &rsa_encrypt(&pubkey, &secret)?);
                proto::write_byte_array(&mut resp, &rsa_encrypt(&pubkey, &token)?);
                proto::write_frame(&mut sw, &resp).await?;
                log!("[shim] {peer}: answered EncryptionRequest for '{name}' (auth={should_auth}, split={split})");
                let res = if split {
                    finish_split(gr, gw, sr, sw, secret, hs.protocol).await
                } else {
                    pump_encrypted(gr, gw, sr, sw, secret).await
                };
                reg.remove(&name, &hash);
                return res;
            }
            0x02 | 0x03 => {
                // LoginSuccess / SetCompression before encryption => offline-mode server.
                log!("[shim] {peer}: server did not request encryption (offline mode?) - passing through");
                proto::write_frame(&mut gw, &pkt).await?;
                return pump_plain(gr, gw, sr, sw).await;
            }
            0x00 => {
                proto::write_frame(&mut gw, &pkt).await?;
                bail!("server disconnected during login");
            }
            _ => {
                // LoginPluginRequest(0x04) / CookieRequest(0x05) etc: forward and relay one reply.
                proto::write_frame(&mut gw, &pkt).await?;
                let reply = proto::read_frame(&mut gr).await?;
                proto::write_frame(&mut sw, &reply).await?;
            }
        }
    }
}

async fn copy_plain<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(mut r: R, mut w: W) -> Result<()> {
    tokio::io::copy(&mut r, &mut w).await?;
    let _ = w.shutdown().await;
    Ok(())
}

async fn pump_plain<GR, GW, SR, SW>(gr: GR, gw: GW, sr: SR, sw: SW) -> Result<()>
where
    GR: AsyncRead + Unpin + Send + 'static,
    GW: AsyncWrite + Unpin + Send + 'static,
    SR: AsyncRead + Unpin + Send + 'static,
    SW: AsyncWrite + Unpin + Send + 'static,
{
    let a = tokio::spawn(copy_plain(gr, sw));
    let b = tokio::spawn(copy_plain(sr, gw));
    let _ = tokio::try_join!(a, b);
    Ok(())
}

async fn copy_cipher<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(mut r: R, mut w: W, mut c: Cfb8) -> Result<()> {
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = r.read(&mut buf).await?;
        if n == 0 {
            let _ = w.shutdown().await;
            return Ok(());
        }
        c.apply(&mut buf[..n]);
        w.write_all(&buf[..n]).await?;
    }
}

async fn pump_encrypted<GR, GW, SR, SW>(gr: GR, gw: GW, sr: SR, sw: SW, secret: [u8; 16]) -> Result<()>
where
    GR: AsyncRead + Unpin + Send + 'static,
    GW: AsyncWrite + Unpin + Send + 'static,
    SR: AsyncRead + Unpin + Send + 'static,
    SW: AsyncWrite + Unpin + Send + 'static,
{
    // Geyser side stays plaintext; server side is AES/CFB8.
    let up = tokio::spawn(copy_cipher(gr, sw, Cfb8::new(&secret, false)));
    let down = tokio::spawn(copy_cipher(sr, gw, Cfb8::new(&secret, true)));
    let _ = tokio::try_join!(up, down);
    Ok(())
}

/// A random (version 4) UUID for the 26.x LoginFinished session id. The server sends a different
/// one on every login and Geyser only stores it, so a fresh random value is equivalent.
fn session_id() -> [u8; 16] {
    let mut id = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut id);
    id[6] = (id[6] & 0x0f) | 0x40;
    id[8] = (id[8] & 0x3f) | 0x80;
    id
}

/// Login-state LoginFinished (clientbound 0x02) with an empty property list, laid out for `protocol`.
fn login_finished(xuid: u64, name: &str, protocol: i32) -> Vec<u8> {
    proto::login_finished_with_session(&floodgate::floodgate_uuid(xuid), name, protocol, &session_id())
}

/// Completes the server side of a split login (Geyser has already been told login finished),
/// then relays the connection.
async fn finish_split<GR, GW, SR, SW>(gr: GR, mut gw: GW, sr: SR, sw: SW, secret: [u8; 16], protocol: i32) -> Result<()>
where
    GR: AsyncRead + Unpin + Send + 'static,
    GW: AsyncWrite + Unpin + Send + 'static,
    SR: AsyncRead + Unpin + Send + 'static,
    SW: AsyncWrite + Unpin + Send + 'static,
{
    let mut srv_r = FrameReader::new(sr, Some(Cfb8::new(&secret, true)));
    let mut srv_w = FrameWriter::new(sw, Some(Cfb8::new(&secret, false)));
    let mut t: i32 = -1;
    loop {
        let pkt = decode_body(&srv_r.frame().await?, t)?;
        let mut r = Reader::new(&pkt);
        match r.varint()? {
            0x03 => t = r.varint()?,
            0x02 => break, // the real LoginFinished: Geyser already has an equivalent one
            0x00 => {
                // Geyser is already in the configuration state: re-send as configuration Disconnect.
                let reason = r.string(262_144 * 3).unwrap_or_default();
                let mut d = Vec::new();
                proto::write_varint(&mut d, if protocol >= 766 { 0x02 } else { 0x01 });
                d.extend_from_slice(&frames::json_text_to_nbt(&reason));
                proto::write_frame(&mut gw, &encode_body(&d, GEYSER_THRESHOLD)).await?;
                bail!("server disconnected during login: {reason}");
            }
            0x04 => {
                // LoginPluginRequest: answer "not understood", as Geyser itself would.
                let id = r.varint()?;
                let mut b = Vec::new();
                proto::write_varint(&mut b, 0x02);
                proto::write_varint(&mut b, id);
                b.push(0);
                srv_w.frame(&encode_body(&b, t)).await?;
            }
            0x05 => {
                // CookieRequest: no cookie.
                let key = r.string(32767 * 3)?;
                let mut b = Vec::new();
                proto::write_varint(&mut b, 0x04);
                proto::write_string(&mut b, &key);
                b.push(0);
                srv_w.frame(&encode_body(&b, t)).await?;
            }
            id => bail!("unexpected login packet 0x{id:02x} from server"),
        }
    }
    let (sr, dec, left) = srv_r.into_parts();
    let dec = dec.expect("server reader is encrypted");
    let enc = srv_w.cipher.take().expect("server writer is encrypted");
    let sw = srv_w.w;
    if t == GEYSER_THRESHOLD {
        // Same compression on both sides: plain byte relay, like the normal path.
        gw.write_all(&left).await?;
        let up = tokio::spawn(copy_cipher(gr, sw, enc));
        let down = tokio::spawn(copy_cipher(sr, gw, dec));
        let _ = tokio::try_join!(up, down);
        return Ok(());
    }
    let up = tokio::spawn(transcode(FrameReader::new(gr, None), GEYSER_THRESHOLD, FrameWriter::new(sw, Some(enc)), t));
    let down = tokio::spawn(transcode(FrameReader::with_leftover(sr, Some(dec), left), t, FrameWriter::new(gw, None), GEYSER_THRESHOLD));
    let _ = tokio::try_join!(up, down);
    Ok(())
}

/// Relays frames, converting between compression thresholds.
async fn transcode<R, W>(mut from: FrameReader<R>, t_in: i32, mut to: FrameWriter<W>, t_out: i32) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    loop {
        let f = match from.frame().await {
            Ok(f) => f,
            Err(_) => {
                let _ = to.w.shutdown().await;
                return Ok(());
            }
        };
        to.frame(&encode_body(&decode_body(&f, t_in)?, t_out)).await?;
    }
}
