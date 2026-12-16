<!-- Version: 1.8.0 · updated 26-09-24-17-00 -->
# Gorilla Portable Network Hub

<!-- WHO-THIS-IS-FOR: managed block, do not edit by hand -->

**Turn a laptop into the network: hand a folder to every device in the room, with no internet and no router.**

Built for the people every other tool prices out: kids with no credit
card, 15-year-old laptops, data sold by the megabyte. Free forever, by
design, not as a trial.
Why, with the numbers: [PHILOSOPHY.md](https://github.com/gorillanobakaa-dot/Gorilla.Opencode/blob/main/PHILOSOPHY.md)

<!-- /WHO-THIS-IS-FOR -->

A laptop that **creates a network where none exists**, and hands a folder to
every device in the room. The children's machines need no app, no account, no
privileges and no internet, ever: a browser from 2009 is enough. Nothing here
phones home, checks a licence, or expires.

Run `hub` with no arguments and it opens the screen. That is the way in for
anybody who is not the person who wrote it.

[![The teacher's screen on a 2012 laptop: the hub roster showing a wifi network it created, the password, the address to type, and a real phone connected and named](docs/screenshots/gallery/hero-desktop-with-live-roster.png)](docs/screenshots/gallery/hero-desktop-with-live-roster.png)

**New to it? Start with the step-by-step guide: [docs/HOW-TO.md](docs/HOW-TO.md).**
Written for somebody who has never opened a terminal, with a picture of every
screen.

---

## For AI sessions: `hub agents` (G14.52, G14.53)

`hub agents [--port 8099] [--cable IP] [--no-window]` runs the same room as a net for programs on one computer
(and a cable): no wifi, ZERO is the operator, each program joins as a signed member (HMAC-SHA256 with `members.key`)
and reads only "anything after N" (`/net/lines?after=N`) instead of having whole messages pushed into it. People watch
and talk in the window. It works offline on Windows and Linux; every agent uses the same calls
(`fieldkit hub say|read|who|check|answer`). Nothing leaves the computer and the cable.

## New in 0.11.0: a window, a net with a briefing, one room

- **The hub is a window now**: every screen the person in charge sees has
  buttons, lists and menus. The terminal is no longer the product.
- **Open a net.** A team leader's way in: your name on the net, the wifi name
  and password, and the briefing. One button brings the wifi up and opens the
  main channel. No folder needed; files can be handed out later from inside.
  Built for a rescue team in a disaster area or a medical team at an outbreak
  as much as for a class: "ZERO has been established", read by everybody who
  joins.
- **The briefing comes first** on every phone and every joining laptop, with
  an **I HAVE READ IT** button; the list of people says who has read it, and a
  changed briefing is unread by everybody again.
- **One room, like a radio net**: everybody writes in # main, a **comms
  check** counts who can hear, HELP is one tap and always on, private chats
  open as windows. **Join a net nearby** puts a laptop in the room with one
  button.

In plain language: [docs/0.11.0-WHAT-CHANGED.md](docs/0.11.0-WHAT-CHANGED.md).
For developers: [docs/0.11.0-DEVELOPER-NOTES.md](docs/0.11.0-DEVELOPER-NOTES.md).
The guide below still shows the terminal screens of 0.10.0; the window's
pictures follow.

## New in 0.10.0: talking both ways, and private help for children

<a href="docs/screenshots/gallery/phone-0.10.0-help-page.png"><img src="docs/screenshots/gallery/phone-0.10.0-help-page.png" width="240" align="right" alt="The private help page on a phone: HIDE THIS, I NEED TO TALK TO SOMEONE, and a box to write privately"></a>

- **Each child can talk to the teacher**, and the teacher answers each one
  from the laptop (**m**). Answers appear on the phone by themselves; seen
  marks go both ways; the teacher can write first.
- **Private help.** Some children cannot say what is wrong in front of the
  class, their family or visiting officials. A HELP page lets them reach one
  **trusted adult** (the teacher, or somebody else who signs in on their own
  phone) with one tap, **I NEED TO TALK TO SOMEONE**, or in writing. Nothing
  rings or pops up; **HIDE** leaves no trace on the phone; the adult can ask
  quietly to talk. Off until switched on at the start of the lesson.
- **Every private word is kept, locked** with the adults' passwords (standard
  ciphers, checked against their published test values).
- **The children's pages in six languages**: English, French, Swahili,
  Portuguese, Dari and Pashto (right to left). *First drafts, not yet checked
  by native speakers.*

Not yet tried on a real phone over the air, and not yet reviewed by
child-protection professionals: both before it reaches a child.
In plain language: [docs/0.10.0-WHAT-CHANGED.md](docs/0.10.0-WHAT-CHANGED.md).
For developers: [docs/0.10.0-DEVELOPER-NOTES.md](docs/0.10.0-DEVELOPER-NOTES.md).

<br clear="right">

## New in 0.9.10: it explains itself

<a href="docs/screenshots/gallery/phone-0.9.10-class-page.png"><img src="docs/screenshots/gallery/phone-0.9.10-class-page.png" width="260" align="right" alt="The class page on a phone in 0.9.10: three numbered parts, each with a line saying what its buttons do"></a>

- **The phone page reads like instructions.** Three numbered parts, a line
  under each saying what its buttons do, a send button that counts up
  (*SENDING... 40% - KEEP THIS PAGE OPEN*), and a result that says what
  happened and what to do next.
- **The teacher's screens explain themselves** where the question comes up:
  what each first-screen choice does, what each start-screen line is for,
  what the tick marks mean, and **h** for one page of help while handing out.
- **The network no longer drops when the room goes quiet.** Windows switches
  its hotspot off after five minutes with no phone on it; the hub stops it
  doing that, and puts the setting back when it ends.
- **Measured on a 2022 laptop:** about **23 MB every second** to a Wi-Fi 6
  phone, three and a half times the 2012 laptop's speed, at 4% processor.
  [bench/RESULTS-WINDOWS.md](bench/RESULTS-WINDOWS.md).

In plain language: [docs/0.9.10-WHAT-CHANGED.md](docs/0.9.10-WHAT-CHANGED.md).
For developers: [docs/0.9.10-DEVELOPER-NOTES.md](docs/0.9.10-DEVELOPER-NOTES.md).

<br clear="right">

## New in 0.9.9 (Windows)

Found by using it with real phones on a laptop far from any town: no internet,
no router, just the laptop and the phones.

[![Handing out on Windows: the network Gorilla Hub, the channel it is really broadcasting on, and two codes side by side, one to join the wifi and one to open the page](docs/screenshots/gallery/windows-0.9.9-handing-out-codes.png)](docs/screenshots/gallery/windows-0.9.9-handing-out-codes.png)

- **Windows makes its own wifi network.** No Settings page, no administrator,
  and it works with no internet at all. It uses 2.4 GHz, which every phone can
  see, shows the channel it is really on, brings itself back if Windows drops
  it, and switches off when the window is closed.
- **The codes scan.** Every code the program had ever drawn was unreadable; one
  small part was written backwards. Scan the first and the phone joins; the
  page then opens by itself.
- **Laptops that have been "sped up"** are caught on the first screen, and the
  missing parts of Windows are switched back on with one permission prompt.
- **Files:** lists that fill the window and go one folder at a time, a question
  before ticking a folder of thousands, received work in one folder you can
  find, **accept it all with one key**, and on the phone a REMOVE button for a
  file picked by mistake.

What changed, in plain language: [docs/0.9.9-WHAT-CHANGED.md](docs/0.9.9-WHAT-CHANGED.md).
For developers, every change and how it was measured:
[docs/0.9.9-DEVELOPER-NOTES.md](docs/0.9.9-DEVELOPER-NOTES.md).

---

## The story, told by the screens it happened on

Everything below is a real screenshot from the field days of 25 August 2026:
one very old laptop being the entire network, one plain unmodified Windows
laptop and one Xiaomi phone as the class, browser only, nothing installed on
either. The harshest honest conditions we could assemble, on purpose. This is
what the rooms this is built for actually look like: Kabul, Mogadishu, Goma,
Luanda, or simply a school where the router money never arrived.

### Where it started

[![A phone browser showing a connection error after joining the hotspot: this network has no internet, and nothing else](docs/screenshots/gallery/before-edge-no-internet-error.jpeg)](docs/screenshots/gallery/before-edge-no-internet-error.jpeg)

This is the first thing a real phone said to the first version: *this network
has no internet*, and then nothing. A child at this screen is stuck, and no
child should need to know what an IP address is. The fix became the founding
feature: the hub answers the phone's own "is there internet?" check in a way
that makes the phone itself open the class page, the same trick every hotel
wifi uses, pointed at a lesson instead of a bill.

### What a child sees now

[![The class page in a phone browser: a green box saying the work was handed in, a file with READ and GET IT buttons, a form to hand in work, and a box to send a note to the teacher](docs/screenshots/gallery/phone-handed-in-confirmation.jpeg)](docs/screenshots/gallery/phone-handed-in-confirmation.jpeg)

Join the wifi, and the page appears by itself. Big buttons. READ opens a file
right there, GET IT keeps it, *Hand in your work* takes several files at once,
and there is a box to write to the teacher. No app store, no sign-up, no
JavaScript, and it works on browsers back to 2009 because the phones in these
rooms are the phones nobody else wanted.

### The first note ever sent through it

[![The teacher's roster showing a live transfer at full speed, and beneath it the first note a real phone sent: Yo teacher. Leave the kids alone](docs/screenshots/gallery/roster-live-progress-and-first-note.png)](docs/screenshots/gallery/roster-live-progress-and-first-note.png)

The first message a real human sent across this thing was *"Yo teacher. Leave
the kids alone."* One word shy of the anthem, which of course leaves *them*
kids alone. It arrived attributed: name, device, and a short tag derived from
the hardware that no child can type their way out of. Thirty identical phones
and a class-clown name policy are assumed from the start, because the tester
assumed them first, forty-six years after somebody first put that sentiment to
a bass line.

### The failure we kept

[![The waiting-work screen showing a piece of handed-in work whose device column has fallen back to a bare network address, because the laptop that sent it never told the network its name](docs/screenshots/gallery/waiting-work-with-the-device-column-empty.png)](docs/screenshots/gallery/waiting-work-with-the-device-column-empty.png)

An hour after a release, a laptop handed in work and the record showed only a
number where the device should be. Phones announce their names; laptops often
do not, and nothing had ever tested that. The screenshot stays in the gallery
because the fix only makes sense next to what it fixes: the record now asks
the browser, which has been announcing roughly what it is on every request all
along. Every bug this project finds is written up, not buried; the two
explanations that turned out wrong during the speed hunt below are still on
the record too, withdrawn in place.

### The teacher stays in charge

[![The class screen listing two devices by their chosen names with hardware tags, one row highlighted, above plain text explaining that a paused device keeps the wifi but loses the lesson, and that a phone can come back wearing a different name](docs/screenshots/gallery/class-screen-two-devices-and-the-limits.png)](docs/screenshots/gallery/class-screen-two-devices-and-the-limits.png)

Pause one device and it keeps the wifi but loses the lesson: no files, no
handing in, no notes, and a page that says so, which un-pauses itself when the
teacher relents. Change the wifi password and the whole room is knocked off at
once. The screen states the limits out loud, because a teacher who believes a
pause is a lock will otherwise be corrected by a child, in front of a class.

### The invisible thief

[![The send form with the wifi channel field set to 13, an explanation that channels are lanes on the same road, and the radio's own allowed list reading 1 to 14](docs/screenshots/gallery/send-form-channel-13-lanes-explained.png)](docs/screenshots/gallery/send-form-channel-13-lanes-explained.png)

One evening the same transfer that had run at 7 MB/s ran at 4.7, and every
counter said everything was fine: retries clean, receiver happy, laptop cool.
The thief was the wifi channel, picked automatically, and the proof was
surgical because nobody stopped the download: the network was moved to another
channel **underneath the live transfer**, the stream rode through the gap, and
the same connection immediately ran a third faster. A crowded lane looks fine
from the front of the room; it is just slow. So the teacher got the dial, and
the list of lanes it offers is read from the radio and the country, never
assumed. The full hunt, with every suspect and every number, is in
[bench/RESULTS.md](bench/RESULTS.md). (That dial is on Linux. On Windows,
Windows picks the channel; the hub chooses the band and shows the channel.)

### The receipt

[![The roster at rest at the end of the evening: one device on the network, none moving files, 5.7 GB sent, the client still listed by name](docs/screenshots/gallery/roster-after-5.7gb-none-moving.png)](docs/screenshots/gallery/roster-after-5.7gb-none-moving.png)

End of the field day: a 5.7 GB database delivered in one piece to a machine
running nothing but Edge, across a transfer that survived its own network
being re-tuned mid-flight, served by a 2012 laptop that never left 4% CPU.
The screen looking bored is the point.

---

## How fast it is, measured on two laptops

### A 2012 Sony on Linux: 73% of what the radio can physically do

This laptop's wifi is a 1x1 Atheros AR9485 from 2012. Its hardware ceiling,
read from the driver, is **72.2 Mbit/s**. Nothing can go faster than that on
this machine.

| | measured | of the 72.2 Mbit/s ceiling |
|---|---|---|
| **this tool, four connections** | **6.57 MB/s** (52.56 Mbit/s) | **72.8%** |
| this tool, best second | 7.04 MB/s (56.32 Mbit/s) | 78.0% |
| a browser alone, clean channel | 6.07 MB/s (48.6 Mbit/s) | 67.3% |
| speedtest.net over the ISP | 5.36 MB/s (42.86 Mbit/s) | 59.4% |

Textbook TCP efficiency over 802.11n is around 60%, which is what the internet
path gives. Over its own hotspot this tool holds **73%**, sustained. The
ceiling is airtime, not software: the peak is 7.0 MB/s at every connection
count from one to 32, so four is the default for having the best mean and the
lowest variance, not for being fastest.

Full sweeps, the method, and what is NOT proven: [bench/RESULTS.md](bench/RESULTS.md).

### A 2022 ThinkPad on Windows: three and a half times faster, 67% of the radio

An Intel Wi-Fi 6 AX201 (two antenna streams), Windows 11, the network made by
the hub on 2.4 GHz, to a Wi-Fi 6 phone two metres away. The link's top rate,
as Windows reports it, is **286.8 Mbit/s**. Figures are the phone's own count
of what arrived.

| | measured | of the 286.8 Mbit/s link |
|---|---|---|
| **one connection, best 30 seconds** | **23.86 MB/s** (191 Mbit/s) | **66.6%** |
| one connection, whole 2 minutes | 22.93 MB/s (183 Mbit/s) | 64.0% |
| four connections, best 30 seconds | 22.63 MB/s (181 Mbit/s) | 63.1% |
| the laptop's processor while doing it | about 4% | |

**85% was the goal and was not reached.** On Windows the radio is driven by
Intel's closed driver, and the settings that pack the air more tightly are not
reachable from outside it; on the Sony they were, through the open driver and
the owner's own kernel. What was tried, what was not, and why:
[bench/RESULTS-WINDOWS.md](bench/RESULTS-WINDOWS.md).

**Status: not finished.** What works and is measured: the laptop becomes a
properly configured access point, whole folders move across it either as one
streamed download or file by file with resume and per-piece verification, and
there is a screen to drive it all from. What is unproven: everything involving
thirty devices in one room at once, and the Arch package has never met an Arch
machine.

## Read these in order

| | |
|---|---|
| [bench/RESULTS.md](bench/RESULTS.md) | **the numbers, on one page**, for the 2012 laptop on Linux. What it achieves, against what the hardware can physically do, and what is NOT proven |
| [bench/RESULTS-WINDOWS.md](bench/RESULTS-WINDOWS.md) | the same for a 2022 laptop on Windows, with both laptops' specifications side by side |
| [docs/HOW-TO.md](docs/HOW-TO.md) | **start here if you want to use it.** The step-by-step guide for 0.10.0, with a picture of every screen and every key on one page, written for somebody who has never opened a terminal |
| [docs/WHY-THIS-EXISTS.md](docs/WHY-THIS-EXISTS.md) | the layman track. What the problem is and what was proved, in plain language |
| [docs/DEVELOPER.md](docs/DEVELOPER.md) | the developer track. Architecture, wire format, every measurement with its method |
| [docs/SCREENSHOTS.md](docs/SCREENSHOTS.md) | every screen, photographed on real hardware |
| [docs/0.9.0-WHAT-CHANGED.md](docs/0.9.0-WHAT-CHANGED.md) | what 0.9.0 added, in plain language, including what is not yet proven |
| [docs/0.9.0-DEVELOPER-NOTES.md](docs/0.9.0-DEVELOPER-NOTES.md) | the same release as an audit trail: every decision, what was abandoned, and why |
| [docs/0.9.0-WHAT-CHANGED-PART-2.md](docs/0.9.0-WHAT-CHANGED-PART-2.md) | what the owner found by using it, in plain language, including a near miss |
| [docs/0.9.0-DEVELOPER-NOTES-PART-2.md](docs/0.9.0-DEVELOPER-NOTES-PART-2.md) | three stale-state faults in the address guard, and how each was measured |
| [docs/0.9.0-HANDOVER-TO-THE-LINUX-SIDE.md](docs/0.9.0-HANDOVER-TO-THE-LINUX-SIDE.md) | what the Linux side still has to settle, and why each question is asked |
| [docs/0.9.1-WHAT-CHANGED.md](docs/0.9.1-WHAT-CHANGED.md) | a test that failed once in twenty-five runs, and why a rerun was the wrong answer |
| [docs/0.9.1-DEVELOPER-NOTES.md](docs/0.9.1-DEVELOPER-NOTES.md) | the same, as an audit trail: the diagnostic, the measurements, and what is still not proven |
| [docs/0.9.9-WHAT-CHANGED.md](docs/0.9.9-WHAT-CHANGED.md) | Windows makes its own wifi network, phones find it and land on the page, in plain language |
| [docs/0.9.9-DEVELOPER-NOTES.md](docs/0.9.9-DEVELOPER-NOTES.md) | a day of field testing with real phones: each fault, how it was measured, and where the fix is |
| [docs/0.9.10-WHAT-CHANGED.md](docs/0.9.10-WHAT-CHANGED.md) | the pages and screens explain themselves; the network stays up in a quiet room; how fast a newer laptop is, in plain language |
| [docs/0.9.10-DEVELOPER-NOTES.md](docs/0.9.10-DEVELOPER-NOTES.md) | each change and how it was checked, the Windows bench tools, and what is not yet seen working |
| [docs/0.10.0-WHAT-CHANGED.md](docs/0.10.0-WHAT-CHANGED.md) | talking both ways, private help for children, six languages, in plain language |
| [docs/0.10.0-DEVELOPER-NOTES.md](docs/0.10.0-DEVELOPER-NOTES.md) | the message model and its polling, the adult's page, the locked record's format and ciphers, the translation table and its tests |
| [docs/0.9.8-WHAT-CHANGED.md](docs/0.9.8-WHAT-CHANGED.md) | one fewer thing to type, because somebody actually checked |
| [docs/0.9.8-DEVELOPER-NOTES.md](docs/0.9.8-DEVELOPER-NOTES.md) | settling a judgement call with a controlled experiment, and why over-reporting is unfalsifiable |
| [docs/0.9.7-WHAT-CHANGED.md](docs/0.9.7-WHAT-CHANGED.md) | the laptop is not broken, somebody switched part of it off: in plain language |
| [docs/0.9.7-DEVELOPER-NOTES.md](docs/0.9.7-DEVELOPER-NOTES.md) | diagnosing a modified machine, why the message is the feature, and what is only reasoned |
| [docs/0.9.6-WHAT-CHANGED.md](docs/0.9.6-WHAT-CHANGED.md) | a line that told every Windows laptop it had no wifi, in plain language |
| [docs/0.9.6-DEVELOPER-NOTES.md](docs/0.9.6-DEVELOPER-NOTES.md) | the same as an audit trail, plus the three Windows commits that shipped inside 0.9.5 |
| [bench/cable/](bench/cable/) | testing the cable with the network genuinely off, unattended |
| [bench/](bench/) | the raw research: source reading, measurements, corrections, open questions |

Both tracks are complete. The layman one is a different language, not a
simplification.

## What is here

One binary, `hub`, with a screen and six commands inside it. Wifi for a room
full of devices, a cable for one other laptop, and the two do not replace each
other: whichever the room allows is the one you use.

```
src/hub/src/tui.rs      the screen a teacher uses: hand out, or go and get
src/hub/src/term.rs     raw mode, size, keys, and a frame that is exactly
                        the height of the terminal
src/hub/src/net.rs      finding the other machine, making the wifi network,
                        and asking the radio which channels are allowed
src/hub/src/serve.rs    HTTP/1.1 with byte ranges and keep-alive
src/hub/src/page.rs     the class page: captive portal, uploads, notes
src/hub/src/zip.rs      the GET EVERYTHING button: a whole folder streamed
                        as one download, never staged, nothing compressed
src/hub/src/qr.rs       the join-by-camera code, drawn without a library
src/hub/src/fetch.rs    parallel, resumable, verifying client
src/hub/src/sums.rs     per-piece SHA-256 across every core
src/hub/src/sha256.rs   142 lines, no dependencies
src/hub/src/cable.rs    saying where this computer is, down a bare cable
src/hub/src/dhcp.rs     giving the other laptop an address, because Linux
                        waits for one forever and no router is coming
src/hub/src/tune.rs     reading the wire speed once, and sizing the work
                        to match it
bench/                  measurements, design notes, corrections
```

Rust, `std` only, **no dependencies at all**, screen included. There is no
terminal-UI library, no HTTP library, no zip library and no QR library in
here: each would have added more to the download than the code that replaced
it.

| | bytes |
|---|---|
| three separate command-line tools | 1,262,576 |
| merged into one binary | 514,480 |
| with the whole screen added | 596,960 |
| **0.8.0, with folders, the streamed archive, the QR code and the channel picker** | **761,224** |
| the same 0.8.0 built for Windows | 653,824 |
| **0.9.0, adding the cable, the address server and the wire tuning** | **not measured on Linux yet** |
| the same 0.9.0 built for Windows, as published | 828,928 |
| 0.9.0 built for Linux, static, runs on any distribution | 913,016 |
| **0.9.1, a test-harness fix and packaging that verifies itself** | |
| the same 0.9.1 built for Windows | 828,928 |
| 0.9.1 built for Linux, static, runs on any distribution | 913,016 |
| **0.9.2, the cable address, the port 80 message and the licence** | |
| 0.9.2 built for Linux, static, with musl-gcc rather than zig | 992,592 |
| the same 0.9.2 built for Windows | not measured yet |
| **0.9.3, the first screen says which version it is** | |
| 0.9.3 built for Linux, static, with musl-gcc rather than zig | 992,592 |
| the same 0.9.3 built for Windows | not measured yet |
| **0.10.0, talking both ways, private help, six languages** | |
| **0.10.0 built for Windows** | **956,416** |
| **0.9.10, pages and screens that explain themselves** | |
| **0.9.10 built for Windows, as published** | **830,464** |
| **0.9.9, Windows makes its own wifi network; codes that scan** | |
| **0.9.9 built for Windows, as published** | **819,200** |
| 0.9.9 built for Linux, cross-built here with zig, never published | 984,128 |
| **0.9.8, one fewer service to switch on, measured** | |
| **0.9.8 built for Windows, as published** | **842,752** |
| 0.9.8 built for Linux, cross-built here with zig, never published | 922,600 |
| **0.9.7, telling somebody their laptop was switched off, not broken** | |
| **0.9.7 built for Windows, as published** | **842,752** |
| 0.9.7 built for Linux, cross-built here with zig, never published | 922,600 |
| **0.9.6, doctor stops claiming a search it never made** | |
| **0.9.6 built for Windows, as published** | **839,168** |
| 0.9.6 built for Linux, cross-built here with zig, never published | 922,552 |
| **0.9.5, a hint that fits the window** | |
| 0.9.5 built for Linux, static, with musl-gcc rather than zig | 1,000,784 |
| **0.9.5 built for Windows, as published** | **838,656** |
| **0.9.4, names instead of addresses, and a code for a camera** | |
| 0.9.4 built for Linux, static, with musl-gcc rather than zig | 1,000,784 |
| 0.9.4 cross-built for Windows on Linux, never published | 844,800 |

The 0.9.0 rows above said 700,416 and 858,160 until 0.9.1. Both were measured
before the icon was embedded and never updated, so the table understated the
published files by about 128 KB and 55 KB. It is corrected here rather than
quietly, because a table of costs that is not checked is worth less than no
table: the numbers now match what the release page actually serves. 0.9.1 adds
nothing to either binary, which is what a release touching only comments and
test code should do, and is why the figures repeat.

0.10.0 costs 125,952 bytes on Windows over 0.9.10 (830,464 to 956,416), for the messages,
the private help pages, the adult's pages, the locked record and its ciphers, and the
translation table in six languages. How that splits between them was not measured.

0.9.10 costs 11,264 bytes on Windows over 0.9.9 (819,200 to 830,464), for the help page, the
explanations on each screen, the phone page's instructions and its upload script, and the
timeout switch, and scrolling for long messages. How that splits between text and code was not measured.

0.9.9 is 23,552 bytes smaller on Windows than 0.9.8 (842,752 to 819,200) while adding a
good deal of code: the Windows hotspot, the services fix, the column lists. That is
measured, not explained; the build toolchain on this laptop has changed since 0.9.8
and may account for it. The Linux cross-build grew by 61,528 bytes (922,600 to 984,128).

0.9.8 is the same size as 0.9.7 to the byte, at 842,752. It removes one entry
from a list of two lines and adds a test, and those happen to cancel out.

0.9.7 costs 3,584 bytes on Windows over 0.9.6, 839,168 to 842,752. Almost all
of that is the text itself: a page of plain English explaining that two
Windows services have been switched off, which two, and the exact lines to
type to put them back. The check that decides whether to print it is three
calls to reg query and a hex parse. On the hardware this is for, 3.5 KB is
nothing against a teacher concluding the laptop is broken and stopping.
It changes nothing on Linux, where the check returns an empty list.

0.9.6 costs 512 bytes on Windows over 0.9.5, 838,656 to 839,168, and that is
the whole of it: three lines of text replacing one. It changes nothing on
Linux, where the wording it replaces never appeared, so there is no Linux
figure to compare and no reason to build one.

0.9.5 is the same size as 0.9.4 to the byte, at 1,000,784: it removes ten
characters from one hint line and adds a test.

The published Windows figure is 838,656 and was measured on the machine that
built it, with rustc 1.98.1 on the x86_64-pc-windows-gnu host, which is mingw
rather than MSVC: the same family as the 844,800 cross-build, and not the same
number. The 6,144 bytes between them are the linker's, not this program's, and
that is the point of saying which toolchain produced each row. 1,024 of the
838,656 are the version resource added in this release, so the code itself came
to 837,632.

Right-clicking hub.exe and opening Details now shows 0.9.5, the name of the
program and the licence. Before this release that pane was empty. The menu
screen has named the version since 0.9.3, which is no help at all to somebody
holding a copy that arrived on a memory stick: they are looking at it in
Explorer, and an executable with no publisher and no version is exactly the
shape of the thing an IT department tells people to delete. It costs 1,024
bytes and is built by the same windres already there for the icon, so it adds
no dependency.

0.9.4 costs 8,192 bytes over 0.9.3, measured. That is the whole of it: asking
a machine what it is called, refusing to promise a name another machine already
answers to, and putting the page address in a code a camera can read. It buys
back a person typing four numbers and three dots, which on the hardware this is
for is the difference between a lesson starting and a lesson not starting.

The Windows figure is a cross-build made with mingw on the Debian machine, so
it is comparable with earlier Windows rows only in the loosest sense; the
published Windows binaries are built on Windows. It is written down because a
number nobody measured is worse than one with its method attached.

0.9.3 is byte for byte the same size as 0.9.2, and that is measured rather
than assumed: both are 992,592. Putting the version on the first screen cost
nothing because the version string was already in the binary for `--version`
and the formatting it needed was already there too. A row that repeats is
worth more than a row that is missing, so it is written down.

The 0.9.2 Linux figure is measured but is NOT comparable with the rows above
it, and is marked with its linker for that reason. Every earlier Linux binary
was linked by zig and is plain static; this one was linked by musl-gcc on a
Debian machine and is static-pie, which is a different layout, not 79,576 bytes
of new program. 0.9.2 adds no features. The two numbers can only be compared
once the same release is built both ways, and saying so is cheaper than a table
that quietly compares two different things.

On the connections this is for, the whole program is about a minute of
somebody's life. Everything it gained since the first release cost 246,744
bytes.

The access point rig used to take the measurements lives separately in
`Scripts.For.Work/wifi-ap-lab/`, because those are bench instruments rather
than part of the product.

## Installing

Built packages for all three are on the
[releases page](https://github.com/gorillanobakaa-dot/Gorilla.Portable.Network.Hub/releases).
[docs/HOW-TO.md](docs/HOW-TO.md) walks through each one with pictures.

**Debian, Ubuntu, Mint:**

```
sudo dpkg -i gorilla-portable-network-hub_0.9.5_amd64.deb
```

**Arch, CachyOS, Manjaro:**

```
sudo pacman -U gorilla-portable-network-hub-0.9.5-1-x86_64.pkg.tar.zst
```

Or from source with `makepkg -si` in `packaging/`. The Arch package is
assembled to spec and structurally verified on a Debian machine; it has not yet
been installed on an Arch one, and that is exactly the kind of thing worth
telling us about.

**Windows 10 and 11:** unzip `hub-0.10.0-windows-x86_64.zip` and double-click
`hub.exe`. From 0.9.9 the hub switches Windows' hotspot on itself; nothing to
set up in Settings. If the first screen says the computer is not ready, choose
*Fix problems with this computer* and say Yes to Windows' permission prompt.

The newest Linux packages are 0.9.5; the Linux build of 0.10.0 is being tested.

**From this repository:**

```
cd src/hub && cargo build --release && cd ../..
./packaging/build-deb.sh          # or ./packaging/build-arch.sh
sudo dpkg -i packaging/build/gorilla-portable-network-hub_*_amd64.deb
```

It installs `hub`, a menu entry called **Portable Network Hub**, a man page, and
both documentation tracks under `/usr/share/doc`. Nothing is required at run
time beyond the C library; NetworkManager is only needed to CREATE a wifi
network, not to hand files out over one that already exists.

The icon is rendered at every size from one master rather than one file copied
into nine slots, which is what makes it sharp in a menu instead of grainy. The
build refuses to finish if any two sizes turn out to be the same file.

**One name clash to know about:** Debian already ships a package called `hub`
(GitHub's command-line wrapper), which also owns `/usr/bin/hub`. They cannot be
installed at the same time. dpkg will say so rather than overwrite anything, and
the binary name here is not settled yet.

## How it is used

**Handing out.** Open `hub`, choose *Hand out files to the class*, point it at
a folder (a USB drive is fine, that is what teachers actually carry), tick
which files the class may see, and give the wifi network a name and a password
(on Windows *Gorilla Hub* and a password are ready; on Linux a channel can be
chosen, on Windows a band). Folders inside the folder are included, exactly as
they sit, one folder at a time on screen, and ticking a folder of thousands of
files asks first with the number. It shows the network, the channel it is
really on, the address, two codes to scan, and one line per device.

**The kids need nothing installed, ever.** A phone or laptop that joins the
wifi is told by its own operating system that something is waiting: the same
"Sign in to this network" screen every hotel wifi uses, and the sign-in screen
IS the class page. Big buttons: READ or PLAY opens a file right there (video
streams instead of filling an 8 GB phone), GET IT keeps a copy, and one purple
**GET EVERYTHING** button takes the whole folder as a single download that
Windows opens like a folder. The page also has *Hand in your work*, which takes
**several files at once** and understands the formats a real curriculum
produces (Word, Excel, PowerPoint, OpenDocument, PDF, Markdown, CSV, zip), and
*Send a note to your teacher*. No addresses typed, no apps, no JavaScript
needed, works in browsers back to 2009.

**Every device says who it is.** Each one is asked its name once, and every
note and every piece of work is filed with that name, the device, and a short
tag derived from the hardware that a child cannot type their way out of. When
two devices claim one name the teacher is told, rather than left to work it
out.

**Nothing lands on the teacher's computer unasked.** Work arrives in a holding
area and waits. She sees who sent it, what it is and how big, and accepts or
refuses without opening anything: one piece, everything from one child, or all
of it with one key. Accepted work goes to one named folder, *Documents\Gorilla
Hub received*, shown on the screen and opened with one key. A refusal is kept,
never deleted. Nothing sent in is ever handed back out to the class, not even
while it waits. On the phone, a file picked by mistake can be removed before
sending.

**The teacher stays in charge.** A notice at the top of every kid's page (the
blackboard, duplicated), a tick list that publishes or withdraws a file live
during the lesson, and a roster naming every device: who is getting, who is
handing in, how long is left, and who has not opened the page yet.

**Two ways to remove somebody, and they are not the same.** Pausing a device
leaves it on the wifi and cuts it off from the lesson. Changing the wifi
password knocks the whole room off at once. The screen is honest about the
difference: a pause recognises a device, and a phone can come back wearing a
different name, which is what the password is for.

**Joining by camera, as a bonus and never the way in.** The handing-out screen
draws two codes: one joins the wifi, password and all, one opens the page (`j`
shows the first on its own). Checked with an independent reader, read back from
a photograph of the screen. The network name and password stay printed above
them at full size, because plenty of these phones have a cracked camera or a
camera app that wants an account first, and a screen showing only a code locks
those children out invisibly.

**Going and getting, tool to tool.** Open `hub` on a second machine, choose
*Get files from another computer*. It finds the teacher by itself, and one key
takes every file on the list, rebuilding the folder structure, several files
in the air at once, resuming per file if the signal drops.

Everything is still there from the command line, for anybody who prefers it:

```
hub serve ~/lessons --name Classroom --password chalkdust --channel 13
hub serve C:\Lessons --name "Gorilla Hub" --password chalkdust --band 2.4   # Windows
hub get http://10.42.0.1/lessons.zip
hub doctor
hub services --fix        # Windows: switch on the parts of Windows the hub needs
```

## Tell us how it went

This has been used in one room, over two field days, by one person. A report
from a second room is worth more than anything that can be worked out from
here.

[Open an issue](https://github.com/gorillanobakaa-dot/Gorilla.Portable.Network.Hub/issues).
There are two forms, one for when it went wrong and one for when it worked, and
neither needs you to be technical. The most useful box on either is the one
asking what was awkward even though it worked.

## A network that comes back

Making a wifi network **replaces the teacher's own wifi** while the lesson runs.
Putting it back is not left to a shutdown handler, because a shutdown handler
does not run when a process is killed. A systemd timer owned by the operating
system, re-armed every minute while the lesson is going, restores the previous
connection within three minutes of the tool stopping for any reason at all.

That is written the hard way because it was learned the hard way: this machine
locked itself off its own network twice during development, both times because
the teardown lived somewhere that never ran.

On Windows the same promise is kept differently. A guard checks every few
seconds that the network is really there and switches it, and the laptop's wifi
radio, back on if Windows or anyone else drops it. A small watchman process
switches the network off when the hub ends, however it ends, including the
window's X. Every outage and Windows' answer is written to `network.log`.
Windows' own habit of switching the network off after five minutes with no
phone on it is turned off while the hub runs, and turned back on when it
ends.

## The one-line summary of the field days

**On the 2012 Sony, on Linux, August 2026.** Day one: the broadcast rate went
from **1 Mbit/s to 54** by changing one line of `hostapd` configuration, and a
fourteen-year-old laptop held **52.6 Mbit/s, 73% of its radio**, peaking at
**56 Mbit/s (78%)**, while being the network. Day two: the same laptop handed
**5.7 GB to a bare browser** in one piece, and the 2 MB/s that had gone missing
turned out to be a channel number nobody chose. **The hardware was never the
limit. The defaults were.**

**On a 2022 ThinkPad, on Windows, September 2026.** The same hub, making its
own network, gave a Wi-Fi 6 phone **191 Mbit/s, 67% of the link**, at 4% of the
processor: three and a half times the Sony. Here the defaults were not ours to
change: the broadcast rate and the channel belong to Windows, and the radio's
packing to Intel's driver. The one setting that could be switched, Throughput
Booster, made no difference.

## Name

Working title. The binary is called `hub` and the rest is not named yet,
deliberately. Criteria: named for what it does rather than the mechanism, no
vanity prefix, comprehensible to a teacher with no technical background, **no
charity connotation**, and it has to tab-complete cleanly.
