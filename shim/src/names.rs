//! Bedrock gamertag -> Java profile name mapping (see docs/design.md, "名前の変換").
//!
//! Follows Floodgate's defaults (prefix ".", space -> "_", at most 16 chars) and adds one rule
//! for gamertags that are not plain ASCII:
//! 1. Space becomes `_`. `[A-Za-z0-9_]` is kept. Every other character (Japanese, `#`, ...) is dropped.
//! 2. If nothing was dropped, the name is `prefix + body`, truncated to 16 chars
//!    (Xbox already keeps such gamertags unique).
//! 3. If something was dropped, the name lost information, so a collision suffix is added:
//!    `prefix + body' + "_" + hex4`, where hex4 is the first 4 lowercase hex chars of
//!    SHA-256(xuid as decimal string) and body' is body truncated so the whole name fits in
//!    16 chars. If body is empty, it becomes `BE`.
//!    Examples: `マイクラ太郎` -> `.BE_xxxx`, `Gamer#1234` -> `.Gamer1234_xxxx`.

use sha2::{Digest, Sha256};

pub const MAX_NAME: usize = 16;

pub fn java_name(prefix: &str, gamertag: &str, xuid: &str) -> String {
    let mut body = String::new();
    let mut lossy = false;
    for c in gamertag.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            body.push(c);
        } else if c == ' ' {
            body.push('_');
        } else {
            lossy = true;
        }
    }
    if body.is_empty() {
        lossy = true;
    }
    let plen = prefix.chars().count();
    if !lossy {
        let max_body = MAX_NAME.saturating_sub(plen);
        return format!("{prefix}{}", truncate(&body, max_body));
    }
    if body.is_empty() {
        body.push_str("BE");
    }
    let suffix = format!("_{}", xuid_hex4(xuid));
    let max_body = MAX_NAME.saturating_sub(plen + suffix.len());
    format!("{prefix}{}{suffix}", truncate(&body, max_body))
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn xuid_hex4(xuid: &str) -> String {
    let h = Sha256::digest(xuid.as_bytes());
    hex::encode(&h[..2])
}

#[cfg(test)]
mod tests {
    use super::*;
    const X: &str = "2535400000001234";

    #[test]
    fn lossless_names_unchanged() {
        assert_eq!(java_name(".", "Steve", X), ".Steve");
        assert_eq!(java_name(".", "Some Gamer", X), ".Some_Gamer");
        assert_eq!(java_name(".", "ABCDEFGHIJKLMNOPQRS", X), ".ABCDEFGHIJKLMNO");
    }

    #[test]
    fn lossy_names_get_suffix() {
        let h = xuid_hex4(X);
        assert_eq!(h.len(), 4);
        assert_eq!(java_name(".", "マイクラ太郎", X), format!(".BE_{h}"));
        assert_eq!(java_name(".", "Gamer#1234", X), format!(".Gamer1234_{h}"));
        assert_eq!(java_name(".", "太郎Taro", X), format!(".Taro_{h}"));
        // Long lossy name: body is cut so the suffix survives.
        let n = java_name(".", "VeryLongGamerName#9999", X);
        assert_eq!(n, format!(".VeryLongGa_{h}"));
        assert_eq!(n.chars().count(), MAX_NAME);
    }

    #[test]
    fn suffix_differs_by_xuid() {
        assert_ne!(java_name(".", "太郎", "1"), java_name(".", "太郎", "2"));
    }

    #[test]
    fn always_valid_for_vanilla() {
        for g in ["マイクラ太郎", "Gamer#1234", "a b", "", "ABCDEFGHIJKLMNOPQRS", "x#"] {
            let n = java_name(".", g, X);
            assert!(n.chars().count() <= MAX_NAME, "{n}");
            assert!(n.chars().all(|c| ('\u{21}'..='\u{7e}').contains(&c)), "{n}");
        }
    }
}
