// A window program on Windows (0.11): double-clicking the hub opens its window
// and nothing else. Typed commands (hub serve, hub doctor...) borrow the
// console they were typed into; see attach_console below.
#![cfg_attr(windows, windows_subsystem = "windows")]

// Version: 0.1.0 · updated 26-08-24-21-45
//
// Gorilla Portable Network Hub.
//
// A laptop that creates a network where none exists and hands a folder to every
// device in the room. Built for classrooms with no internet, no router and often
// no mains power.
//
// One binary, three subcommands. As three separate executables the same code
// came to 1,233 KB because each carried its own Rust runtime, panic machinery
// and SHA-256. Merged, they share one copy. On the connections this is for,
// bytes are minutes of somebody's life.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

mod sha256;
#[cfg(test)]
mod scratchdir;
mod term;
mod dns;
mod net;
mod radio;
mod cable;
mod dhcp;
mod tune;
mod page;
mod qr;
mod zip;
mod tui;
mod fetch;
mod serve;
mod sums;
mod services;
mod grid;
mod chat;
mod record;
mod crypto;
mod adult;
mod i18n;
mod room;
mod members;
mod json;

const USAGE: &str = "\
Gorilla Portable Network Hub

  hub                       open the screen, which is the way in for most people

  hub serve <folder>        hand out the files in a folder
  hub cable <folder>        hand a folder down a cable to one other computer
  hub agents                the AI sessions' net on this computer: no wifi, ZERO
                            operating, the window shows #main (--help for more)
  hub cable-get             find the computer on the other end and take it all
  hub get   <url>           download a file, resuming if interrupted
  hub sums  <file>          fingerprint each piece, using every core
  hub doctor                say what this computer can and cannot do
  hub fix-firewall          let this computer be reached from the network
  hub services              find parts of Windows the hub needs that are switched off
  hub services --fix        switch them back on (Windows asks permission once)
  hub services --put-back   put them back exactly as they were
  hub private-record [dir]  read the locked record of private help (asks the password)

  hub <command> --help      detail for one command

Everything works with no internet. On Windows the hub makes its own wifi
network with no administrator rights; on Linux making one may ask for your
password. Joining a network that already exists needs nothing at all. A cable
between two computers needs neither, and is the fastest way to move a lot.";

/// A path a person can read, with Windows' verbatim prefix taken off.
///
/// canonicalize() on Windows returns an extended-length path, so the folder a
/// teacher is told their work went into reads `\\?\C:\Users\...`. That
/// prefix is for the API, not for people, and it is exactly the kind of thing
/// that makes somebody think the program has gone wrong.
fn plain_path(p: &std::path::Path) -> String {
    let s = p.display().to_string();
    #[cfg(windows)]
    {
        return s.strip_prefix(r"\\?\UNC\")
            .map(|rest| format!(r"\\{rest}"))
            .or_else(|| s.strip_prefix(r"\\?\").map(|rest| rest.to_string()))
            .unwrap_or(s);
    }
    #[cfg(not(windows))]
    {
        s
    }
}

/// "   (built 23 Sep 2026 11:46)", or nothing when the build could not say.
/// See build.rs for why the version number alone was not enough.
pub fn built() -> String {
    match option_env!("HUB_BUILD") {
        Some(s) if !s.is_empty() => format!("   (built {s})"),
        _ => String::new(),
    }
}

/// A typed command's output goes to the console it was typed into.
///
/// A window program starts with no console. When its output is already going
/// somewhere (a script redirected it), that is left alone; otherwise it joins
/// the console of whatever started it, and `hub screen` (the terminal screens)
/// gets a console of its own if there is none to join.
#[cfg(windows)]
fn attach_console(own_if_none: bool) {
    extern "system" {
        fn GetStdHandle(which: u32) -> isize;
        fn AttachConsole(pid: u32) -> i32;
        fn AllocConsole() -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    // SAFETY: plain Win32 calls with no pointers.
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        if out != 0 && out != -1 {
            return;
        }
        if AttachConsole(u32::MAX) == 0 && own_if_none {
            AllocConsole();
        }
    }
}

fn main() {
    // Write down any crash, where a person can find it.
    //
    // With panic = "abort" a crash ends the program at once, and the screen's
    // own window takes the message with it. On 2026-09-23 the hub vanished
    // twelve seconds after a phone joined its network, and nothing anywhere
    // said why: the laptop's tweaks had switched Windows Error Reporting off
    // too. So the panic message and where it happened go to a file first,
    // then the usual message is printed.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("HOME"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join("PortableNetworkHub");
        let _ = std::fs::create_dir_all(&dir);
        let when = crate::net::timestamp();
        let line = format!("{when}  hub {}{} crashed: {info}
", env!("CARGO_PKG_VERSION"), built());
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("crash.log")) {
            let _ = f.write_all(line.as_bytes());
        }
        default_hook(info);
    }));
    let args: Vec<String> = std::env::args().collect();
    // No arguments opens the screen rather than printing usage and stopping.
    //
    // This is the whole difference between a tool for the person who wrote it
    // and a tool for a teacher. On Windows the program is a file on a memory
    // stick that gets double-clicked: that passes no arguments, and a usage
    // message in a console window that closes again is indistinguishable from
    // the program being broken.
    if args.len() < 2 {
        // The window (0.11). The terminal screens remain as `hub screen`, and
        // are what runs where no window can be opened (a Linux machine with
        // no desktop, over ssh).
        tui::run_window();
        return;
    }
    #[cfg(windows)]
    attach_console(matches!(args[1].as_str(), "screen" | "tui"));
    // The subcommand is dropped and argv[0] kept, so each module sees exactly
    // the argument shape it saw when it was its own program.
    let mut rest: Vec<String> = vec![args[0].clone()];
    rest.extend_from_slice(&args[2..]);

    match args[1].as_str() {
        "serve" => serve::run(rest),
        "agents" | "local-net" => agents(rest),
        "cable" | "cable-send" => cable_send(rest),
        "cable-get" | "cable-receive" => cable_get(rest),
        "fix-firewall" => tune::fix_firewall(),
        "services" | "fix-services" => services::run(rest),
        "get" | "fetch" => fetch::run(rest),
        "sums" => sums::run(rest),
        "private-record" => record::run(rest),
        "screen" | "tui" => tui::run(),
        "doctor" => doctor(),
        "-h" | "--help" | "help" => println!("{USAGE}"),
        "-V" | "--version" | "version" => println!("hub {}{}", env!("CARGO_PKG_VERSION"), built()),
        other => {
            eprintln!("Not a command: {other}\n");
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

/// The wifi lines of `doctor`, kept apart from the printing so they can be
/// tested.
///
/// WHY THIS IS NOT ONE LINE ANY MORE. Until 0.9.5 doctor said, on Windows,
/// every single time:
///
///     wifi adapter   none found, so this computer cannot make a network
///
/// Measured on the Windows laptop, 2026-09-08, while that line was printing:
/// an Intel Wi-Fi 6 AX201, Up, connected to a network at 173.3 Mbps. There was
/// nothing to find, because nothing looked: net::wifi_interface() shells out to
/// nmcli and is compiled to a bare `None` anywhere that is not Linux. So the
/// line was not a failed detection, it was an unconditional false statement
/// about the machine, and the shape of it sends a teacher to hunt for a driver
/// that is present and working.
///
/// The CONCLUSION was right and the reason was wrong, which is the worse of
/// the two ways to be wrong: this program cannot make a wifi network on
/// Windows, because hotspot_up() is nmcli and is an error on every other
/// system. But a teacher can make one in Settings in about four taps, and then
/// everything here works over it. That is what hotspot_up already says when
/// you try, and doctor should not contradict it.
///
/// It does not claim to have looked, either. `netsh wlan show interfaces`
/// would name the adapter, and its output is translated on a Windows installed
/// in any other language, which is the same trap that made
/// connected_addresses() test for membership rather than parse a label. There
/// is nothing here worth a fragile parse: the advice is the same whether an
/// adapter is present or not.
fn wifi_lines() -> Vec<String> {
    if cfg!(target_os = "linux") {
        return match net::wifi_interface() {
            Some(i) => vec![format!("  wifi adapter   {i}")],
            None => vec![
                "  wifi adapter   none found, so this computer cannot make a network".to_string(),
            ],
        };
    }
    // Windows, since 0.9.9: the hub switches Mobile Hotspot on itself, so
    // the old advice to go to Settings first had become untrue. Said with
    // what the card itself reports it can do, where it can be read.
    if cfg!(windows) {
        let mut v = vec![
            "  wifi adapter   the hub switches Windows' Mobile Hotspot on itself".to_string(),
            "                 when you start handing out (2.4 GHz unless you choose 5)".to_string(),
        ];
        for r in radio::read() {
            v.push(format!("  wifi radio     {}: {}  [{}]{}", r.name, r.line(), r.status, if r.carries_hotspot { "  carries the hotspot" } else { "" }));
        }
        if let Some(card) = net::wifi_card_summary() {
            v.push(format!("  wifi card      {card}"));
        }
        return v;
    }
    vec![
        "  wifi adapter   this program cannot turn one into a network by itself here".to_string(),
        "                 to hand out over wifi, switch the hotspot on first".to_string(),
        "                 in this system's network settings, then come back".to_string(),
    ]
}

/// What this computer can do, in one screen, for when it will not work and
/// there is nobody nearby to ask.
///
/// Every line is something that has actually gone wrong: a wifi card that can
/// join a network but not create one, a terminal reporting no size, a machine
/// with no route off itself. Guessing at those over a bad phone line is
/// hopeless; reading them out is not.
fn doctor() {
    println!("hub {}", env!("CARGO_PKG_VERSION"));
    println!("  built for      {}", std::env::consts::OS);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    println!("  processors     {threads}");
    println!("  devices at once (default)  {}", serve::default_helpers());
    let (rows, cols) = term::size();
    println!("  window         {rows} rows by {cols} columns");
    for line in wifi_lines() {
        println!("{line}");
    }
    match net::default_gateway() {
        // On Linux this is read from the kernel's routing table. Everywhere
        // else it is ".1 of whatever subnet we are on", which is right for
        // every hotspot and most home routers and wrong for a network with a
        // mask wider than a /24. Said out loud rather than presented as fact.
        Some(g) if cfg!(target_os = "linux") => println!("  gateway        {g}"),
        // Windows reads the real one from the route table since 0.9.9: the
        // guess said .1 while the phone that was the router sat at .74.
        #[cfg(windows)]
        Some(_) if net::route_gateway().is_some() => {
            println!("  gateway        {}", net::route_gateway().unwrap_or(std::net::Ipv4Addr::UNSPECIFIED))
        }
        Some(g) => println!("  gateway        {g} (a guess, not read from the system)"),
        None => println!("  gateway        none, this computer has no route off itself"),
    }
    let addrs = net::local_addresses();
    if addrs.is_empty() {
        println!("  addresses      none, so nobody can reach this computer");
    }
    for a in addrs {
        println!("  address        {a}");
    }
    // Only when this machine looks like it IS the hotspot. Listing "everyone on
    // the network" from inside an office would print the whole building.
    let hotspot_here = net::local_addresses().into_iter().find(|a| {
        let o = a.octets();
        (o[0] == 10 && o[1] == 42) || (o[0] == 192 && o[1] == 168 && (o[2] == 137 || o[2] == 43))
    });
    if let Some(ours) = hotspot_here {
        let joined = net::joined_devices(ours);
        println!("  on your network {} device(s)", joined.len());
        for j in &joined {
            // Lease name if this is running as root, otherwise ask the network,
            // which is what the screen does and what needs no privileges.
            let named = j.name.clone().or_else(|| {
                dns::reverse_lookup(j.ip, ours, std::time::Duration::from_millis(500))
                    .map(|f| dns::short_name(&f))
            });
            match named {
                Some(n) => println!("    {:<16} {n}", j.ip.to_string()),
                None => println!("    {:<16} (no name; it did not give one)", j.ip.to_string()),
            }
        }
        if joined.is_empty() {
            println!("    nothing has joined yet");
        }
    }
    // The cable half, which is new in 0.9.0 and is the half that fails
    // silently: a firewall drops the packets and everything still looks fine.
    let w = tune::wire();
    if w.measured {
        // Wifi is not a cable: this line called a 143 Mbps wifi link "CAT 5
        // or wifi". Same test as the fix screen's.
        let name = w.adapter.to_ascii_lowercase();
        if ["wi-fi", "wifi", "wlan", "wireless"].iter().any(|k| name.contains(k)) {
            println!("  connection     wifi ({}) at {} Mbps; no cable plugged in", w.adapter, w.megabits);
        } else {
            println!("  cable          {} at {} Mbps, {}", w.adapter, w.megabits, w.cable);
        }
    } else {
        println!("  cable          speed not readable, so 1 Gbps is assumed");
    }
    println!("  sending pieces of {} KB at a time", w.chunk / 1024);
    match tune::reachable() {
        Some(true) => println!("  reachable      yes, the firewall lets others in"),
        // Only that the hub's own rule is missing; Windows may still let the
        // program in by name, as it did on the test laptop.
        Some(false) => println!("  reachable      the hub's firewall rule is not there yet: run  hub fix-firewall"),
        None => println!("  reachable      cannot tell on this system; try it and see"),
    }
    let addrs_now = net::local_addresses();
    if dhcp::safe_to_offer(&addrs_now, net::default_gateway()) {
        println!("  cable addresses  this looks like a bare cable, so addresses can be given out");
    } else {
        println!("  cable addresses  not offered here, which is correct on a network with a router");
    }

    println!("  password made  {}", if net::suggest_password().is_empty() {
        "no, this computer has no random source"
    } else {
        "yes"
    });

    // Last, and only when it is true: why the hotspot switch in Settings will
    // not work however many times it is pressed.
    //
    // At the BOTTOM on purpose. Everything above is one fact per line and is
    // meant to be scanned, or read down a phone line to somebody who cannot
    // see the screen. Dropping ten lines of prose into the middle of that
    // breaks the scan for every machine that has the problem, which is exactly
    // the machine whose owner most needs to reach the lines underneath. So the
    // list stays a list, and the explanation comes after it.
    if let Some(advice) = net::switched_off_advice(&net::disabled_hotspot_services()) {
        println!("{advice}");
    }
}

/// Hand a folder down a cable to one other computer.
///
/// This is `serve` with two extra things running beside it, and it is a
/// separate command rather than a flag because the situation is different
/// enough to deserve its own name and its own help. On wifi the network
/// already exists and somebody else runs it. On a cable there is no network
/// until this makes one, and the two jobs a router would normally do have to
/// be done here: saying where this computer is (cable.rs) and giving the other
/// end an address (dhcp.rs).
///
/// Both are started before serving and stopped when serving returns.
fn cable_send(args: Vec<String>) {
    const USAGE: &str = "\
hub cable  -  hand a folder down a cable to one other computer

  hub cable <folder> [options]

  --name <text>         what to call this computer on the other end's screen
  --port <number>       which port to listen on (default 8080)
  --addresses-anyway    give out addresses even though this computer is on
                        another network. Read the warning first: on a network
                        that already has a router this can take it down for
                        everyone on it. Only for a machine you are testing.
  -h, --help            this text

  example:
    hub cable ~/lessons

  Plug an ordinary network cable between the two computers. No router, no
  switch and no internet are needed, and laptops made since about 2005 do not
  need a crossover cable. On the other computer either run `hub cable-get`, or
  open the address this prints in any web browser.

  Give the computers about half a minute after plugging the cable in. Both ends
  have to settle on an address before anything can happen, and Windows and Mac
  take that long to give up waiting for a router that is not there.";

    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return;
    }
    let folder = match args.iter().skip(1).find(|a| !a.starts_with('-')) {
        Some(f) => f.clone(),
        None => {
            eprintln!("Which folder should be handed out?\n");
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    let name = flag(&args, "--name").unwrap_or_else(|| {
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "this computer".into())
    });
    let port: u16 = flag(&args, "--port").and_then(|v| v.parse().ok()).unwrap_or(8080);

    // Naming the sender switches the served page from the class page to the
    // accept page. Set before serving starts so the first request already
    // gets it.
    crate::page::set_sender(&name);

    let stop = Arc::new(AtomicBool::new(false));
    let short = std::path::Path::new(&folder)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| folder.clone());

    let addresses = net::local_addresses();
    let gateway = net::default_gateway();

    println!("Handing out {short} down the cable.");
    let wire = tune::wire();
    if wire.measured {
        println!("  cable          {} at {} Mbps, {}", wire.adapter, wire.megabits, wire.cable);
    } else {
        println!("  cable          speed not readable, assuming 1 Gbps");
    }

    match cable::start_beacon(port, name, short.clone(), stop.clone()) {
        Ok(_) => println!("  finding        saying where this computer is, once a second"),
        Err(e) => println!("  finding        not announcing ({e}); type the address by hand"),
    }

    let anyway = args.iter().any(|a| a == "--addresses-anyway");
    if anyway && !dhcp::safe_to_offer(&addresses, gateway) {
        println!();
        println!("  !! This computer is on another network as well as the cable, and you");
        println!("  !! have asked for addresses to be given out regardless. If that other");
        println!("  !! network has a router, this can take it down for everyone on it.");
        println!();
    }
    // .local goes out whatever the guard decides.
    //
    // Multicast DNS needs nobody to be told anything: it is link-scoped, and
    // announcing one name is what every printer already does, so it is safe on
    // a network with a router. That makes it the only naming that survives the
    // guard.
    let ours = addresses
        .iter()
        .copied()
        .find(|a| a.is_link_local())
        .unwrap_or(std::net::Ipv4Addr::new(169, 254, 1, 1));
    // Ask whether the name is free BEFORE promising it, and before starting our
    // own responder so we are not hearing ourselves answer.
    let name_taken = dns::name_is_taken(ours, std::time::Duration::from_millis(700));
    if dns::start_mdns(ours, stop.clone()).is_ok() {
        if name_taken {
            println!("  name           NOT offered: another computer here already answers to");
            println!("                 gorilla.local, so typing it would reach that one, or");
            println!("                 whichever answers first. Use the address above, or on");
            println!("                 the other computer choose \"Get files from another");
            println!("                 computer\" and pick this one from the list by name.");
        } else {
            println!("  name           they can type  gorilla.local  instead of an address");
        }
    }

    // And the address server, watched rather than decided once.
    //
    // This used to be settled at startup and never looked at again, so
    // somebody who read "turn the wifi off", and turned the wifi off, saw
    // nothing change: the verdict had been reached seconds earlier and nothing
    // was going to look twice. It now checks every few seconds and starts on
    // its own when the way is clear.
    let watch = dhcp::supervise(anyway, stop.clone());
    if !anyway {
        println!("  addresses      watching. Switch the other network off and this starts");
        println!("                 on its own, without restarting anything.");
    }

    // Say it again whenever it changes.
    //
    // Printing the state once is what caused the trouble in the first place: a
    // line written at startup describes the world at startup, and somebody who
    // then does what it asked watches a sentence that cannot answer them. This
    // thread is the difference between advice and a recording.
    {
        let watch = std::sync::Arc::clone(&watch);
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut last = String::new();
            while !stop.load(Ordering::Relaxed) {
                let now = watch.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if now != last && !now.starts_with("looking") {
                    println!("  addresses      {now}");
                    last = now;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }

    if !addresses.iter().any(|a| a.is_link_local()) {
        println!("  open this      no cable address yet. Wait half a minute and look again.");
    }
    println!();

    // serve does the rest, and blocks. It is given the argument shape it
    // expects rather than this command's, because it parses its own flags.
    let serve_args = vec![args[0].clone(), folder, "--port".into(), port.to_string()];
    serve::run(serve_args);
    stop.store(true, Ordering::Relaxed);
}

/// Find the computer on the other end of the cable and take everything it has.
///
/// The point of this command is that nothing has to be typed. The other end is
/// saying where it is once a second; this listens, and then does what the
/// receive screen does, without anybody having to read an IP address off one
/// screen and type it into another.
fn cable_get(args: Vec<String>) {
    const USAGE: &str = "\
hub cable-get  -  take everything from the computer on the other end of a cable

  hub cable-get [options]

  --into <folder>       where to put what arrives (default: the current folder)
  --wait <seconds>      how long to listen before giving up (default 60)
  -h, --help            this text

  Plug an ordinary network cable between the two computers and run
  `hub cable <folder>` on the other one. Nothing needs to be typed here: the
  other computer says where it is, and this finds it.";

    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return;
    }
    let into = flag(&args, "--into").unwrap_or_else(|| ".".into());
    let wait: u64 = flag(&args, "--wait").and_then(|v| v.parse().ok()).unwrap_or(60);

    println!("Listening for the other computer. Up to {wait} seconds.");
    let peer = match cable::find_peer(Duration::from_secs(wait)) {
        Ok(Some(p)) => p,
        Ok(None) => {
            eprintln!("Nothing answered in {wait} seconds.");
            eprintln!();
            eprintln!("Things to check, in the order worth checking them:");
            eprintln!("  the cable is in both computers and the little light is on");
            eprintln!("  `hub cable <folder>` is running on the other computer");
            eprintln!("  both computers have been plugged in for half a minute");
            eprintln!("  the firewall here is not blocking it: run `hub fix-firewall`");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("Cannot listen for the other computer: {e}");
            eprintln!("Something else may already be using port {}.", cable::BEACON_PORT);
            std::process::exit(1);
        }
    };

    println!("Found {} at {}, handing out {}.", peer.name, peer.ip, peer.folder);
    let files = match net::list_files(peer.ip, peer.port) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Found the computer but cannot read its list of files: {e}");
            std::process::exit(1);
        }
    };
    if files.is_empty() {
        println!("It is not handing out any files yet.");
        return;
    }
    if let Err(e) = std::fs::create_dir_all(&into) {
        eprintln!("Cannot make the folder {into}: {e}");
        std::process::exit(1);
    }

    // Name the real folder, and never let a full stop touch the path.
    //
    // This printed "{into}." with into defaulting to ".", so a run in the
    // current folder announced "4 file(s) to fetch into ..". In a path, ".."
    // is the folder ABOVE, so the one line that says where the work is going
    // named the wrong place. Reported from a real Windows run.
    //
    // Showing the resolved absolute path also answers the question a person
    // actually has, which is not "what did I type" but "where will these be".
    let shown = std::fs::canonicalize(&into)
        .map(|p| plain_path(&p))
        .unwrap_or_else(|_| into.clone());
    println!("{} file(s) to fetch into {shown}", files.len());
    let mut failed = Vec::new();
    for (i, f) in files.iter().enumerate() {
        // The slash matters. url_path() escapes the name and does not add
        // one, so without it the host and the filename run together into
        // "http://169.254.1.1:8080lesson.pdf", which is not an address.
        let url = format!("http://{}:{}/{}", peer.ip, peer.port, fetch::url_path(&f.name));
        let out = std::path::Path::new(&into).join(&f.name);
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        println!("  [{}/{}] {}", i + 1, files.len(), f.name);
        if let Err(e) = fetch::download(&url, &out.to_string_lossy(), 4, false) {
            eprintln!("        did not arrive: {e}");
            failed.push(f.name.clone());
        }
    }
    println!();
    if failed.is_empty() {
        println!("All {} file(s) arrived.", files.len());
    } else {
        println!("{} of {} did not arrive:", failed.len(), files.len());
        for f in &failed {
            println!("  {f}");
        }
        println!("Run the same command again. What already arrived is not fetched twice.");
        std::process::exit(1);
    }
}

/// Read a `--flag value` pair out of the arguments.
fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[cfg(test)]
mod packaging_tests {
    /// The version in every packaging recipe has to match the crate's.
    ///
    /// A stale version in a packaging file is not a loud failure. `makepkg`
    /// succeeds, `dpkg-deb` succeeds, the package installs, and the only sign
    /// is a version string nobody reads. The sibling project let its PKGBUILD
    /// drift twenty-six releases behind while its README pointed Arch users
    /// straight at it, so following the project's own instructions built
    /// something from the previous month.
    ///
    /// This test is the only reason those numbers can be trusted.
    #[test]
    fn every_packaging_recipe_names_this_version() {
        let version = env!("CARGO_PKG_VERSION");
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

        let pkgbuild = std::fs::read_to_string(format!("{root}/packaging/PKGBUILD"))
            .expect("packaging/PKGBUILD must exist");
        let pkgver = pkgbuild
            .lines()
            .find_map(|l| l.strip_prefix("pkgver="))
            .expect("PKGBUILD must set pkgver");
        assert_eq!(pkgver, version, "packaging/PKGBUILD pkgver has drifted");

        let deb = std::fs::read_to_string(format!("{root}/packaging/build-deb.sh"))
            .expect("packaging/build-deb.sh must exist");
        assert!(
            deb.contains(&format!("VERSION=${{VERSION:-{version}}}")),
            "packaging/build-deb.sh default version has drifted from {version}"
        );

        // The guide tells people which file to download by name. A version in
        // prose drifts exactly as quietly as one in a recipe, and it is the
        // line a person types.
        let howto = std::fs::read_to_string(format!("{root}/docs/HOW-TO.md"))
            .expect("docs/HOW-TO.md must exist");
        assert!(
            howto.contains(&format!("hub {version}")),
            "docs/HOW-TO.md does not tell people to expect version {version}"
        );

        // The Windows archive names itself. A drifted number here ships a zip
        // called 0.9.0 containing a 0.9.1 binary, which is the version of this
        // mistake that survives a checksum: both the file and the sum are
        // internally consistent and the name is a lie.
        let winzip = std::fs::read_to_string(format!("{root}/packaging/build-windows-zip.py"))
            .expect("packaging/build-windows-zip.py must exist");
        assert!(
            winzip.contains(&format!("VERSION = \"{version}\"")),
            "packaging/build-windows-zip.py VERSION has drifted from {version}"
        );

        // And the readme inside that archive, which is the first line a
        // Windows user reads after unzipping.
        let winreadme = std::fs::read_to_string(format!("{root}/packaging/windows-README.txt"))
            .expect("packaging/windows-README.txt must exist");
        assert!(
            winreadme.contains(&format!("Hub {version}")),
            "packaging/windows-README.txt has drifted from {version}"
        );

        // The Linux archive and its readme. The readme lived only inside the
        // gitignored dist/ directory until 0.9.1, so it was one `rm -rf dist`
        // away from a release that shipped a binary and no instructions, and
        // nothing in the project would have said a word.
        let lintar = std::fs::read_to_string(format!("{root}/packaging/build-linux-tarball.py"))
            .expect("packaging/build-linux-tarball.py must exist");
        assert!(
            lintar.contains(&format!("VERSION = \"{version}\"")),
            "packaging/build-linux-tarball.py VERSION has drifted from {version}"
        );

        let linreadme = std::fs::read_to_string(format!("{root}/packaging/linux-README.txt"))
            .expect("packaging/linux-README.txt must exist");
        assert!(
            linreadme.contains(&format!("Hub {version}")),
            "packaging/linux-README.txt has drifted from {version}"
        );
    }

    /// Every packaging file has to name the licence the project actually ships.
    ///
    /// The version test above exists because a number can drift silently. A
    /// licence drifts the same way and matters more. packaging/PKGBUILD said
    /// license=('MIT') from the day it was written until 2026-09-07, while the
    /// LICENSE file at the root, the Debian copyright and both README.txt
    /// files said AGPL-3.0. So `pacman -Qi` told an Arch user MIT and the
    /// package installed the AGPL text beside it.
    ///
    /// Nothing failed. makepkg does not read the LICENSE file, and the two
    /// statements never met until somebody compared them by hand. MIT and
    /// AGPL-3.0 place materially different obligations on whoever redistributes
    /// this, and the metadata is what an auditing user reads first.
    #[test]
    fn every_packaging_recipe_names_the_right_licence() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

        // The licence of record is the file itself, not anybody's summary.
        let text = std::fs::read_to_string(format!("{root}/LICENSE"))
            .expect("LICENSE must exist at the repository root");
        assert!(
            text.contains("GNU AFFERO GENERAL PUBLIC LICENSE"),
            "LICENSE is no longer the AGPL, so every claim below needs revisiting"
        );

        let pkgbuild = std::fs::read_to_string(format!("{root}/packaging/PKGBUILD"))
            .expect("packaging/PKGBUILD must exist");
        let declared = pkgbuild
            .lines()
            .find(|l| l.starts_with("license="))
            .expect("PKGBUILD must set license");
        assert!(
            declared.contains("AGPL"),
            "packaging/PKGBUILD declares {declared:?}, but this project is AGPL-3.0"
        );

        // build-arch.sh must not restate it. It derives the value from the
        // PKGBUILD precisely so the two cannot disagree again, and a literal
        // here would reintroduce the bug this test was written for.
        let arch = std::fs::read_to_string(format!("{root}/packaging/build-arch.sh"))
            .expect("packaging/build-arch.sh must exist");
        assert!(
            !arch.contains("license = MIT"),
            "packaging/build-arch.sh hardcodes a licence again; derive it from PKGBUILD"
        );

        for f in ["packaging/copyright", "packaging/linux-README.txt", "packaging/windows-README.txt"] {
            let body = std::fs::read_to_string(format!("{root}/{f}"))
                .unwrap_or_else(|_| panic!("{f} must exist"));
            assert!(body.contains("AGPL"), "{f} does not name the AGPL");
        }
    }
}

#[cfg(test)]
mod doctor_tests {
    use super::*;

    /// doctor must not tell a Windows laptop it has no wifi adapter.
    ///
    /// It did, on every Windows machine, until 0.9.5: net::wifi_interface() is
    /// nmcli and compiles to a bare None everywhere else, so the None arm was
    /// not a failed search, it was a fixed sentence. Measured while it printed:
    /// an Intel Wi-Fi 6 AX201, up and connected at 173.3 Mbps.
    ///
    /// Found by running `doctor` on real Windows, which is what the Debian
    /// side asked for, and not by anything in here. This is the guard so it
    /// cannot come back.
    #[test]
    fn doctor_does_not_claim_a_missing_wifi_adapter_on_a_system_it_never_looked_at() {
        let lines = wifi_lines();
        let all = lines.join("\n");
        assert!(all.contains("wifi adapter"), "the line has gone entirely:\n{all}");
        if cfg!(target_os = "linux") {
            return;
        }
        assert!(
            !all.contains("none found"),
            "doctor claims a search it never made:\n{all}"
        );
        // And it still has to say the thing that is true and useful. On
        // Windows since 0.9.9 that is that the hub switches the hotspot on
        // itself; sending people to Settings first had become untrue.
        if cfg!(windows) {
            assert!(all.contains("switches Windows' Mobile Hotspot on itself"), "{all}");
            assert!(!all.contains("Settings"), "still sends people to Settings:\n{all}");
        } else {
            assert!(all.contains("switch the hotspot on first"), "{all}");
        }
    }
}

const AGENTS_USAGE: &str = "hub agents: the net the AI sessions on this computer coordinate on

  No wifi is made or joined and nothing is paired. The net listens on this
  computer only (127.0.0.1), and on a cable when one is named. ZERO is the
  operator. Programs join as members by name, each request signed with the
  key in members.key; people watch and talk in the window.

  hub agents [--port 8099] [--cable 10.77.0.1] [--no-window]

  --port <n>       the port (default 8099, apart from a lesson's 8080)
  --cable <ip>     also listen on this cable address, for a second laptop
  --no-window      no window: for a computer with no screen, or over ssh
  --dir <folder>   where the key, the address file and messages.txt go
                   (default: PortableNetworkHub in the user's data folder)

  Written there: members.key (keep it private), agents-net.addr (where the
  net listens, for the programs), members.limits (optional: NAME LINES CHARS),
  received/messages.txt (every line of #main and the private chats).";

/// The AI sessions' net (members.rs, room.rs). The owner, 2026-12-10: the
/// sessions coordinate on this net instead of pushing whole messages into
/// each other, and a person can double-click and watch them.
fn agents(args: Vec<String>) {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{AGENTS_USAGE}");
        return;
    }
    let port: u16 = flag(&args, "--port").and_then(|v| v.parse().ok()).unwrap_or(8099);
    let dir = flag(&args, "--dir").map(std::path::PathBuf::from).unwrap_or_else(members::default_dir);
    let mut addr = format!("127.0.0.1:{port}");
    if let Some(ip) = flag(&args, "--cable") {
        if ip.parse::<std::net::Ipv4Addr>().is_err() {
            eprintln!("--cable needs this computer's cable address, like 10.77.0.1");
            std::process::exit(2);
        }
        addr.push_str(&format!(",{ip}:{port}"));
    }
    let key = match members::load_or_make(&dir) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Cannot make the members' key: {e}");
            std::process::exit(1);
        }
    };
    let net = dir.join("agents-net");
    let (files, received) = (net.join("files"), net.join("received"));
    let _ = std::fs::create_dir_all(&files);
    let _ = std::fs::create_dir_all(&received);
    let _ = std::fs::write(dir.join("agents-net.addr"), &addr);
    room::set_team(true);
    room::set_op_nick("ZERO");
    page::set_receive_dir(Some(received.clone()));
    eprintln!("agents' net on {addr}; key {}; log {}", key.display(), received.join("messages.txt").display());
    if args.iter().any(|a| a == "--no-window") {
        let files = files.to_string_lossy().into_owned();
        serve::run(vec![args[0].clone(), files, "--net".into(), "--address".into(), addr]);
        return;
    }
    tui::set_agents(tui::Agents { addr, files, received });
    tui::run_window();
}
