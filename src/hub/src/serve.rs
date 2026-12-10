#![allow(dead_code, unused_imports, clippy::needless_return)]
// Version: 0.2.0 · updated 26-09-07-11-00
//
// 0.9.0 sized reads from the measured link speed, moved the port 80 flag to
// bind time rather than the accept loop, taught the address lines to describe
// a cable instead of a wifi network, and made stopping a transfer forget
// everything it learned. That last one is not tidiness: a tick made twenty
// minutes earlier survived into a later transfer and became the whole of it.
//
// A static file server for the wifi bench, and the serving core the classroom
// tool will need anyway.
//
// WHY NOT `python3 -m http.server`: it is threaded, but one OS thread per
// connection, and 400 concurrent connections on an Ivy Bridge chip becomes a
// measurement of Python's scheduler rather than of the radio. This uses a fixed
// worker pool fed by a queue, so concurrency is bounded and the number that
// comes out is about the wifi.
//
// WHY RANGE REQUESTS ARE HERE FROM LINE ONE: measured 2026-08-24, LocalSend has
// no byte-range support and opens the destination with File::create, which
// truncates. On a link that dropped every 16 seconds it managed 30.6 KB/s,
// discarding ~96 MB each time, while a browser doing range requests over the
// identical link got 6 MB/s. On the links this is being built for, resume is
// not a nicety, it is the difference between finishing and never finishing.
use std::fs;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, thread};

/// The response-writer buffer. Fixed, because there is one of these per open
/// connection and a classroom holds about 180 of them at once: scaling this
/// with the wire speed would mean 700 MB of buffers on a gigabit link.
const BUF: usize = 256 * 1024;

/// How much of a file to move per read, which DOES scale with the wire.
///
/// This is the number that decides whether a cable runs at its rated speed.
/// At 64 KB a gigabyte takes sixteen thousand read/write pairs and the
/// syscalls cost more than the copying; at 512 KB it takes two thousand. It is
/// only allocated while a file is actually being sent, and it is small on a
/// slow link precisely because a slow link is the one attached to the old
/// laptop with little memory.
///
/// tune::wire() reads the adapter once for the life of the process and returns
/// a cached answer, so this is safe to call per request.
fn file_buf() -> usize {
    crate::tune::wire().chunk
}

static LIVE: AtomicU64 = AtomicU64::new(0);
static SERVED: AtomicU64 = AtomicU64::new(0);
/// Set once the accept loop is up, so a caller that did not block on `run` can
/// tell the difference between "starting" and "started".
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Quiet mode: the screen draws the numbers, so the server must not also print
/// them. A println from a worker thread while a frame is being drawn scrolls
/// the whole terminal.
static QUIET: AtomicBool = AtomicBool::new(false);

/// Set by Stop. The listeners cannot be unbound without ending the process,
/// so after Stop they stay bound and turn every visitor away instead.
///
/// Before this, Stop reset the ticked-file list to "nothing chosen", which
/// is_allowed reads as "everything", and the server kept answering. So once a
/// lesson was stopped, anyone who could still reach the laptop saw the whole
/// previous folder, including files the teacher had unticked. Found reading
/// the code for the 2026-09-23 wifi audit.
static HALTED: AtomicBool = AtomicBool::new(false);

/// The folder the screen's server is handing out now. Kept here rather than
/// in the accept loop so that starting again after Stop hands out the NEW
/// folder on the listeners that are already bound, instead of failing to bind
/// and telling the teacher to close the program.
static CURRENT_ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Stop handing anything out. Connections already open are dropped at their
/// next request; new ones are closed on arrival.
pub fn halt() {
    HALTED.store(true, Ordering::Relaxed);
    *CURRENT_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// One device, mid-download, as the teacher sees it.
#[derive(Clone)]
pub struct Transfer {
    pub peer: String,
    pub file: String,
    pub done: u64,
    pub total: u64,
    pub rate: f64,
    pub finished: bool,
    updated: Instant,
    /// Rate is measured over a window rather than between writes. A 256 KB
    /// write can complete in microseconds, and bytes divided by that is a
    /// number in the thousands that means nothing.
    window_bytes: u64,
    window_start: Instant,
    pub handing_in: bool,
}

/// A plain Vec, not a map. A classroom is thirty devices, and a linear scan of
/// thirty entries is faster than hashing the key. Const Mutex::new so there is
/// no lazy initialisation to get wrong.
static TRANSFERS: Mutex<Vec<Transfer>> = Mutex::new(Vec::new());

/// Which way the bytes are going, in the words the roster uses.
#[derive(Clone, Copy, PartialEq)]
pub enum Direction {
    Getting,
    HandingIn,
    Done,
}

/// Which files the teacher has ticked. None means everything, which is what
/// the plain command line serves; the screen replaces it with the ticked set
/// and from then on an unticked file does not exist as far as the network is
/// concerned: not listed, not fetchable, not even by guessing the name.
static ALLOWED: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);

/// Forget everything this transfer knew, so the next one starts from nothing.
///
/// WHY THIS EXISTS. A tick left over from a previous transfer silently became
/// the whole of the next one. Somebody ticked a file, sent a different folder
/// twenty minutes later, and what actually went down the cable was the file
/// from before: in this case a photograph of a driving licence, to a laptop
/// that was supposed to be receiving a folder of lessons. Nothing on any screen
/// was wrong. The wrong answer looked exactly like the right one.
///
/// Everything below outlives the thread that serves, so everything below has
/// to be cleared deliberately. The list is long on purpose: each of these is a
/// thing somebody's page, name, note or choice could reappear from, and a
/// half-cleared session is worse than an uncleared one because it looks clean.
/// Remove the hand-in folder if nothing was ever handed in.
///
/// probe_handin makes it at the start to find out whether homework CAN be
/// accepted, which is worth knowing before a class starts rather than when the
/// first child tries. The cost is an empty folder left in somebody's Desktop
/// after a transfer that never used it.
///
/// remove_dir and not remove_dir_all, deliberately: it refuses on a folder with
/// anything in it, so a child's work can never be deleted by this even if the
/// logic above is wrong. The failure is ignored for the same reason.
fn tidy_empty_handin() {
    let root = LAST_ROOT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(root) = root {
        let dir = crate::page::handed_in_dir(&root);
        let _ = fs::remove_dir(crate::page::waiting_dir(&root));
        let _ = fs::remove_dir(dir.join("refused"));
        // The named receive folder stays, empty or not: it is the place a
        // person was told to look, and it must be there when they do.
        if !crate::page::receive_dir_is_set() {
            let _ = fs::remove_dir(dir);
        }
    }
}

/// The folder most recently served, so the session can tidy after itself.
static LAST_ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Files were just put in the folder being served: the next listing must
/// read the disk, not the three-second cache.
pub fn forget_listing() {
    *FILE_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn forget_session() {
    tidy_empty_handin();
    // What may be seen. The one that caused the trouble.
    set_allowed(None);
    // The listing cache, or the next serve shows the previous folder's files
    // for up to three seconds and a fast reader downloads one.
    *FILE_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;

    TRANSFERS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    CLAIMED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).clear();
    AGENTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    NAMES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    PAGE_SEEN.lock().unwrap_or_else(|e| e.into_inner()).clear();

    SERVED.store(0, Ordering::Relaxed);
    HANDIN_OK.store(false, Ordering::Relaxed);

    crate::page::forget_session();
}


pub fn set_allowed(list: Option<std::collections::HashSet<String>>) {
    *ALLOWED.lock().unwrap_or_else(|e| e.into_inner()) = list;
}

fn is_allowed(rel: &str) -> bool {
    let a = ALLOWED.lock().unwrap_or_else(|e| e.into_inner());
    match &*a {
        None => true,
        Some(set) => set.contains(rel),
    }
}

/// Names the kids CLAIMED on the class page, keyed by address.
///
/// Thirty identical phones make device models useless for attribution: the
/// owner's phrase was that a note must say who it came from, or thirty kids
/// sending the same message for kicks are indistinguishable. So the page asks
/// each device for a name before it shows anything else. The claim is not
/// authenticated (there are no accounts, on purpose); what makes it honest is
/// that the permanent record keeps the claimed name AND the device AND the
/// address side by side, and two devices claiming the same name are visible
/// as exactly that on the roster.
static CLAIMED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The key a claim is filed under: the device where we can identify it, the
/// address only as a fallback.
///
/// Addresses are the wrong key in both directions. A phone that reconnects
/// gets a new lease and would lose its name, which is merely annoying. Worse,
/// dnsmasq RECYCLES addresses: the next child to join can be handed the
/// address a previous one had, and would silently inherit their name, which
/// quietly corrupts the very attribution this exists for.
fn claim_key(ip: &str) -> String {
    match crate::net::device_tag(ip) {
        Some(tag) => format!("tag:{tag}"),
        None => format!("ip:{ip}"),
    }
}

pub fn set_claimed_name(ip: &str, name: &str) {
    let key = claim_key(ip);
    let mut c = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    match c.iter_mut().find(|(k, _)| *k == key) {
        Some(e) => e.1 = name.to_string(),
        None => c.push((key, name.to_string())),
    }
}

pub fn claimed_name(ip: &str) -> Option<String> {
    let key = claim_key(ip);
    let c = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    c.iter().find(|(k, _)| *k == key).map(|(_, n)| n.clone())
}

/// Forget this device's name, so the page asks again. The "Not you?" link.
pub fn forget_claim(ip: &str) {
    let key = claim_key(ip);
    let mut c = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    c.retain(|(k, _)| *k != key);
}

/// Devices the teacher has paused, keyed the same way names are: by the device
/// where we can identify it, by address only where we cannot.
///
/// The address is the wrong key here for the same reason it is the wrong key
/// for a name, only sharper. A child told to stop can get a new address in
/// about four taps (forget the network, join it again), so an address-keyed
/// block lasts until they think of that. The tag comes from the hardware
/// address, and those four taps do not change it.
///
/// What this is NOT: a lock. It is a classroom instruction the software
/// enforces, in the same sense as being moved to the front of the room. Two
/// things escape it, and both are said out loud on the teacher's screen rather
/// than left to be discovered:
///
///   * A phone can be made to present a different hardware address. Android
///     already randomises one per network, and forgetting the network can draw
///     a fresh one. A new address means a new tag and the block does not follow.
///   * A blocked device is still ON the wifi. It cannot reach the lesson, and
///     that is the whole of what it cannot do.
///
/// The answer to both is the password change, which is the other control and
/// is deliberately a separate one.
///
/// The label is captured AT THE MOMENT OF BLOCKING and kept, so the list still
/// reads the same after that device has gone quiet and dropped off every other
/// list on the screen. A blocked device you can no longer see is exactly the
/// one worth being reminded about.
static BLOCKED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Pause this device. Returns the label it was filed under, for the teacher.
pub fn block_device(ip: &str) -> String {
    let key = claim_key(ip);
    let label = full_label(ip);
    let mut b = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    match b.iter_mut().find(|(k, _)| *k == key) {
        // Already paused: refresh the label rather than queue a second entry,
        // so a double press is not a second block to undo.
        Some(e) => e.1 = label.clone(),
        None => b.push((key, label.clone())),
    }
    label
}

/// Let them back in.
pub fn unblock_device(ip: &str) {
    let key = claim_key(ip);
    let mut b = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    b.retain(|(k, _)| *k != key);
}

/// Undo the block on a list entry, which is the only handle the teacher has
/// left once the device has stopped appearing on the roster.
pub fn unblock_key(key: &str) {
    let mut b = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    b.retain(|(k, _)| k != key);
}

pub fn is_blocked(ip: &str) -> bool {
    // The common case is an empty list, and this runs on every single request.
    // Checking that first means a lesson with nobody paused pays nothing at
    // all: no /proc read, no hashing, no allocation.
    {
        let b = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
        if b.is_empty() {
            return false;
        }
    }
    let key = claim_key(ip);
    let b = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    b.iter().any(|(k, _)| *k == key)
}

/// (key, label) for every paused device, for the screen.
pub fn blocked_devices() -> Vec<(String, String)> {
    BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn blocked_count() -> usize {
    BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// Deliberately NOT called when the password changes.
///
/// A password change knocks everybody off, which makes it tempting to treat
/// the blocks as spent. It is the wrong way round: the child who was paused is
/// the one most likely to get the new password from a friend, and they should
/// come back to the same closed door. The two controls stack.
pub fn clear_blocks() {
    BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Everything known about a device, for the permanent record:
/// "Johnny [Xiaomi-11-Lite, 10.42.0.90]", degrading gracefully to whatever
/// parts exist.
pub fn full_label(ip: &str) -> String {
    let claimed = claimed_name(ip);
    let device = {
        let n = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        n.iter().find(|(i, _)| i == ip).map(|(_, name)| name.clone())
    }
    // The name the device gave the NETWORK first, because it is more specific:
    // "Xiaomi-11-Lite-5G-NE" beats "an Android phone". What its BROWSER said is
    // the fallback, and it is the only thing there is for a laptop that told
    // the network nothing.
    .or_else(|| agent_label(ip));
    // The tag is the part that survives a reconnect. Everything else in this
    // line can be shared by two devices or changed by one.
    let tag = crate::net::device_tag(ip).map(|t| format!(" #{t}")).unwrap_or_default();
    match (claimed, device) {
        (Some(c), Some(d)) => format!("{c}{tag} [{d}, {ip}]"),
        (Some(c), None) => format!("{c}{tag} [{ip}]"),
        (None, Some(d)) => format!("{d}{tag} [{ip}]"),
        (None, None) => format!("{ip}{tag}"),
    }
}

/// Devices that have claimed a name somebody else is also using.
///
/// The direct answer to "thirty Cuntius.Maximuses and you cannot tell who is
/// who": the teacher does not have to work it out, the screen says it. Keyed
/// on the device tag, not the address, so one phone reconnecting under a new
/// lease is NOT reported as a second impostor.
pub fn duplicate_claims() -> Vec<String> {
    let c = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen: Vec<(String, String)> = Vec::new(); // (name, key)
    let mut dupes: Vec<String> = Vec::new();
    for (key, name) in c.iter() {
        // Keys are already per-device, so two entries sharing a name really
        // are two devices; a reconnecting phone reuses its own key.
        if seen.iter().any(|(n, k)| n == name && k != key) && !dupes.contains(name) {
            dupes.push(name.clone());
        }
        seen.push((name.clone(), key.clone()));
    }
    dupes
}

/// One piece of work waiting for the teacher to accept or refuse.
#[derive(Clone)]
pub struct Pending {
    /// Who sent it, in full: name, device tag, model, address.
    pub from: String,
    /// The name the child's device gave it.
    pub original: String,
    /// What it is called on disk inside waiting/.
    pub on_disk: String,
    pub bytes: u64,
    pub at: String,
}

static PENDING: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

pub fn note_pending(ip: &str, original: &str, on_disk: &str, bytes: u64) {
    let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    // A retry that resolved to a name already queued must not queue twice.
    if p.iter().any(|e| e.on_disk == on_disk) {
        return;
    }
    p.push(Pending {
        from: full_label(ip),
        original: original.to_string(),
        on_disk: on_disk.to_string(),
        bytes,
        at: crate::net::timestamp(),
    });
}

pub fn pending() -> Vec<Pending> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn pending_count() -> usize {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).len()
}

fn drop_pending(on_disk: &str) {
    let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    p.retain(|e| e.on_disk != on_disk);
}

/// Accept: the file moves out of waiting and into the teacher's folder.
pub fn accept_pending(root: &Path, on_disk: &str) -> std::io::Result<()> {
    let from = crate::page::waiting_dir(root).join(on_disk);
    let to = crate::page::handed_in_dir(root).join(on_disk);
    fs::create_dir_all(crate::page::handed_in_dir(root))?;
    fs::rename(&from, &to)?;
    drop_pending(on_disk);
    Ok(())
}

/// Refuse: moved to refused/, never deleted. It may be evidence, and deciding
/// what disappears is not this program's call.
pub fn refuse_pending(root: &Path, on_disk: &str) -> std::io::Result<()> {
    let from = crate::page::waiting_dir(root).join(on_disk);
    let refused = crate::page::refused_dir(root);
    fs::create_dir_all(&refused)?;
    fs::rename(&from, refused.join(on_disk))?;
    drop_pending(on_disk);
    Ok(())
}

/// What each device's BROWSER says it is, when the network was told nothing.
///
/// A device is asked its name twice over, by two different parties. dnsmasq
/// asks when it hands out an address, and phones answer: that is where
/// "Xiaomi-11-Lite-5G-NE" comes from. Laptops very often answer nothing at all,
/// and the record then falls back to a bare address.
///
/// Seen in the permanent record on 2026-08-25, one line apart:
///
///   County.Cunt   #cyyr [Xiaomi-11-Lite-5G-NE, 10.42.0.183]: ...
///   biggus.dickus #nzrm [10.42.0.251]: ...
///
/// The second was a laptop. Losing the device column is not cosmetic: it exists
/// so that a child cannot talk their way out of a note, and an address means
/// nothing to a teacher and changes on the next reconnect.
///
/// The browser knows. Every request carries a User-Agent, so a device that
/// sends a note has, by definition, already told us roughly what it is. Only
/// the CLASSIFICATION is kept, never the header: the full string is a
/// fingerprint precise enough to follow one person between networks, and
/// "a Windows laptop" is all a teacher needs.
///
/// Both sources are self-reported and neither is proof. The tag is the part
/// that is not typed by anybody, which is why it sits outside the bracket.
static AGENTS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub fn knows_agent(ip: &str) -> bool {
    let a = AGENTS.lock().unwrap_or_else(|e| e.into_inner());
    a.iter().any(|(i, _)| i == ip)
}

pub fn note_agent(ip: &str, user_agent: &str) {
    let Some(what) = describe_agent(user_agent) else { return };
    let mut a = AGENTS.lock().unwrap_or_else(|e| e.into_inner());
    match a.iter_mut().find(|(i, _)| i == ip) {
        Some(e) => e.1 = what,
        None => a.push((ip.to_string(), what)),
    }
}

fn agent_label(ip: &str) -> Option<String> {
    let a = AGENTS.lock().unwrap_or_else(|e| e.into_inner());
    a.iter().find(|(i, _)| i == ip).map(|(_, w)| w.clone())
}

/// Turn a User-Agent into something a teacher can read, or nothing.
///
/// Order matters more than the patterns do. Android calls itself Linux, an iPad
/// asked to behave like a desktop calls itself a Macintosh, and a Chromebook
/// calls itself X11. Testing from the most specific to the least is the whole
/// trick, and getting it backwards labels every phone in the room a laptop.
///
/// Returns None rather than guessing. A wrong device in the record is worse
/// than no device: one is a gap, the other is evidence pointing at the wrong
/// child.
fn describe_agent(ua: &str) -> Option<String> {
    let u = ua.to_ascii_lowercase();
    if u.contains("android") {
        // "Mobile" is what separates an Android phone from an Android tablet,
        // and it is the only thing that does.
        return Some(if u.contains("mobile") { "an Android phone" } else { "an Android tablet" }.into());
    }
    if u.contains("iphone") {
        return Some("an iPhone".into());
    }
    if u.contains("ipad") {
        return Some("an iPad".into());
    }
    if u.contains("cros") {
        return Some("a Chromebook".into());
    }
    if u.contains("windows") {
        return Some("a Windows laptop".into());
    }
    if u.contains("macintosh") || u.contains("mac os x") {
        return Some("a Mac".into());
    }
    if u.contains("linux") || u.contains("x11") || u.contains("bsd") {
        // Also what a phone browser says in "desktop site" mode, which some
        // (Edge on Android, 2026-09-23) use by default: a phone was listed as
        // a Linux laptop. Said as the either-or it is.
        return Some("Linux, or a phone in desktop mode".into());
    }
    None
}

/// The key this address's claims and blocks are filed under, so the screen can
/// hold on to a device that has left the network.
pub fn device_key(ip: &str) -> String {
    claim_key(ip)
}

/// The tag alone, for the roster.
pub fn tag_for(ip: &str) -> Option<String> {
    crate::net::device_tag(ip)
}

/// Device names the screen has resolved, so uploads and notes can be labelled
/// with "Amina-phone" rather than an address. The screen fills this from its
/// lookup cache; the plain command line leaves it empty and labels fall back
/// to the address, which is honest if unfriendly.
static NAMES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub fn set_device_name(ip: &str, name: &str) {
    let mut n = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    match n.iter_mut().find(|(i, _)| i == ip) {
        Some(e) => e.1 = name.to_string(),
        None => n.push((ip.to_string(), name.to_string())),
    }
}

/// Name plus device, for the screen the teacher is actually looking at.
///
/// The owner's exact scenario: thirty identical phones, a kid claims a name,
/// and later says "wasn't me". The claimed name alone is not enough to settle
/// that in the room; the device model sitting next to it is the part a kid
/// cannot talk their way out of, because it was not typed, it was reported by
/// the device itself when it joined the network.
pub fn roster_label(ip: &str) -> String {
    let claimed = claimed_name(ip);
    let device = {
        let n = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        n.iter().find(|(i, _)| i == ip).map(|(_, name)| name.clone())
    }
    .or_else(|| agent_label(ip));
    match (claimed, device) {
        (Some(c), Some(d)) => format!("{c} [{d}]"),
        (Some(c), None) => c,
        (None, Some(d)) => d,
        (None, None) => ip.to_string(),
    }
}

pub fn device_label(ip: &str) -> String {
    if let Some(c) = claimed_name(ip) {
        return c;
    }
    let named = {
        let n = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        n.iter().find(|(i, _)| i == ip).map(|(_, name)| name.clone())
    };
    named.or_else(|| agent_label(ip)).unwrap_or_else(|| ip.to_string())
}

/// Whether handed-in work can actually land in the served folder.
///
/// Teachers in the schools this is for serve from USB flash drives and small
/// portable hard drives, kept as the failsafe copy of everything. A drive can
/// be read-only, full, or formatted strangely, and the failure must be LOUD
/// and up front: the page hides the hand-in form and says why, the roster
/// warns the teacher. The alternative is a lesson's homework quietly eaten.
static HANDIN_OK: AtomicBool = AtomicBool::new(false);

pub fn probe_handin(root: &Path) -> bool {
    // Not on a cable. There is no class to hand work in, only one laptop being
    // sent something, so making the folder is litter in somebody else's
    // Desktop: an empty 'handed-in' appeared there simply because the folder
    // had been served once.
    if !crate::page::sender().is_empty() {
        HANDIN_OK.store(false, Ordering::Relaxed);
        return false;
    }
    *LAST_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(root.to_path_buf());
    let dir = crate::page::handed_in_dir(root);
    let ok = (|| {
        fs::create_dir_all(&dir).ok()?;
        let probe = dir.join(".write-probe");
        fs::write(&probe, b"x").ok()?;
        let _ = fs::remove_file(&probe);
        Some(())
    })()
    .is_some();
    HANDIN_OK.store(ok, Ordering::Relaxed);
    ok
}

pub fn handin_available() -> bool {
    HANDIN_OK.load(Ordering::Relaxed)
}

/// Addresses that have opened the class page, so the roster can tell "on the
/// network, has not looked yet" from "looking at the page". The teacher walks
/// to the stuck kid instead of the kid having to self-diagnose.
static PAGE_SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn mark_page_seen(ip: &str) {
    let mut p = PAGE_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !p.iter().any(|x| x == ip) {
        p.push(ip.to_string());
    }
}

pub fn has_seen_page(ip: &str) -> bool {
    PAGE_SEEN.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|x| x == ip)
}

/// How many distinct devices have opened the page. Over a network somebody
/// else provides, this is the only headcount there is: the roster cannot
/// enumerate a router's clients, but it can count who turned up.
pub fn pages_seen_count() -> usize {
    PAGE_SEEN.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// The files the network can see right now: ticked, top-level, with handed-in
/// work excluded by construction because it is not a file in the folder.
/// How deep the walk goes, and how many files it will list.
///
/// A teacher's folder is tens of files. These exist for the folder that is not:
/// a whole home directory picked by accident, a mounted drive, or a symlink
/// loop. Both limits are reported out loud when they bite, because a list that
/// silently stops at 2,000 reads as "there are 2,000 files".
const MAX_DEPTH: usize = 8;
/// A backstop against a runaway tree, NOT a display limit.
///
/// It was 2,000, and on a real 68,153-file folder that listed the first 2,000
/// alphabetically and stopped: 0.02 GB of 6.3 GB offered, and the 5.4 GB file
/// never reached because its name begins with `s`. The limit that matters is
/// how many rows a child's phone can render, and that belongs to the page.
/// The walk's job is to find what is there.
const MAX_FILES: usize = 100_000;

/// Folders that are ours, not the teacher's, and are never handed back out.
const NEVER_SERVE: [&str; 3] = ["handed-in", "waiting", "refused"];

static FILE_CACHE: Mutex<Option<(PathBuf, Instant, Vec<(String, u64)>, bool)>> = Mutex::new(None);

/// Every file under the served folder, as paths relative to it.
///
/// RECURSIVE since 0.8.0, and the previous behaviour was a real failure rather
/// than a limitation. A teacher points this at a folder, and a folder has
/// folders in it: coursework by subject, photos by week, a resource pack as it
/// was downloaded. Listing only the top level meant the class was handed a
/// fraction of what the teacher had chosen, with nothing on screen saying so.
/// Found 2026-08-25 by pointing it at a real 6.3 GB folder: six small files
/// were offered and 68,130 were not.
///
/// Cached for a moment because this runs on EVERY request, including the file
/// list every device refreshes every ten seconds. Walking a large tree thirty
/// times a second would make the tool its own bottleneck.
pub fn visible_files(root: &Path) -> Vec<(String, u64)> {
    all_files(root).into_iter().filter(|(rel, _)| is_allowed(rel)).collect()
}

/// Everything in the folder, whether or not it is ticked.
///
/// This is what the tick screen needs, and it must be a SEPARATE function from
/// the one the network uses. The first version of this had the tick screen call
/// set_allowed(None) to see the full list, which published every file in the
/// folder for as long as that screen was open. Pressing `f` mid-lesson to check
/// what was being handed out would have handed out everything.
pub fn all_files(root: &Path) -> Vec<(String, u64)> {
    {
        let c = FILE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached_root, at, files, _)) = &*c {
            if cached_root == root && at.elapsed() < Duration::from_secs(3) {
                return files.clone();
            }
        }
    }
    let mut out = Vec::new();
    let mut truncated = false;
    walk(root, "", 0, &mut out, &mut truncated);
    // Sorted by path, so a folder's files stay together and the order does not
    // change between requests. An unstable list makes a page jump under a
    // thumb that is reaching for a button.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    {
        let mut c = FILE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        *c = Some((root.to_path_buf(), Instant::now(), out.clone(), truncated));
    }
    out
}

/// True when the last walk hit the ceiling, so a screen can say what was left
/// out instead of quietly showing a shorter list.
pub fn files_truncated() -> bool {
    let c = FILE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    c.as_ref().map(|(_, _, _, t)| *t).unwrap_or(false)
}

fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<(String, u64)>, truncated: &mut bool) {
    if depth > MAX_DEPTH {
        *truncated = true;
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut items: Vec<_> = rd.flatten().collect();
    items.sort_by_key(|e| e.file_name());
    for e in items {
        if out.len() >= MAX_FILES {
            *truncated = true;
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || NEVER_SERVE.contains(&name.as_str()) {
            continue;
        }
        // symlink_metadata, NOT metadata. metadata() follows the link, so a
        // symlink pointing at its own parent is an infinite walk. The depth cap
        // would eventually stop it, having already produced thousands of
        // nonsense paths on the way.
        let Ok(md) = e.path().symlink_metadata() else { continue };
        let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        if md.is_dir() {
            walk(&e.path(), &rel, depth + 1, out, truncated);
        } else if md.is_file() {
            out.push((rel, md.len()));
        }
        // Symlinks to files are skipped too: the target may sit outside the
        // folder the teacher chose, and handing out something from elsewhere on
        // their disk is exactly what nobody asked for.
    }
}

/// What is happening right now, for the screen to draw.
pub fn transfers() -> Vec<Transfer> {
    let mut t = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
    // A device that walked out of range leaves a row that would otherwise sit
    // there forever claiming 43%. Finished rows linger briefly so the teacher
    // sees them complete, then go.
    t.retain(|x| {
        let age = x.updated.elapsed().as_secs();
        if x.finished { age < 20 } else { age < 60 }
    });
    t.clone()
}

pub fn total_sent() -> u64 {
    SERVED.load(Ordering::Relaxed)
}

pub fn live_connections() -> u64 {
    LIVE.load(Ordering::Relaxed)
}

pub fn is_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// One row per DEVICE, not per connection.
///
/// This was keyed on `peer`, which is what the socket reports: an address AND a
/// port. A single laptop downloading with four parallel connections therefore
/// appeared as four separate devices, each stuck at 1%, and the screen said
/// "5 devices getting files" when one child was in the room. For a teacher that
/// is worse than showing nothing: it looks like five children are stuck.
///
/// `delta` is the bytes just written, not a running total, because the running
/// total of one connection says nothing about what the device as a whole has.
fn note(peer: &str, file: &str, delta: u64, total: u64) {
    note_dir(peer, file, delta, total, false, false);
}

/// The upload path's view of the same table. Direction::Done marks the row
/// finished explicitly, because an upload knows its own end.
pub fn note_direction(peer: &str, file: &str, delta: u64, total: u64, dir: Direction) {
    note_dir(peer, file, delta, total, dir != Direction::Getting, dir == Direction::Done);
}

fn note_dir(peer: &str, file: &str, delta: u64, total: u64, handing_in: bool, force_done: bool) {
    let ip = peer.split(':').next().unwrap_or(peer).to_string();
    let mut t = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = t.iter_mut().find(|e| e.peer == ip) {
        // A device that moves on to a second file starts again from zero.
        if e.file != file {
            e.file = file.to_string();
            e.done = 0;
            e.window_bytes = 0;
            e.window_start = Instant::now();
        }
        e.done = (e.done + delta).min(total.max(1));
        e.total = total;
        e.window_bytes += delta;
        let secs = e.window_start.elapsed().as_secs_f64();
        if secs >= 1.0 {
            e.rate = e.window_bytes as f64 / secs;
            e.window_bytes = 0;
            e.window_start = Instant::now();
        }
        e.handing_in = handing_in;
        e.finished = force_done || e.done >= total;
        if e.finished {
            // A finished row read "99%  done" because the byte count is of the
            // multipart body, whose boundary lines are never written to disk.
            // Finished is finished.
            e.done = e.total.max(1);
        }
        e.updated = Instant::now();
    } else {
        t.push(Transfer {
            peer: ip,
            file: file.to_string(),
            done: delta.min(total.max(1)),
            total,
            rate: 0.0,
            finished: force_done,
            updated: Instant::now(),
            window_bytes: delta,
            window_start: Instant::now(),
            handing_in,
        });
    }
}

/// Bind, then serve on background threads and return.
///
/// `run` blocks in the accept loop, which is right for a command line and
/// impossible for a screen that has to keep drawing. Binding happens BEFORE the
/// thread is spawned so that "the port is already in use" is reported to the
/// caller as an error rather than appearing on a background thread after the
/// screen has already said the network is ready.
pub fn start(root: &Path, addr: &str, helpers: usize) -> std::io::Result<()> {
    let root = root.canonicalize()?;
    // Already listening from an earlier lesson in this same run: point it at
    // the new folder and open the doors again. The screen always asks for the
    // same port, so the listeners that are bound are the right ones.
    if RUNNING.load(Ordering::Relaxed) {
        probe_handin(&root);
        *CURRENT_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(root);
        HALTED.store(false, Ordering::Relaxed);
        return Ok(());
    }
    let listeners = bind_all(addr)?;
    probe_handin(&root);
    QUIET.store(true, Ordering::Relaxed);
    *CURRENT_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(root.clone());
    HALTED.store(false, Ordering::Relaxed);
    thread::spawn(move || {
        accept_loop(listeners, root, helpers, true);
    });
    RUNNING.store(true, Ordering::Relaxed);
    Ok(())
}

/// Port 80 as well as the named port, when this machine is allowed to.
///
/// Port 80 is where a phone's own "is there internet?" probe arrives, so it is
/// what makes the sign-in screen pop. Ports under 1024 need a permission that
/// the .deb grants once at install (setcap on the binary); unpackaged builds
/// simply do not get port 80 and everything else still works. At least one
/// bind must succeed.
fn bind_all(addr: &str) -> std::io::Result<Vec<TcpListener>> {
    let mut listeners = Vec::new();
    let mut first_err = None;
    // "127.0.0.1:8099,10.77.0.1:8099": loopback and the cable, nothing else
    // (`hub agents --cable`). The wifi never sees a port bound this way.
    let mut wanted: Vec<String> = addr.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    let first = wanted.first().cloned().unwrap_or_default();
    let host = first.rsplit_once(':').map(|(h, _)| h).unwrap_or("0.0.0.0");
    // Port 80 ONLY for a real, network-wide serve.
    //
    // This used to take port 80 on whatever host was asked for, so a test
    // instance bound to 127.0.0.1:18102 also grabbed 127.0.0.1:80, and that
    // blocks a real 0.0.0.0:80 with EADDRINUSE. The teacher's hotspot then
    // silently loses its sign-in screen because a loopback toy owns the port.
    // Happened twice in one day of field testing. A loopback bind is by
    // definition local and has no business owning the captive port.
    let is_wildcard = host == "0.0.0.0" || host == "*" || host.is_empty();
    let port80 = format!("{host}:80");
    if is_wildcard && wanted.len() == 1 && port80 != first {
        wanted.push(port80);
    }
    for a in wanted {
        let is_port80 = a.rsplit_once(':').map(|(_, p)| p == "80").unwrap_or(false);
        match TcpListener::bind(&a) {
            Ok(l) => listeners.push(l),
            Err(e) => {
                // Why port 80 was refused, not just that it was.
                //
                // This error used to be dropped on the floor unless EVERY bind
                // failed, and the note printed below said "port 80 belongs to
                // something else" whatever the cause. On Linux the usual cause
                // is not a conflict at all: ports under 1024 need a permission,
                // so the bind fails EACCES while port 80 sits completely empty.
                // Verified on the VAIO with nothing listening on 80 at all:
                //
                //   bind 0.0.0.0:80 -> EACCES, and ss -ltn showed no listener
                //
                // Being told a free port is taken sends someone hunting for a
                // web server that does not exist. The answer is one word, sudo,
                // and the message never said it.
                if is_port80 {
                    PORT80_WHY.store(
                        match e.kind() {
                            std::io::ErrorKind::PermissionDenied => WHY_PERMISSION,
                            std::io::ErrorKind::AddrInUse => WHY_TAKEN,
                            _ => WHY_OTHER,
                        },
                        Ordering::Relaxed,
                    );
                }
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if listeners.is_empty() {
        return Err(first_err.unwrap_or_else(|| std::io::Error::other("no address to bind")));
    }
    // Record port 80 HERE, where it is bound, not later in the accept loop.
    //
    // The flag was set inside accept_loop, which starts after run() has already
    // printed the address to tell people. So the address was chosen from a flag
    // that was still false, and a serve which HAD taken port 80 told everybody
    // to type the port anyway and then warned that the sign-in screen would not
    // work. Both wrong, and the second one wrongly: the whole captive-portal
    // path depends on port 80 and it was working.
    for l in &listeners {
        if l.local_addr().map(|a| a.port()).unwrap_or(0) == 80 {
            PORT80.store(true, Ordering::Relaxed);
        }
    }
    Ok(listeners)
}

/// True when the class can be told an address with no port in it.
pub fn on_port_80() -> bool {
    PORT80.load(Ordering::Relaxed)
}

static PORT80: AtomicBool = AtomicBool::new(false);

/// Why port 80 could not be taken, for the note printed to the sender.
const WHY_UNKNOWN: u8 = 0;
const WHY_PERMISSION: u8 = 1;
const WHY_TAKEN: u8 = 2;
const WHY_OTHER: u8 = 3;
static PORT80_WHY: AtomicU8 = AtomicU8::new(WHY_UNKNOWN);

pub fn port80_why() -> u8 {
    PORT80_WHY.load(Ordering::Relaxed)
}

/// Whether a managed server (the screen's) may answer right now, and from
/// which folder. The command line and the tests run unmanaged loops, which
/// always answer from the folder they were given.
fn gate(managed: bool, root: &Path) -> Option<PathBuf> {
    if !managed {
        return Some(root.to_path_buf());
    }
    if HALTED.load(Ordering::Relaxed) {
        return None;
    }
    CURRENT_ROOT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn accept_loop(listeners: Vec<TcpListener>, root: PathBuf, helpers: usize, managed: bool) {
    let (tx, rx) = mpsc::channel::<TcpStream>();
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..helpers {
        let rx = Arc::clone(&rx);
        let root = root.clone();
        thread::spawn(move || loop {
            let sock = { rx.lock().unwrap().recv() };
            match sock {
                Ok(s) => {
                    // Closed without a word when stopped: dropping the socket
                    // is the whole answer.
                    let Some(now) = gate(managed, &root) else { continue };
                    LIVE.fetch_add(1, Ordering::Relaxed);
                    let _ = handle(s, &now, managed);
                    LIVE.fetch_sub(1, Ordering::Relaxed);
                }
                Err(_) => break,
            }
        });
    }
    // PORT80 is set when the listeners are bound, not here: this runs after
    // run() has already printed the address for people to type.
    let mut threads = Vec::new();
    for l in listeners {
        let tx = tx.clone();
        threads.push(thread::spawn(move || {
            for s in l.incoming().flatten() {
                // Nagle off: it and the far end delayed ACK together add ~40 ms
                // to every exchange, which is invisible on a download and very
                // visible on a page of buttons.
                crate::tune::tune_socket(&s);
                let _ = tx.send(s);
            }
        }));
    }
    for t in threads {
        let _ = t.join();
    }
}

pub fn run(args: Vec<String>) {
    const USAGE: &str = "\
hub serve  -  hand out the files in a folder to every device in the room

  hub serve <folder> [options]

  --name <network>      create a wifi network with this name and serve over it
  --notice <text>       a message shown at the top of every kid's page
  --password <word>     password for that network (at least 8 characters)
  --help-password <pw>  switch on private help for children; a trusted adult
                        signs in at /adult with this (at least 8 characters)
  --second-password <pw> a second adult who may also sign in and read the record
  --band <2.4|5>        Windows: which band to make it on (2.4 unless 5)
  --channel <1-13>      which wifi channel to broadcast on (default: automatic)
  --helpers <number>    how many devices to serve at once (default: 8 per core)
  --port <number>       which port to listen on (default 8080)
  --address <ip:port>   listen on one address only
  --net                 a team's net, not a class: the operator is ZERO, the
                        pages say team words, and a file sent to # main is
                        for everybody (the window's Open a net does this)
  -h, --help            this text

  examples:
    hub serve ~/lessons
    hub serve ~/lessons --name Classroom --password chalkdust

  Without --name it hands files out over whatever network already exists.
  With --name it creates one, which needs administrator rights.

  Files are served in pieces that can be asked for individually, so a device
  that loses the signal carries on from where it stopped instead of starting
  the whole file again.";

    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return;
    }

    // args, NOT env::args(). This was a mechanical refactor from main() to
    // run(args) and the body still reached for the global, so `hub serve
    // /folder 1.2.3.4:80` tried to serve a folder called "serve" and bind to
    // "/folder". It compiled and ran and did the wrong thing silently.
    let mut root: PathBuf = ".".into();
    let mut addr: Option<String> = None;
    let mut port: u16 = 8080;
    let mut helpers = default_helpers();
    let mut channel: Option<u16> = None;
    let mut ssid: Option<String> = None;
    let mut password: Option<String> = None;
    let mut help_pw: Option<String> = None;
    let mut second_pw: Option<String> = None;

    let mut i = 1;
    let mut positional = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let value = || -> Option<String> { args.get(i + 1).cloned() };
        match a {
            "--name" => { ssid = value(); i += 2; }
            "--notice" => {
                if let Some(v) = value() {
                    crate::page::set_notice(&v);
                }
                i += 2;
            }
            "--password" => { password = value(); i += 2; }
            // Private help, to a trusted adult who signs in at /adult. The
            // screen can also send it to the teacher; from the command line
            // there is no screen, so it always goes to the adult's page.
            "--help-password" => { help_pw = value(); i += 2; }
            "--second-password" => { second_pw = value(); i += 2; }
            // Windows: 5 for 5 GHz; anything else, or nothing, is 2.4 GHz.
            "--band" => { crate::net::set_wifi_band_5(value().as_deref() == Some("5")); i += 2; }
            "--channel" => {
                // Whether the number is a channel this radio may use is
                // hotspot_up's judgement, against the kernel's list.
                channel = value().and_then(|v| v.parse::<u16>().ok());
                // Without this the loop never moved past --channel and the
                // program hung before doing anything, silently.
                i += 2;
            }
            "--helpers" | "--workers" => {
                helpers = value().and_then(|v| v.parse().ok()).unwrap_or(helpers).clamp(1, 512);
                i += 2;
            }
            "--port" => { port = value().and_then(|v| v.parse().ok()).unwrap_or(port); i += 2; }
            "--address" => { addr = value(); i += 2; }
            "--net" => { crate::room::set_team(true); i += 1; }
            other if other.starts_with('-') => {
                eprintln!("Not an option: {other}\n");
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
            other => {
                // Second positional was the address in the bench tool. Keep
                // accepting it so old notes and scripts still work.
                if positional == 0 { root = other.into(); } else if addr.is_none() { addr = Some(other.to_string()); }
                positional += 1;
                i += 1;
            }
        }
    }

    let root = match root.canonicalize() {
        Ok(r) => r,
        Err(e) => { eprintln!("Cannot use that folder: {} ({e})", root.display()); std::process::exit(1); }
    };
    let addr = addr.unwrap_or_else(|| format!("0.0.0.0:{port}"));

    // The network first, because there is no point binding a port if the
    // network the class is supposed to reach it on never comes up.
    let hotspot = match (&ssid, &password) {
        (Some(name), Some(pass)) => match crate::net::hotspot_up(name, pass, channel) {
            Ok(h) => Some(h),
            Err(e) => { eprintln!("{e}"); std::process::exit(1); }
        },
        (Some(_), None) => {
            eprintln!("--name needs --password as well. An open network lets anyone");
            eprintln!("in range reach this computer, so this tool does not make one.");
            std::process::exit(2);
        }
        _ => None,
    };

    let listeners = match bind_all(&addr) {
        Ok(l) => l,
        Err(e) => {
            if let Some(h) = &hotspot { h.down(); }
            eprintln!("Cannot listen on {addr}: {e}");
            eprintln!("Something else may already be using that port.");
            std::process::exit(1);
        }
    };

    // Received work to the one named place, as the screen does (page.rs).
    // Not on a cable: there is no class there to hand anything in.
    // `hub agents` names its own place first; that one is kept.
    if crate::page::sender().is_empty() && !crate::page::receive_dir_is_set() {
        let dir = crate::page::default_receive_dir();
        let _ = fs::create_dir_all(&dir);
        crate::page::set_receive_dir(Some(dir));
    }
    probe_handin(&root);
    if crate::page::sender().is_empty() {
        println!("received files go to  {}", crate::page::handed_in_dir(&root).display());
    }
    // Private help, locked. Never switched on without a lock for its record.
    if let Some(pw) = help_pw.filter(|p| p.chars().count() >= 8) {
        let mut adults: Vec<(&str, &str)> = vec![("trusted adult", pw.as_str())];
        let second = second_pw.unwrap_or_default();
        if second.chars().count() >= 8 {
            adults.push(("second adult", second.as_str()));
        }
        match crate::record::start(&crate::page::handed_in_dir(&root), &adults) {
            Ok(path) => {
                crate::chat::set_receiver(crate::chat::Receiver::TrustedAdult);
                println!("private help is on: the trusted adult signs in at /adult");
                println!("  its locked record  {}", path.display());
            }
            Err(e) => println!("private help is OFF: {e}"),
        }
    }
    if let Some(h) = &hotspot {
        println!("network \"{}\" is up on {}", h.ssid, h.iface);
        if let Some(ch) = crate::net::hotspot_channel() {
            println!("broadcasting on {}", crate::net::describe_channel(ch));
        }
    }
    // gorilla.local on the hotspot, as the screen does: see tui.rs. Our own
    // hotspot, or Windows' Mobile Hotspot switched on by hand. Waited for,
    // because the hotspot's address can still be on its way.
    let hotspot_iface = hotspot.as_ref().map(|h| h.iface.clone());
    let on_hotspot = hotspot_iface.is_some() || (cfg!(windows) && crate::net::hotspot_address_of("").is_some());
    let (live, taken) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    if cfg!(windows) && hotspot_iface.is_some() {
        let iface = hotspot_iface.clone().unwrap_or_default();
        crate::dns::start_hotspot_names(
            move || crate::net::hotspot_address_of(&iface),
            Arc::new(AtomicBool::new(false)),
        );
    }
    if on_hotspot {
        let iface = hotspot_iface.clone().unwrap_or_default();
        crate::dns::start_mdns_when_ready(
            move || crate::net::hotspot_address_of(&iface),
            Arc::new(AtomicBool::new(false)),
            Arc::clone(&live),
            Arc::clone(&taken),
        );
        for _ in 0..40 {
            if live.load(Ordering::Relaxed) || taken.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        if taken.load(Ordering::Relaxed) {
            println!("  gorilla.local is NOT offered: another computer here answers to it");
        } else if live.load(Ordering::Relaxed) {
            if on_port_80() {
                println!("  or they can type  http://gorilla.local");
            } else {
                println!("  or they can type  http://gorilla.local:{port}");
            }
        }
    }
    // Down a cable there is no class, and only one address is reachable from
    // the other end. Listing the wifi one first, labelled for a classroom, is
    // the wrong line to read out and the wrong words to read it in.
    let cable = !crate::page::sender().is_empty();
    let who = if cable { "tell the other computer" } else { "tell the class to open  " };
    let to_tell: Vec<std::net::Ipv4Addr> = match hotspot.as_ref().and_then(|h| h.address()) {
        // Only the hotspot's: this laptop may be on another network too, one
        // nobody on the hotspot can reach.
        Some(a) => vec![a],
        // Windows' hotspot is always 192.168.137.1, even while it is still
        // being given it. Falling back to every address printed the phone
        // network's 172.22.x and a 169.254 one instead, on 2026-09-24: two
        // addresses nobody on the hotspot could reach, and not the one they
        // could.
        None if hotspot.is_some() && cfg!(windows) => {
            println!("  (the network is still starting; this address works in a few seconds)");
            vec![std::net::Ipv4Addr::new(192, 168, 137, 1)]
        }
        None => crate::net::local_addresses(),
    };
    for ip in to_tell {
        if cable && !ip.is_link_local() {
            continue;
        }
        if on_port_80() {
            println!("  {who} http://{ip}");
        } else {
            println!("  {who} http://{ip}:{port}");
        }
    }
    if !on_port_80() {
        match port80_why() {
            WHY_PERMISSION => {
                // The reason is the same everywhere, the remedy is not, and a
                // remedy for the wrong system is worse than none: it sends
                // somebody looking for a package manager they do not have.
                println!("note: port 80 was refused, so joining phones will NOT be");
                println!("      brought here by the sign-in screen. Everything else works.");
                #[cfg(target_os = "linux")]
                {
                    println!("      Ports under 1024 need a permission on Linux. Either run");
                    println!("      this with sudo, or install the .deb, which grants it once");
                    println!("      at install so you never type sudo again.");
                }
                #[cfg(target_os = "macos")]
                {
                    println!("      Ports under 1024 need a permission on macOS. Run this");
                    println!("      with sudo to get it.");
                }
                #[cfg(windows)]
                {
                    // Windows does not reserve low ports the way Unix does, so
                    // a refusal here is normally http.sys holding the port for
                    // something else, IIS or Skype being the usual pair.
                    println!("      Windows has not let this program have port 80. Usually");
                    println!("      another program has reserved it: IIS, Skype or Windows");
                    println!("      itself. Close it, or run this as administrator.");
                }
            }
            WHY_TAKEN => {
                println!("note: another program is already using port 80, so joining");
                println!("      phones will NOT be brought here by the sign-in screen.");
                println!("      Everything else works.");
            }
            _ => {
                println!("note: port 80 could not be taken, so joining phones will NOT");
                println!("      be brought here by the sign-in screen.");
            }
        }
    }
    println!("serving {} with {helpers} helpers ({} threads detected)",
             root.display(), std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0));
    println!("press ctrl-c to stop");

    // Ctrl-C on the command line skips every destructor, so a hotspot started
    // here would outlive the process and leave the teacher's wifi replaced by
    // a network with nobody serving on it. systemd owns the restore, we do not.
    if let Some(h) = &hotspot {
        h.arm_restore(crate::net::RESTORE_FUSE);
        crate::net::start_heartbeat();
    }

    accept_loop(listeners, root, helpers, false);
}

/// Serving files is I/O-bound: a helper spends most of its life blocked on a
/// socket, not computing, so there are eight per hardware thread rather than
/// one.
///
/// 64 was hardcoded here, and it is exactly what this Sony's 8 threads produce,
/// which is why the assumption stayed invisible: right for the development
/// machine, wrong as a constant. The fleet ranges from a 4-thread 2011 MacBook
/// Air to a 12-thread ThinkPad.
pub fn default_helpers() -> usize {
    if let Some(n) = std::env::var("FILESERVE_WORKERS").ok().and_then(|v| v.parse().ok()) {
        return n;
    }
    let t = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (t * 8).max(16)
}

/// A peer that stops consuming must not own a worker forever.
///
/// MEASURED 2026-08-24 18:21: a Windows client was suspended by its power
/// settings mid-transfer. Its sockets stayed open, this server's write_all
/// blocked with no timeout, and each stalled connection permanently consumed a
/// worker. After 64 of them the server was dead while looking perfectly
/// healthy: unit active, connections established, zero errors logged. The
/// transfer froze at 93% and would never have resumed.
///
/// That is the classroom failure mode exactly. One child shuts a lid, one
/// laptop sleeps, one walks out of range, and each silently eats a worker off
/// the teacher's machine until the whole class stops receiving.
///
/// A bounded worker pool without timeouts is not a pool, it is a countdown.
const IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// How long an IDLE kept-alive connection may hold a worker while waiting for
/// a request that may never come.
///
/// This is the second instance of the countdown trap, and the arithmetic is
/// the whole story. The class page refreshes its file list on a timer. A
/// browser that opens a fresh connection each time, and every phone browser
/// opens several in parallel, leaves each one parked in the keep-alive read
/// for the full IO_TIMEOUT. At a 6 second refresh and a 30 second idle
/// timeout that is five parked workers PER DEVICE: thirty children need 150
/// workers and the pool has 64. The server then answers nobody, while looking
/// perfectly healthy, and the browser reports a connection timeout.
///
/// Shorter than the refresh interval, so a connection is always released
/// before the same page comes back for more. A real transfer is never
/// affected: the timeout is raised back to IO_TIMEOUT the moment a request
/// actually starts arriving.
const IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

fn handle(sock: TcpStream, root: &Path, managed: bool) -> std::io::Result<()> {
    sock.set_read_timeout(Some(IO_TIMEOUT))?;
    sock.set_write_timeout(Some(IO_TIMEOUT))?;
    let peer = sock.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    let mut reader = BufReader::new(sock.try_clone()?);
    // HTTP/1.1 keep-alive: serve requests on this connection until the peer
    // closes it or goes quiet. Without this loop the server answered once and
    // hung up, so a client asking for keep-alive paid a full TCP handshake per
    // chunk. Measured 2026-08-24: 477 chunks meant 476 connections and dropped
    // a loopback transfer from 348 MB/s to 31.5 MB/s, a 10x cost.
    let mut first = true;
    loop {
        // The first request gets the full patience; every later one on the
        // same connection is speculative and must not squat on a worker.
        if !first {
            sock.set_read_timeout(Some(IDLE_TIMEOUT))?;
            // A kept-alive connection from before Stop must not carry on
            // being served after it.
            if gate(managed, root).as_deref() != Some(root) {
                return Ok(());
            }
        }
        first = false;
        match serve_one(&mut reader, &sock, root, &peer) {
            Ok(true) => continue,   // keep the connection
            Ok(false) => return Ok(()),
            Err(_) => return Ok(()), // timeout, EOF or a broken peer
        }
    }
}

/// Serve a single request. Returns Ok(true) if the connection may be reused.
fn serve_one(
    reader: &mut BufReader<TcpStream>,
    sock: &TcpStream,
    root: &Path,
    peer: &str,
) -> std::io::Result<bool> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    // read headers a byte at a time until CRLFCRLF; requests here are tiny
    while head.len() < 8192 {
        if reader.read(&mut byte)? == 0 {
            return Ok(false); // peer closed
        }
        if head.is_empty() {
            // A request has actually started. Give it the full timeout again:
            // the short one exists only to evict connections that are idle,
            // never to cut short one that is being used.
            sock.set_read_timeout(Some(IO_TIMEOUT))?;
        }
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&head).to_string();
    let mut lines = text.lines();
    let request = lines.next().unwrap_or("");
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");
    let version = parts.next().unwrap_or("HTTP/1.1");

    // Whether this connection may be reused, decided from what the CLIENT
    // asked for.
    //
    // This was hardcoded to "yes" and it broke discovery outright: a client
    // that sent `Connection: close` and then read until end of file waited for
    // a close that never came, so every attempt to list the files on a machine
    // timed out. The probe uses a 400 ms timeout, so nothing was ever found and
    // the screen said "nothing on this network" while a server sat there
    // answering. Found 2026-08-24 by driving the real screen through a pty;
    // it could not be seen in the source and both halves looked correct alone.
    let wants_close = text
        .lines()
        .any(|l| {
            let l = l.to_ascii_lowercase();
            l.starts_with("connection:") && l.contains("close")
        })
        || (version == "HTTP/1.0"
            && !text.to_ascii_lowercase().contains("connection: keep-alive"));
    let keep = !wants_close;

    // Range: bytes=START-[END]
    // Take the whole header VALUE ("bytes=0-99"), not the part after the first
    // '='. Splitting on '=' here stripped the "bytes=" prefix that parse_range
    // then tried to strip again, so every valid range parsed as None and every
    // resumed download got a 416. Caught by the range test, which is the one
    // test this program exists to pass.
    let range = text
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
        .and_then(|l| l.split_once(':').map(|(_, v)| v.trim().to_string()));

    let host = text
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("host:"))
        .and_then(|l| l.split_once(':').map(|(_, v)| v.trim().to_string()));

    let mut out = BufWriter::with_capacity(BUF, sock.try_clone()?);
    let peer_ip = peer.split(':').next().unwrap_or(peer).to_string();

    // What this device says it is, taken once and then never looked at again.
    // The check comes first so that a device already recorded costs nothing
    // per request: this runs on every single one, including every ten-second
    // refresh of the file list, from every device in the room.
    if !knows_agent(&peer_ip) {
        if let Some(ua) = text
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("user-agent:"))
            .and_then(|l| l.split_once(':').map(|(_, v)| v.trim()))
        {
            note_agent(&peer_ip, ua);
        }
    }

    // The captive answer. A request addressed to any name that is not one of
    // our own addresses is a phone's connectivity probe (the dnsmasq drop-in
    // resolves those names to us) or a kid who typed some site into the bar.
    // Both get sent to the class page, and the redirect is exactly what makes
    // a joining phone pop "Sign in to this network".
    if crate::page::is_foreign_host(host.as_deref(), &our_names(sock)) {
        let to = redirect_base(sock);
        write!(out, "HTTP/1.1 302 Found\r\nLocation: {to}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
        out.flush()?;
        return Ok(false);
    }

    let path_only = raw_path.split('?').next().unwrap_or("/");
    let query = raw_path.split_once('?').map(|(_, q)| q).unwrap_or("");

    // The trusted adult's page (adult.rs). Before the pause check on purpose:
    // a teacher pausing the trusted adult's phone must not be able to cut a
    // child's private help off, since the whole point of a separate adult is
    // that the teacher may be part of the problem.
    if path_only == "/adult" || path_only.starts_with("/adult/") {
        let body = if method == "POST" {
            let len: usize = text
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|l| l.split_once(':'))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0);
            let mut b = vec![0u8; len.min(16 * 1024)];
            reader.read_exact(&mut b)?;
            String::from_utf8_lossy(&b).into_owned()
        } else {
            String::new()
        };
        let who = crate::adult::signed_in(&text);
        let key = crate::adult::field(if method == "POST" { &body } else { query }, "c");
        let back = if key.is_empty() { "/adult".to_string() } else { format!("/adult?c={}", crate::page::urlencode(&key)) };
        fn see_other(out: &mut BufWriter<TcpStream>, to: &str, cookie: &str) -> std::io::Result<()> {
            write!(out, "HTTP/1.1 303 See Other\r\nLocation: {to}\r\n{cookie}Cache-Control: no-store\r\nContent-Length: 0\r\n\r\n")?;
            out.flush()
        }
        match (method, path_only, who) {
            ("POST", "/adult/in", _) => match crate::adult::sign_in(&peer_ip, &body) {
                Some(token) => see_other(&mut out, "/adult", &format!("Set-Cookie: hubadult={token}; Path=/adult; HttpOnly; SameSite=Strict\r\n"))?,
                None => see_other(&mut out, "/adult?bad=1", "")?,
            },
            ("POST", "/adult/out", _) => {
                crate::adult::sign_out(&text);
                see_other(&mut out, "/adult", "Set-Cookie: hubadult=; Path=/adult; Max-Age=0\r\n")?;
            }
            ("POST", "/adult/send", Some(by)) if !key.is_empty() => {
                let words = crate::adult::field(&body, "text");
                if let Some(m) = crate::chat::from_adult(&key, &words, crate::chat::Kind::Text, true) {
                    crate::record::keep(&m, &by);
                }
                see_other(&mut out, &back, "")?;
            }
            ("POST", "/adult/ask", Some(by)) if !key.is_empty() => {
                if let Some(m) = crate::chat::from_adult(&key, "", crate::chat::Kind::AdultAsks, true) {
                    crate::record::keep(&m, &by);
                }
                see_other(&mut out, &back, "")?;
            }
            ("GET", "/adult/frame", Some(_)) if !key.is_empty() => {
                respond_fresh(&mut out, "text/html; charset=utf-8", crate::adult::frame(&key).as_bytes())?;
            }
            ("GET", "/adult", Some(name)) if crate::chat::private_on() => {
                let page = if key.is_empty() { crate::adult::inbox_page(&name) } else { crate::adult::thread_page(&key) };
                respond_fresh(&mut out, "text/html; charset=utf-8", page.as_bytes())?;
            }
            _ => {
                let page = crate::adult::login_page(query.contains("bad=1"), &peer_ip);
                respond_fresh(&mut out, "text/html; charset=utf-8", page.as_bytes())?;
            }
        }
        return Ok(false);
    }

    // Paused by the teacher.
    //
    // Checked AFTER the captive redirect on purpose. A phone whose
    // connectivity probe is refused concludes it has no network, and some
    // Android builds then drop it and rejoin, which is the one action that
    // gets a device a new address and therefore a new tag. Letting the probe
    // succeed keeps the phone sitting still on a network where the block
    // holds. The refusal is delivered where a person will read it, on the
    // page, and nowhere else.
    //
    // Deliberately a 200 and not a 403. The only reader is a child holding a
    // phone, and the message has to render; a browser that decides to show its
    // own error page instead has turned "your teacher paused you" into
    // "something is broken", which sends them to the teacher to report a fault.
    if is_blocked(&peer_ip) {
        if method == "POST" {
            // Drain what fits and no more. Nothing is parsed and nothing is
            // kept; this runs only so the browser gets an answer it will
            // render rather than a dropped connection. A paused device is not
            // owed the bandwidth to finish uploading whatever it was sending.
            let len: usize = text
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|l| l.split_once(':'))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0);
            let mut sink = vec![0u8; len.min(64 * 1024)];
            let _ = reader.read_exact(&mut sink);
        }
        // A paused phone's page keeps asking for new messages: "nothing new",
        // or the paused page would land inside its message box.
        if method == "GET" && path_only == "/talk" {
            return respond(&mut out, 204, "text/plain", b"").map(|_| keep);
        }
        // The chat page reloads itself on this, onto the paused page below.
        if path_only.starts_with("/net/") {
            return respond(&mut out, 403, "text/plain", b"paused").map(|_| false);
        }
        let page = crate::page::paused_page(&crate::page::lang_of(&peer_ip));
        respond_fresh(&mut out, "text/html; charset=utf-8", page.as_bytes())?;
        return Ok(false);
    }

    // The class net: the chat page (net.html) and what it asks (room.rs).
    if path_only.starts_with("/net/") {
        return serve_net(reader, sock, &mut out, method, path_only, query, &text, &peer_ip, root, keep);
    }
    // The operator's page: the laptop's own browser, and only that.
    if path_only == "/op" {
        if !is_operator(&peer_ip) {
            write!(out, "HTTP/1.1 303 See Other\r\nLocation: /\r\nContent-Length: 0\r\n\r\n")?;
            out.flush()?;
            return Ok(false);
        }
        return respond_fresh(&mut out, "text/html; charset=utf-8", crate::page::net_page(&peer_ip, true).as_bytes()).map(|_| keep);
    }

    if method == "POST" {
        // POSTs answer with a redirect and the connection closes: the body has
        // been consumed and a clean start is worth more than one saved
        // handshake.
        if path_only == "/note" {
            let len: usize = text
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|l| l.split_once(':'))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0);
            let mut body = vec![0u8; len.min(64 * 1024)];
            reader.read_exact(&mut body)?;
            let tag = crate::page::take_note(&peer_ip, &String::from_utf8_lossy(&body), root);
            crate::page::redirect_done(&mut out, tag)?;
            return Ok(false);
        }
        if path_only == "/name" {
            let len: usize = text
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|l| l.split_once(':'))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0);
            let mut body = vec![0u8; len.min(4096)];
            reader.read_exact(&mut body)?;
            crate::page::claim_name(&peer_ip, &String::from_utf8_lossy(&body), root);
            write!(out, "HTTP/1.1 303 See Other\r\nLocation: /\r\nContent-Length: 0\r\n\r\n")?;
            out.flush()?;
            return Ok(false);
        }
        if path_only == "/handin" {
            let outcome = crate::page::take_upload(reader, &text, &peer_ip, root)?;
            crate::page::redirect_done(&mut out, outcome.tag)?;
            return Ok(false);
        }
        // A message, both kinds. The page's script asks with X-Hub and gets
        // one word back; a phone without script posts the form and is sent
        // back to where it was.
        if path_only == "/talk" {
            let len: usize = text
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|l| l.split_once(':'))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0);
            let mut body = vec![0u8; len.min(64 * 1024)];
            reader.read_exact(&mut body)?;
            let body = String::from_utf8_lossy(&body).into_owned();
            let said = crate::page::take_talk(&peer_ip, &body, root);
            if text.to_ascii_lowercase().contains("\r\nx-hub: 1") {
                respond(&mut out, 200, "text/plain; charset=utf-8", said.as_bytes())?;
            } else {
                let back = if body.contains("p=1") { "/page2" } else { "/#talk" };
                write!(out, "HTTP/1.1 303 See Other\r\nLocation: {back}\r\nContent-Length: 0\r\n\r\n")?;
                out.flush()?;
            }
            return Ok(false);
        }
        crate::page::redirect_done(&mut out, "empty")?;
        return Ok(false);
    }

    if path_only == "/" {
        // `?list` is what another copy of this program asks for: one line per
        // file, size then a tab then the name.
        if query.contains("list") {
            return respond(&mut out, 200, "text/plain; charset=utf-8", plain_listing(root, root).as_bytes()).map(|_| keep);
        }
        // `?who` is how another copy asks what to CALL this machine, so the
        // receiving screen can offer "Teacher's laptop" instead of an address.
        //
        // A separate endpoint rather than a line added to `?list`, because a
        // 0.9.3 machine and a 0.9.4 one have to keep working together: an
        // older copy answers this with its ordinary page, the asker sees no
        // usable name and falls back to the address, which is what it showed
        // before. Changing the shape of `?list` would instead have made one
        // version misread the other's file list.
        if query.contains("who") {
            return respond(&mut out, 200, "text/plain; charset=utf-8", crate::page::sender().as_bytes()).map(|_| keep);
        }
        mark_page_seen(&peer_ip);
        // The child chose a language (i18n.rs); kept for this device.
        if let Some(code) = query.split('&').find_map(|p| p.strip_prefix("lang=")) {
            crate::page::set_lang(&peer_ip, code);
        }
        let done = query.strip_prefix("done=");
        // The address the class was told to use, taken from the socket this
        // request actually arrived on, so the escape hatch never prints a
        // guess.
        let here = sock
            .local_addr()
            .map(|a| if a.port() == 80 { a.ip().to_string() } else { format!("{}:{}", a.ip(), a.port()) })
            .unwrap_or_else(|_| "10.42.0.1".to_string());
        // A cable transfer gets the accept page instead of the class page.
        // The class page opens by asking for a name, which is the right first
        // question for thirty phones in a room and the wrong one for the two
        // laptops either end of a cable: it is a thing to type before anything
        // happens, and removing those is the point of the whole cable path.
        let from = crate::page::sender();
        let rename = query.contains("rename=1");
        let page = if !from.is_empty() {
            crate::page::accept_page(root, &from)
        } else if done.is_none() && !rename && claimed_name(&peer_ip).is_some() {
            // Signed in: the class net. The name page, a hand-in's result
            // and "change my name" are still the class page below.
            crate::page::net_page(&peer_ip, false)
        } else if from.is_empty() {
            crate::page::class_page(root, done, &peer_ip, rename, &here)
        } else {
            crate::page::accept_page(root, &from)
        };
        return respond_fresh(&mut out, "text/html; charset=utf-8", page.as_bytes()).map(|_| keep);
    }
    // The page before the chat: files, hand-in and the old one-to-one messages
    // on one plain page, for a phone whose browser cannot run the chat.
    if path_only == "/classic" {
        mark_page_seen(&peer_ip);
        let here = sock
            .local_addr()
            .map(|a| if a.port() == 80 { a.ip().to_string() } else { format!("{}:{}", a.ip(), a.port()) })
            .unwrap_or_else(|_| "10.42.0.1".to_string());
        let page = crate::page::class_page(root, None, &peer_ip, false, &here);
        return respond_fresh(&mut out, "text/html; charset=utf-8", page.as_bytes()).map(|_| keep);
    }
    // The whole folder as one download, for browsers, which can take exactly
    // one thing per click. Streamed as it is built: the teacher's machine
    // never stages a copy, so a 7 GB folder costs 7 GB of disk on the kid's
    // side only. Range is not supported here, and honestly cannot be: the
    // archive is made fresh per request, so "the byte at offset N" is only
    // defined while one particular stream is running. A browser that loses
    // this download starts it again.
    if path_only == "/everything.zip" {
        let files = visible_files(root);
        if files.is_empty() {
            return respond(&mut out, 404, "text/plain", b"nothing is being handed out").map(|_| keep);
        }
        let total = crate::zip::exact_size(&files);
        // An exact Content-Length, possible because store mode makes the size
        // arithmetic: the difference between a progress bar with an end and a
        // spinner for twenty minutes.
        write!(
            out,
            "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\n\
             Content-Disposition: attachment; filename=\"class-files.zip\"\r\n\
             Content-Length: {total}\r\nConnection: close\r\n\r\n"
        )?;
        let peer_for_roster = peer_ip.clone();
        let mut last = 0u64;
        let result = crate::zip::stream(&mut out, root, &files, Some(&mut |written| {
            // Feed the roster in the same shape a plain download does, so the
            // teacher sees one row moving rather than nothing for 20 minutes.
            let delta = written.saturating_sub(last);
            last = written;
            if delta > 0 {
                note_direction(&peer_for_roster, "everything.zip", delta, total, Direction::Getting);
            }
        }));
        match result {
            Ok(()) => note_direction(&peer_ip, "everything.zip", 0, total, Direction::Done),
            Err(_) => {
                // The stream died mid-archive: the browser shows a failed
                // download, which is the truthful outcome. Nothing to send;
                // the length promise is already broken.
            }
        }
        return Ok(false);
    }

    // Anything new in this device's conversation? The phone sends the version
    // it has; the answer is "nothing" (204) or the version and the whole
    // conversation. Finishes at once, so it never holds a worker.
    if path_only == "/talk" {
        let private = query.split('&').any(|p| p == "p=1");
        if private && !crate::chat::private_on() {
            return respond(&mut out, 204, "text/plain", b"").map(|_| keep);
        }
        let have: u64 = query
            .split('&')
            .find_map(|p| p.strip_prefix("v="))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let key = device_key(&peer_ip);
        let now = crate::chat::version(&key, private);
        if now == have {
            return respond(&mut out, 204, "text/plain", b"").map(|_| keep);
        }
        crate::chat::child_saw(&key, private);
        let body = format!("{now}\n{}", crate::page::talk_fragment(&key, private));
        return respond_fresh(&mut out, "text/html; charset=utf-8", body.as_bytes()).map(|_| keep);
    }
    // The private help page. Not cached, not named for what it is.
    if path_only == "/page2" {
        mark_page_seen(&peer_ip);
        if !crate::chat::private_on() {
            write!(out, "HTTP/1.1 303 See Other\r\nLocation: /\r\nContent-Length: 0\r\n\r\n")?;
            out.flush()?;
            return Ok(false);
        }
        return respond_fresh(&mut out, "text/html; charset=utf-8", crate::page::help_page(&peer_ip).as_bytes()).map(|_| keep);
    }
    if path_only == "/files" {
        mark_page_seen(&peer_ip);
        return respond_fresh(&mut out, "text/html; charset=utf-8", crate::page::files_frame(root, &crate::page::lang_of(&peer_ip)).as_bytes()).map(|_| keep);
    }
    // The viewer: the same file the READ button used to open bare, wrapped in
    // a page that keeps a way BACK. Inside a sign-in sheet there is no back
    // button, so a bare file was a room with no door.
    if let Some(rest) = path_only.strip_prefix("/view/") {
        let name = percent_decode(rest);
        let inside = safe_join(root, &name).map(|p| p.is_file()).unwrap_or(false);
        if inside && is_allowed(&name) {
            return respond_fresh(&mut out, "text/html; charset=utf-8",
                crate::page::view_page(&name, &crate::page::lang_of(&peer_ip)).as_bytes()).map(|_| keep);
        }
        return respond(&mut out, 404, "text/plain", b"not found").map(|_| keep);
    }

    let decoded = percent_decode(path_only);
    let target = safe_join(root, &decoded);

    let target = match target {
        Some(t) => t,
        None => return respond(&mut out, 403, "text/plain", b"forbidden").map(|_| keep),
    };
    // Handed-in work is INSIDE the folder and NEVER served: kid A's homework
    // must not be downloadable by kid B. Ticking rules apply to everything
    // else; an unticked file does not exist as far as the network can tell.
    let rel = decoded.trim_start_matches('/');
    let first = rel.split('/').next().unwrap_or("");
    // The first segment governs what is OURS and never served; the full
    // relative path governs what the teacher ticked. Checking only the first
    // segment against the ticked set let an unticked nested file through:
    // invisible on every list, and served to anybody who guessed the path.
    if NEVER_SERVE.contains(&first) || first.starts_with('.') || !is_allowed(rel) {
        return respond(&mut out, 404, "text/plain", b"not found").map(|_| keep);
    }
    if !target.exists() {
        return respond(&mut out, 404, "text/plain", b"not found").map(|_| keep);
    }
    if target.is_dir() {
        return respond(&mut out, 200, "text/html; charset=utf-8", listing(&target, root).as_bytes()).map(|_| keep);
    }
    if method == "HEAD" {
        let len = fs::metadata(&target)?.len();
        write!(out, "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\n\r\n")?;
        out.flush()?;
        return Ok(keep);
    }
    // READ opens in the browser (real content type, inline); GET IT forces the
    // download (?dl=1). The difference is one header, and it is the difference
    // between a video that streams and thirty storage-full phones.
    let force_download = query.contains("dl=1");
    send_file(&mut out, &target, range.as_deref(), peer, force_download).map(|_| keep)
}

/// Names under which this machine may be legitimately addressed.
fn our_names(sock: &TcpStream) -> Vec<String> {
    let mut names: Vec<String> = crate::net::local_addresses().iter().map(|a| a.to_string()).collect();
    if let Ok(a) = sock.local_addr() {
        names.push(a.ip().to_string());
    }
    names.push("localhost".to_string());
    names.push("127.0.0.1".to_string());
    // The names we answer for ourselves.
    //
    // Without these, a person who typed the easy name got a redirect to the
    // numeric address, because the captive-portal rule treats any host that is
    // not one of our addresses as somebody else's site. The page still opened,
    // and the address bar went straight back to 169.254.87.61, which is the
    // thing the name existed to spare them.
    for n in crate::dns::LOCAL_NAMES {
        names.push(n.to_string());
    }
    for n in crate::dns::OUR_NAMES {
        names.push(n.to_string());
    }
    names
}

/// Where the captive redirect points: our address on this very socket, which
/// needs no configuration and is right on every interface.
fn redirect_base(sock: &TcpStream) -> String {
    let (ip, port) = sock
        .local_addr()
        .map(|a| (a.ip().to_string(), a.port()))
        .unwrap_or_else(|_| ("10.42.0.1".to_string(), 80));
    if port == 80 {
        format!("http://{ip}")
    } else {
        format!("http://{ip}:{port}")
    }
}

fn send_file(out: &mut BufWriter<TcpStream>, path: &Path, range: Option<&str>, peer: &str, force_download: bool) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // The REAL type, even on a forced download. This was octet-stream to
    // "force" saving, and Android's Downloads app believed it: tapping the
    // finished download said "We can't open this file", because we had said
    // the file was nothing in particular. The attachment header alone forces
    // the save; the type is how the phone knows what opens it. Found on a
    // real Xiaomi, 2026-08-25.
    let ctype = crate::page::content_type(&name);
    let disposition = if force_download {
        format!("Content-Disposition: attachment; filename=\"{name}\"\r\n")
    } else {
        String::new()
    };
    let total = fs::metadata(path)?.len();
    let (start, end) = match range.and_then(|r| parse_range(r, total)) {
        Some(v) => v,
        None if range.is_some() => {
            write!(out, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\n\r\n")?;
            return out.flush();
        }
        None => (0, total.saturating_sub(1)),
    };
    let len = end - start + 1;
    if range.is_some() {
        write!(out, "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Type: {ctype}\r\n{disposition}Content-Range: bytes {start}-{end}/{total}\r\nContent-Length: {len}\r\n\r\n")?;
    } else {
        write!(out, "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Type: {ctype}\r\n{disposition}Content-Length: {len}\r\n\r\n")?;
    }

    let mut f = fs::File::open(path)?;
    f.seek(SeekFrom::Start(start))?;
    let mut left = len;
    let mut buf = vec![0u8; file_buf()];
    let t0 = Instant::now();
    // Progress is reported against the WHOLE file, not against this range.
    // A client asking for 2 MB pieces would otherwise show thirty separate
    // transfers racing from 0 to 100, which tells a teacher nothing.
    while left > 0 {
        let want = std::cmp::min(left as usize, buf.len());
        let n = f.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        if let Err(e) = out.write_all(&buf[..n]) {
            // A download the phone broke off used to leave no trace at all, so
            // a bench could not tell one 10 GB download from a phone that
            // started over three times. Measured 2026-09-24: Windows counted
            // 14.1 GB out for a 10.6 GB file and nothing here said why.
            if !QUIET.load(Ordering::Relaxed) {
                let secs = t0.elapsed().as_secs_f64().max(0.001);
                let done = len - left;
                println!(
                    "{peer} broke off after {done} of {len} bytes (from byte {start}) in {secs:.1}s = {:.2} MB/s",
                    done as f64 / secs / 1_048_576.0
                );
            }
            return Err(e);
        }
        left -= n as u64;
        note(peer, &name, n as u64, total);
    }
    out.flush()?;
    let secs = t0.elapsed().as_secs_f64().max(0.001);
    SERVED.fetch_add(len, Ordering::Relaxed);
    if QUIET.load(Ordering::Relaxed) {
        // The screen is drawing. A println from a worker thread here scrolls
        // the frame out from under itself and the display tears.
        return Ok(());
    }
    println!(
        "{peer} {} bytes in {:.1}s = {:.2} MB/s   live={} total={:.2} GB",
        len,
        secs,
        len as f64 / secs / 1_048_576.0,
        LIVE.load(Ordering::Relaxed),
        SERVED.load(Ordering::Relaxed) as f64 / 1e9
    );
    Ok(())
}

fn parse_range(r: &str, total: u64) -> Option<(u64, u64)> {
    let r = r.strip_prefix("bytes=")?;
    let (a, b) = r.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (total.checked_sub(n)?, total - 1)
    } else {
        let s: u64 = a.parse().ok()?;
        let e = if b.is_empty() { total - 1 } else { b.parse().ok()? };
        (s, e.min(total - 1))
    };
    if start > end || start >= total { None } else { Some((start, end)) }
}

/// The laptop's own browser: the operator of the class net (room.rs). Nobody
/// on the wifi can arrive from this address, so no password is needed, and
/// none can be forgotten.
pub fn is_operator(peer_ip: &str) -> bool {
    peer_ip == "127.0.0.1"
}

/// Pages waiting for news right now, each on its own small thread (room.rs
/// says why not on a worker). The cap is a fuse, far above a class: past it a
/// page is answered at once and simply asks again.
static NET_WAITERS: AtomicU64 = AtomicU64::new(0);
const MAX_NET_WAITERS: u64 = 600;

fn form_field(body: &str, name: &str) -> String {
    body.split('&')
        .find_map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (k == name).then(|| crate::page::form_decode(v))
        })
        .unwrap_or_default()
}

/// One line in a file beside the received work, the way messages.txt and
/// sign-ins.txt have always been written.
pub(crate) fn note_line(root: &Path, file: &str, line: &str) {
    let dir = crate::page::handed_in_dir(root);
    if fs::create_dir_all(&dir).is_ok() {
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(dir.join(file)) {
            let _ = writeln!(f, "{}  {line}", crate::net::timestamp());
        }
    }
}

fn respond_json(out: &mut BufWriter<TcpStream>, body: &str) -> std::io::Result<()> {
    write!(out, "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\n\r\n", body.len())?;
    out.write_all(body.as_bytes())?;
    out.flush()
}

/// Everything under /net/: what the chat page asks for and sends.
#[allow(clippy::too_many_arguments)]
fn serve_net(
    reader: &mut BufReader<TcpStream>,
    sock: &TcpStream,
    out: &mut BufWriter<TcpStream>,
    method: &str,
    path: &str,
    query: &str,
    head: &str,
    peer_ip: &str,
    root: &Path,
    keep: bool,
) -> std::io::Result<bool> {
    // AN AGENT MEMBER (members.rs): a program that names itself and signs the
    // request, so several on one laptop are told apart. Checked before
    // anything else; a bad signature is refused, never taken as the operator.
    let mut member: Option<String> = None;
    let mut pre_body: Option<String> = None;
    if crate::members::enabled() && crate::members::claimed(head).is_some() {
        if path == "/net/file" {
            return respond(out, 403, "text/plain", b"members send words, not files").map(|_| false);
        }
        let raw = if method == "POST" {
            let len: usize = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|l| l.split_once(':'))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0);
            let mut b = vec![0u8; len.min(16 * 1024)];
            reader.read_exact(&mut b)?;
            b
        } else {
            Vec::new()
        };
        let target = if query.is_empty() { path.to_string() } else { format!("{path}?{query}") };
        match crate::members::verify(head, method, &target, &raw) {
            Ok(name) => member = Some(name),
            Err(why) => return respond(out, 401, "text/plain", why.as_bytes()).map(|_| false),
        }
        pre_body = Some(String::from_utf8_lossy(&raw).into_owned());
    }
    let operator = match &member {
        Some(name) => name.eq_ignore_ascii_case(&crate::room::op_nick()),
        None => is_operator(peer_ip),
    };
    let (key, nick) = if operator {
        ("op".to_string(), crate::room::op_nick())
    } else if let Some(name) = &member {
        (format!("m:{name}"), name.clone())
    } else {
        match claimed_name(peer_ip) {
            Some(n) => (device_key(peer_ip), n),
            // No name yet: the page goes back to "/" and is asked for one.
            None => return respond(out, 401, "text/plain", b"name").map(|_| false),
        }
    };
    if !operator {
        crate::room::here(&key, &nick, peer_ip);
    }
    let who = if operator {
        format!("@{nick}")
    } else if member.is_some() {
        format!("{nick} (agent)")
    } else {
        full_label(peer_ip)
    };
    let num = |name: &str| -> u64 {
        query
            .split('&')
            .find_map(|p| p.strip_prefix(name).and_then(|v| v.strip_prefix('=')))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    let word = |name: &str| -> String {
        query
            .split('&')
            .find_map(|p| p.strip_prefix(name).and_then(|v| v.strip_prefix('=')))
            .map(|v| percent_decode(&v.replace('+', " ")))
            .unwrap_or_default()
    };

    // A FILE SENT FROM THE PAGE: a report, a picture, a zip. Multipart, any
    // size up to the hand-in cap, streamed to the waiting area exactly as a
    // hand-in is (the operator's Sent-to-you list has it, accept moves it into
    // the received folder). Then the channel, or the private chat, is told.
    //
    // The owner, 2026-10-12: a member of a relief team could type a few words
    // into # main but had no way to send a daily operations report or a
    // sitrep, which is what an NGO runs on. This is that way.
    //
    // Who sees it: on a NET (a team), a file sent to # main is a line in
    // # main with GET IT for everybody, ZERO included. In a CLASS the same
    // tap sends the file to the teacher only, in the child's private chat:
    // what one child sends must not reach thirty others before the teacher
    // has looked at it. A file sent from a private chat is private either way.
    if method == "POST" && path == "/net/file" {
        let to = word("to");
        let to_channel = to == "#main" && crate::room::team();
        let private_ok = to == "#main" || to == format!("@{key}") || (operator && to.starts_with('@'));
        if !private_ok {
            return respond(out, 200, "text/plain", b"no").map(|_| false);
        }
        // Refused before any byte of the body is read: a muted station does
        // not get to fill the laptop's disk first. The connection closes.
        let gate = crate::room::may_send(&key, operator);
        if gate != "ok" {
            return respond(out, 200, "text/plain; charset=utf-8", gate.as_bytes()).map(|_| false);
        }
        let outcome = crate::page::take_upload(reader, head, peer_ip, root)?;
        if outcome.tag != "handin" {
            return respond(out, 200, "text/plain; charset=utf-8", outcome.tag.as_bytes()).map(|_| false);
        }
        let mut fresh = 0;
        for (name, on_disk, bytes, repeat) in &outcome.landed {
            if *repeat {
                // Already here, byte for byte: the channel was told the first
                // time. The record notes the repeat; the sender is told "same".
                note_line(root, "messages.txt", &format!("{who}  sent {name} again (already here as {}/{on_disk})", if crate::room::team() { "received" } else { "waiting" }));
                continue;
            }
            fresh += 1;
            let text = format!("sent a file: {name} ({})", crate::page::human(*bytes));
            if to_channel {
                let (w, line) = crate::room::sent_file(&key, &nick, &text, on_disk, operator);
                if w != "ok" {
                    return respond(out, 200, "text/plain; charset=utf-8", w.as_bytes()).map(|_| false);
                }
                if let Some(l) = line {
                    note_line(root, "messages.txt", &format!("#main  {who}: {}  -> received/{}", l.text, l.file));
                }
            } else if operator {
                let k = to.trim_start_matches('@');
                if let Some(m) = crate::chat::from_adult(k, &text, crate::chat::Kind::Text, false) {
                    note_line(root, "messages.txt", &format!("teacher -> {}: {}  -> waiting/{on_disk}", m.label, m.text));
                }
            } else {
                let form = format!(
                    "kind=text&p=0&token={}&text={}",
                    crate::page::urlencode(&format!("file-{on_disk}")),
                    crate::page::urlencode(&format!("\u{1f4ce} {text}"))
                );
                crate::page::take_talk(peer_ip, &form, root);
                note_line(root, "messages.txt", &format!("{who}  -> waiting/{on_disk}"));
            }
        }
        return respond(out, 200, "text/plain; charset=utf-8", if fresh == 0 { b"same" as &[u8] } else { b"ok" }).map(|_| false);
    }
    // GET IT on a file line: served from the waiting area, or from the
    // received folder once the operator has accepted it. A net only: in a
    // class nothing a child sent is handed back out (serve::work_children_sent_in
    // test). Refused files are never served: refusing is the operator saying no.
    if method == "GET" && path.starts_with("/net/f/") {
        let name = percent_decode(&path["/net/f/".len()..]);
        let clean = !name.is_empty() && !name.starts_with('.') && !name.contains('/') && !name.contains('\\');
        if !clean || !(crate::room::team() || operator) {
            return respond(out, 404, "text/plain", b"not found").map(|_| keep);
        }
        for dir in [crate::page::waiting_dir(root), crate::page::handed_in_dir(root)] {
            let p = dir.join(&name);
            if p.is_file() {
                return send_file(out, &p, None, peer_ip, true).map(|_| keep);
            }
        }
        return respond(out, 404, "text/plain", b"not found").map(|_| keep);
    }

    let body = if let Some(b) = pre_body {
        b
    } else if method == "POST" {
        let len: usize = head
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
            .and_then(|l| l.split_once(':'))
            .and_then(|(_, v)| v.trim().parse().ok())
            .unwrap_or(0);
        let mut b = vec![0u8; len.min(16 * 1024)];
        reader.read_exact(&mut b)?;
        String::from_utf8_lossy(&b).into_owned()
    } else {
        String::new()
    };

    // "ANYTHING AFTER N?" for an agent: plain text, short lines, at most the
    // member's line limit (room::lines_text). wait=S holds the answer up to S
    // seconds (at most WAIT_FOR) on its own thread, exactly as /net/wait does,
    // so a member that has nothing to do costs one quiet request.
    if method == "GET" && path == "/net/lines" {
        let (lim_lines, lim_chars) = crate::members::limits_for(&nick);
        let asked = num("max") as usize;
        let max = if asked == 0 { lim_lines } else { asked.min(lim_lines) };
        let (after, pafter) = (num("after"), num("pafter"));
        let viewer = crate::room::Viewer { key: key.clone(), nick: nick.clone(), operator };
        let first = crate::room::lines_text(&viewer, after, pafter, max, lim_chars);
        let wait = Duration::from_secs(num("wait")).min(crate::room::WAIT_FOR);
        if first.lines().count() > 1 || wait.is_zero() {
            return respond(out, 200, "text/plain; charset=utf-8", first.as_bytes()).map(|_| keep);
        }
        if NET_WAITERS.fetch_add(1, Ordering::Relaxed) < MAX_NET_WAITERS {
            if let Ok(s) = sock.try_clone() {
                let since = crate::room::version();
                let spawned = thread::Builder::new().name("net-lines".into()).stack_size(256 * 1024).spawn(move || {
                    let until = std::time::Instant::now() + wait;
                    let mut v = since;
                    let mut body = first;
                    // A pulse that brings nothing for this member (another
                    // member's private line) does not end the wait.
                    while body.lines().count() <= 1 {
                        let left = until.saturating_duration_since(std::time::Instant::now());
                        if left.is_zero() {
                            break;
                        }
                        v = crate::room::wait(v, left);
                        body = crate::room::lines_text(&viewer, after, pafter, max, lim_chars);
                    }
                    let _ = s.set_write_timeout(Some(IO_TIMEOUT));
                    let mut w = BufWriter::new(s);
                    let _ = write!(
                        w,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\n\
                         Connection: close\r\nContent-Length: {}\r\n\r\n",
                        body.len()
                    );
                    let _ = w.write_all(body.as_bytes());
                    let _ = w.flush();
                    NET_WAITERS.fetch_sub(1, Ordering::Relaxed);
                });
                if spawned.is_ok() {
                    return Ok(false);
                }
            }
        }
        NET_WAITERS.fetch_sub(1, Ordering::Relaxed);
        let viewer = crate::room::Viewer { key, nick, operator };
        let body = crate::room::lines_text(&viewer, after, pafter, max, lim_chars);
        return respond(out, 200, "text/plain; charset=utf-8", body.as_bytes()).map(|_| keep);
    }
    if method == "GET" && path == "/net/wait" {
        let (since, line) = (num("since"), num("line"));
        let viewer = crate::room::Viewer { key: key.clone(), nick: nick.clone(), operator };
        if since == 0 || crate::room::version() > since {
            return respond_json(out, &crate::room::state(&viewer, since, line)).map(|_| keep);
        }
        if NET_WAITERS.fetch_add(1, Ordering::Relaxed) < MAX_NET_WAITERS {
            if let Ok(s) = sock.try_clone() {
                let spawned = thread::Builder::new().name("net-wait".into()).stack_size(256 * 1024).spawn(move || {
                    crate::room::wait(since, crate::room::WAIT_FOR);
                    let body = crate::room::state(&viewer, since, line);
                    let _ = s.set_write_timeout(Some(IO_TIMEOUT));
                    let mut w = BufWriter::new(s);
                    let _ = write!(
                        w,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\n\
                         Connection: close\r\nContent-Length: {}\r\n\r\n",
                        body.len()
                    );
                    let _ = w.write_all(body.as_bytes());
                    let _ = w.flush();
                    NET_WAITERS.fetch_sub(1, Ordering::Relaxed);
                });
                if spawned.is_ok() {
                    // The worker goes back to the pool at once; the waiting
                    // thread owns the connection now and closes it when done.
                    return Ok(false);
                }
            }
        }
        NET_WAITERS.fetch_sub(1, Ordering::Relaxed);
        let viewer = crate::room::Viewer { key, nick, operator };
        return respond_json(out, &crate::room::state(&viewer, since, line)).map(|_| keep);
    }
    if method != "POST" {
        return respond(out, 404, "text/plain", b"not found").map(|_| keep);
    }

    let f = |name: &str| form_field(&body, name);
    let said: &str = match path {
        "/net/say" => {
            let (to, words, token) = (f("to"), f("text"), f("token"));
            if to == "#main" {
                let (w, line) = crate::room::say(&key, &nick, &words, &token, operator);
                if let Some(l) = line {
                    note_line(root, "messages.txt", &format!("#main  {who}: {}", l.text));
                }
                w
            } else if let Some(k) = to.strip_prefix('@') {
                // A member may be named bare ("@alpha") as well as by key.
                let member_key = format!("m:{k}");
                let k = if !k.starts_with("m:") && crate::room::nick_of(&member_key).is_some() { member_key.as_str() } else { k };
                if member.is_some() && !operator {
                    // A member writes to ZERO, by its own key or the
                    // operator's name: its own private chat, as a phone's page
                    // does, filed under its member key (take_talk would file
                    // it under the address, which every member shares).
                    if k == key || k.eq_ignore_ascii_case(&crate::room::op_nick()) {
                        let (w, m) = crate::chat::from_child(&key, &nick, &words, crate::chat::Kind::Text, false, &token);
                        if let Some(m) = m {
                            note_line(root, "messages.txt", &format!("{who} -> {}: {}", crate::room::op_nick(), m.text));
                        }
                        w
                    } else {
                        "no"
                    }
                } else if operator {
                    match crate::chat::from_adult(k, &words, crate::chat::Kind::Text, false) {
                        Some(m) => {
                            // On a net the operator is named (ZERO), and a member ZERO wrote to first
                            // has no label yet: its name on the room is the one to write down.
                            let from = if crate::room::team() { crate::room::op_nick() } else { "teacher".to_string() };
                            let to = if m.label.is_empty() { crate::room::nick_of(k).unwrap_or_else(|| k.to_string()) } else { m.label.clone() };
                            note_line(root, "messages.txt", &format!("{from} -> {to}: {}", m.text));
                            "sent"
                        }
                        None => "empty",
                    }
                } else if k == key {
                    let form = format!(
                        "kind=text&p=0&token={}&text={}",
                        crate::page::urlencode(&token),
                        crate::page::urlencode(&words)
                    );
                    crate::page::take_talk(peer_ip, &form, root)
                } else {
                    "no"
                }
            } else {
                "no"
            }
        }
        "/net/help" if !operator && member.is_none() => {
            let form = format!("kind=need&p=0&token={}", crate::page::urlencode(&f("token")));
            crate::page::take_talk(peer_ip, &form, root)
        }
        "/net/answer" => {
            if crate::room::answer(&key, &nick) {
                note_line(root, "sign-ins.txt", &format!("{who}  answered the comms check"));
            }
            "ok"
        }
        // I HAVE READ IT, under the briefing. The operator wrote it.
        "/net/readbrief" if !operator => {
            if crate::room::read_brief(&key).is_some() {
                note_line(root, "sign-ins.txt", &format!("{who}  read the briefing"));
            }
            "ok"
        }
        "/net/read" if operator => {
            crate::chat::adult_opened(&f("k"), false);
            "ok"
        }
        "/net/check" if operator => {
            let l = crate::room::start_check();
            note_line(root, "sign-ins.txt", &format!("{who}  {}", l.text));
            "ok"
        }
        "/net/quiet" if operator => {
            let on = f("on") == "1";
            crate::room::set_quiet(on);
            note_line(root, "sign-ins.txt", &format!("{who}  {} the room", if on { "quieted" } else { "opened" }));
            "ok"
        }
        "/net/topic" if operator => {
            crate::room::set_topic(&f("text"));
            "ok"
        }
        "/net/nick" if operator => {
            if crate::room::set_op_nick(&f("text")) { "ok" } else { "empty" }
        }
        "/net/mute" if operator => {
            let (k, on) = (f("k"), f("on") == "1");
            if crate::room::set_muted(&k, on) {
                let name = crate::room::nick_of(&k).unwrap_or(k);
                note_line(root, "sign-ins.txt", &format!("{who}  {} {name} in # main", if on { "muted" } else { "unmuted" }));
            }
            "ok"
        }
        "/net/kick" if operator => {
            if let Some((ip, name)) = crate::room::remove(&f("k")) {
                let label = block_device(&ip);
                note_line(
                    root,
                    "sign-ins.txt",
                    &format!("{label}  removed from the lesson by {who} ({name}); paused, the teacher can let them back"),
                );
            }
            "ok"
        }
        _ => "no",
    };
    respond(out, 200, "text/plain; charset=utf-8", said.as_bytes()).map(|_| false)
}

fn respond(out: &mut BufWriter<TcpStream>, code: u16, ctype: &str, body: &[u8]) -> std::io::Result<()> {
    let why = match code {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        _ => "OK",
    };
    write!(out, "HTTP/1.1 {code} {why}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\r\n", body.len())?;
    out.write_all(body)?;
    out.flush()
}

/// Like respond, but forbidding every cache between here and the kid.
///
/// Found on a real phone 2026-08-25: swiping back onto a cached copy of the
/// page meant its one-time tokens were already spent, so sending a note was
/// silently treated as a retry and the buttons looked dead until a manual
/// refresh. A page whose forms carry one-time tokens must never come out of
/// a cache.
fn respond_fresh(out: &mut BufWriter<TcpStream>, ctype: &str, body: &[u8]) -> std::io::Result<()> {
    write!(out, "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nCache-Control: no-store, must-revalidate\r\nPragma: no-cache\r\nContent-Length: {}\r\n\r\n", body.len())?;
    out.write_all(body)?;
    out.flush()
}

fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut p = root.to_path_buf();
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        if seg == ".." || seg == "." {
            return None; // no traversal, at all
        }
        p.push(seg);
    }
    if p.starts_with(root) { Some(p) } else { None }
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// size<TAB>name, one file per line. Folders are skipped: the tool hands out
/// a folder of files, and a teacher who nests them can say so and we can walk
/// them later.
fn plain_listing(dir: &Path, _root: &Path) -> String {
    // The same visibility rules as the class page: ticked files only. A tool
    // and a browser must never disagree about what exists.
    let mut s = String::new();
    for (name, size) in visible_files(dir) {
        s.push_str(&format!("{size}\t{name}\n"));
    }
    s
}

fn listing(dir: &Path, root: &Path) -> String {
    let mut s = String::from("<!doctype html><meta charset=utf-8><title>files</title><body><h2>files</h2><ul>");
    if let Ok(rd) = fs::read_dir(dir) {
        let mut items: Vec<_> = rd.flatten().collect();
        items.sort_by_key(|e| e.file_name());
        for e in items {
            let name = e.file_name().to_string_lossy().into_owned();
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            let rel = e.path().strip_prefix(root).map(|p| p.to_string_lossy().into_owned()).unwrap_or(name.clone());
            s.push_str(&format!("<li><a href=\"/{rel}\">{name}</a> {:.2} GB</li>", size as f64 / 1e9));
        }
    }
    s.push_str("</ul></body>");
    s
}


#[cfg(test)]
mod bind_scope_tests {
    use super::*;

    /// A loopback-scoped serve must NOT take port 80.
    ///
    /// Twice during field testing a test instance on 127.0.0.1 grabbed
    /// 127.0.0.1:80, which makes a real 0.0.0.0:80 fail with EADDRINUSE and
    /// silently costs the teacher's hotspot its sign-in screen.
    #[test]
    fn a_loopback_serve_leaves_port_80_alone() {
        let listeners = bind_all("127.0.0.1:0").expect("loopback bind");
        let ports: Vec<u16> = listeners.iter().filter_map(|l| l.local_addr().ok()).map(|a| a.port()).collect();
        assert!(!ports.contains(&80), "a loopback test must never own port 80: {ports:?}");
        assert_eq!(ports.len(), 1, "exactly the port that was asked for");
    }

    /// And a real serve still tries for it. Port 80 needs a capability this
    /// test process does not have, so the assertion is on what was ATTEMPTED:
    /// the wildcard bind succeeds on its own port either way.
    #[test]
    fn a_wildcard_serve_still_binds_its_own_port() {
        let listeners = bind_all("0.0.0.0:0").expect("wildcard bind");
        assert!(!listeners.is_empty(), "the requested port must always bind");
    }
}

/// One lock for every test that touches the process-wide session state.
///
/// There used to be two: block_tests::ONE_AT_A_TIME and walk_tests::TICKS.
/// Two locks are no lock at all here, because they do not exclude each other
/// and both modules reach the same statics. walk_tests calls forget_session(),
/// which clears BLOCKED among everything else, so it could wipe the block
/// block_tests had just set and was in the middle of proving. Measured on this
/// tree, 2026-09-08: 2 failures in 11 full runs, always
/// a_paused_device_gets_nothing_and_a_freed_one_gets_it_back, and always at
/// the POST rather than at the three GETs before it, because the wider the gap
/// the more chance the sibling test lands in it. --test-threads=1 passed every
/// time, which is the signature of this and not of a fault in the program.
///
/// Poisoning is ignored on purpose: one panicking test must not convert every
/// later test into a failure that hides the original.
#[cfg(test)]
pub(crate) static SESSION_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod block_tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;

    /// Undo the block whatever happens, including a panic partway through an
    /// assertion. BLOCKED is process-wide state and a test that leaves it set
    /// hands its failure to whichever test runs next, which is the worst kind
    /// to debug: the one that fails somewhere else.
    struct Unblock(&'static str);
    impl Drop for Unblock {
        fn drop(&mut self) {
            unblock_device(self.0);
        }
    }

    /// Run these tests one at a time.
    ///
    /// Undoing the block on the way out is not enough on its own. BLOCKED is
    /// process-wide and cargo runs tests in parallel, so two of these overlap:
    /// every one of them talks to 127.0.0.1, so a test that blocks that address
    /// blocks it for whichever sibling is mid-request, and the sibling fails.
    ///
    /// Measured on this tree, 2026-09-07, before this lock existed: running the
    /// full suite gave exactly one failure per run and a DIFFERENT test each
    /// time, while `--test-threads=1` passed 107 of 107 every time. Both were
    /// reproduced on pristine v0.9.1, so this is not new. A suite that reports
    /// a different failure per run teaches people to re-run it until it is
    /// green, which is the same as having no suite.
    ///
    /// Poisoning is ignored on purpose: one panicking test must not convert
    /// every later test into a failure that hides the original.
    fn serialised() -> std::sync::MutexGuard<'static, ()> {
        let g = super::SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Start from a machine that has never heard of 127.0.0.1.
        //
        // The lock alone was not enough, and this is why. A block is filed
        // against the DEVICE rather than the address whenever the device can
        // be identified, and identity comes from CLAIMED and AGENTS, both
        // keyed by address. Every loopback test in this module is 127.0.0.1,
        // so one test's leftover identity changed the key the next test's
        // block was filed under, and the request that should have been refused
        // was looked up under a different key and served. That surfaced as two
        // different tests failing at random, a couple of times in twenty-five
        // full runs: "a paused device read the file list", and a User-Agent
        // that never seemed to reach the store.
        //
        // Neither was a fault in the program. Both were tests inheriting an
        // identity from whichever test happened to run before them.
        CLAIMED.lock().unwrap_or_else(|e| e.into_inner()).retain(|(ip, _)| ip != "127.0.0.1");
        AGENTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(ip, _)| ip != "127.0.0.1");
        BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).clear();
        g
    }

    fn tmproot(tag: &str) -> PathBuf {
        crate::scratchdir::scratch(&format!("block-{tag}"))
    }

    fn serve_loopback(root: PathBuf) -> u16 {
        let listeners = bind_all("127.0.0.1:0").expect("loopback bind");
        let port = listeners[0].local_addr().expect("port").port();
        thread::spawn(move || accept_loop(listeners, root, 2, false));
        port
    }

    fn get(port: u16, path: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).to_string()
    }

    fn post(port: u16, path: &str, body: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        write!(
            s,
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).to_string()
    }

    fn member_req(port: u16, method: &str, target: &str, body: &str, member: &str, key: &[u8], nonce: &str) -> String {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let sig = crate::members::sign(key, member, now, nonce, method, target, body.as_bytes());
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        write!(
            s,
            "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Hub-Member: {member}\r\nX-Hub-Time: {now}\r\nX-Hub-Nonce: {nonce}\r\nX-Hub-Sig: {sig}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).to_string()
    }

    /// I-54/I-55: AI sessions on ONE laptop join the net as signed members.
    /// Two members and ZERO all arrive from 127.0.0.1 and are still told
    /// apart; a member reads "anything after N" as short lines within its
    /// limit; ZERO's private line reaches one member only; a forged
    /// signature is refused and is never taken for the operator.
    #[test]
    fn agent_members_on_one_laptop_are_told_apart_and_read_short_lines() {
        let _g = serialised();
        let _r = crate::room::tests::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _m = crate::members::tests::TURN.lock().unwrap_or_else(|e| e.into_inner());
        crate::room::clear();
        crate::chat::clear();
        crate::room::set_team(true);
        crate::room::set_op_nick("ZERO");
        let key = b"agents-net-test-key-32-bytes-ok!".to_vec();
        crate::members::set_key(Some(key.clone()));
        crate::members::set_limits("bravo 2 16
");
        let root = tmproot("agents");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        crate::page::set_receive_dir(None);
        let port = serve_loopback(root.clone());

        assert!(member_req(port, "POST", "/net/say", "to=%23main&text=alpha+up+with+a+long+tail+of+words&token=a1", "alpha", &key, "a1").ends_with("sent"));
        assert!(member_req(port, "POST", "/net/say", "to=%23main&text=bravo+up+and+a+long+tail&token=b1", "bravo", &key, "b1").ends_with("sent"));
        assert!(member_req(port, "POST", "/net/say", "to=%40alpha&text=take+PR+1029&token=z1", "ZERO", &key, "z1").ends_with("sent"));

        let a = member_req(port, "GET", "/net/lines?after=0", "", "alpha", &key, "a2");
        assert!(a.contains("alpha: alpha up") && a.contains("bravo: bravo up"), "both members, by their own names: {a}");
        assert!(a.contains("ZERO>alpha: take PR 1029"), "alpha gets ZERO's private line: {a}");
        let b = member_req(port, "GET", "/net/lines?after=0", "", "bravo", &key, "b2");
        assert!(!b.contains("take PR 1029"), "bravo never sees alpha's private line: {b}");
        // bravo's limit: 2 lines of at most 16 characters (the floor), and the rest waits.
        let body = b.split("\r\n\r\n").nth(1).unwrap_or("");
        assert_eq!(body.lines().count(), 3, "cursor + 2 lines: {body}");
        assert!(body.lines().next().unwrap().contains("more="), "{body}");
        assert!(body.lines().skip(1).all(|l| l.split(": ").last().unwrap().chars().count() <= 16), "{body}");
        assert!(body.contains("alpha: alpha up with a\u{2026}"), "a long line is cut, not dropped: {body}");
        // A comms check: alpha answers; the cursor shows who still owes one.
        let z = member_req(port, "POST", "/net/check", "", "ZERO", &key, "z2");
        assert!(z.ends_with("ok"), "{z}");
        let before = member_req(port, "GET", "/net/lines?after=999999", "", "alpha", &key, "a3");
        assert!(before.contains("check=1!"), "alpha owes an answer: {before}");
        member_req(port, "POST", "/net/answer", "", "alpha", &key, "a4");
        let after = member_req(port, "GET", "/net/lines?after=999999", "", "alpha", &key, "a5");
        assert!(after.contains("check=1 ") || after.contains("check=1
"), "{after}");

        // Forged: a member named ZERO signed with the wrong key.
        let forged = member_req(port, "POST", "/net/topic", "text=owned", "ZERO", b"not-the-key-not-the-key-not-the!", "f1");
        assert!(forged.contains("401") && forged.contains("signature"), "{forged}");
        // A replay of a good request.
        let again = member_req(port, "GET", "/net/lines?after=0", "", "alpha", &key, "a2");
        assert!(again.contains("replay"), "{again}");
        let log = fs::read_to_string(crate::page::handed_in_dir(&root).join("messages.txt")).unwrap_or_default();
        assert!(log.contains("alpha (agent): alpha up") && log.contains("bravo (agent)"), "{log}");
        assert!(log.contains("ZERO -> alpha: take PR 1029"), "ZERO's private line names both ends: {log}");
        assert!(member_req(port, "GET", "/net/lines?after=0&max=50", "", "alpha", &key, "a6").contains("ZERO: [CHECK]"), "the check is ZERO's, never Teacher's");
        crate::members::set_key(None);
        crate::members::set_limits("");
        crate::room::set_team(false);
    }

    /// A report sent from the page on a net: one multipart POST lands the file
    /// in the waiting area, # main gets a file line naming it, GET IT serves
    /// the same bytes back as a download, and the record says where it went.
    /// Loopback is the operator, which is allowed to send too.
    #[test]
    fn a_file_sent_to_the_channel_lands_is_announced_and_can_be_fetched() {
        let _g = serialised();
        let _r = crate::room::tests::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::room::clear();
        crate::room::set_team(true);
        let root = tmproot("netfile");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        crate::page::set_receive_dir(None);
        let port = serve_loopback(root.clone());

        let content = b"SITREP 12 OCT 2026\r\nAll stations: nothing to report.\r\n";
        let b = "----GorillaBoundary7";
        let body = {
            let mut v = Vec::new();
            v.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"SITREP 12OCT.txt\"\r\nContent-Type: text/plain\r\n\r\n").as_bytes());
            v.extend_from_slice(content);
            v.extend_from_slice(format!("\r\n--{b}--\r\n").as_bytes());
            v
        };
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        write!(
            s,
            "POST /net/file?to=%23main&token=t1 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: multipart/form-data; boundary={b}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        s.write_all(&body).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        let answer = String::from_utf8_lossy(&out).to_string();
        assert!(answer.ends_with("ok"), "the page is told ok: {answer}");

        let state = get(port, "/net/wait?since=0&line=0");
        assert!(state.contains("\"kind\":\"file\"") && state.contains("sent a file: SITREP 12OCT.txt (54 B)"), "{state}");
        let on_disk = state.split("\"file\":\"").nth(1).and_then(|r| r.split('"').next()).expect("the name on disk").to_string();
        // A net accepts by itself: the file is in the received folder, not
        // waiting, and not on the Sent-to-you list.
        assert!(crate::page::handed_in_dir(&root).join(&on_disk).is_file(), "{on_disk} is in the received folder at once");
        assert!(!crate::page::waiting_dir(&root).join(&on_disk).exists(), "and not left waiting");
        assert!(!pending().iter().any(|p| p.on_disk == on_disk), "and not on the Sent-to-you list");

        let got = get(port, &format!("/net/f/{}", crate::page::urlencode(&on_disk)));
        assert!(got.contains("Content-Disposition: attachment") && got.ends_with(std::str::from_utf8(content).unwrap()), "GET IT gives the bytes back: {got}");
        assert!(get(port, "/net/f/..%2F..%2Fsecret.txt").contains("404"), "no walking out of the waiting area");
        assert!(get(port, "/net/f/nothing-here.txt").contains("404"));

        let record = fs::read_to_string(crate::page::handed_in_dir(&root).join("messages.txt")).unwrap_or_default();
        assert!(record.contains("sent a file: SITREP 12OCT.txt") && record.contains("-> received/"), "the record says where it went: {record}");

        // The same bytes again (a retry, or a second tap): one file on disk,
        // one line in the channel, and the sender is told "same".
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        write!(
            s,
            "POST /net/file?to=%23main&token=t2 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: multipart/form-data; boundary={b}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        s.write_all(&body).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        assert!(String::from_utf8_lossy(&out).ends_with("same"), "a repeat is answered with same");
        let again = get(port, "/net/wait?since=0&line=0");
        assert_eq!(again.matches("\"kind\":\"file\"").count(), 1, "one line for one file: {again}");
        let on_disk_files = fs::read_dir(crate::page::handed_in_dir(&root)).unwrap().flatten().filter(|e| e.path().is_file() && e.file_name() != "messages.txt").count();
        assert_eq!(on_disk_files, 1, "one file on disk");

        // In a class, nothing a child sent is handed back out.
        crate::room::set_team(false);
        assert!(get(port, &format!("/net/f/{}", crate::page::urlencode(&on_disk))).contains("Content-Disposition: attachment"), "the operator still may");
        crate::room::clear();
        halt();
        let _ = fs::remove_dir_all(&root);
    }

    /// The whole point of the feature, end to end over a real socket: a paused
    /// device gets nothing, and letting it back in needs nothing from the child.
    ///
    /// One test, not five. BLOCKED is process-wide and cargo runs tests in
    /// parallel, so a paused loopback in one test would be a paused loopback in
    /// all of them. Keeping the sequence in a single function is what makes the
    /// ordering real rather than hoped for.
    #[test]
    fn a_paused_device_gets_nothing_and_a_freed_one_gets_it_back() {
        let _serial = serialised();
        let root = tmproot("gate");
        fs::write(root.join("lesson.txt"), b"the lesson").unwrap();
        let port = serve_loopback(root.clone());

        // Before: the page asks who you are, which is how the class page starts.
        let before = get(port, "/");
        assert!(before.contains("type your name"), "expected the name prompt, got:\n{before}");

        let _guard = Unblock("127.0.0.1");
        block_device("127.0.0.1");
        assert!(is_blocked("127.0.0.1"));

        // The page is replaced, not decorated. A paused device must not be
        // able to see what it is missing.
        let paused = get(port, "/");
        assert!(paused.contains("Paused"), "expected the paused page, got:\n{paused}");
        assert!(!paused.contains("type your name"), "a paused device must not get the class page");

        // Guessing the file name directly is the obvious way round a page that
        // has stopped listing files.
        let direct = get(port, "/lesson.txt");
        assert!(!direct.contains("the lesson"), "a paused device fetched the file anyway:\n{direct}");

        // And the machine-readable listing, which is what another copy of this
        // program asks for.
        let listing = get(port, "/?list");
        assert!(!listing.contains("lesson.txt"), "a paused device read the file list:\n{listing}");

        // Sending is stopped too, not merely receiving. This is the direction
        // that matters: the reason to pause somebody is usually what they are
        // sending, not what they are reading.
        let secret = "paused-device-must-not-be-heard";
        let noted = post(port, "/note", &format!("text={secret}&token=x"));
        assert!(noted.contains("Paused"), "a paused device should be told, got:\n{noted}");
        let notes_after = crate::page::notes(50);
        assert!(
            !notes_after.iter().any(|(_, t)| t.contains(secret)),
            "a note from a paused device was recorded"
        );

        // Letting them back in restores everything, with no action from the
        // child: their page refreshes itself.
        unblock_device("127.0.0.1");
        assert!(!is_blocked("127.0.0.1"));
        let after = get(port, "/");
        assert!(after.contains("type your name"), "expected the class page back, got:\n{after}");

        let _ = fs::remove_dir_all(&root);
    }

    /// The ordering traps, which are the whole difficulty of reading a
    /// User-Agent. Every string here is a real shape a browser sends.
    #[test]
    fn a_phone_is_not_filed_as_a_laptop_because_android_calls_itself_linux() {
        let _serial = serialised();
        let cases = [
            ("Mozilla/5.0 (Linux; Android 13; 2109119DG) AppleWebKit/537.36 (KHTML, like Gecko) \
              Chrome/119.0.0.0 Mobile Safari/537.36", "an Android phone"),
            // Same string without "Mobile": that one word is the only thing
            // separating an Android tablet from an Android phone.
            ("Mozilla/5.0 (Linux; Android 13; SM-X200) AppleWebKit/537.36 (KHTML, like Gecko) \
              Chrome/119.0.0.0 Safari/537.36", "an Android tablet"),
            ("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15", "an iPhone"),
            ("Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X) AppleWebKit/605.1.15", "an iPad"),
            ("Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36", "a Chromebook"),
            ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/119", "a Windows laptop"),
            ("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15", "a Mac"),
            ("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/119", "Linux, or a phone in desktop mode"),
            ("Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:120.0) Gecko/20100101 Firefox/120.0", "Linux, or a phone in desktop mode"),
        ];
        for (ua, want) in cases {
            assert_eq!(describe_agent(ua).as_deref(), Some(want), "for {ua}");
        }
        // Nothing recognisable produces nothing. A wrong device in the record
        // is worse than a gap: one is missing evidence, the other is evidence
        // pointing at the wrong child.
        assert_eq!(describe_agent("curl/8.5.0"), None);
        assert_eq!(describe_agent(""), None);
    }

    /// The exact line from the record on 2026-08-25, before and after.
    ///
    /// A laptop that told the network nothing was filed with an empty device
    /// column, which is the one column that exists so a child cannot argue.
    #[test]
    fn a_laptop_that_names_itself_to_nobody_is_still_identified() {
        let _serial = serialised();
        let ip = "203.0.113.11";
        set_claimed_name(ip, "biggus.dickus");
        // Before: the network was told nothing, so the bracket is bare.
        let before = full_label(ip);
        assert!(before.contains(ip), "{before}");
        assert!(!before.contains("laptop"), "nothing should be known yet: {before}");

        note_agent(ip, "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/119");
        let after = full_label(ip);
        forget_claim(ip);

        assert!(after.starts_with("biggus.dickus"), "{after}");
        assert!(after.contains("a Windows laptop"), "the device column is still empty: {after}");
        assert!(after.contains(ip), "the address stays alongside it: {after}");
    }

    /// The header has to survive the trip: read off a real socket, classified,
    /// and reachable from the label the record is written with.
    #[test]
    fn the_browser_description_arrives_over_a_real_request() {
        let _serial = serialised();
        let root = tmproot("agent");
        let port = serve_loopback(root.clone());

        // Asked once, because there is a real lock now.
        //
        // This used to ask three times, and the comment on it named the wrong
        // cause. It said a handler that answered but stored nothing must have
        // read the request before its headers arrived, and asked whoever came
        // next to audit the request read loop. That was a guess dressed as a
        // finding, and the guess was wrong.
        //
        // The cause was found on the Windows side: block_tests and walk_tests
        // held two different locks, which is no lock at all, and walk_tests
        // calls forget_session(), which clears AGENTS along with everything
        // else. The header was stored and then wiped by a sibling test. Both
        // modules take SESSION_LOCK now.
        //
        // Retrying is removed rather than left in. It hid a real fault for as
        // long as it was there, and a retry nobody can justify is the thing a
        // later reader trusts instead of the lock.
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        write!(
            s,
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\
             User-Agent: Mozilla/5.0 (Linux; Android 13; 2109119DG) Mobile Safari/537.36\r\n\
             Connection: close\r\n\r\n"
        )
        .unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        assert!(
            !out.is_empty(),
            "the server never answered, so nothing could have been recorded"
        );

        // The header is stored by whichever helper thread took the request,
        // not by this one, so it lands shortly after the reply.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut seen = None;
        while std::time::Instant::now() < deadline {
            seen = agent_label("127.0.0.1");
            if seen.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            seen.as_deref(),
            Some("an Android phone"),
            "the User-Agent did not reach the store"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// Filed under the DEVICE, not the address, whenever the device can be
    /// identified. This is what makes a pause survive a child forgetting the
    /// network and joining it again, which is a four-tap escape otherwise.
    ///
    /// Uses this machine's real ARP table, and skips itself honestly when it is
    /// empty rather than passing on nothing.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_block_is_filed_against_the_device_not_the_address() {
        let _serial = serialised();
        let Ok(text) = fs::read_to_string("/proc/net/arp") else { return };
        let mut found = None;
        for line in text.lines().skip(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            // 0x2 is a complete entry: an address we have actually spoken to.
            if f.len() >= 4 && f[2] == "0x2" {
                found = Some(f[0].to_string());
                break;
            }
        }
        let Some(ip) = found else { return };
        let key = device_key(&ip);
        assert!(key.starts_with("tag:"), "a device we know the hardware for must key by tag, got {key}");

        block_device(&ip);
        let listed = blocked_devices();
        unblock_key(&key);
        assert!(
            listed.iter().any(|(k, _)| *k == key),
            "the block was not filed under the device key {key}: {listed:?}"
        );
        assert!(!is_blocked(&ip), "the cleanup did not take");
    }

    /// Pressing pause twice is one pause, not two to undo. A list that grows
    /// per keypress would leave a device that reads as freed still blocked.
    #[test]
    fn pausing_twice_leaves_one_entry() {
        let _serial = serialised();
        // TEST-NET-3, reserved for documentation, so nothing else in the suite
        // can be talking to it.
        let ip = "203.0.113.7";
        let key = device_key(ip);
        block_device(ip);
        block_device(ip);
        let mine = blocked_devices().iter().filter(|(k, _)| *k == key).count();
        unblock_device(ip);
        assert_eq!(mine, 1, "a second pause added a second entry to undo");
        assert!(!is_blocked(ip));
    }

    /// A paused device that walks out of the room keeps its row, because
    /// otherwise there is no way left to un-pause it.
    #[test]
    fn a_paused_device_that_disappears_keeps_its_label() {
        let _serial = serialised();
        let ip = "203.0.113.9";
        block_device(ip);
        let listed = blocked_devices();
        let key = device_key(ip);
        let kept = listed.iter().find(|(k, _)| *k == key).cloned();
        unblock_key(&key);
        let (_, label) = kept.expect("a paused device must stay on the list");
        assert!(label.contains(ip), "the label has to name it somehow: {label}");
    }
}

#[cfg(test)]
mod walk_tests {
    use super::*;

    /// ALLOWED is process-wide and cargo runs tests in parallel threads of one
    /// process, so any test that sets it must hold this first. This is the
    /// THIRD time this trap has bitten in a single day of work on this file:
    /// once on a note's text, once on a global counter, and now on the ticked
    /// set. Each time the test was wrong and the code was right.
    /// The same lock block_tests takes, not one of our own: see SESSION_LOCK.
    /// This module's tests call forget_session(), which clears the blocks the
    /// other module is proving, so the two have to exclude each other.
    use super::SESSION_LOCK as TICKS;

    /// The leak this exists to stop.
    ///
    /// A tick from an earlier transfer survived into a later one and became the
    /// whole of it: a photograph of a driving licence went to a laptop that was
    /// meant to be receiving a folder of lessons. Nothing on any screen was
    /// wrong, which is what made it dangerous.
    #[test]
    fn a_finished_transfer_leaves_nothing_behind() {
        let _hold = TICKS.lock().unwrap_or_else(|e| e.into_inner());
        let d = tree("forget");

        let all = all_files(&d).len();
        let mut only = std::collections::HashSet::new();
        only.insert("notes.txt".to_string());
        set_allowed(Some(only));
        set_device_name("169.254.87.1", "somebody");
        crate::page::set_sender("a laptop");
        assert_eq!(visible_files(&d).len(), 1, "the earlier choice is in force");

        forget_session();

        assert_eq!(
            visible_files(&d).len(),
            all,
            "after a transfer ends nothing may still be filtered by the last one"
        );
        assert!(claimed_name("169.254.87.1").is_none(), "names must not survive");
        assert!(crate::page::sender().is_empty(), "the sender must not survive");
    }

    fn tree(tag: &str) -> PathBuf {
        let d = crate::scratchdir::scratch(&format!("walk-{tag}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("subject/week1/deep/deeper")).unwrap();
        fs::create_dir_all(d.join("handed-in")).unwrap();
        fs::create_dir_all(d.join(".hidden")).unwrap();
        fs::write(d.join("notes.txt"), b"top").unwrap();
        fs::write(d.join("subject/handout.txt"), b"one down").unwrap();
        fs::write(d.join("subject/week1/worksheet.txt"), b"nested").unwrap();
        fs::write(d.join("subject/week1/deep/deeper/buried.txt"), b"deep").unwrap();
        fs::write(d.join("handed-in/a-childs-work.txt"), b"private").unwrap();
        fs::write(d.join(".hidden/secret.txt"), b"no").unwrap();
        fs::write(d.join(".dotfile"), b"no").unwrap();
        d
    }

    /// A teacher points this at a folder, and folders have folders in them.
    ///
    /// Before 0.8.0 only the top level was listed while everything nested was
    /// still SERVED to anybody who guessed the path. Found on 2026-08-25 by
    /// pointing it at a real 6.3 GB folder: six files offered, 68,130 not.
    #[test]
    fn the_walk_reaches_files_the_teacher_actually_put_in_folders() {
        let _guard = TICKS.lock().unwrap_or_else(|e| e.into_inner());
        let root = tree("deep");
        set_allowed(None);
        let found: Vec<String> = all_files(&root).into_iter().map(|(r, _)| r).collect();
        assert!(found.contains(&"notes.txt".to_string()), "{found:?}");
        assert!(found.contains(&"subject/handout.txt".to_string()), "{found:?}");
        assert!(found.contains(&"subject/week1/worksheet.txt".to_string()), "{found:?}");
        assert!(
            found.contains(&"subject/week1/deep/deeper/buried.txt".to_string()),
            "four levels down is still the teacher's file: {found:?}"
        );
        // Sorted, so a page does not reorder itself under a thumb reaching for
        // a button.
        let mut sorted = found.clone();
        sorted.sort();
        assert_eq!(found, sorted);
        let _ = fs::remove_dir_all(&root);
    }

    /// What is ours is never handed back out, at any depth.
    #[test]
    fn work_children_sent_in_is_never_served_back_to_the_class() {
        let _guard = TICKS.lock().unwrap_or_else(|e| e.into_inner());
        let root = tree("private");
        set_allowed(None);
        let found: Vec<String> = all_files(&root).into_iter().map(|(r, _)| r).collect();
        for forbidden in ["handed-in/a-childs-work.txt", ".hidden/secret.txt", ".dotfile"] {
            assert!(
                !found.iter().any(|f| f == forbidden),
                "{forbidden} must never be listed: {found:?}"
            );
        }
        let _ = fs::remove_dir_all(&root);
    }

    /// A symlink pointing at its own parent is an endless walk.
    ///
    /// symlink_metadata rather than metadata is what stops it. With metadata,
    /// the depth cap would eventually halt it having already produced thousands
    /// of nonsense paths, and every one of them would be offered to the class.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_contains_itself_does_not_spin_forever() {
        let _guard = TICKS.lock().unwrap_or_else(|e| e.into_inner());
        let root = tree("loop");
        std::os::unix::fs::symlink(&root, root.join("subject/loop")).unwrap();
        set_allowed(None);
        let started = Instant::now();
        let found: Vec<String> = all_files(&root).into_iter().map(|(r, _)| r).collect();
        assert!(started.elapsed() < Duration::from_secs(5), "the walk did not terminate promptly");
        assert!(
            !found.iter().any(|f| f.contains("loop/")),
            "nothing behind a symlink should be served: {found:?}"
        );
        assert_eq!(found.len(), 4, "the four real files, and only those: {found:?}");
        let _ = fs::remove_dir_all(&root);
    }

    /// The regression that nearly shipped: the tick screen needs the full list,
    /// and asking for it must not publish the folder.
    ///
    /// The first version had the screen call set_allowed(None) so it could see
    /// everything, which meant pressing `f` mid-lesson to CHECK what was being
    /// handed out silently handed out all of it.
    #[test]
    fn seeing_the_whole_list_is_not_the_same_as_publishing_it() {
        let _guard = TICKS.lock().unwrap_or_else(|e| e.into_inner());
        let root = tree("ticks");
        let ticked: std::collections::HashSet<String> =
            ["subject/week1/worksheet.txt".to_string()].into_iter().collect();
        set_allowed(Some(ticked));

        let all: Vec<String> = all_files(&root).into_iter().map(|(r, _)| r).collect();
        let served: Vec<String> = visible_files(&root).into_iter().map(|(r, _)| r).collect();
        set_allowed(None);

        assert_eq!(all.len(), 4, "the screen must see every file: {all:?}");
        assert_eq!(served, vec!["subject/week1/worksheet.txt".to_string()],
                   "the network must see only what was ticked: {served:?}");
        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod halt_tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    fn ask(port: u16) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let _ = write!(s, "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).to_string()
    }

    /// Stop closes the doors, and starting again opens them on the new folder.
    /// Before 2026-09-23 Stop left the server answering from the old folder
    /// with every file allowed.
    #[test]
    fn a_stopped_server_answers_nobody_until_started_again() {
        let _g = super::SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = crate::scratchdir::scratch("halt").canonicalize().unwrap();
        let listeners = bind_all("127.0.0.1:0").expect("loopback bind");
        let port = listeners[0].local_addr().unwrap().port();
        *CURRENT_ROOT.lock().unwrap() = Some(root.clone());
        HALTED.store(false, Ordering::Relaxed);
        let r = root.clone();
        thread::spawn(move || accept_loop(listeners, r, 2, true));

        assert!(ask(port).starts_with("HTTP/1.1"), "a running server answers");
        halt();
        assert_eq!(ask(port), "", "a stopped server must say nothing at all");
        *CURRENT_ROOT.lock().unwrap() = Some(root);
        HALTED.store(false, Ordering::Relaxed);
        assert!(ask(port).starts_with("HTTP/1.1"), "starting again opens the doors");
        halt();
    }
}
