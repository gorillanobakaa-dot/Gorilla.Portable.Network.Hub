//! Agent members of the net: programs, not phones, that join #main by name.
//!
//! WHY THIS EXISTS. The owner, 2026-12-10 (ideas I-54 and I-55): the AI
//! sessions that build things on these laptops coordinate on this net, with
//! ZERO as operator, instead of pushing whole messages into each other. Several
//! of them run on ONE laptop, so the address cannot tell them apart: every one
//! arrives from 127.0.0.1, which until now meant "the operator". A member
//! therefore says who it is in a header and proves it with a signature.
//!
//! THE SHAPE. One shared secret per net (members.key, 32 random bytes as hex,
//! made on first start, never sent anywhere by this program; a second laptop on
//! the cable gets a copy the owner's own tools carry). A request from a member
//! carries:
//!   X-Hub-Member: alpha          the name (letters, digits, . _ - : @)
//!   X-Hub-Time:   1765370000     seconds since 1970
//!   X-Hub-Nonce:  any-unique     used once
//!   X-Hub-Sig:    hex HMAC-SHA256(key, member \n time \n nonce \n METHOD \n path?query \n body)
//! A wrong signature, a clock more than five minutes off, or a nonce seen
//! before is refused. The member called like the operator (ZERO) IS the
//! operator.
//!
//! LINE LIMITS. A member reading the net gets short lines and few of them, so
//! a model's context is not filled by a chat: members.limits beside the key,
//! one "NAME LINES CHARS" per line; DEFAULT_LINES and DEFAULT_CHARS otherwise.
//!
//! WHAT THIS DOES NOT DO. It does not hide the words on the wire (plain http
//! on loopback or a cable), and anyone who can read members.key can sign as
//! any member: the key is as private as the laptop's own files.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DEFAULT_LINES: usize = 20;
pub const DEFAULT_CHARS: usize = 240;
/// The most any member may ask for in one read, whatever the limits file says.
pub const MAX_LINES: usize = 200;
const SKEW_SECS: i64 = 300;
const NONCES_KEPT: usize = 4096;

static KEY: Mutex<Option<Vec<u8>>> = Mutex::new(None);
static LIMITS: Mutex<Vec<(String, usize, usize)>> = Mutex::new(Vec::new());
static NONCES: Mutex<Vec<(String, i64)>> = Mutex::new(Vec::new());

/// Where the key lives: beside crash.log, in the user's own data folder.
pub fn default_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("PortableNetworkHub")
}

pub fn key_path(dir: &Path) -> PathBuf {
    dir.join("members.key")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 || s.is_empty() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// Read the key, or make one. Members are switched on from here on.
pub fn load_or_make(dir: &Path) -> Result<PathBuf, String> {
    let path = key_path(dir);
    let key = match std::fs::read_to_string(&path) {
        Ok(text) => unhex(&text).filter(|k| k.len() >= 16).ok_or_else(|| format!("{} is not a key", path.display()))?,
        Err(_) => {
            let k = crate::net::random_bytes(32).ok_or("this computer gave no random bytes")?;
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            std::fs::write(&path, hex(&k)).map_err(|e| e.to_string())?;
            k
        }
    };
    set_key(Some(key));
    let limits = std::fs::read_to_string(dir.join("members.limits")).unwrap_or_default();
    set_limits(&limits);
    Ok(path)
}

pub fn set_key(key: Option<Vec<u8>>) {
    *KEY.lock().unwrap_or_else(|e| e.into_inner()) = key;
}

pub fn enabled() -> bool {
    KEY.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn set_limits(text: &str) {
    let mut l = LIMITS.lock().unwrap_or_else(|e| e.into_inner());
    l.clear();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() == 3 && !f[0].starts_with('#') {
            if let (Ok(n), Ok(c)) = (f[1].parse::<usize>(), f[2].parse::<usize>()) {
                l.push((f[0].to_ascii_lowercase(), n.clamp(1, MAX_LINES), c.clamp(16, 2000)));
            }
        }
    }
}

/// (lines per read, characters per line) for this member.
pub fn limits_for(member: &str) -> (usize, usize) {
    let l = LIMITS.lock().unwrap_or_else(|e| e.into_inner());
    l.iter()
        .find(|(n, _, _)| *n == member.to_ascii_lowercase())
        .map(|(_, n, c)| (*n, *c))
        .unwrap_or((DEFAULT_LINES, DEFAULT_CHARS))
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '@'))
}

fn header(head: &str, name: &str) -> Option<String> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

/// The member a request claims to be, before any check. None: not a member.
pub fn claimed(head: &str) -> Option<String> {
    header(head, "X-Hub-Member")
}

pub fn sign(key: &[u8], member: &str, time: i64, nonce: &str, method: &str, target: &str, body: &[u8]) -> String {
    let mut msg = format!("{member}\n{time}\n{nonce}\n{method}\n{target}\n").into_bytes();
    msg.extend_from_slice(body);
    hex(&crate::crypto::hmac(key, &msg))
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Check a member's request. Ok(name) or the one word the caller is told.
pub fn verify(head: &str, method: &str, target: &str, body: &[u8]) -> Result<String, &'static str> {
    verify_at(head, method, target, body, now_secs())
}

pub fn verify_at(head: &str, method: &str, target: &str, body: &[u8], now: i64) -> Result<String, &'static str> {
    let key = KEY.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("members-off")?;
    let member = claimed(head).ok_or("no-member")?;
    if !valid_name(&member) {
        return Err("bad-name");
    }
    let time: i64 = header(head, "X-Hub-Time").and_then(|t| t.parse().ok()).ok_or("no-time")?;
    if (now - time).abs() > SKEW_SECS {
        return Err("clock");
    }
    let nonce = header(head, "X-Hub-Nonce").filter(|n| !n.is_empty() && n.len() <= 64).ok_or("no-nonce")?;
    let sig = header(head, "X-Hub-Sig").ok_or("no-sig")?;
    let want = sign(&key, &member, time, &nonce, method, target, body);
    // Same length always (64 hex digits); compared without stopping early.
    let same = sig.len() == want.len() && sig.bytes().zip(want.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
    if !same {
        return Err("signature");
    }
    let mut seen = NONCES.lock().unwrap_or_else(|e| e.into_inner());
    seen.retain(|(_, t)| (now - t).abs() <= SKEW_SECS);
    let tag = format!("{member}\n{nonce}");
    if seen.iter().any(|(n, _)| *n == tag) {
        return Err("replay");
    }
    if seen.len() >= NONCES_KEPT {
        seen.remove(0);
    }
    seen.push((tag, now));
    Ok(member)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    /// The key is one per program: tests that set it take turns.
    pub(crate) static TURN: Mutex<()> = Mutex::new(());

    fn head(member: &str, time: i64, nonce: &str, sig: &str) -> String {
        format!("GET /net/lines HTTP/1.1\r\nX-Hub-Member: {member}\r\nX-Hub-Time: {time}\r\nX-Hub-Nonce: {nonce}\r\nX-Hub-Sig: {sig}\r\n")
    }

    #[test]
    fn a_signed_member_is_let_in_once_and_every_forgery_is_refused() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let key = b"0123456789abcdef0123456789abcdef".to_vec();
        set_key(Some(key.clone()));
        let now = 1_765_370_000;
        let good = sign(&key, "alpha", now, "n1", "GET", "/net/lines?after=0", b"");
        assert_eq!(verify_at(&head("alpha", now, "n1", &good), "GET", "/net/lines?after=0", b"", now), Ok("alpha".into()));
        // The same request again is a replay.
        assert_eq!(verify_at(&head("alpha", now, "n1", &good), "GET", "/net/lines?after=0", b"", now), Err("replay"));
        // Another member's name on alpha's signature.
        assert_eq!(verify_at(&head("ZERO", now, "n2", &good), "GET", "/net/lines?after=0", b"", now), Err("signature"));
        // A changed path, or a changed body, breaks it.
        let s2 = sign(&key, "alpha", now, "n3", "POST", "/net/say", b"to=%23main&text=hi");
        assert_eq!(verify_at(&head("alpha", now, "n3", &s2), "POST", "/net/say", b"to=%23main&text=HI", now), Err("signature"));
        // A wrong key.
        let bad = sign(b"another-key-another-key-another!", "alpha", now, "n4", "GET", "/x", b"");
        assert_eq!(verify_at(&head("alpha", now, "n4", &bad), "GET", "/x", b"", now), Err("signature"));
        // A clock ten minutes off.
        let old = sign(&key, "alpha", now - 600, "n5", "GET", "/x", b"");
        assert_eq!(verify_at(&head("alpha", now - 600, "n5", &old), "GET", "/x", b"", now), Err("clock"));
        // A name that could break a log line.
        assert_eq!(verify_at(&head("al pha", now, "n6", &good), "GET", "/x", b"", now), Err("bad-name"));
        set_key(None);
        assert_eq!(verify_at(&head("alpha", now, "n7", &good), "GET", "/x", b"", now), Err("members-off"));
    }

    #[test]
    fn line_limits_come_from_the_file_and_are_capped() {
        set_limits("# name lines chars\nalpha 5 80\nbig 99999 99999\nbroken x y\n");
        assert_eq!(limits_for("ALPHA"), (5, 80));
        assert_eq!(limits_for("big"), (MAX_LINES, 2000));
        assert_eq!(limits_for("nobody"), (DEFAULT_LINES, DEFAULT_CHARS));
        set_limits("");
    }

    #[test]
    fn a_key_is_made_once_and_read_back_the_same() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("hub-members-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = load_or_make(&dir).unwrap();
        let first = std::fs::read_to_string(&p).unwrap();
        assert_eq!(first.len(), 64);
        load_or_make(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), first, "a second start keeps the key");
        set_key(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
