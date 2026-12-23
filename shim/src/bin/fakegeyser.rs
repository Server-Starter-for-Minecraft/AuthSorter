//! Test client that behaves like Geyser Standalone in floodgate mode on the Java side:
//! it appends encrypted BedrockData to the handshake and logs in *without* any Mojang
//! account. Also usable as an "attacker" Java client (--direct / --no-floodgate / --wrong-key).
//!
//! Prints the GameProfile from LoginSuccess, optionally continues into the play state
//! (--play) and sends a chat message to observe enforce-secure-profile behaviour.
//!
//! --tap-skin FILE plays the part of the Geyser skin tap: it says hello to the shim's control
//! port before logging in and, once the (split-login) LoginFinished arrives, reports the
//! "value signature" pair in FILE as the skin upload result after --tap-delay-ms
//! (--tap-fail reports a failed upload instead).
use anyhow::{bail, Context, Result};
use authsorter::crypto::{hmac_hex, rsa_encrypt, Cfb8};
use authsorter::floodgate::{self, BedrockData};
use authsorter::proto::{write_byte_array, write_string, write_varint, Handshake, Reader};
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use rand::RngCore;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

struct Conn {
    s: TcpStream,
    enc: Option<(Cfb8, Cfb8)>,
    threshold: Option<i32>,
}

fn read_varint_io(r: &mut impl Read) -> Result<i32> {
    let mut out: u32 = 0;
    for i in 0..5 {
        let mut b = [0u8; 1];
        r.read_exact(&mut b)?;
        out |= ((b[0] & 0x7F) as u32) << (7 * i);
        if b[0] & 0x80 == 0 {
            return Ok(out as i32);
        }
    }
    bail!("varint")
}

struct DecReader<'a>(&'a mut Conn);
impl Read for DecReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.0.s.read(buf)?;
        if let Some((_, d)) = self.0.enc.as_mut() {
            d.apply(&mut buf[..n]);
        }
        Ok(n)
    }
}

impl Conn {
    fn send(&mut self, body: &[u8]) -> Result<()> {
        let mut payload = Vec::new();
        match self.threshold {
            Some(t) if body.len() as i32 >= t => {
                write_varint(&mut payload, body.len() as i32);
                let mut z = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                z.write_all(body)?;
                payload.extend(z.finish()?);
            }
            Some(_) => {
                write_varint(&mut payload, 0);
                payload.extend_from_slice(body);
            }
            None => payload.extend_from_slice(body),
        }
        let mut frame = Vec::new();
        write_varint(&mut frame, payload.len() as i32);
        frame.extend(payload);
        if let Some((e, _)) = self.enc.as_mut() {
            e.apply(&mut frame);
        }
        self.s.write_all(&frame)?;
        Ok(())
    }
    fn recv(&mut self) -> Result<Vec<u8>> {
        let mut rd = DecReader(self);
        let len = read_varint_io(&mut rd)? as usize;
        let mut buf = vec![0u8; len];
        rd.read_exact(&mut buf)?;
        if self.threshold.is_some() {
            let mut r = Reader::new(&buf);
            let dlen = r.varint()?;
            let rest = r.remaining().to_vec();
            if dlen == 0 {
                return Ok(rest);
            }
            let mut out = Vec::with_capacity(dlen as usize);
            ZlibDecoder::new(&rest[..]).read_to_end(&mut out)?;
            return Ok(out);
        }
        Ok(buf)
    }
}

struct Args {
    target: String,
    key: String,
    gamertag: String,
    xuid: String,
    protocol: i32,
    direct: bool,
    no_floodgate: bool,
    wrong_key: bool,
    name_override: Option<String>,
    play: bool,
    chat: Option<String>,
    stay: u64,
    ids: Ids,
    tap_skin: Option<String>,
    tap_delay_ms: u64,
    tap_fail: bool,
    control: String,
    secret: String,
    dump: Option<String>,
}

/// Packet ids that differ per version (configuration/play). Defaults are for 26.3 and
/// can be overridden: --ids cfg_finish=3,cfg_known=14,cfg_keepalive=4,cfg_ping=5,... (decimal)
#[derive(Clone, Copy)]
struct Ids {
    c_cfg_disconnect: i32,
    c_cfg_finish: i32,
    c_cfg_keepalive: i32,
    c_cfg_ping: i32,
    c_cfg_known_packs: i32,
    s_cfg_finish: i32,
    s_cfg_keepalive: i32,
    s_cfg_pong: i32,
    s_cfg_known_packs: i32,
    c_play_disconnect: i32,
    c_play_keepalive: i32,
    c_play_ping: i32,
    c_play_system_chat: i32,
    c_play_player_chat: i32,
    c_play_login: i32,
    s_play_keepalive: i32,
    s_play_pong: i32,
    s_play_chat: i32,
    s_play_loaded: i32,
}

fn parse_ids(s: &str, ids: &mut Ids) -> Result<()> {
    for kv in s.split(',') {
        let (k, v) = kv.split_once('=').context("ids k=v")?;
        let v: i32 = v.parse()?;
        match k {
            "c_cfg_disconnect" => ids.c_cfg_disconnect = v,
            "c_cfg_finish" => ids.c_cfg_finish = v,
            "c_cfg_keepalive" => ids.c_cfg_keepalive = v,
            "c_cfg_ping" => ids.c_cfg_ping = v,
            "c_cfg_known_packs" => ids.c_cfg_known_packs = v,
            "s_cfg_finish" => ids.s_cfg_finish = v,
            "s_cfg_keepalive" => ids.s_cfg_keepalive = v,
            "s_cfg_pong" => ids.s_cfg_pong = v,
            "s_cfg_known_packs" => ids.s_cfg_known_packs = v,
            "c_play_disconnect" => ids.c_play_disconnect = v,
            "c_play_keepalive" => ids.c_play_keepalive = v,
            "c_play_ping" => ids.c_play_ping = v,
            "c_play_system_chat" => ids.c_play_system_chat = v,
            "c_play_player_chat" => ids.c_play_player_chat = v,
            "c_play_login" => ids.c_play_login = v,
            "s_play_keepalive" => ids.s_play_keepalive = v,
            "s_play_pong" => ids.s_play_pong = v,
            "s_play_chat" => ids.s_play_chat = v,
            "s_play_loaded" => ids.s_play_loaded = v,
            _ => bail!("unknown id {k}"),
        }
    }
    Ok(())
}

fn args() -> Result<Args> {
    let mut a = Args {
        target: "127.0.0.1:30066".into(),
        key: "key.pem".into(),
        gamertag: "Test Gamer".into(),
        xuid: "2535400000000010".into(),
        protocol: 0,
        direct: false,
        no_floodgate: false,
        wrong_key: false,
        name_override: None,
        play: false,
        chat: None,
        stay: 0,
        tap_skin: None,
        tap_delay_ms: 600,
        tap_fail: false,
        control: "127.0.0.1:30067".into(),
        secret: "authsorter.secret".into(),
        dump: None,
        ids: Ids { // 26.3 (protocol 777), from the data generator packets.json
            c_cfg_disconnect: 2,
            c_cfg_finish: 3,
            c_cfg_keepalive: 4,
            c_cfg_ping: 5,
            c_cfg_known_packs: 15,
            s_cfg_finish: 3,
            s_cfg_keepalive: 4,
            s_cfg_pong: 5,
            s_cfg_known_packs: 7,
            c_play_disconnect: 32,
            c_play_keepalive: 45,
            c_play_ping: 62,
            c_play_system_chat: 124,
            c_play_player_chat: 66,
            c_play_login: 50,
            s_play_keepalive: 28,
            s_play_pong: 45,
            s_play_chat: 9,
            s_play_loaded: 44,
        },
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().context("value");
        match k.as_str() {
            "--target" => a.target = v()?,
            "--key" => a.key = v()?,
            "--gamertag" => a.gamertag = v()?,
            "--xuid" => a.xuid = v()?,
            "--protocol" => a.protocol = v()?.parse()?,
            "--direct" => a.direct = true,
            "--no-floodgate" => a.no_floodgate = true,
            "--wrong-key" => a.wrong_key = true,
            "--name" => a.name_override = Some(v()?),
            "--play" => a.play = true,
            "--chat" => a.chat = Some(v()?),
            "--stay" => a.stay = v()?.parse()?,
            "--ids" => parse_ids(&v()?, &mut a.ids)?,
            "--tap-skin" => a.tap_skin = Some(v()?),
            "--tap-delay-ms" => a.tap_delay_ms = v()?.parse()?,
            "--tap-fail" => a.tap_fail = true,
            "--control" => a.control = v()?,
            "--secret" => a.secret = v()?,
            "--dump-login" => a.dump = Some(v()?),
            _ => bail!("unknown arg {k}"),
        }
    }
    if a.protocol == 0 {
        bail!("--protocol required");
    }
    Ok(a)
}

fn main() {
    match run() {
        Ok(()) => {}
        Err(e) => {
            println!("RESULT: ERROR {e:#}");
            std::process::exit(2);
        }
    }
}

fn hex_uuid(b: &[u8]) -> String {
    let h = hex::encode(b);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// Sends one control line (as the Geyser skin tap would) and returns the reply.
fn control_line(a: &Args, build: impl FnOnce(&[u8], &str) -> String) -> Result<String> {
    let secret = hex::decode(std::fs::read_to_string(&a.secret).context("read secret")?.trim())?;
    let mut n = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut n);
    let line = build(&secret, &hex::encode(n));
    let mut s = TcpStream::connect(&a.control).context("connect control")?;
    s.write_all(line.as_bytes())?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out.trim().to_string())
}

fn tap_hello(a: &Args) -> Result<()> {
    let r = control_line(a, |k, nonce| {
        format!("H2 {nonce} hooked TAP_OK - {}\n", hmac_hex(k, &format!("H2|{nonce}|hooked|TAP_OK|-")))
    })?;
    println!("tap: hello -> {r}");
    Ok(())
}

fn tap_report(a: &Args, xuid: String) {
    let a2 = Args { ids: a.ids, ..args().expect("args") };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(a2.tap_delay_ms));
        let (ok, v, s) = if a2.tap_fail {
            ("fail".to_string(), "-".to_string(), "-".to_string())
        } else {
            let f = std::fs::read_to_string(a2.tap_skin.as_ref().unwrap()).expect("read tap skin file");
            let mut it = f.split_whitespace();
            ("ok".into(), it.next().expect("value").to_string(), it.next().expect("signature").to_string())
        };
        let r = control_line(&a2, |k, nonce| {
            let mac = hmac_hex(k, &format!("S1|{nonce}|{xuid}|{ok}|{v}|{s}"));
            format!("S1 {nonce} {xuid} {ok} {v} {s} {mac}\n")
        });
        println!("tap: reported skin ({ok}) after {} ms -> {r:?}", a2.tap_delay_ms);
    });
}

fn run() -> Result<()> {
    let a = args()?;
    if a.tap_skin.is_some() || a.tap_fail {
        tap_hello(&a)?;
    }
    let login_started = Instant::now();
    let s = TcpStream::connect(&a.target).context("connect")?;
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    s.set_nodelay(true)?;
    let mut c = Conn { s, enc: None, threshold: None };

    let mut host = "127.0.0.1".to_string();
    if !a.no_floodgate {
        let key = if a.wrong_key { floodgate::generate_key().to_vec() } else { std::fs::read(&a.key).context("read key")? };
        let bd = BedrockData {
            version: "1.26.30".into(),
            username: a.gamertag.clone(),
            xuid: a.xuid.clone(),
            device_os: 7,
            language_code: "ja_JP".into(),
            ui_profile: 0,
            input_mode: 1,
            ip: "127.0.0.1".into(),
            linked_player: None,
            from_proxy: false,
            subscribe_id: -1,
            verify_code: "null".into(),
        };
        host = format!("{host}\0{}", floodgate::encrypt(&key, &bd.encode())?);
    }
    let port: u16 = a.target.rsplit(':').next().unwrap().parse()?;
    c.send(&Handshake { protocol: a.protocol, host, port, intent: 2 }.encode())?;

    let login_name = a.name_override.clone().unwrap_or_else(|| a.gamertag.replace(' ', "_"));
    let mut b = Vec::new();
    write_varint(&mut b, 0);
    write_string(&mut b, &login_name);
    b.extend_from_slice(&[0u8; 16]);
    c.send(&b)?;

    if let Some(d) = &a.dump {
        std::fs::write(d, "")?;
    }
    loop {
        let p = c.recv()?;
        if let Some(d) = &a.dump {
            // One line per clientbound login packet (id + data, after decompression), for scripts/mcpl-test.sh.
            let mut f = std::fs::OpenOptions::new().append(true).open(d)?;
            writeln!(f, "{}", hex::encode(&p))?;
        }
        let mut r = Reader::new(&p);
        match r.varint()? {
            0x00 => {
                let reason = r.string(262144)?;
                println!("RESULT: DISCONNECTED(login) {reason}");
                return Ok(());
            }
            0x01 => {
                let server_id = r.string(80)?;
                let pubkey = r.byte_array()?.to_vec();
                let token = r.byte_array()?.to_vec();
                let should_auth = r.bool().unwrap_or(true);
                println!("got EncryptionRequest (shouldAuthenticate={should_auth}) serverId='{server_id}'");
                if !a.direct {
                    bail!("EncryptionRequest reached the client through the shim (unexpected)");
                }
                // Attacker path: do the key exchange but obviously cannot call Mojang's join endpoint.
                let mut secret = [0u8; 16];
                rand::rngs::OsRng.fill_bytes(&mut secret);
                let mut resp = Vec::new();
                write_varint(&mut resp, 0x01);
                write_byte_array(&mut resp, &rsa_encrypt(&pubkey, &secret)?);
                write_byte_array(&mut resp, &rsa_encrypt(&pubkey, &token)?);
                c.send(&resp)?;
                c.enc = Some((Cfb8::new(&secret, false), Cfb8::new(&secret, true)));
            }
            0x03 => {
                let t = r.varint()?;
                c.threshold = Some(t);
            }
            0x02 => {
                let uuid = r.bytes(16)?.to_vec();
                let name = r.string(64)?;
                let n = r.varint()?;
                println!("LoginSuccess uuid={} name={}", hex_uuid(&uuid), name);
                for _ in 0..n {
                    let pn = r.string(256)?;
                    let pv = r.string(65536)?;
                    let sig = if r.bool()? { Some(r.string(4096)?) } else { None };
                    println!("  property {pn} value.len={} signed={}", pv.len(), sig.is_some());
                }
                if a.protocol >= authsorter::proto::PROTOCOL_LOGIN_SESSION_ID {
                    let sid = r.bytes(16)?;
                    println!("  sessionId {}", hex_uuid(sid));
                }
                if !r.remaining().is_empty() {
                    bail!("LoginFinished has {} unexpected trailing bytes", r.remaining().len());
                }
                println!("RESULT: LOGIN_OK {} {} ({} ms)", hex_uuid(&uuid), name, login_started.elapsed().as_millis());
                if a.tap_skin.is_some() || a.tap_fail {
                    tap_report(&a, a.xuid.clone());
                }
                // LoginAcknowledged
                let mut ack = Vec::new();
                write_varint(&mut ack, 0x03);
                c.send(&ack)?;
                if a.play {
                    return play(&mut c, &a);
                }
                return Ok(());
            }
            0x04 => {
                // Login plugin request: answer "not understood"
                let mid = r.varint()?;
                let mut resp = Vec::new();
                write_varint(&mut resp, 0x02);
                write_varint(&mut resp, mid);
                resp.push(0);
                c.send(&resp)?;
            }
            id => println!("login packet 0x{id:02x} ignored"),
        }
    }
}

fn play(c: &mut Conn, a: &Args) -> Result<()> {
    let ids = a.ids;
    // ---- configuration ----
    loop {
        let p = c.recv()?;
        let mut r = Reader::new(&p);
        let id = r.varint()?;
        if id == ids.c_cfg_disconnect {
            println!("RESULT: DISCONNECTED(config) {}", hex::encode(r.remaining()));
            return Ok(());
        } else if id == ids.c_cfg_known_packs {
            let mut b = Vec::new();
            write_varint(&mut b, ids.s_cfg_known_packs);
            b.extend_from_slice(r.remaining()); // echo the same list back
            c.send(&b)?;
        } else if id == ids.c_cfg_keepalive {
            let mut b = Vec::new();
            write_varint(&mut b, ids.s_cfg_keepalive);
            b.extend_from_slice(r.remaining());
            c.send(&b)?;
        } else if id == ids.c_cfg_ping {
            let mut b = Vec::new();
            write_varint(&mut b, ids.s_cfg_pong);
            b.extend_from_slice(r.remaining());
            c.send(&b)?;
        } else if id == ids.c_cfg_finish {
            let mut b = Vec::new();
            write_varint(&mut b, ids.s_cfg_finish);
            c.send(&b)?;
            break;
        }
    }
    println!("configuration finished");
    // ---- play ----
    let start = Instant::now();
    let mut chatted = false;
    let mut joined = false;
    loop {
        let p = match c.recv() {
            Ok(p) => p,
            Err(e) => {
                println!("RESULT: CONNECTION_CLOSED {e}");
                return Ok(());
            }
        };
        let mut r = Reader::new(&p);
        let id = r.varint()?;
        if id == ids.c_play_login && !joined {
            joined = true;
            println!("RESULT: JOINED_PLAY");
            if ids.s_play_loaded >= 0 {
                let mut b = Vec::new();
                write_varint(&mut b, ids.s_play_loaded);
                c.send(&b)?;
            }
        } else if id == ids.c_play_disconnect {
            println!("RESULT: DISCONNECTED(play) {}", String::from_utf8_lossy(r.remaining()));
            return Ok(());
        } else if id == ids.c_play_keepalive {
            let mut b = Vec::new();
            write_varint(&mut b, ids.s_play_keepalive);
            b.extend_from_slice(r.remaining());
            c.send(&b)?;
        } else if id == ids.c_play_ping {
            let mut b = Vec::new();
            write_varint(&mut b, ids.s_play_pong);
            b.extend_from_slice(r.remaining());
            c.send(&b)?;
        } else if id == ids.c_play_system_chat {
            println!("SYSTEM_CHAT {}", String::from_utf8_lossy(r.remaining()).chars().filter(|c| !c.is_control()).collect::<String>());
        } else if id == ids.c_play_player_chat {
            println!("PLAYER_CHAT (len {})", p.len());
        }
        if joined && !chatted && start.elapsed() > Duration::from_secs(3) {
            if let Some(msg) = &a.chat {
                // ServerboundChat: message, timestamp(long), salt(long), signature(opt), lastSeen(offset varint, acknowledged fixed bitset 20 bits=3 bytes), checksum(byte)
                let mut b = Vec::new();
                write_varint(&mut b, ids.s_play_chat);
                write_string(&mut b, msg);
                b.extend_from_slice(&(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64).to_be_bytes());
                b.extend_from_slice(&0i64.to_be_bytes());
                b.push(0); // no signature
                write_varint(&mut b, 0); // offset
                b.extend_from_slice(&[0, 0, 0]); // acknowledged bitset (20 bits)
                b.push(0); // checksum
                c.send(&b)?;
                println!("sent chat '{msg}'");
            }
            chatted = true;
        }
        if a.stay > 0 && start.elapsed() > Duration::from_secs(a.stay) {
            println!("RESULT: STAYED {}s", a.stay);
            return Ok(());
        }
    }
}
