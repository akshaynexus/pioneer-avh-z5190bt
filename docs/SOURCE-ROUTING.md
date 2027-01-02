# Native Material Home Source Routing (AVH-Z5190BT India 8.11)

Use the [current control inventory](MATERIAL-PARITY.md) for visible actions. See [Files and Track list](NATIVE-FILES.md), [tuner and presets](NATIVE-RADIO.md), [projection guidance](NATIVE-GUIDANCE.md) and [screen fit](NATIVE-VIDEO.md#screen-fit) for actions that stay inside Material. The controller asks the receiver to change sources and follows the resulting report.

This document records the positively verified stock UI source-selection and
read-only playback feedback bindings for the cooperative Material Home port on
Pioneer AVH-Z5190BT (`CVJ2791-G /XNID`, India firmware 8.11).

> **Verification status:** All bindings below are verified by freestanding
> ARMv7-A compilation (`[BUILD]`), stubbed Unicorn ARM32 tests (`[STUBBED]`),
> and Unicorn ARM32 emulation of the pinned local India 8.11 getters and
> switch dispatchers with OS/IPC service boundaries intercepted
> (`[EMULATED-8.11]`). **No physical receiver is attached (`[UNVERIFIED]`):**
> live IPC backends, audio/video focus handshakes, USB CarPlay/Android Auto
> enumeration, and in-vehicle hardware transitions remain unverified on
> hardware.

## Safety and Ownership Boundaries

* **Stock UI task only (outside `avh_present`):** Every entry point in
  `panel/port/avh811/sources.h` runs only on Pioneer's UI task (task 31) on
  task 31's own stock stack from `avh_drain` — never from an interrupt
  handler, `avh_present` (invoked synchronously on task 31 via stock's
  `0x20333154` dispatcher, or hypothetically task 30), or Material Home's
  private Rust stack (`avh_call`). Because presentation runs synchronously on
  task 31, `avh_source_select()` must stay outside `state.busy` (`leave()`
  before dispatch) so any stock window/flush transition cannot self-contend.
* **No hardware or service bypass:** No direct peripheral, register, flash,
  backlight, GPIO, bootloader, pairing, activation, camera, or service-mode
  writes are performed. All source transitions go exclusively through
  Pioneer's stock UI request entry points, which preserve stock audio/video
  resource teardown, CarPlay/Android Auto handshakes, prohibition rules, and
  camera/service window priorities.
* **Unified fail-closed guards across all six sources (including wired
  CarPlay and Android Auto):** `avh_source_eligible()` and
  `avh_source_select()` reject requests (returning `0` /
  `AVH_SOURCE_UNAVAILABLE` with zero stock mutator calls) whenever any of the
  following hold:
  * Home (window 43) is not the top window (`stock_window() != 43` in
    `avh_source_select()`).
  * Status-manager context is uninitialized or out of domain
    (`front_source` outside `1..=34`, `stock_source_masks() != 2`,
    `carplay_active > 1` such as sentinel `3`, `aap_connected > 1`,
    `ext_mode > 4`, `aap_allowed > 1`, `usb_device_type > 4`, or
    `stock_win_exists() > 1`).
  * Any active call, speech, or transition lockout is present: TEL call
    interrupt (`front_source == 7`), CarPlay speech/call interrupt
    (`stock_carplay_interrupt() != 0`), Android Auto voice/call interrupt
    (`stock_aap_interrupt() != 0`), or iDataLink lock (window 103 present
    with `stock_idl_state() >= 2`).
  * Any priority UI window is present or reports an out-of-domain existence
    code: system priority (`16`), Camera (`17`), PowerOff (`32`), motorized
    Flap (`42`), Alert (`72`), or Prohibition (`74`, `75`, `76`).
  * Projection state is ambiguous or stale: both CarPlay and Android Auto
    report active (`cp == 1 && aa == 1`), or `stock_ext_mode()` contradicts
    the active projection flags (`ext == 3 && !cp`, `ext == 4 && !aa`,
    `cp && ext == 4`, or `aa && ext == 3`).
  * The requested source is unknown, unconfigured in `stock_source_list`,
    masked unavailable in `stock_source_masks`, BT Audio is disabled
    (`bt_audio_setting != 2`), USB is occupied by Android Auto, or the
    requested projection session is disconnected or disallowed.
* **Source changes in Material.** A normal AV tile requests a switch only when the input differs. Playback stays in Material. The explicit Pioneer shortcut can close Home for an already active source with a matching stock window and no overlays. Otherwise Pioneer mediates the transition. Existing projections and priority windows retain ownership. See [Material handoffs](MATERIAL-PARITY.md).
* **Request submission is not on-device confirmation:**
  `AVH_SOURCE_DISPATCHED` (`1`) means only that eligibility checks passed and
  a stock UI request was submitted. It never affirms that the receiver
  completed the switch; callers must rely solely on subsequent stock readback
  (`stock_window()`, `stock_front_source()`, `avh_source_playback()`,
  `avh_source_projection()`) to observe actual state.

## Verified Source Routing Table

All ARM VMAs map from the leading CVJ2791-G application image by
`VMA = file_offset + 0x200fe600`.

| Material Home Source | Pioneer System Source | Stock Window | Stock Dispatch Path | Eligibility Guards (Fail Closed) |
|---|---|---|---|---|
| `MATERIAL_CARPLAY` (0) | Projection | 20 | `stock_win_open(20, 110, 0, 0)` (triggers CarPlay `RequestUI` or busy Event 22) | Unified initialized/priority/call/speech/IDL/projection-consistency guards clear, `carplay_active == 1`, `aap_connected == 0` |
| `MATERIAL_ANDROID_AUTO` (1) | Projection | 0 | `stock_aap_show(0)` (stock creates/raises window 0, closes higher non-priority windows, requests AAP video focus) | Unified guards clear, `aap_connected == 1`, `carplay_active == 0`, `aap_allowed == 1` |
| `MATERIAL_BLUETOOTH` (2) | `sys_src = 22` | 6 | `stock_select_source(15, 0)` | Unified guards clear, `22` in `source_list`, `bt_audio_setting == 2`, `(avail[2] >> 4) & 1` |
| `MATERIAL_RADIO` (3) | `sys_src = 2` | 81 | `stock_select_source(5, 0)` | Unified guards clear, `2` in `source_list`, `(avail[0] >> 6) & 1` |
| `MATERIAL_USB` (4) | `sys_src = 16` | 91 / 92 | `stock_select_source(11, 0)` | Unified guards clear, `16` in `source_list`, `usb_device_type <= 4`, not occupied by Android Auto, `(avail[1] >> 1) & 1` |
| `MATERIAL_AUX` (5) | `sys_src = 14` | 3 | `stock_select_source(10, 0)` | Unified guards clear, `14` in `source_list`, `(avail[1] >> 3) & 1` |

Notes on regional/sibling sources:
* **AUX vs. AV:** `sys_src = 14` (`req_code = 10`, `(avail[1] >> 3) & 1`) is
  positively identified as **AUX**. Composite **AV** (`sys_src = 13`,
  `req_code = 9`, `(avail[1] >> 5) & 1`) is distinct and never conflated with
  `MATERIAL_AUX`. Action 155 selects it (arg 0) through `avh_av_open`, or opens
  its picture in Pioneer (arg 1) when it is already the front source. Both
  inputs use stock window 3. Selecting keeps Material in front. Only the
  explicit button leaves it there.
* **FM/AM Radio vs. HD Radio:** India `CVJ2791-G /XNID` uses standard AM/FM
  tuner (`sys_src = 2`, `req_code = 5`). HD Radio (`sys_src = 10`,
  `req_code = 8`) is separate and excluded.

## Read-Only Playback and Projection Feedback

`panel/port/avh811/sources.h` supplies two bounded, read-only feedback
helpers for Material Home's `MATERIAL_QUERY` and unavailable-source paths:

* `avh_source_playback(session, source, &track)`:
  * Clears the snapshot before filling source-specific capabilities, modes,
    times and presets. Rust checks `Now::valid()` in `panel/src/media.rs`.
  * Fails closed to `MATERIAL_UNAVAILABLE` whenever a source is ineligible,
    not the active front source, disconnected, or reports uninitialized,
    stale, or out-of-domain status/frequency/band/media metadata.
  * **Radio (`MATERIAL_RADIO`):** Reads FM/AM band family (`1` FM with
    sub-band `1..=3`, `2..=4` AM), 6-digit BCD frequency with strict decimal
    position (`1..=5` with `1..=3` fractional digits on FM, `0` on AM;
    validated to `60000..=110000` kHz FM / `100..=30000` kHz AM), and 8-byte
    printable ASCII RDS PS label (cleared on control or non-ASCII bytes).
  * **Bluetooth Audio (`MATERIAL_BLUETOOTH`):** Requires
    `stock_bt_connected() == 1` and `stock_bt_play_state()` in `1..=3`
    (`3 -> PLAYING`, `2 -> PAUSED`, `1 -> READY`; `0` or `> 3` fails closed).
    The controller reads three 68-byte records at offsets 4 (title), 72
    (artist) and 140 (album) in the Bluetooth text bank. The stock display
    copies the album at `0x20481184`. Each ready record (`rec[0] == 2`)
    is decoded separately as ASCII (1–7), UTF-16 (8) or UTF-8 (9–10).
    Pending or unknown records stay blank. A late album refreshes the
    text without changing the track token, cover or playback controls.
  * **USB (`MATERIAL_USB`):** Requires active media category `1..=3` and
    play state `1..=21` (`3 -> PAUSED`, `4/5/6/7/13/14/17 -> PLAYING`, other
    valid nonzero `-> READY`; `0` or `> 21` fails closed).
  * **AUX (`MATERIAL_AUX`):** Reports `MATERIAL_READY` when active and
    eligible.
  * Generates a deterministic nonzero FNV-1a `item` token from source and
    station/track identity.
* `avh_source_projection(&configured, &allowed, &active, &step)`:
  * Fails closed to `(0, 0, 0, 0)` on uninitialized display/status context,
    out-of-domain getter responses (`carplay_active > 1`, `aap_connected > 1`,
    `aap_allowed > 1`, `ext_mode > 4`), ambiguous dual projection
    (`cp && aa`), or stale contradictory `ext_mode`.
  * When one wired session is cleanly active, reports `(1, allowed, 1, 3)`
    for CarPlay or `(2, allowed, 2, 3)` for Android Auto, setting
    `allowed = 0` whenever call/speech/priority/IDL guards (or
    `aap_allowed == 0`) block launch.

### Transport and policy

Material follows hardware volume, mute, source and playback changes from receiver feedback. Pioneer handles volume and mute. On a confirmed local media route, Material sends one skip or seek request per [directional press](NATIVE-INPUTS.md#steering-playback-controls). If a selection fails, leaving the retry page restores the confirmed source. Disc and USB use distinct playback sessions. A Bluetooth command must still match the active registration and audio slot when dispatched.

* **`MATERIAL_TRANSPORT`** routes supported commands through
  `avh_source_transport`. Material uses the active source's capabilities
  to expose controls and Pioneer handles the underlying requests.
* **`MATERIAL_POLICY`:** Intentionally unbound. The AVH-Z5190BT India 8.11
  stock image uses wired USB CarPlay/Android Auto rather than a wireless
  projection admission daemon; policy toggles do not modify stock pairing or
  activation state.

## Coordinator Integration Directions

The source test checks 55 imports. The following excerpts cover the
selection and playback paths. See `panel/port/avh811/controller.ld` for
the complete symbol list.

### 1. Add Verified Stock Symbols to `panel/port/avh811/controller.ld`

`stock_window = 0x204243c8;` and the following entries refer to India 8.11.

```ld
stock_front_source      = 0x20385648;
stock_source_list       = 0x203855dc;
stock_source_masks      = 0x20385668;
stock_select_source     = 0x2045fe90;
stock_win_exists        = 0x204242e4;
stock_win_open          = 0x20424fbc;
stock_win_close         = 0x20425270;
stock_carplay_active    = 0x2036fc14;
stock_carplay_interrupt = 0x2036fbb4;
stock_aap_connected     = 0x20463730;
stock_aap_allowed       = 0x2045e2ac;
stock_aap_show          = 0x20463ba0;
stock_aap_interrupt     = 0x203de4ac;
stock_bt_audio_setting  = 0x20383154;
stock_usb_device_type   = 0x2037356c;
stock_ext_mode          = 0x2037262c;
stock_idl_state         = 0x204b3ed4;
stock_radio_band_type   = 0x203829e8;
stock_radio_subband     = 0x203829d0;
stock_radio_freq        = 0x2038292c;
stock_radio_ps          = 0x203828c8;
stock_bt_connected      = 0x2036b670;
stock_bt_play_state     = 0x203e15e0;
stock_bt_title          = 0x203e1458;
stock_bt_artist         = 0x203e1448;
stock_bt_album          = 0x203e1438;
stock_usb_media_type    = 0x20389128;
stock_usb_play_state    = 0x20388fa0;
```

### 2. Hook Up `panel/port/avh811/controller.c`

1. Include `#include "sources.h"` after `#include "../material_home.h"`.
2. In `state`, record `source` and `session` from `material_status(&s, sizeof s)`
   inside `application()`, plus UI-task-only pending flags:
   `want_select`, `want_query`, and `select_source`.
3. In `issue()`:
   * If `result & MATERIAL_SELECT_SOURCE`, latch `state.want_select = 1` and
     `state.select_source = state.source` (do **not** invoke stock window or
     source APIs while `state.busy` is held or inside `avh_call`).
   * If `result & MATERIAL_QUERY`, latch `state.want_query = 1`.
4. In `avh_drain()`, before `leave()`:
   * Capture `int do_select = state.want_select; uint32_t target = state.select_source;`
     and `int do_query = state.want_query; uint32_t sess = state.session; uint32_t src = state.source;`,
     clearing the pending flags.
   * `sync_source_feedback` reads the snapshot on task 31's stock stack via
     `avh_source_playback(sess, src, &track)`. Pass `&track.now` to
     `material_playback` with 352 bytes for Bluetooth and 256 bytes for
     other sources. The extended report includes 96 bytes of album text.
     A legacy 256-byte report clears any previous album. Projection
     feedback still uses `material_projection(cfg, allow, act, step)`.
   * Call `leave()` **before** invoking `avh_source_select(target)` so no
     controller spinlock is held across stock window-manager or source-switch
     calls.
5. After `leave()` in `avh_drain()`:
   * If `do_select`: call `int ok = avh_source_select(target);`.
   * Do **not** assume `ok == AVH_SOURCE_DISPATCHED` completed the switch on
     hardware; let subsequent `owner()` / `stock_window()` and readback
     getters confirm whether Home yielded or remained top (for example, if
     stock ignored a superseded transition). When `owner()` becomes 0, call
     `release()` and reset Material Home to `Page::Home` (`MATERIAL_HOME`)
     before or right after the next `material_resume()`.
   * If `ok == AVH_SOURCE_UNAVAILABLE`: re-enter `enter()`/`leave()` cleanly
     and deliver the `avh_source_playback` / `avh_source_projection` fail-closed
     feedback so the visible Material Home page immediately displays
     unavailable/disconnected status rather than waiting indefinitely.

## Local Verification

Run from the repository root using a fresh scratch directory outside
`target/`, `out/`, and `Builds/`:

```bash
rustc --edition=2021 -O -D warnings \
    -L tools/lib -C link-arg=-Wl,-rpath,"$PWD/tools/lib" \
    tools/sources-check.rs -o ../scratch/sources-check
../scratch/sources-check --work ../scratch/run --firmware firmware/CVJ2791-G.avh
```

Verification tiers reported by `tools/sources-check.rs`:
1. **`[BUILD]`:** Freestanding ARMv7-A C11 compile (`-ffreestanding
   -fno-builtin -fno-ident -ffile-prefix-map=... -Werror -Wall -Wextra
   -Wpedantic -O2`), exact 55-symbol import set, 0 libc/compiler-rt imports,
   and clean-object scan verifying no private host paths or extracted stock
   strings leak into compiled output.
2. **`[STUBBED]`:** Unicorn ARM32 mock suite covering 6-source dispatch,
   zero unsolicited overlay closes, unified priority/call/speech/IDL guards
   on all 6 sources (including CarPlay and Android Auto), ambiguous/stale/
   uninitialized state rejection, invalid Radio/BT/USB metadata rejection,
   and `Now::valid()` invariants.
3. **`[EMULATED-8.11]`:** Unicorn ARM32 execution of `sources.h` linked
   directly against the India 8.11 ARM VMAs in `firmware/CVJ2791-G.avh`
   with synthetic RAM and 11 OS/IPC/UI-queue service boundaries intercepted
   in volatile guest memory: exercises real read-only getters plus all four
   real stock switch dispatchers (`stock_select_source`, `stock_win_open`,
   `stock_aap_show`, `stock_win_close`) across normal, busy/superseded,
   CarPlay teardown, overlay-present, priority-blocked, ambiguous, and
   uninitialized cases.
4. **`[UNVERIFIED]`:** Live AVH-Z5190BT hardware, IPC backends, audio/video
   focus, USB projection handshakes, and in-vehicle safety transitions remain
   untested until physical hardware verification.
