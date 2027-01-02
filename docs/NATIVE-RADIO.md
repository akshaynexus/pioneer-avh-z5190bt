# Material radio controls on India 8.11

The AVH-Z5190BT display controller owns the tuner UI on both Linux builds.
In **Sources → Radio**, use + and − to step, **Seek** to find a station, or
the band button to change bands. Tap a populated preset to recall it. To
save the tuned frequency, hold any preset for two seconds and release on
the same slot. An empty preset ignores a short tap.

**Radio → Tuner → Best stations memory** shows the active band and the six
presets a scan could replace. **Scan & replace** submits one request. During
the scan, reopen this row and confirm **Stop scan** to cancel. Stopping
does not request restoration of earlier presets. Back on either review
submits nothing. The displayed station, scan state and preset values come
from receiver reports. Material keeps no shadow copy in the profile.

Park before changing tuner settings. **Radio → Tuner → Radio tuning**
offers Local sensitivity for the current band. **Source OFF** stops playback
only when tapped. After the receiver reports Off, use Radio tuning to set
the FM or AM tuning step, or RDS preferences to set Auto PI. Tune to FM
for Regional, Alternative frequency, Traffic announcements, News and Alarm
interrupts. The player and Tuner page show the received program type when
the station provides one.

## AM source level

Choose **Sound → More source levels → AM radio** while parked and tuned to AM.
FM and AM share front source 2. The menu at `0x205d9df0` checks the band
through `0x203829e8`. The AM branch at `0x205d9f78` selects group 1.
Its level reader at `0x205da1b4` uses `0x2038430c`, which reads the
signed level at `STSMNG_DISP + 0x1c4b2`. The original edit at
`0x205da970` calls `0x203845e8(6, 1, &db, 0)` with a single signed byte.

The [ARM test](../tools/native_radio_settings.rs) executes the original
selector, getter and edit, then compares the request from Material.
A different band, subband, previous level or active source invalidates a
pending edit. A busy tuner or a released parking brake also blocks the
request. FM remains the fixed 0 dB reference.

## Receiver evidence

These are absolute ARM addresses for the pinned India `CVJ2791-G.avh`,
SHA-256 `f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269`.
Material source 3 maps to Pioneer front source 2. The HD Radio branch
for source 10 has different commands and tables.

| Operation | Stock code | Source 2 request to `0x20382fac` |
| --- | --- | --- |
| Step up / down | `0x2053d008`, `0x2053d078` | 0 / 1 |
| Seek up / down | `0x20547610`, `0x205476a8` | 2 / 3 |
| FM / AM band buttons | `0x20541b48`, `0x20541bf4` | 9 / 10 |
| Recall P1–P6 | `0x2053d1ec`, table `0x20cd7830` | 12–17 |
| Store P1–P6 | `0x2053d27c`, table `0x20cd7870` | 18–23 |
| Start Best Stations Memory | `0x20541a40..0x20541a48` | 5 with second argument 1 |
| Stop Best Stations Memory | `0x2053d30c..0x2053d340` | 6 with second argument 0 |

The release handler at `0x20540d48` compares the press time with 2000 ms
at `0x20540df4`. The hold handler at `0x20540f64` checks the threshold
at `0x20540ff4` and uses a one-shot latch before dispatching. Material
uses the same threshold and waits for an on-target release even after the
threshold passes. The stock dispatchers take one-based preset numbers.
The Material ABI uses zero-based slots. The command wrapper builds a
class 4 packet with mask `0x8000` and zero payload for these operations
before calling `0x2036b270`. It reports submission only.

The BSM control is widget 51. Its pressed state uses sprite 251 at
`0x20541a00`. The normal state at `0x2053e298..0x2053e2b8` uses sprite
250, whose label in the pinned image reads BSM. The operation getter
`0x20382b78` reads the shared status bank at offset `0x25f`. The receiver
updates that byte at `0x203bf818..0x203bf820`. The source 2 handler at
`0x205431e8` opens the cancel dialog on entering operation 2 and closes
it on leaving. The dialog uses the Cancel label and handler `0x2053d30c`.

## Radio settings

Radio settings are menu 9, opened at `0x2050db4c`. The 36-byte menu records
begin at `0x20db2104` and contain the handler addresses at offset 20.
The initializer at `0x2050c834` indexes the support matrix at
`0xa008eb40 + variant × 1000 + class × 100`. On this unit, class 4 and
variant 2 give `0xa008f4a0`. The nine supported entries precede a disabled
Tuner Sound row. The runtime gate at `0x204e8df8..0x204e9028` enables the
two steps and Auto PI on source 1, Local on source 2, and the remaining
controls on source 2 with band family 1. The adapter accepts this model's
FM and AM families 1 and 2. It excludes HD Radio and other regional bands.

The [settings adapter](../panel/port/avh811/radio_settings.h) uses the
same read-only getter as Pioneer's per-row wrappers at the addresses below.
It pins `0x2038c084`, validates the configuration bank and permits only the
nine listed keys. Each callback sends one request through `0x20383838`
with argument 0. The IPC packet has mask `0x8000` and class 40. The request
numbers in the last column are in order of increasing raw readback, starting
at 1. A zero or out-of-range readback disables that row.

| Control | Stock handler | Getter wrapper | Key | Raw value order | Requests |
| --- | --- | --- | --- | --- | --- |
| Local | `0x204db680` | `0x203830b4` | 93 | Off, levels 1–4 FM or 1–2 AM | 31–35 FM, 31–33 AM |
| FM step | `0x204db648` | `0x203830e4` | 97 | 50, 100 kHz | 10, 11 |
| AM step | `0x204db610` | `0x203830d4` | 98 | 9, 10 kHz | 12, 13 |
| Regional | `0x204db5d8` | `0x20383134` | 94 | Off, On | 15, 14 |
| Alternative frequency | `0x204db5a0` | `0x20383144` | 96 | Off, On | 17, 16 |
| Auto PI | `0x204db568` | `0x20383124` | 95 | Off, On | 9, 8 |
| Alarm | `0x204db530` | `0x20383104` | 101 | Off, On | 22, 21 |
| Traffic | `0x204db4ec` | `0x203830a4` | 99 | Off, On | 28, 27 |
| News | `0x204db4b4` | `0x203830c4` | 100 | Off, On | 30, 29 |

Pioneer's tables at `0x20ccdb60..0x20ccdbf0` and
`0x20cc4860..0x20cc48d0` supply the labels and binary request numbers.
Material reverses the FM step index because it lists 100 kHz first.
Local uses the jump table at `0x204db6a4`. The AM list stops after three
items at `0x204f849c`. The TA handler checks the two-option layout at
`0x204d8ab0`. The [Material menu](../panel/src/ui/radio_settings.rs) uses
the latest valid value. Every action carries its previous raw value,
source, family and subband for revalidation at dispatch. FM and AM have
distinct Local actions because their shared status byte describes only
the active band. No handler writes the configuration bank directly.

## FM program type search

Open **Radio → Tuner → Program type** while parked. Use **Up** or **Down**
to select News & info, Popular, Classics or Others. Tap **Search** to start
or **Cancel search** to stop. **Close** exits the picker. Back leaves the
receiver in its current mode. Radio shows **Resume** and the appropriate
Close or Cancel control until the receiver leaves that mode.

The FM program type display reads `0x20382914` and uses the station label
table at `0xa00950b0` as seen at `0x20542030`. Material preserves the
station name and uses the secondary text field for codes 1–31. The four
search categories use a separate getter, `0x203828fc`, and label table
at `0xa00951b0`. The decoder at `0x203c83a4..0x203c84a0` maps incoming
codes 33–36 to groups 1–4 at display bank offset `0x1f717`, or zero for
an unknown group. Event 68 indicates a change.

The receiver's status handler at `0x203bf6dc` reads the mode at packet
offset `0x14`, posts event 59 on a change and copies it to common bank
offset `0x268`. This is independent of the operation nibble at `0x25f`.
The stock event handler at `0x2054a598` passes it to `0x2053e2c4` for
picker mode 145 and search mode 9. The original source 2 callback sends
the first radio command at `0x2053d83c` and separately opens window 82
at `0x2053d858`. The stock pane forwards message `0x10015` to the PTY
event handler only for the active pane at `0x20400914..0x20400944`.
[Material](../panel/src/ui/radio_pty.rs) renders its
own controls and the [adapter](../panel/port/avh811/radio_pty.h) calls
only the radio command wrapper `0x20382fac`.

| Explicit action | 8.11 handler or widget | Wrapper arguments |
| --- | --- | --- |
| Enter picker | `0x2053d83c` | 30, 2 |
| Up | Widget 14, sprite 5063, `0x2054a340` | 39, 1 |
| Down | Widget 28, sprite 5066, `0x2054a368` | 38, 2 |
| Search | Widget 42, sprite 781, `0x2054a318` | 36, 1 |
| Cancel search | `0x2054a08c` | 37, 0 |
| Close picker | `0x2054a0b0` | 31, 0 |

Only confirmed groups can be changed or searched. The controller checks
the source, FM bank, mode and group at press and again before dispatch.
Tuning, BSM and preset writes lock from the Open request through picker
and search. A change during a press or before dispatch drops the request.
Each command waits up to two seconds for changed status before allowing a
fresh tap. Timeouts and status changes never generate commands. The
receiver reports “Not found” via the transient event 63 at `0x203bf85c`
and the four-second dialog at `0x20549f40`. That event leaves no state to
read, so Material infers the result. If a search ends by itself and the
frequency is the one it started from, Radio and Program type show **No other
station found** until you tap **Done** or retune. Cancelling shows nothing.
The notice sends no command.

## Live controls and stale requests

The [adapter](../panel/port/avh811/sources.h) brackets the preset copy with
reads of band family, subband, frequency and operation. The stock list
getter at `0x203e52c8` takes a `0x16b4`-byte aligned workspace. Its header
contains the list start, first visible row and last row. At `0x203e539c`
it derives the bank from rows 1–6, 7–12 or 13–18. The copy at `0x203e53fc`
can end early. The adapter requires ready byte `+0x70 == 2`, a full
six-row range starting at the current bank boundary, and a matching
subband. Only the documented FM and AM bank families enable preset writes.
The renderer at `0x20544df0` uses rows at `+0x284` with stride `0x110`,
six digits at `+8` and the decimal position at `+0x14`. A missing, partial
or malformed bank disables recall, storage and scan start. Step, seek and
band switching can still work with a valid station.

The controller captures the item from the releasing event alongside the
session and original front source. A freshly sampled item must still match
the band, frequency, capabilities, station name and all six slots before
dispatch. An observed interruption during a press invalidates that contact
even if Radio returns before release. The controller also checks Home
ownership, active source, external mode, calls and priority windows.
Task 31 submits on the stock stack after releasing the controller lock.
Operation 0 allows tuning. During operation 2, only the verified band's
scan cancellation is available. The transient frequencies and changing
list are omitted. Other operations allow no tuning commands.

## Verification and limits

* [Host gesture tests](../panel/src/home/radio_tests.rs) exercise both
  reviews, receiver changes while held, focus loss, drift outside a slot
  and explicit cancellation. [Player tests](../panel/src/ui/player/tests.rs)
  cover all six slots, short taps, empty slots and the timer wrapping.
* [Source tests](../tools/sources-check.rs) compare requests with both stock
  six-slot dispatchers, the source 2 BSM start branch after its graphics
  calls and the original cancel callback. They also change the synthetic
  source, station, operation and list while sampling.
* [Native touch tests](../tools/native_sources.rs) drive the ARM controller
  and Material hitboxes through the stock IPC boundary in Unicorn. The
  fixture intercepts that boundary before any device action.
* [Settings tests](../panel/src/home/native_radio_settings_tests.rs) check
  both FM step positions, all Local levels, switches, locked rows, source
  changes, held touches, PTY controls, steering keys, interrupted queued
  actions, Resume and separate Source OFF intent.
  [ARM comparisons](../tools/native_radio_settings.rs) execute the nine
  original menu handlers and compare the packets for all 24 valid choices
  against the Material controller, including both Local lists. They also
  drive all six PTY controls through actual ARM touches, compare packets
  with the original callbacks and check the stock mode and group decoders.

These checks cover software dispatch. RF tuning, acquisition of a live
preset bank, station selection by BSM and persistence across a power cycle
still require a physical receiver. Live RDS reception, PTY station matching,
interrupt behavior and settings persistence also need a bench check.
