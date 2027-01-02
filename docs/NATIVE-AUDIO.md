# Native Audio Interoperability — Pioneer AVH-Z5190BT (India 8.11)

Material 07 uses Pioneer's normal audio menu services in the India 8.11 controller image (`CVJ2791-G.avh`). The [settings guide](SETTINGS.md) identifies the controls that can send requests. This reference describes their readback, request formats and limits.

> [!NOTE]
> The audio service evidence comes from static inspection and isolated CPU tests. Queue acceptance and matching status cannot establish audible output, physical DSP behavior or retention after reboot. No receiver was used.

## 1. Native EQ, subwoofer, stage and tone

### Task 31 and allowed audio requests

Pioneer's audio UI and [the controller](../panel/port/avh811/controller.c) run on µITRON task 31. The bridge reads the double-buffered `stsmng` state via AVH offsets `0x29b9b4` and `0x29b704` (base `0xa0415164`, stride `0x21c78`). Startup code at `0x29c818` clears the audio region `0x1c482..0x1c54e`. A zero-filled buffer cannot establish readiness.

Only two stock functions can submit audio changes. The outer command identifies the service. The IDs in the last column are decimal arguments to that service. Both use flag zero.

| Stock service | Outer command | Allowed IDs and purpose |
| --- | --- | --- |
| `stock_audio_value(sub_id, len, payload, 0)` | `0x2e` | `0` fader/balance (2 bytes), `1` EQ (14), `2` subwoofer crossover or phase (3), `3` subwoofer level step (3), `7` Bass Boost (1) |
| `stock_audio_cmd(cmd_id, 0)` | `0x2d` | `17–20` Loudness, `31/32` subwoofer on/off, `46/47` Custom1/Custom2, `58–60` Sound Retriever, `69–71` Automatic Level Control |

Neither path issues master volume, mute, attenuation, source level or speaker mute requests. The bridge makes no direct hardware register writes.

With `ref_tsk(31) == TTS_RUN`, the services queue a 292-byte entry (tag 8) via `0x26cc70` → `0x2df184`, then signal event flag 5 with mask `0x2000`. The ring at `0xa0cbf3e8` has 34 slots. The bridge waits if the index at `0xa0469430` is outside 0–33 or the next tag is nonzero. The stock path runs through `0x2df22c` → `0x2def68` → `0x2f56f4` → `0x2f2bf4` or `0x2f2c24` to the link boundary at `0x225f08`.

### Controller and Rust interfaces

[Sound bridge](../panel/port/avh811/sound.h) defines `AVH_SOUND_SEED_API`, `AVH_SOUND_STAGE_API` and `AVH_SOUND_TONE_API` as 1. [The Rust ABI](../panel/src/home/abi.rs) includes [native_sound.rs](../panel/src/home/native_sound.rs) and [native_tone.rs](../panel/src/home/native_tone.rs) for tests and freestanding targets. The sound object imports `material_status` plus the following six Material functions. Snapshots take `(revision, sound_revision, dst, bytes)`. Seeds take `(src, bytes)` and import receiver state without sending audio requests.

| Controls | Snapshot and size | Seed and size |
| --- | --- | --- |
| EQ and subwoofer | `material_native_sound`, 24-byte `avh_sound_snap` | `material_native_seed`, 21-byte `avh_sound_seed` |
| Fader and balance | `material_native_stage`, 4-byte `avh_stage_snap` | `material_native_stage_seed`, 4-byte `avh_stage_seed` |
| Tone | `material_native_tone`, 8-byte `avh_tone` | `material_native_tone_seed`, same 8-byte layout |

1. Each `OPEN` calls `avh_sound_request_seed()`. While Material owns the visible Home screen, task 31 checks stable readings at idle and before accepting a new contact. `avh_sound_read_stock()` can return a stage or tone update independently of EQ and subwoofer availability.
2. Inside `avh_call()` on the private Rust stack, `avh_sound_seed()` applies validated readings and refreshes the baseline. A seed can request a repaint. The first capture and subsequent captures of the same sound revision send nothing.
3. After `material_status()`, `avh_sound_capture()` records explicit edits. `avh_sound_pending()` tracks unsent changes and requests awaiting feedback. Pending work can delay the display of fresh readings. `avh_sound_sync()` submits at most one request per call, with at least 80 ms between accepted sends. Losing ownership cancels remaining work in Material. A command already accepted by Pioneer can still take effect.

### Stock linker symbols

The sound object uses **33 stock symbols** from [controller.ld](../panel/port/avh811/controller.ld), counting the 13 band getters individually. The [packager](../src/package/controller/native.rs) uses AVH file offsets. Add `0x200fe600` to obtain each controller VMA.

| Symbol | VMA (AVH offset) | Role |
| --- | --- | --- |
| `stock_audio_value` | `0x203845e8` (`0x285fe8`) | Direct-value command (`0x2e`) |
| `stock_audio_cmd` | `0x20384660` (`0x286060`) | Mode/key command (`0x2d`) |
| `stock_audio_can_eq` | `0x205c7d84` (`0x4c9784`) | Stock GEQ editability guard (`1` = allowed) |
| `stock_audio_level_blocked` | `0x2051d118` (`0x41eb18`) | Stock speaker-level guard (`0` = allowed) |
| `stock_speaker_mode` | `0x20383d40` (`0x285740`) | `0` = uninit, `1` = Standard, `2` = Network |
| `stock_eq_preset` | `0x203841ec` (`0x285bec`) | `0` = uninit, `1..13` (`11` = Custom1, `12` = Custom2) |
| `stock_sub_enabled` | `0x20384204` (`0x285c04`) | `0` = uninit, `1` = Off, `2` = On |
| `stock_sub_level` | `0x20383d58` (`0x285758`) | Signed subwoofer level (`-24..+10` dB, requires valid mode and subwoofer state) |
| `stock_sub_cutoff` | `0x20383dd0` (`0x2857d0`) | `0` = uninit, `1..11` = `25..250 Hz` (`CROSSOVERS[val - 1]`) |
| `stock_sub_slope` | `0x20383e60` (`0x285860`) | `0` = uninit, `1` = Pass, `2..7` = `-6, -12, -18, -24, -30, -36 dB/oct` |
| `stock_sub_phase` | `0x20383ef0` (`0x2858f0`) | `0` = uninit, `1` = Normal, `2` = Reverse |
| `stock_eq_band_0..12` | `0x203841bc - i*0x18` (`0x285bbc..0x285a9c`) | Active preset signed gain (`int32_t`, `-12..+12` even dB) |
| `stock_balance` | `0x20384704` (`0x286104`) | Signed balance (`-25..+25`, `-` = Left, `+` = Right) |
| `stock_fader` | `0x20384738` (`0x286138`) | Signed fader (`-25..+25`, `+` = Front, `-` = Rear — inverted vs Material) |
| `stock_rear_out` | `0x20383fb0` (`0x2859b0`) | `0` = uninit, `1` = Rear/Full, `2` = Subwoofer |
| `stock_stage_ready` | `0x2038445c` (`0x285e5c`) | Audio status and Loudness enable. `0` uninitialized, `1` Off, `2` On |
| `stock_audio_can_stage` | `0x20517608` (`0x419008`) | Shared stage and tone guard. Only `*allowed == 1` permits edits |
| `stock_bass_boost` | `0x2038442c` (`0x285e2c`) | Bass Boost level `0..6` |
| `stock_loudness_level` | `0x20384444` (`0x285e44`) | `1..3` when Loudness is on |
| `stock_auto_level` | `0x20383fc8` (`0x2859c8`) | Automatic Level Control `1..3` |
| `stock_retriever` | `0x20384028` (`0x285a28`) | Sound Retriever `1..3` |

### Tone controls and status decoding

**Settings → Sound → Bass, loudness & tone** exposes four stock controls for class 4, variant 2. The stock menu at `0x412d90..0x4131b8` reads Bass Boost unconditionally and checks the variant table for the other three rows. Material labels Automatic Level Control as **Auto level control**. **Preamp (local)** stays in session memory.

Action keys and service IDs are decimal. Choices and IDs appear in matching order. Frame and status offsets, callbacks and serialized bytes are hexadecimal.

| Stock control and Material field | Mask | Frame bits → status offset | Key → callback | Choices → request | Serialized bytes |
| --- | --- | --- | --- | --- | --- |
| Bass Boost (`boost`) | `0x01` | `18[6:4]` → `1c48c` | 12 → `40a1a0` | 0 to +6 → `stock_audio_value(7, 1, &level, 0)` | `90 07 level` |
| Loudness (`loudness`) | `0x02` | `17[3]`, `17[2:1]` → `1c48a`, `1c48b` | 15 → `3ee3c8` | Off / Low / Mid / High → `stock_audio_cmd` IDs 17 / 18 / 19 / 20 | `90` then `35 / 36 / 37 / 38` |
| Automatic Level Control (`leveler`) | `0x04` | `19[2:1]` → `1c497` | 16 → `3ee368` | Off / Mode 1 / Mode 2 → `stock_audio_cmd` IDs 69 / 70 / 71 | `90` then `ea / eb / ec` |
| Sound Retriever (`retriever`) | `0x08` | `10[5:4]` → `1c495` | 17 → `3ee308` | Off / Mode 1 / Mode 2 → `stock_audio_cmd` IDs **60 / 59 / 58** | `90` then `db / e3 / da` |

The stock parser at `0x2da3dc..0x2da678` maps two-bit codes `0/1/2/3` to getter values `1/2/3/0`. Zero here means unavailable. Auto level control and Sound Retriever subtract one from valid getters to obtain Material indices `0..2`. Loudness uses index 0 when `stock_stage_ready() == 1`, ignoring the level. When it returns 2, Loudness requires a level of `1..3`. Bass uses menu levels `0..6` directly, with 7 reserved.

`avh_tone_read()` compares two full-width readings of speaker mode, readiness and all four getters. Standard or Network mode and readiness 1 or 2 are required. Within that frame, each field has its own validity bit. The stock UI calls `stock_audio_can_stage(&allowed)` at `0x3e9728`. Its return code is zero even when allowed. The output word must equal 1. [The menu](../panel/src/menu.rs) shows **Unavailable** for an invalid reading and **Locked by Pioneer** for a valid field without permission.

### Tone edits, feedback and recovery

The byte order in Rust `NativeTone` and C `struct avh_tone` is `boost, loudness, leveler, retriever, valid, editable, intent, reserved`. Only the low four mask bits are defined (`0x0f`). Every editable field must be valid and every intended edit must be editable. Invalid fields encode zero. A zero valid mask clears availability. The reserved byte and seed intent must be zero.

- Both tone functions require a focused native session. Snapshots require matching nonzero revisions. Seeds update only valid values and refresh the masks. Changed readings or permissions can repaint the page without creating an edit. Losing focus clears the masks. Reopening reads the receiver again.
- [Input handling](../panel/src/home/mod.rs) records one bit for a changed Bass boost slider or nudge, or a changed choice in one of the other three rows. Opening a list, reselecting the current value, changing presets, undoing, loading a profile or resetting generates no tone request.
- During a Settings press, Task 31 checks speaker mode, readiness and the shared Stage and tone permission while held and again before release. A denial at either point blocks that press, even if permission returns before release. Rust rejects tone, Balance, Fader and Center edits before changing any settings. Navigation still works. A new press starts a fresh check.
- The bridge checks pending tone edits even during the 80 ms wait or when the queue is busy. It skips a target already reached. A service return of 1 means Pioneer accepted the request into its queue. The next tone request waits for exact feedback. If Pioneer confirms **Bass boost +** while a second press is held and permission stays open, releasing can request the next level.
- A change of speaker mode, inconsistent readings, lost permission, conflicting feedback, rejection or a 4,000 ms timeout cancels pending tone work. Once idle, Material refreshes the controls from live readings. Unlocking a row never replays a canceled change.

### EQ, subwoofer and stage behavior

- **Equalizer.** Opening reads the active Custom1 or Custom2 curve when valid. Seeding clears undo for the affected slots and protects edits made before late readback. Switching A/B cancels earlier pending EQ work, sends only 46/47 and reloads the confirmed curve. An edit from a factory preset waits for the selected Custom slot before merging. **Flat**, **Sound profiles** and **Copy to other preset** request all 13 bands (`0x1fff`).
- **Pending gains.** Each packet replaces the whole curve. The bridge retains the old and requested gains for every changed band. If feedback still shows an old gain, later edits and **Undo** wait. Once all changes are confirmed, the bridge uses the 13-bit `eq_mask` for single-band and group edits and the changed bands for **Undo**. It merges them into a fresh, consistent double read, keeping live gains on untouched bands. Byte 13 carries a zero-based edited band index, or zero for a bulk edit. Conflicting feedback, a preset change, lost permission, rejection or expiry cancels pending EQ work. New edits cannot extend a sent packet’s 4,000 ms deadline.
- **Subwoofer.** Global settings apply across both slots. Active adjustments wait for confirmed enable. Cutoff edits preserve any valid live slope (`2..7`), deferring on uninitialized or Pass. Slope edits preserve the live cutoff (`1..11`). Only −12 and −24 dB/oct populate `lp_order`. Crossover payloads use channel 2 in Standard and 5 in Network, with selector 0 for cutoff/slope and 3 for phase. The bridge leaves the low-pass enable switch alone. Delay and stereo width remain local.
- **Slope display.** Until a listed value is read or explicitly chosen, **Sub low-pass slope** shows **Unknown or unlisted** with neither choice selected. A fresh subwoofer reading without a listed slope clears the selection, as does losing focus. An EQ-only refresh leaves it alone. With the subwoofer on, selecting **12 dB/oct** or **24 dB/oct** requests that value even if it matches the stored default.
- **Subwoofer level.** Each request raises or lowers the level by 1 dB. Material waits for exact confirmation before the next step, including a reversal after **Undo**. The sequence allows 34 accepted steps total, counting reversals. Changing the target while waiting preserves the count and the 4,000 ms step deadline. A wrong step, overshoot, speaker mode change, rejection or timeout stops the sequence.
- **Level permission.** Material checks `stock_audio_level_blocked() == 0` before checking the 80 ms interval, queue space or other pending requests. It checks again at dispatch. A busy queue alone delays the level change. A detected lock cancels the remaining steps, including a pending **Undo**. Independent tone or phase changes can still proceed.
- **Late level feedback.** After a lock, Material waits until idle to refresh the level in both presets. It requires the subwoofer to be on and two valid readings to agree. If Pioneer already accepted a step, its result can appear later. Material updates the display without continuing or reversing the sequence. A new edit is required.
- **Fader & balance.** An explicit edit sends `stock_audio_value(0, 2, {wire_fader, wire_balance}, 0)` only when the pair differs from live status. Material reverses the fader sign and preserves balance polarity. An axis outside ±15 is locked for direct edits. A single-axis edit always preserves the other live value.
- **Center.** In Standard mode with rear speakers, **Center the sound** zeros both axes, including out-of-range values. In Network mode or with the rear output assigned to the subwoofer, only balance is adjustable. **Center balance** preserves the live fader. Both Center actions reset local listening position and ambience when applied.
- **Stage permission.** A lock detected while held or first seen on release leaves both axes and local Center settings unchanged, even if another request delays live readback. The bridge also checks pending Stage edits during pacing, when the queue is busy and before sending. On denial it discards the edit and requests fresh readings. Unlocking never replays the edit.
- **Profiles and resets.** Saving sound creates a session copy and records whether the slope is known. **Load saved sound**, **Restore initial sound**, **Reset speaker tuning** and **Restore all preferences** can request a complete active EQ curve, a preset change and subwoofer updates. Loading requires both the saved and current slopes to be known before requesting a slope change. Resets preserve an unknown slope. These actions retain live balance, fader, all four tone values and their edit restrictions without issuing stage or tone commands. **Reset** on the Subwoofer screen leaves the EQ curve intact.

---

## 2. Dolby Atmos / Spatial Audio Limits on India 8.11

[Dolby’s CarPlay requirements](https://professional.dolby.com/en-gb/music/dolby-atmos-for-cars/carplay-support-for-dolby-atmos/) specify iOS 18+ on the iPhone and integration of Dolby Car Experience 2.1+ and CarPlay SDK R18A (February 2024) or later on the receiver. The receiver advertises supported formats, and the SDK decodes the projected stream to PCM for in-car rendering ([Dolby and Qualcomm, p. 12, fig. 6](https://professional.dolby.com/globalassets/dolby-qualcomm-white-paper-1.pdf#page=12)).

**Stock AVH-Z5190BT India 8.11** (`CVJ2791-G.avh`) supports at most two channels across every examined live phone transport and across the Linux-to-µITRON PCM bridge. A stereo downmix of an Atmos track carries only left and right audio and cannot deliver discrete surround or height channels or Atmos object metadata.

### Where live phone audio reaches its limit

| Input on stock 8.11 | Evidence from the receiver |
| --- | --- |
| CarPlay | `APSAudioSessionGetSupportedFormats` in `libAirPlaySupport.so` advertises media mask `0x8800`. The [format check](../tools/probe.rs) resolves those two bits to 16-bit stereo LPCM at 44.1 or 48 kHz. The general parser in `libAirPlay.so` also recognizes 24-bit and ALAC formats. Those entries are absent from the media mask. |
| Android Auto | The [stock channel probe](../tools/probe.rs) accepts mono and stereo in `libaapsink.so` and rejects 3–16 channels. The [adapter configuration](../tools/real-adapter/aap-host.c) uses 16-bit, 48 kHz stereo media. The [Linux projection receiver](../drivers/lts/projection/src/android.rs) also requires 48 kHz stereo music and 16 kHz mono prompts. These paths expose PCM with no JOC payload. The channel probe alone does not identify the negotiated codec of a particular phone. |
| Bluetooth | The stock A2DP audio path uses SBC/AAC decoding and opens 16-bit PCM on `hw:0,3`. No Atmos metadata reaches the stereo processing code along this path. |

[The Evolution X Dolby project](https://github.com/Evolution-X-Devices/hardware_dolby) integrates Dolby components into Android. It supplies neither a receiver for a new phone transport nor a standalone renderer for this unit's ARM Linux environment. The Linux driver `gerda_pcm.ko` advertises one or two channels for both playback and capture, with format mask `0x44`. Replacing only the kernel leaves the phone negotiation, renderer and controller interface unchanged. Native Atmos would require a compatible source and receiver, an Atmos renderer, and a verified audio path from the renderer to the speakers. A phone's Atmos badge cannot verify that chain.

### Stereo processing on Linux

**Spatial audio → Crossover & delay** controls the music pair on the Linux 822 overlay. The high-pass starts off and both channels start at 0.0 ms. Choose Linkwitz-Riley (−6 dB at the corner) or Butterworth (−3 dB), with a 12 or 24 dB/octave slope. Auto uses 24 dB/octave on that stereo input. The chosen cutoff replaces the Bass Enhancer’s default 40 Hz rumble filter when both are active. Each delay runs from 0 to 8 ms in 0.1 ms steps, rounded to the nearest sample. Changes crossfade over 25 ms.

The controller requires Standard speaker mode with Auto EQ off and idle. Stereo high-pass also requires a full-range rear output, the subwoofer off and both Pioneer high-pass switches off. The stock crossover display reads these switches from controller functions at `0x20383f80` and `0x20383d28`. Their value 1 means off. Software delays require Pioneer time alignment off. The controller checks again on dispatch. If stock changes while Material is hidden, Task 31 checks active extensions once per second during normal event drains and can withdraw them. Unknown readings lock the affected controls. No speaker-mode or routing writes are issued.

The original 24-byte DAP1 message still sets the base controls and clears any active extension. DAP2 packs the original flags in bits 0–14, cutoff index in 15–18 and filter type in 19–20. Width and two delay bytes follow. The 32-byte config file uses the previous zero padding at offsets 25–28. The local CLI reports the active file with `avh-dap-ctl --show` and `--status` reports eligible ALSA streams. A successful controller send alone cannot confirm that the audio process read the file.

The Rust mixer in `avh-audio stream` creates a separate sub bus in 2.1 and 4.1 modes. The curve and slope apply to both main and sub filters. Auto keeps the per-output slopes. With a sub enabled the mixer leaves the stereo input full range so the split can redirect low frequencies. The Pioneer stereo link cannot expose this independent sub bus. Keep using the receiver’s own crossover for separately wired speakers.

The optional Linux overlay runs `libavh_dap.so` on the music endpoints for CarPlay/main (`hw:0,0`), Android Auto (`hw:0,2`), Bluetooth (`hw:0,3`) and USB (`hw:2,2`). It accepts two-channel interleaved `S16_LE` and `S24_LE` PCM from 32 to 192 kHz. In the latter format each sample occupies four bytes. Three-byte packed samples are excluded. The DSP uses floating-point filters. Bypass preserves the original samples, and partial writes advance the filters only for accepted frames. This adds no new phone codec or channel layout.

On a system running the updated Linux overlay, `/usr/lib/avh/avh-dap-ctl --status` reads `/run/avh-audio-status.bin`. The header describes the stock driver and the overlay's transport capability. Each line describes one PCM endpoint. `active=1` means a process has the endpoint open. `rate`, `ch`, `fmt` and `bits` describe its PCM configuration. `eligible` identifies formats that can be processed and `dsp` identifies the selected processing state. These fields cannot establish which song is playing or the format originally streamed to the phone. An absent or unreadable report yields `state=unavailable` and exit status 1.

`pioneer native-linux-check` builds the ARM components from source in a temporary directory against the pinned stock libraries and checks the repacked filesystem. It leaves existing update images untouched. The ARM test uses the original ALSA library with a null output and synthetic samples. Phone negotiation, physical sound and the controller's treatment of 24-bit samples require testing on a receiver.

Under **Settings → Spatial audio**, **Phone audio** shows the three input capabilities. The receiver reports audio focus and Bluetooth connection separately. Neither indication identifies a song’s codec. **Listening presets** changes stereo EQ and tone through the same controls as **Stereo effects**. These settings apply across sources. The controller keeps the existing page IDs for saved favorites.

For a local file containing the actual E-AC-3 JOC bitstream, [render a stereo USB WAV](JOC-USB.md) with `avh-audio joc-usb`. The computer performs the decode. The stock player receives ordinary stereo PCM. This leaves all phone transports unchanged.

---

## 3. Isolated Verification

The isolated 8.11 tone study exercised **2,048 status frames** (1,024 bit combinations in each status buffer), including reserved codes. Synthetic inputs exercised both permission outcomes in Standard and Network modes. The stock action switches at `0x40c4e8` and `0x409fec` accepted **17 valid choices** and rejected **8 out-of-range selections**. Each valid choice queued one entry, wrapped slot 33 to 0 and produced the bytes listed above. Invalid selections made no service call. Reading status and checking permissions sent nothing.

The harness supplied the RTOS and UI context, invoked the serializer at `0x2f56f4` directly on each queued entry and stopped before `0x225f08`. It did not run the live queue consumer or DSP. These are isolated stock results. They do not establish end-to-end behavior of a linked image.

To run [the isolated sound checks](../tools/sound-check.rs) from the repository root with the pinned firmware available, use a fresh scratch directory.

```sh
work=$(mktemp -d)
rustc --edition=2021 -O -D warnings -L tools/lib tools/sound-check.rs -o "$work/sound-check"
LD_LIBRARY_PATH=tools/lib "$work/sound-check" "$work/harness"
```

The checker covers stock ARM parsing, getters, menu callbacks and serialization in Unicorn. It also inspects the PCM descriptors in `gerda_pcm.ko`, runs a standalone Rust harness for `native_sound.rs` and exercises the C bridge with simulated feedback, busy queues, denial and recovery. Its freestanding ARMv7A object check requires all three audio API macros at version 1, zero `.data` bytes and **40 undefined symbols (33 stock + 7 Material)**.

The C bridge checks in `sound-check` cover a held Bass boost nudge, partial EQ feedback, merging, Undo, preset changes and the 34-step limit. Subwoofer level cases include a one-tick lock during pacing, a busy queue, a tone request or dispatch. They check independent phase changes and late feedback after a canceled continuation or Undo. See `logs/sound-check.log` for a particular build.

Separate [Rust tone tests](../panel/src/home/native_tone.rs) and [panel tests](../panel/src/home/tests.rs) cover field masks, revision and focus checks, mid-press locks, local preamp and explicit slope choices. Four [full-panel tests](../panel/src/home/native_sound_ui_tests.rs) use the real menu to check stage values and permissions after loads and resets, slope readback across focus changes, protection of unlisted slopes and the saved/current slope requirement.

[Controller service tests](../tools/native_services.rs) check allowed audio calls, denial, timeout and recovery. With Subwoofer On awaiting confirmation, the ARM tests deny Balance during a hold and separately on release. Both leave the settings revisions unchanged and send no Stage request. They also check navigation during a lock and Bass boost confirmation during a second press. [Rust tests](../panel/src/home/native_tone.rs) cover Balance and Fader sliders and nudges plus Center, including local settings when no tone fields are available. See `logs/native-check.log` for the `sound` scenario.
