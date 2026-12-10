//! The class net: one room everybody talks in, like an IRC channel.
//!
//! WHY THIS EXISTS. The 0.10.0 messages were one thread per child, read on
//! the teacher's terminal, and the owner's two-phone test (2026-09-25) found
//! it "a joke": no room the whole class shares, no list of who is there, no
//! way to see two children at once. What was asked for is what mIRC and irssi
//! did for millions of people on 1990s machines, and what a radio net does
//! with voices: one channel everybody hears, where the operator opens the net
//! and calls a comms check and the stations answer, plus a private line to
//! any one station.
//!
//! THE SHAPE.
//!   * #main: everybody signed in can write, everybody reads. Kept here.
//!   * The operator (teacher, team leader): the laptop's own browser, and only
//!     that (see `serve::is_operator`). Sets the topic, calls comms checks,
//!     can quiet the room (IRC's +m), mute one person, remove a device.
//!   * Private chats, operator and one person: the existing per-child
//!     conversations in chat.rs, HELP included, so the terminal's message
//!     screens and alarms keep working unchanged.
//!
//! HOW PAGES LEARN SOMETHING HAPPENED. One counter, bumped on every change
//! anywhere (here or in chat.rs), with a condition variable. A page asks
//! "anything after N?" and the server answers the moment there is, or after
//! WAIT_FOR with nothing. The waiting happens on its own small thread, never
//! on one of the server's fixed pool of workers: serve.rs explains the
//! countdown a held worker starts (IO_TIMEOUT, IDLE_TIMEOUT).
//!
//! WHAT IS KEPT. Every line of #main goes to messages.txt beside the received
//! work, with the private chats, in plain words. Comms checks, answers and
//! removed devices go to sign-ins.txt. In memory everything is forgotten when
//! the lesson stops.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

/// This lesson was opened as a NET (a team, a camp), not a class: the
/// operator is ZERO by default, and every page says "net", never "class",
/// "teacher" or "child". The owner, 2026-10-06: the people this part is for
/// are NGOs, Red Cross and rescue teams, highly structured organisations.
static TEAM: AtomicBool = AtomicBool::new(false);

pub fn set_team(on: bool) {
    TEAM.store(on, Ordering::Relaxed);
}

pub fn team() -> bool {
    TEAM.load(Ordering::Relaxed)
}

/// What # main is called in an event line: a class's room, a net's channel.
fn place() -> &'static str {
    if team() { "channel" } else { "room" }
}
use std::time::{Duration, Instant};

/// A line is a line. Longer thoughts go in two.
pub const TEXT_CAP: usize = 500;
/// Lines one device may write per minute. The operator is not limited.
const PER_MINUTE: usize = 12;
/// Lines #main keeps in memory; the record keeps everything.
const KEPT: usize = 500;
/// Lines a page gets when it first opens.
const FIRST_LOAD: usize = 150;
/// How long a page waits for news before it is answered anyway. Shorter than
/// the 30 s a phone browser or a proxy is likely to give up on a quiet
/// request, long enough that an idle class costs almost nothing.
pub const WAIT_FOR: Duration = Duration::from_secs(25);
/// Somebody whose page has not asked for this long has gone.
const ONLINE_FOR: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Text,
    /// The operator's comms check.
    Call,
    /// "I read you".
    Answer,
    /// Joins, topic changes, quiet, mute: said by nobody.
    Event,
    /// Somebody sent a file to the channel: a report, a picture, a zip. The
    /// line carries the file's name on disk so a page can offer GET IT.
    File,
}

impl LineKind {
    fn word(self) -> &'static str {
        match self {
            LineKind::Text => "text",
            LineKind::Call => "call",
            LineKind::Answer => "ans",
            LineKind::Event => "ev",
            LineKind::File => "file",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    pub id: u64,
    pub at: String,
    /// The writer's device key, "op" for the operator, empty for events.
    pub key: String,
    pub nick: String,
    pub kind: LineKind,
    pub text: String,
    /// LineKind::File only: the name in the waiting area that /net/f/ serves.
    pub file: String,
}

#[derive(Clone, Debug)]
struct Person {
    key: String,
    nick: String,
    ip: String,
    last_seen: Instant,
    /// "HH:MM" when they read the briefing as it stands now, empty if not.
    /// Cleared for everybody when the briefing changes.
    read: String,
}

#[derive(Clone, Debug)]
struct Check {
    id: u64,
    at: String,
    /// (key, "HH:MM")
    answered: Vec<(String, String)>,
}

#[derive(Default)]
struct Room {
    lines: Vec<Line>,
    next_id: u64,
    /// The briefing: what everybody on the net must know. IRC's topic, kept
    /// under that name in the wire format (/net/topic, "topic") so pages and
    /// benches written before it was called a briefing keep working.
    topic: String,
    /// "HH:MM" the briefing was last set.
    topic_at: String,
    quiet: bool,
    muted: Vec<String>,
    check: Option<Check>,
    checks: u64,
    people: Vec<Person>,
    recent: Vec<(String, Instant)>,
    tokens: Vec<(String, String)>,
    op_nick: String,
}

static ROOM: Mutex<Option<Room>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Room) -> R) -> R {
    let mut g = ROOM.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Room::default))
}

// ---------------------------------------------------------------- the pulse
//
// A leaf lock: nothing else is ever taken while it is held, so chat.rs can
// pulse from inside its own lock and this module from inside its own.

struct Pulse {
    v: u64,
    /// (conversation key, version it last changed at), for chat.rs threads.
    convs: Vec<(String, u64)>,
}

static PULSE: Mutex<Pulse> = Mutex::new(Pulse { v: 1, convs: Vec::new() });
static BELL: Condvar = Condvar::new();

/// Something changed. `conv` names a private conversation that changed.
pub fn pulse(conv: Option<&str>) {
    let mut p = PULSE.lock().unwrap_or_else(|e| e.into_inner());
    p.v += 1;
    let v = p.v;
    if let Some(k) = conv {
        match p.convs.iter_mut().find(|(c, _)| c == k) {
            Some(e) => e.1 = v,
            None => p.convs.push((k.to_string(), v)),
        }
    }
    drop(p);
    BELL.notify_all();
}

pub fn version() -> u64 {
    PULSE.lock().unwrap_or_else(|e| e.into_inner()).v
}

/// Block until something changes after `since`, or `max` passes. Returns the
/// version now.
pub fn wait(since: u64, max: Duration) -> u64 {
    let end = Instant::now() + max;
    let mut p = PULSE.lock().unwrap_or_else(|e| e.into_inner());
    while p.v <= since {
        let now = Instant::now();
        if now >= end {
            break;
        }
        p = BELL.wait_timeout(p, end - now).unwrap_or_else(|e| e.into_inner()).0;
    }
    p.v
}

/// Private conversations that changed after `since`.
fn convs_changed(since: u64) -> Vec<String> {
    let p = PULSE.lock().unwrap_or_else(|e| e.into_inner());
    p.convs.iter().filter(|(_, v)| *v > since).map(|(k, _)| k.clone()).collect()
}

// ---------------------------------------------------------------- the room

fn clock() -> String {
    let t = crate::net::timestamp();
    t.rsplit(' ').next().unwrap_or("").to_string()
}

fn push(r: &mut Room, key: &str, nick: &str, kind: LineKind, text: &str) -> Line {
    r.next_id += 1;
    let l = Line { id: r.next_id, at: clock(), key: key.into(), nick: nick.into(), kind, text: text.into(), file: String::new() };
    r.lines.push(l.clone());
    if r.lines.len() > KEPT {
        r.lines.drain(..r.lines.len() - KEPT);
    }
    l
}

/// The lesson stopped: forget the room.
pub fn clear() {
    *ROOM.lock().unwrap_or_else(|e| e.into_inner()) = None;
    pulse(None);
}

/// What the operator is called on the net.
pub fn op_nick() -> String {
    with(|r| if r.op_nick.is_empty() { if team() { "ZERO".to_string() } else { "Teacher".to_string() } } else { r.op_nick.clone() })
}

pub fn set_op_nick(nick: &str) -> bool {
    let Some(n) = crate::page::sanitize_display_name(nick) else { return false };
    let old = op_nick();
    if n == old {
        return true;
    }
    with(|r| {
        r.op_nick = n.clone();
        push(r, "", "", LineKind::Event, &format!("{old} is now called {n}"));
    });
    pulse(None);
    true
}

/// A page asked: this device is here, with this name. The first time a name
/// is seen, the room is told, as IRC says who joined.
pub fn here(key: &str, nick: &str, ip: &str) {
    let changed = with(|r| {
        match r.people.iter_mut().find(|p| p.key == key) {
            Some(p) => {
                let back = p.last_seen.elapsed() > ONLINE_FOR;
                p.last_seen = Instant::now();
                p.ip = ip.to_string();
                if p.nick != nick {
                    let old = std::mem::replace(&mut p.nick, nick.to_string());
                    push(r, "", "", LineKind::Event, &format!("{old} is now called {nick}"));
                    true
                } else {
                    back
                }
            }
            None => {
                r.people.push(Person { key: key.into(), nick: nick.into(), ip: ip.into(), last_seen: Instant::now(), read: String::new() });
                push(r, "", "", LineKind::Event, &format!("\u{2192} {nick} joined"));
                true
            }
        }
    });
    if changed {
        pulse(None);
    }
}

/// Where a line from somebody lands. The words the page shows for each.
pub fn say(key: &str, nick: &str, text: &str, token: &str, operator: bool) -> (&'static str, Option<Line>) {
    let text: String = text.trim().chars().take(TEXT_CAP).collect();
    if text.is_empty() {
        return ("empty", None);
    }
    let out = with(|r| {
        if !token.is_empty() {
            if r.tokens.iter().any(|(k, t)| k == key && t == token) {
                return ("sent", None);
            }
            r.tokens.push((key.into(), token.into()));
            if r.tokens.len() > 2000 {
                r.tokens.drain(..1000);
            }
        }
        if !operator {
            if r.muted.iter().any(|k| k == key) {
                return ("muted", None);
            }
            if r.quiet {
                return ("quiet", None);
            }
            r.recent.retain(|(_, t)| t.elapsed().as_secs() < 60);
            if r.recent.iter().filter(|(k, _)| k == key).count() >= PER_MINUTE {
                return ("toofast", None);
            }
            r.recent.push((key.into(), Instant::now()));
        }
        ("sent", Some(push(r, key, nick, LineKind::Text, &text)))
    });
    if out.1.is_some() {
        pulse(None);
    }
    out
}

/// Somebody sent a file to the channel. The same gate as `say`: a muted
/// person or a quiet channel refuses it, and the caller has to know BEFORE
/// reading a 200 MB body off the wire, so this is asked twice: `may_send`
/// first with no file, then this once it has landed. The operator is never
/// refused. No rate limit: a report is one upload, and the upload itself is
/// slower than any tap.
///
/// WHY A LINE IN THE CHANNEL. The owner, 2026-10-12: a member of a relief team
/// had no way to send a daily operations report or a sitrep to the net; a few
/// typed words went through, a .docx or a zip of photographs did not, and an
/// NGO works on written, typed reports for accountability. The file lands in
/// the operator's waiting area as a hand-in always did, AND the channel is
/// told, with the file's name and size, so ZERO and every station see it
/// arrive and can get it.
pub fn may_send(key: &str, operator: bool) -> &'static str {
    with(|r| {
        if !operator {
            if r.muted.iter().any(|k| k == key) {
                return "muted";
            }
            if r.quiet {
                return "quiet";
            }
        }
        "ok"
    })
}

pub fn sent_file(key: &str, nick: &str, text: &str, on_disk: &str, operator: bool) -> (&'static str, Option<Line>) {
    let w = may_send(key, operator);
    if w != "ok" {
        return (w, None);
    }
    let l = with(|r| {
        let mut l = push(r, key, nick, LineKind::File, text);
        l.file = on_disk.to_string();
        if let Some(last) = r.lines.last_mut() {
            last.file = on_disk.to_string();
        }
        l
    });
    pulse(None);
    ("ok", Some(l))
}

/// The operator calls a comms check. With one running and people still to
/// answer, this is the second call, to those only, as a net controller does.
pub fn start_check() -> Line {
    let l = with(|r| {
        let again = r.check.as_ref().map(|c| {
            r.people
                .iter()
                .filter(|p| p.last_seen.elapsed() <= ONLINE_FOR && !c.answered.iter().any(|(k, _)| *k == p.key))
                .map(|p| p.nick.clone())
                .collect::<Vec<_>>()
        });
        // The same name op_nick() gives: on a net that is ZERO even before anybody set it.
        let nick = if !r.op_nick.is_empty() { r.op_nick.clone() } else if team() { "ZERO".to_string() } else { "Teacher".to_string() };
        match again {
            Some(left) if !left.is_empty() => {
                let text = format!("COMMS CHECK again. Not answered yet: {}", left.join(", "));
                push(r, "op", &nick, LineKind::Call, &text)
            }
            _ => {
                r.checks += 1;
                let at = clock();
                r.check = Some(Check { id: r.checks, at, answered: Vec::new() });
                push(r, "op", &nick, LineKind::Call, "COMMS CHECK. Everybody answer.")
            }
        }
    });
    pulse(None);
    l
}

/// Somebody answered the comms check. False when there is none, or they had.
pub fn answer(key: &str, nick: &str) -> bool {
    let done = with(|r| {
        let at = clock();
        let Some(c) = r.check.as_mut() else { return false };
        if c.answered.iter().any(|(k, _)| k == key) {
            return false;
        }
        c.answered.push((key.into(), at));
        push(r, key, nick, LineKind::Answer, "\u{2714} I read you");
        true
    });
    if done {
        pulse(None);
    }
    done
}

/// (check number, answered, online now, names still to answer)
pub fn check_summary() -> Option<(u64, usize, usize, Vec<String>)> {
    with(|r| {
        let c = r.check.as_ref()?;
        let online: Vec<&Person> = r.people.iter().filter(|p| p.last_seen.elapsed() <= ONLINE_FOR).collect();
        let left = online.iter().filter(|p| !c.answered.iter().any(|(k, _)| *k == p.key)).map(|p| p.nick.clone()).collect();
        // Answers from people here NOW. Counting every answer ever given read
        // "1 of 0 answered" on the owner's screen (2026-09-25) once the one
        // phone that had answered went quiet.
        let got = online.iter().filter(|p| c.answered.iter().any(|(k, _)| *k == p.key)).count();
        Some((c.id, got, online.len(), left))
    })
}

/// The operator sets the briefing. Everybody's "read it" is cleared: a
/// briefing that changed is one nobody has read yet, and the people list
/// shows who still has to.
pub fn set_topic(text: &str) {
    let text: String = text.trim().chars().take(TEXT_CAP).collect();
    with(|r| {
        r.topic = text.clone();
        r.topic_at = clock();
        for p in &mut r.people {
            p.read.clear();
        }
        let who = if r.op_nick.is_empty() { if team() { "ZERO".to_string() } else { "Teacher".to_string() } } else { r.op_nick.clone() };
        push(r, "", "", LineKind::Event, &format!("{who} set the briefing: {text}"));
    });
    pulse(None);
}

/// Something the operator did that everybody should see as an event line:
/// files sent to the team, for one.
pub fn announce(text: &str) {
    let text: String = text.trim().chars().take(TEXT_CAP).collect();
    if text.is_empty() {
        return;
    }
    with(|r| {
        push(r, "", "", LineKind::Event, &text);
    });
    pulse(None);
}

/// Somebody pressed I HAVE READ IT under the briefing. Said once in the
/// room per person per briefing, so the operator sees it land. Returns the
/// nick when it counted.
pub fn read_brief(key: &str) -> Option<String> {
    let out = with(|r| {
        if r.topic.is_empty() {
            return None;
        }
        let at = clock();
        let p = r.people.iter_mut().find(|p| p.key == key)?;
        if !p.read.is_empty() {
            return None;
        }
        p.read = at;
        let nick = p.nick.clone();
        push(r, "", "", LineKind::Event, &format!("{nick} read the briefing"));
        Some(nick)
    });
    if out.is_some() {
        pulse(None);
    }
    out
}

pub fn set_quiet(on: bool) {
    let changed = with(|r| {
        if r.quiet == on {
            return false;
        }
        r.quiet = on;
        let who = if r.op_nick.is_empty() { "Teacher".to_string() } else { r.op_nick.clone() };
        let text = if on {
            format!("{who} quieted the {}. Only {who} can write here. HELP and private messages still work.", place())
        } else {
            format!("{who} opened the {}. Everybody can write.", place())
        };
        push(r, "", "", LineKind::Event, &text);
        true
    });
    if changed {
        pulse(None);
    }
}

pub fn quiet() -> bool {
    with(|r| r.quiet)
}

pub fn set_muted(key: &str, on: bool) -> bool {
    let changed = with(|r| {
        let Some(nick) = r.people.iter().find(|p| p.key == key).map(|p| p.nick.clone()) else { return false };
        let was = r.muted.iter().any(|k| k == key);
        if was == on {
            return false;
        }
        if on {
            r.muted.push(key.into());
        } else {
            r.muted.retain(|k| k != key);
        }
        push(r, "", "", LineKind::Event, &format!("{nick} {}", if on { format!("was muted in this {}", place()) } else { "can write again".to_string() }));
        true
    });
    if changed {
        pulse(None);
    }
    changed
}

/// The operator removes a device from the lesson. Returns (address, name) so
/// the caller can pause it (serve::block_device) and write the record.
pub fn remove(key: &str) -> Option<(String, String)> {
    let out = with(|r| {
        let i = r.people.iter().position(|p| p.key == key)?;
        let p = r.people.remove(i);
        push(r, "", "", LineKind::Event, &format!("{} was removed from the {}", p.nick, if team() { "net" } else { "lesson" }));
        Some((p.ip, p.nick))
    });
    if out.is_some() {
        pulse(None);
    }
    out
}

/// The name a device goes by in the room.
pub fn nick_of(key: &str) -> Option<String> {
    with(|r| r.people.iter().find(|p| p.key == key).map(|p| p.nick.clone()))
}

/// People online now, for the terminal's headline.
pub fn online() -> usize {
    with(|r| r.people.iter().filter(|p| p.last_seen.elapsed() <= ONLINE_FOR).count())
}

// ---------------------------------------------------------------- the teacher's window

/// One person as the teacher's window shows them.
#[derive(Clone, Debug)]
pub struct PersonView {
    pub key: String,
    pub nick: String,
    pub online: bool,
    /// "HH:MM" when they answered the current comms check, empty if not.
    pub answered: String,
    /// "HH:MM" when they read the briefing as it stands, empty if not.
    pub read: String,
    pub muted: bool,
}

/// The room as it is now, for the teacher's window (gui.rs), which runs in
/// this same program and so needs no page and no waiting.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub lines: Vec<Line>,
    pub topic: String,
    pub topic_at: String,
    pub quiet: bool,
    /// (number, "HH:MM") of the comms check running now.
    pub check: Option<(u64, String)>,
    pub people: Vec<PersonView>,
}

pub fn snapshot() -> Snapshot {
    with(|r| Snapshot {
        lines: r.lines.clone(),
        topic: r.topic.clone(),
        topic_at: r.topic_at.clone(),
        quiet: r.quiet,
        check: r.check.as_ref().map(|c| (c.id, c.at.clone())),
        people: r
            .people
            .iter()
            .map(|p| PersonView {
                key: p.key.clone(),
                nick: p.nick.clone(),
                online: p.last_seen.elapsed() <= ONLINE_FOR,
                answered: r
                    .check
                    .as_ref()
                    .and_then(|c| c.answered.iter().find(|(k, _)| *k == p.key))
                    .map(|(_, a)| a.clone())
                    .unwrap_or_default(),
                read: p.read.clone(),
                muted: r.muted.iter().any(|k| *k == p.key),
            })
            .collect(),
    })
}

// ---------------------------------------------------------------- the answer an agent gets

/// Cut to `cap` characters, on one line: an agent's context holds a summary,
/// never a page.
fn short(text: &str, cap: usize) -> String {
    let one: String = text.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    if one.chars().count() <= cap {
        return one;
    }
    let mut s: String = one.chars().take(cap.saturating_sub(1)).collect();
    s.push('\u{2026}');
    s
}

/// "Anything after N?" for an agent member, as plain text, a few bytes a line
/// (members.rs says why). The first line is the cursor the next read starts
/// from; then #main lines, then private lines (marked p), oldest first, at
/// most `max` of all of them and each at most `cap` characters. Nothing new:
/// the cursor line alone.
///
///   @ main=42 priv=7 on=3 check=-
///   41 14:02 ZERO: comms check
///   42 14:03 alpha: SITREP done 3 left 1
///   p7 14:03 ZERO>alpha: take PR 1029
pub fn lines_text(v: &Viewer, after: u64, pafter: u64, max: usize, cap: usize) -> String {
    let (main, on, check) = with(|r| {
        let main: Vec<(u64, String)> = r
            .lines
            .iter()
            .filter(|l| l.id > after)
            .map(|l| {
                let who = if l.nick.is_empty() { "*".to_string() } else { l.nick.clone() };
                let mark = match l.kind {
                    LineKind::Call => " [CHECK]",
                    LineKind::Answer => " [READ YOU]",
                    _ => "",
                };
                (l.id, format!("{} {} {who}:{mark} {}", l.id, l.at, short(&l.text, cap)))
            })
            .collect();
        let on = r.people.iter().filter(|p| p.last_seen.elapsed() <= ONLINE_FOR).count();
        let check = r.check.as_ref().map(|c| {
            let answered = c.answered.iter().any(|(k, _)| *k == v.key);
            format!("{}{}", c.id, if answered || v.operator { "" } else { "!" })
        });
        (main, on, check.unwrap_or_else(|| "-".into()))
    });
    let mut private: Vec<(u64, String)> = Vec::new();
    let mut add = |key: &str, label: &str| {
        for m in crate::chat::thread(key, false).into_iter().filter(|m| m.id > pafter) {
            let op = op_nick();
            let (from, to) = if m.from_child { (label.to_string(), op) } else { (op, label.to_string()) };
            private.push((m.id, format!("p{} {} {from}>{to}: {}", m.id, m.at, short(&crate::chat::describe(&m), cap))));
        }
    };
    if v.operator {
        for c in crate::chat::conversations(false) {
            let label = if c.label.is_empty() { nick_of(&c.key).unwrap_or_else(|| c.key.clone()) } else { c.label.clone() };
            add(&c.key, &label);
        }
    } else {
        add(&v.key, &v.nick);
    }
    private.sort_by_key(|(id, _)| *id);
    // Oldest first, and the cursor only moves past what was handed over, so a
    // member with a small limit reads the rest next time instead of losing it.
    let max = max.max(1);
    let take_main = main.len().min(max);
    let take_priv = private.len().min(max - take_main);
    // A cursor past the newest line means the hub was started again (ids
    // begin at 1 each time): say so and hand back the newest id, or the
    // member would wait forever for line 500 of a room that has 3.
    let newest = with(|r| r.lines.last().map(|l| l.id).unwrap_or(0));
    let reset = after > newest;
    let last_main = if take_main > 0 { main[take_main - 1].0 } else if reset { newest } else { after };
    let last_priv = if take_priv > 0 { private[take_priv - 1].0 } else { pafter };
    let mut out = format!("@ main={last_main} priv={last_priv} on={on} check={check}");
    if reset {
        out.push_str(" reset=1");
    }
    let more = main.len() - take_main + private.len() - take_priv;
    if more > 0 {
        out.push_str(&format!(" more={more}"));
    }
    out.push('\n');
    for (_, l) in main.iter().take(take_main).chain(private.iter().take(take_priv)) {
        out.push_str(l);
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------- the answer a page gets

pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            // Never let a message close the script tag it may be printed into.
            '<' => o.push_str("\\u003c"),
            '>' => o.push_str("\\u003e"),
            '&' => o.push_str("\\u0026"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Who is asking.
pub struct Viewer {
    pub key: String,
    pub nick: String,
    pub operator: bool,
}

/// Everything a page needs to draw itself after `since` (the pulse version it
/// last had) and `line` (the last #main line it has). One small JSON object.
pub fn state(v: &Viewer, since: u64, line: u64) -> String {
    let now = version();
    let (lines, topic, topic_at, quiet, muted, check, people, op) = with(|r| {
        let fresh: Vec<Line> = if line == 0 {
            r.lines.iter().rev().take(FIRST_LOAD).rev().cloned().collect()
        } else {
            r.lines.iter().filter(|l| l.id > line).cloned().collect()
        };
        let check = r.check.clone();
        let people = r.people.clone();
        let op = if r.op_nick.is_empty() { if team() { "ZERO".to_string() } else { "Teacher".to_string() } } else { r.op_nick.clone() };
        (fresh, r.topic.clone(), r.topic_at.clone(), r.quiet, r.muted.clone(), check, people, op)
    });
    // chat.rs is read after the room's lock is let go: never both at once.
    let convs = if v.operator { crate::chat::conversations(false) } else { Vec::new() };
    let mut s = String::with_capacity(4096);
    // "read": this viewer has read the briefing as it stands; always true for
    // the operator, who wrote it.
    let my_read = v.operator || people.iter().any(|p| p.key == v.key && !p.read.is_empty());
    s.push_str(&format!("{{\"v\":{now},\"me\":{{\"key\":{},\"nick\":{},\"op\":{},\"read\":{my_read}}}", json_str(&v.key), json_str(&v.nick), v.operator));
    s.push_str(&format!(",\"opnick\":{},\"topic\":{},\"topicat\":{},\"quiet\":{quiet},\"muted\":{}", json_str(&op), json_str(&topic), json_str(&topic_at), muted.iter().any(|k| *k == v.key)));
    match &check {
        Some(c) => {
            let mine = c.answered.iter().any(|(k, _)| *k == v.key);
            s.push_str(&format!(",\"check\":{{\"id\":{},\"at\":{},\"me\":{mine}}}", c.id, json_str(&c.at)));
        }
        None => s.push_str(",\"check\":null"),
    }
    // #main
    s.push_str(",\"lines\":[");
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"id\":{},\"at\":{},\"k\":{},\"who\":{},\"kind\":\"{}\",\"text\":{},\"file\":{}}}",
            l.id,
            json_str(&l.at),
            json_str(&l.key),
            json_str(&l.nick),
            l.kind.word(),
            json_str(&l.text),
            json_str(&l.file)
        ));
    }
    s.push(']');
    // the people, the operator first
    s.push_str(&format!(",\"people\":[{{\"k\":\"op\",\"n\":{},\"op\":true,\"on\":true,\"ans\":\"\",\"read\":\"\",\"muted\":false,\"help\":false,\"unread\":0}}", json_str(&op)));
    for p in &people {
        let on = p.last_seen.elapsed() <= ONLINE_FOR;
        let ans = check.as_ref().and_then(|c| c.answered.iter().find(|(k, _)| *k == p.key)).map(|(_, a)| a.clone()).unwrap_or_default();
        let conv = convs.iter().find(|c| c.key == p.key);
        s.push_str(&format!(
            ",{{\"k\":{},\"n\":{},\"op\":false,\"on\":{on},\"ans\":{},\"read\":{},\"muted\":{},\"help\":{},\"unread\":{}}}",
            json_str(&p.key),
            json_str(&p.nick),
            json_str(&ans),
            json_str(&p.read),
            muted.iter().any(|k| *k == p.key),
            conv.map(|c| c.needs_talk).unwrap_or(false),
            conv.map(|c| c.unread).unwrap_or(0)
        ));
    }
    s.push(']');
    // private chats: which exist (operator), and the full thread of each that
    // changed since the page last asked
    if v.operator {
        s.push_str(",\"convs\":[");
        for (i, c) in convs.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let nick = people.iter().find(|p| p.key == c.key).map(|p| p.nick.clone()).unwrap_or_else(|| c.label.clone());
            s.push_str(&format!(
                "{{\"k\":{},\"n\":{},\"unread\":{},\"help\":{}}}",
                json_str(&c.key),
                json_str(&nick),
                c.unread,
                c.needs_talk
            ));
        }
        s.push(']');
    }
    let wanted: Vec<String> = if v.operator {
        if since == 0 { convs.iter().map(|c| c.key.clone()).collect() } else { convs_changed(since) }
    } else if since == 0 || convs_changed(since).iter().any(|k| *k == v.key) {
        vec![v.key.clone()]
    } else {
        Vec::new()
    };
    s.push_str(",\"threads\":{");
    let mut first = true;
    for k in wanted {
        let t = crate::chat::thread(&k, false);
        if t.is_empty() && !(!v.operator && since == 0) {
            continue;
        }
        if !first {
            s.push(',');
        }
        first = false;
        s.push_str(&json_str(&k));
        s.push_str(":[");
        for (i, m) in t.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let kind = match m.kind {
                crate::chat::Kind::NeedToTalk => "help",
                crate::chat::Kind::Text => "text",
                _ => "other",
            };
            s.push_str(&format!(
                "{{\"id\":{},\"at\":{},\"child\":{},\"kind\":\"{kind}\",\"text\":{},\"seen\":{}}}",
                m.id,
                json_str(&m.at),
                m.from_child,
                json_str(&crate::chat::describe(m)),
                m.seen
            ));
        }
        s.push(']');
    }
    s.push_str("}}");
    s
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// ROOM is process-wide; tests that use it take this first.
    pub static LOCK: Mutex<()> = Mutex::new(());

    fn kid(key: &str, nick: &str) -> Viewer {
        Viewer { key: key.into(), nick: nick.into(), operator: false }
    }

    /// A station sends its report: the channel gets a file line with the
    /// name on disk; a muted station or a quiet channel is refused before
    /// any bytes are read.
    #[test]
    fn a_file_sent_to_the_channel_is_a_line_everybody_sees_and_mute_refuses_it() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        here("kA", "Muie", "10.0.0.2");
        let (w, l) = sent_file("kA", "Muie", "sent a file: DOR-12OCT.docx (1.2 MB)", "Muie--DOR-12OCT.docx", false);
        assert_eq!(w, "ok");
        assert_eq!(l.unwrap().file, "Muie--DOR-12OCT.docx");
        let s = state(&kid("kB", "Kofi"), 0, 0);
        assert!(s.contains("\"kind\":\"file\"") && s.contains("\"file\":\"Muie--DOR-12OCT.docx\""), "{s}");
        set_muted("kA", true);
        assert_eq!(may_send("kA", false), "muted");
        assert_eq!(sent_file("kA", "Muie", "x", "y", false).0, "muted");
        set_muted("kA", false);
        set_quiet(true);
        assert_eq!(may_send("kA", false), "quiet");
        assert_eq!(may_send("op", true), "ok", "the operator is never refused");
        set_quiet(false);
    }

    /// The radio net, end to end: the operator opens, everybody talks in the
    /// one room, a comms check is called and answered, and the count is right.
    #[test]
    fn everybody_talks_in_the_room_and_the_comms_check_counts_answers() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        here("kA", "Amina", "10.0.0.2");
        here("kB", "Kofi", "10.0.0.3");
        assert_eq!(say("op", "Teacher", "Net open", "", true).0, "sent");
        assert_eq!(say("kA", "Amina", "hello", "t1", false).0, "sent");
        let again = say("kA", "Amina", "hello", "t1", false);
        assert!(again.0 == "sent" && again.1.is_none(), "a double tap lands once");
        start_check();
        assert!(answer("kB", "Kofi"));
        assert!(!answer("kB", "Kofi"), "one answer each");
        let (_, got, on, left) = check_summary().unwrap();
        assert_eq!((got, on), (1, 2));
        assert_eq!(left, vec!["Amina".to_string()]);
        let again = start_check();
        assert!(again.text.contains("Not answered yet: Amina"), "{}", again.text);
        let s = state(&kid("kA", "Amina"), 0, 0);
        assert!(s.contains("\"text\":\"hello\"") && s.contains("\"kind\":\"call\"") && s.contains("\"me\":false"), "{s}");
        clear();
    }

    /// The briefing: read once per person, cleared for everybody when it
    /// changes, and the page is told whether its viewer has read it.
    #[test]
    fn the_briefing_is_read_once_and_a_new_one_is_unread_again() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        here("kA", "Amadou", "10.0.0.2");
        here("kB", "Fatou", "10.0.0.3");
        assert!(read_brief("kA").is_none(), "nothing to read before a briefing exists");
        set_topic("ZERO at the north gate. Report on arrival.");
        assert_eq!(read_brief("kA").as_deref(), Some("Amadou"));
        assert!(read_brief("kA").is_none(), "counted once");
        let s = snapshot();
        assert!(!s.topic_at.is_empty());
        assert!(s.people.iter().any(|p| p.key == "kA" && !p.read.is_empty()));
        assert!(s.people.iter().any(|p| p.key == "kB" && p.read.is_empty()));
        assert!(s.lines.iter().any(|l| l.kind == LineKind::Event && l.text == "Amadou read the briefing"));
        let a = state(&kid("kA", "Amadou"), 0, 0);
        let b = state(&kid("kB", "Fatou"), 0, 0);
        assert!(a.contains("\"read\":true") && a.contains("\"topicat\":\""), "{a}");
        assert!(b.contains("\"read\":false"), "{b}");
        set_topic("Triage moved to the tent.");
        assert!(snapshot().people.iter().all(|p| p.read.is_empty()), "a new briefing is unread by everybody");
        assert_eq!(read_brief("kB").as_deref(), Some("Fatou"));
        clear();
    }

    /// Quiet is the room, never HELP; mute is one person; the operator is
    /// never stopped.
    #[test]
    fn quiet_and_mute_stop_the_room_but_never_the_operator() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        here("kA", "Amina", "10.0.0.2");
        here("kB", "Kofi", "10.0.0.3");
        set_quiet(true);
        assert_eq!(say("kA", "Amina", "hi", "", false).0, "quiet");
        assert_eq!(say("op", "Teacher", "listen", "", true).0, "sent");
        set_quiet(false);
        assert!(set_muted("kB", true));
        assert_eq!(say("kB", "Kofi", "spam", "", false).0, "muted");
        assert_eq!(say("kA", "Amina", "fine", "", false).0, "sent");
        assert!(state(&kid("kB", "Kofi"), 0, 0).contains("\"muted\":true"));
        assert_eq!(remove("kB").map(|x| x.1), Some("Kofi".to_string()));
        clear();
    }

    /// A child sees only their own private chat; the operator sees all of
    /// them, HELP marked; and a page is told only what changed.
    #[test]
    fn a_child_sees_only_their_own_private_chat() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _c = crate::chat::tests::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        crate::chat::clear();
        here("kA", "Amina", "10.0.0.2");
        here("kB", "Kofi", "10.0.0.3");
        crate::chat::from_child("kA", "Amina", "secret of Amina", crate::chat::Kind::Text, false, "a");
        crate::chat::from_child("kB", "Kofi", "", crate::chat::Kind::NeedToTalk, false, "b");
        let amina = state(&kid("kA", "Amina"), 0, 0);
        assert!(amina.contains("secret of Amina") && !amina.contains("tapped HELP"), "{amina}");
        let kofi = state(&kid("kB", "Kofi"), 0, 0);
        assert!(!kofi.contains("secret of Amina"), "{kofi}");
        let op = state(&Viewer { key: "op".into(), nick: "Teacher".into(), operator: true }, 0, 0);
        assert!(op.contains("secret of Amina") && op.contains("\"help\":true"), "{op}");
        let v = version();
        crate::chat::from_adult("kA", "answer for Amina", crate::chat::Kind::Text, false);
        let later = state(&kid("kB", "Kofi"), v, 1_000_000);
        assert!(!later.contains("answer for Amina"), "{later}");
        let later = state(&kid("kA", "Amina"), v, 1_000_000);
        assert!(later.contains("answer for Amina"), "{later}");
        crate::chat::clear();
        clear();
    }

    /// A waiting page is woken by news, not left for the whole wait.
    #[test]
    fn a_waiting_page_wakes_when_something_happens() {
        let v = version();
        let t = std::thread::spawn(move || {
            let t0 = Instant::now();
            let now = wait(v, Duration::from_secs(10));
            (now, t0.elapsed())
        });
        std::thread::sleep(Duration::from_millis(200));
        pulse(None);
        let (now, took) = t.join().unwrap();
        assert!(now > v);
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn a_message_cannot_close_the_script_it_is_printed_in() {
        assert_eq!(json_str("</script>\"x\""), "\"\\u003c/script\\u003e\\\"x\\\"\"");
    }
}
