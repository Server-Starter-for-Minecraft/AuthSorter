//! Pending-login registry, skin store and the loopback control channel.
//!
//! Line protocol (one request per connection, ASCII, '\n' terminated, every message HMAC-SHA256
//! authenticated with the shared secret):
//!   server agent -> shim : "Q1 <nonce> <name> <serverHash> <hmac>"     hmac = HMAC("Q1|nonce|name|serverHash")
//!   shim -> server agent : "OK <xuid> <value|-> <signature|-> <hmac>"  hmac = HMAC("R2|nonce|OK|name|xuid|value|signature")
//!                          "NO <hmac>"                                 hmac = HMAC("R1|nonce|NO")
//!   Geyser agent -> shim : "H2 <nonce> <hooked|failed> <code> <detail> <hmac>"
//!                                                                      hmac = HMAC("H2|nonce|state|code|detail")
//!                          hook status of the skin tap, sent on change and every 30 s. detail is
//!                          base64(UTF-8) or "-". Codes: TAP_OK, TAP_NOT_FOUND, TAP_ERROR.
//!                          "S1 <nonce> <xuid> <ok|fail> <value|-> <signature|-> <hmac>"
//!                                                                      hmac = HMAC("S1|nonce|xuid|ok|value|signature")
//!   shim -> Geyser agent : "OK\n"
//! A pending login is removed when answered (single use) and expires after a TTL.
//! value/signature are the Mojang-signed "textures" property from Geyser's skin upload result.
use crate::crypto::{hmac_hex, hmac_verify};
use anyhow::Result;
use std::collections::HashMap;
use base64::Engine;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::Notify;

pub const ENTRY_TTL: Duration = Duration::from_secs(30);
const SKIN_TTL: Duration = Duration::from_secs(600);
const MAX_LINE: u64 = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skin {
    pub value: String,
    pub signature: String,
}

#[derive(Debug, Clone)]
pub struct Pending {
    pub xuid: u64,
    pub skin: Option<Skin>,
    pub created: Instant,
}

#[derive(Default)]
pub struct Registry {
    map: Mutex<HashMap<(String, String), Pending>>,
}

impl Registry {
    pub fn insert(&self, name: &str, hash: &str, xuid: u64, skin: Option<Skin>) {
        let mut m = self.map.lock().unwrap();
        m.retain(|_, p| p.created.elapsed() < ENTRY_TTL);
        m.insert((name.to_string(), hash.to_string()), Pending { xuid, skin, created: Instant::now() });
    }
    /// Removes and returns the entry if present and not expired.
    pub fn take(&self, name: &str, hash: &str) -> Option<Pending> {
        let mut m = self.map.lock().unwrap();
        let p = m.remove(&(name.to_string(), hash.to_string()))?;
        (p.created.elapsed() < ENTRY_TTL).then_some(p)
    }
    pub fn remove(&self, name: &str, hash: &str) {
        self.map.lock().unwrap().remove(&(name.to_string(), hash.to_string()));
    }
}

struct SkinEvent {
    at: Instant,
    skin: Option<Skin>, // None = the upload failed
}

/// Hook status of the Geyser-side skin tap, as last reported to this shim.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TapStatus {
    /// No report yet (no tap configured, Geyser not started, or shim just restarted).
    #[default]
    Unknown,
    /// The tap found and instrumented Geyser's skin-upload websocket.
    Hooked { detail: String },
    /// The tap is loaded but could not hook Geyser (code: TAP_NOT_FOUND / TAP_ERROR / ...).
    Failed { code: String, detail: String },
}

impl TapStatus {
    fn json(&self) -> serde_json::Value {
        let now = chrono::Local::now().to_rfc3339();
        match self {
            TapStatus::Unknown => serde_json::json!({"state": "unknown", "code": "TAP_UNKNOWN", "detail": "", "updated": now}),
            TapStatus::Hooked { detail } => serde_json::json!({"state": "hooked", "code": "TAP_OK", "detail": detail, "updated": now}),
            TapStatus::Failed { code, detail } => serde_json::json!({"state": "failed", "code": code, "detail": detail, "updated": now}),
        }
    }
}

/// Skin upload results reported by the Geyser-side agent, keyed by XUID, plus the tap's hook status.
#[derive(Default)]
pub struct SkinStore {
    map: Mutex<HashMap<u64, SkinEvent>>,
    notify: Notify,
    tap: Mutex<TapStatus>,
    status_file: Mutex<Option<PathBuf>>,
}

impl SkinStore {
    /// Where to write the status JSON (read by ServerStarter2). Writes the current status at once.
    pub fn set_status_file(&self, path: PathBuf) {
        *self.status_file.lock().unwrap() = Some(path);
        self.write_status(&self.tap.lock().unwrap().clone());
    }

    fn write_status(&self, st: &TapStatus) {
        if let Some(p) = self.status_file.lock().unwrap().as_ref() {
            let doc = serde_json::json!({ "skin_tap": st.json() });
            if let Err(e) = std::fs::write(p, serde_json::to_string_pretty(&doc).unwrap_or_default()) {
                crate::log!("[control] could not write status file {}: {e}", p.display());
            }
        }
    }

    /// Records a hook status report; logs and writes the status file when it changes.
    pub fn set_tap(&self, st: TapStatus) {
        let changed = {
            let mut cur = self.tap.lock().unwrap();
            let changed = *cur != st;
            *cur = st.clone();
            changed
        };
        if !changed {
            return;
        }
        match &st {
            TapStatus::Hooked { detail } => crate::log!("[control] SKIN_TAP_OK Geyser skin tap hooked ({detail}); skins will be waited for (split login)"),
            TapStatus::Failed { code, detail } => crate::log!(
                "[control] SKIN_TAP_FAILED code={code} detail={detail} -- Geyser skin tap could not hook Geyser; \
                 logins continue WITHOUT waiting for skins (check the Geyser version)"
            ),
            TapStatus::Unknown => {}
        }
        self.write_status(&st);
    }

    pub fn tap_status(&self) -> TapStatus {
        self.tap.lock().unwrap().clone()
    }

    /// True only when the tap reported that its hook into Geyser succeeded.
    pub fn tap_present(&self) -> bool {
        matches!(*self.tap.lock().unwrap(), TapStatus::Hooked { .. })
    }

    pub fn put(&self, xuid: u64, skin: Option<Skin>) {
        {
            let mut m = self.map.lock().unwrap();
            m.retain(|_, e| e.at.elapsed() < SKIN_TTL);
            m.insert(xuid, SkinEvent { at: Instant::now(), skin });
        }
        self.notify.notify_waiters();
    }
    /// Waits until a result for `xuid` newer than `since` arrives, at most until `max` has passed.
    /// Returns the skin, or None on timeout / failed upload.
    pub async fn wait(&self, xuid: u64, since: Instant, max: Duration) -> Option<Skin> {
        let deadline = tokio::time::Instant::now() + max;
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(e) = self.map.lock().unwrap().get(&xuid) {
                if e.at >= since {
                    return e.skin.clone();
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return None;
            }
        }
    }
}

fn dash(s: &str) -> Option<String> {
    (s != "-").then(|| s.to_string())
}

/// Handles one control line. Returns the reply, or None for unauthenticated / malformed input.
pub fn answer(reg: &Registry, skins: &SkinStore, secret: &[u8], line: &str) -> Option<String> {
    let p: Vec<&str> = line.trim_end().split(' ').collect();
    match (p.first().copied(), p.len()) {
        (Some("Q1"), 5) => {
            let (nonce, name, hash, mac) = (p[1], p[2], p[3], p[4]);
            if nonce.len() < 16 || !hmac_verify(secret, &format!("Q1|{nonce}|{name}|{hash}"), mac) {
                return None;
            }
            Some(match reg.take(name, hash) {
                Some(e) => {
                    let (v, s) = match &e.skin {
                        Some(k) => (k.value.as_str(), k.signature.as_str()),
                        None => ("-", "-"),
                    };
                    let mac = hmac_hex(secret, &format!("R2|{nonce}|OK|{name}|{}|{v}|{s}", e.xuid));
                    format!("OK {} {v} {s} {mac}\n", e.xuid)
                }
                None => format!("NO {}\n", hmac_hex(secret, &format!("R1|{nonce}|NO"))),
            })
        }
        (Some("H2"), 6) => {
            let (nonce, state, code, detail, mac) = (p[1], p[2], p[3], p[4], p[5]);
            if nonce.len() < 16 || !hmac_verify(secret, &format!("H2|{nonce}|{state}|{code}|{detail}"), mac) {
                return None;
            }
            let detail = if detail == "-" {
                String::new()
            } else {
                let b = base64::engine::general_purpose::STANDARD.decode(detail).ok()?;
                String::from_utf8_lossy(&b).into_owned()
            };
            let code = code.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect::<String>();
            match state {
                "hooked" => skins.set_tap(TapStatus::Hooked { detail }),
                "failed" => skins.set_tap(TapStatus::Failed { code, detail }),
                _ => return None,
            }
            Some("OK\n".into())
        }
        (Some("S1"), 7) => {
            let (nonce, xuid, ok, v, s, mac) = (p[1], p[2], p[3], p[4], p[5], p[6]);
            if nonce.len() < 16 || !hmac_verify(secret, &format!("S1|{nonce}|{xuid}|{ok}|{v}|{s}"), mac) {
                return None;
            }
            let xuid: u64 = xuid.parse().ok()?;
            let skin = match (ok, dash(v), dash(s)) {
                ("ok", Some(value), Some(signature)) => Some(Skin { value, signature }),
                _ => None,
            };
            crate::log!("[control] skin upload result for xuid {xuid}: {}", if skin.is_some() { "signed textures" } else { "failed" });
            skins.put(xuid, skin);
            Some("OK\n".into())
        }
        _ => None,
    }
}

pub async fn serve(listener: TcpListener, reg: Arc<Registry>, skins: Arc<SkinStore>, secret: Arc<Vec<u8>>) -> Result<()> {
    loop {
        let (sock, peer) = listener.accept().await?;
        if !peer.ip().is_loopback() {
            continue;
        }
        let reg = reg.clone();
        let skins = skins.clone();
        let secret = secret.clone();
        tokio::spawn(async move {
            let (r, mut w) = sock.into_split();
            let mut r = BufReader::new(r.take(MAX_LINE));
            let mut line = String::new();
            let fut = r.read_line(&mut line);
            if tokio::time::timeout(Duration::from_secs(5), fut).await.is_err() {
                return;
            }
            match answer(&reg, &skins, &secret, &line) {
                Some(resp) => {
                    let _ = w.write_all(resp.as_bytes()).await;
                }
                None => crate::log!("[control] rejected unauthenticated/malformed message from {peer}"),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SECRET: &[u8] = b"0123456789abcdef0123456789abcdef";
    const NONCE: &str = "00112233445566778899aabbccddeeff";

    fn s1(xuid: &str, ok: &str, v: &str, s: &str) -> String {
        let mac = hmac_hex(SECRET, &format!("S1|{NONCE}|{xuid}|{ok}|{v}|{s}"));
        format!("S1 {NONCE} {xuid} {ok} {v} {s} {mac}\n")
    }

    fn h2(state: &str, code: &str, detail: &str) -> String {
        let mac = hmac_hex(SECRET, &format!("H2|{NONCE}|{state}|{code}|{detail}"));
        format!("H2 {NONCE} {state} {code} {detail} {mac}\n")
    }

    #[test]
    fn tap_status_drives_waiting() {
        let reg = Registry::default();
        let skins = SkinStore::default();
        assert!(!skins.tap_present());
        let dir = std::env::temp_dir().join(format!("authsorter-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shim-status.json");
        skins.set_status_file(file.clone());
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"unknown\""));
        let d = base64::engine::general_purpose::STANDARD.encode("not found: FloodgateSkinUploader websocket");
        assert_eq!(answer(&reg, &skins, SECRET, &h2("failed", "TAP_NOT_FOUND", &d)).as_deref(), Some("OK\n"));
        assert!(!skins.tap_present());
        let st = std::fs::read_to_string(&file).unwrap();
        assert!(st.contains("TAP_NOT_FOUND") && st.contains("\"failed\"") && st.contains("FloodgateSkinUploader"), "{st}");
        assert_eq!(answer(&reg, &skins, SECRET, &h2("hooked", "TAP_OK", "-")).as_deref(), Some("OK\n"));
        assert!(skins.tap_present());
        assert!(std::fs::read_to_string(&file).unwrap().contains("TAP_OK"));
        // A skin result alone does not mark the hook as working.
        let s2 = SkinStore::default();
        s2.put(1, None);
        assert!(!s2.tap_present());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn skin_flows_to_query_answer() {
        let reg = Registry::default();
        let skins = SkinStore::default();
        let since = Instant::now();
        assert_eq!(answer(&reg, &skins, SECRET, &s1("42", "ok", "VAL", "SIG")).as_deref(), Some("OK\n"));
        let got = skins.wait(42, since, Duration::from_millis(10)).await;
        assert_eq!(got, Some(Skin { value: "VAL".into(), signature: "SIG".into() }));
        reg.insert(".A", "h", 42, got);
        let mac = hmac_hex(SECRET, &format!("Q1|{NONCE}|.A|h"));
        let resp = answer(&reg, &skins, SECRET, &format!("Q1 {NONCE} .A h {mac}\n")).unwrap();
        let expect = hmac_hex(SECRET, &format!("R2|{NONCE}|OK|.A|42|VAL|SIG"));
        assert_eq!(resp, format!("OK 42 VAL SIG {expect}\n"));
    }

    #[tokio::test]
    async fn wait_times_out_and_ignores_old_results() {
        let skins = SkinStore::default();
        skins.put(7, Some(Skin { value: "old".into(), signature: "x".into() }));
        let since = Instant::now() + Duration::from_millis(1);
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(skins.wait(7, since, Duration::from_millis(30)).await, None);
    }

    #[tokio::test]
    async fn failed_upload_ends_wait_early() {
        let skins = Arc::new(SkinStore::default());
        let since = Instant::now();
        let s2 = skins.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            s2.put(9, None);
        });
        let t = Instant::now();
        assert_eq!(skins.wait(9, since, Duration::from_secs(5)).await, None);
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn rejects_bad_mac() {
        let reg = Registry::default();
        let skins = SkinStore::default();
        assert!(answer(&reg, &skins, SECRET, &format!("S1 {NONCE} 1 ok V S deadbeef\n")).is_none());
        assert!(answer(&reg, &skins, SECRET, &format!("H2 {NONCE} hooked TAP_OK - deadbeef\n")).is_none());
        assert!(!skins.tap_present());
    }
}
