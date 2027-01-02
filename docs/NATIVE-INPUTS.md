# Receiver input and system settings

These controls use the India AVH-Z5190BT, CVJ2791-G 8.11. Apply the parking brake before editing. The switch or selected option follows the last confirmed receiver reading. A page may show a lock reason while Pioneer is busy or when a required input is disabled.

| Material page | Receiver setting | Additional requirements |
| --- | --- | --- |
| Input & output | AV input | Stop playing AV before disabling it. Second camera and Source are read-only. |
| Input & output | AppRadio Mode + sound | Select Android and disconnect AppRadio before changing the output. |
| Video signal | AV and AUX formats | Enable the corresponding input. The rear camera has a separate format. |
| Output & muting | Auto mix, Touch beep and Mute level | Auto mix requires the saved value and live flag to agree. Mute level applies during navigation prompts. |
| System preferences | Touch beep and Demo mode | Demo mode requires Source OFF. Tapping Source OFF never starts Demo mode. |
| System preferences and Phone projection | Driver position | Select iPhone or Android. The setting applies to the next connection. |
| Phone projection | Android Auto auto-launch | Select Android and disconnect the phone before changing it. |
| Keyboard language | AppRadio keyboard language | Select iPhone and disconnect AppRadio. Choose the language used by the phone. |
| Phone calls and Hands-free | Ring tone | The receiver must be ready and the phone idle. Auto answer is independent. |
| MIXTRAX | Short playback, display and cut-in effects, style, ten effect switches and Save custom | Play or pause a USB audio file. Stored Custom recall requires compatible cut-in status. |
| Flash pattern | Sound 1–6, Bass 1–6, Random 1–3 and Off | Play or pause a USB audio file. |
| Key illumination | Blue, Red, Orange, Green, White, Custom and Rainbow | Select Custom and wait for receiver feedback before changing color or brightness. Tap Memo to recall a color, or hold for two seconds and release to request a save. |
| Steering wheel → Wheel setup | Select connection (With adapter, Direct 1, Direct 2) and identify direct buttons in Material | Park with the parking brake applied. Hold for two seconds to apply. |
| Steering wheel → Button assignments | Change the function of a previously learned key | Requires a direct connection, matching button maps and an uninterrupted two-second hold. |

Portable previews retain their local controls. On a receiver these values come directly from telemetry. Opening a page, restoring a profile or resetting local settings cannot issue a write. The separate QWERTY, QWERTZ and AZERTY layout preference remains local. The existing Pioneer camera controls and the Bluetooth PIN flow are separate.

## Command and readback contract

[Material settings](../panel/src/ui/settings.rs) checks the active page and the latest reading. The [Home queue](../panel/src/home/mod.rs) sends an explicit action with the requested and previously observed values. It rejects duplicates waiting in the queue. The [Task 31 controller](../panel/port/avh811/inputs.h) validates both arguments and re-reads the setting before dispatch. A repeated request cannot invert the ring setting after an echo. The controller requests another telemetry sample after dispatch or rejection. Acknowledging a packet alone leaves the displayed value unchanged.

Input and system values occupy bytes 404 through 415. MIXTRAX and physical key illumination occupy bytes 428 through 435 of the [C](../panel/port/avh811/bridge.h) and [Rust](../panel/src/bridge.rs) telemetry records. Bytes 450–451 carry the effect masks and edit state. Byte 454 flags a Custom profile that would enable cut-in. Byte 455 describes the wheel connection and bytes 456–495 carry the function codes. Zero means unavailable for the original scalar fields. Switches use 1 for Off and 2 for On. AppRadio uses 1 for Head unit and 2 for Phone. Driver position uses 1 for Left and 2 for Right. Video signal and Mute level use Pioneer's codes. Keyboard language adds one to the stock code so that French can be distinguished from missing data. Each action below uses its corresponding telemetry encoding.

All addresses in the table are hexadecimal ARM virtual addresses. Subtract `0x200fe600` for the file offset. Each 36-byte stock menu record starts with its label ID and has a handler pointer at byte 20. The English string pointer table starts at `0x20d334fc`.

| Action | Byte | Control | Menu record, label, handler | Readback | Stock write |
| --- | --- | --- | --- | --- | --- |
| 82 | 404 | AV input | `20db8b04`, `07e1`, `204db1e8` | `20383174` | `20383838(0,0)` Off or `20383838(1,0)` On |
| 83 | 405 | Touch beep | `20db251c`, `0796`, `204db820` | `2038b964` | `20383838(7,2)` Off or `20383838(6,1)` On |
| 84 | 406 | Ring tone | `20db8954`, `007e`, `20501c90` | `2036d100` | `2036c004()` toggles after a matching read |
| 85 | 407 | AV format | `20db87c8`, `092c`, `20509664` | `20426024` and `2038ba54` | `20426660(format)` |
| 86 | 408 | AUX format | `20db87ec`, `092d`, `205091d0` | `20426044` and `2038ba34` | `20426630(format)` |
| 87 | 409 | AppRadio sound | `20db8ae0`, `082f`, `20508554` | `20383114` | `203837a8(0)` Head unit or `203837a8(1)` Phone |
| 88 | 410 | Auto mix | `20db2540`, `082c`, `20507570` | `20425f14` and `20383a24` | `20383ab0(1 or 2)`, then `20425f04(0 or 1)` after a matching read |
| 89 | 411 | Demo mode | `20db25d0`, `0768`, `20507d98` | `2038b924` | `2036b23c(23)` followed by `2038bd2c(0)` for Off, or `22` and `1` for On |
| 91 | 412 | Driver position | `20db2714`, `0832`, `205074d4` | `20372ad4` | `20372b30(0)` Left or `20372b30(1)` Right |
| 92 | 413 | Android Auto auto-launch | `20db2738`, `0835`, `20507520` | `20372ab4` | `203741d4(1)` Off or `203741d4(2)` On |
| 93 | 414 | Navigation mute level | `20dadd98`, `01b7`, `204dba14` | `20383034` | `20383838(cmd,0)` with 83 Off, 84 Mute or 85 ATT |
| 94 | 415 | AppRadio keyboard language | `20db26a8`, `0781`, `204f1cac` | `20425fb4` and `2038ba14` | `20426728(code)` for 0 through 19 |
| 95 | 428 | Short playback | `20db8be0`, `080e`, `20502da8` | `20389970(1)` | `20389fdc(code)` |
| 96 | 429 | Display effects | `20db8c04`, `0816`, `205029e0` | `20426064` and the high nibble of `2038b89c` | `204265fc(on)` followed by `203899d4(2,on)` |
| 97 | 430 | Cut-in effects | `20db8c28`, `0819`, `205029a0` | `203898cc(5)` and the active status bank | `2038b5b8(5,1 or 2)` |
| 98 | 431 | Effect style | `20db8c4c`, `081c`, `20501e64` | `203899c0` | `2038a484(0 or 1)` or `20389ab8()` for Custom |
| 99 | 432 | Flash pattern | `20db8c70`, `07fa`, `205028d0` | `20383054` | `20383268(10,1,&code,0)` |
| 100 | 433 | Physical key mode | `20db8b74`, `0860`, `205021c8` | `203836f0` | `20383838(cmd,0)` and `20392200(0,0)` for fixed colors |
| 114 | 434 | Custom color | Key illumination, `20559354` | `20383544` | `20383268(7,1,&color,0)` |
| 115 | 435 | Custom brightness | Key illumination, `205593ac` | `2038352c` | `20383268(12,1,&level,0)` |
| 154 | 433–435 | Lighting Memo | Custom control 121, `205590d4` and `20559414` | Live mode, color and brightness | `20383838(130,0)` recall or `20383838(131,0)` store |

## Stock evidence and limits

- Startup at `205147ec` reads the model class and variant via `20650ccc` and `20650cdc`. This port requires class 4, variant 2, and an aligned configuration bank in stock RAM. A missing bank can otherwise return zero, which encodes a valid Off or Head unit choice in some stock getters.
- AV labels at `20cd4380` and the conversion at `2050f624` identify 1 as Off, 2 as On, 3 as Camera and 4 as Source. The controller accepts only the two-option model result from `204d8afc`. The AV and beep handlers share the general settings packet service. Receiver callbacks near `203d0270` and `203d059c` update configuration fields 88 and 187. Beep uses the labels at `20cce070` and the conversion at `20512298`.
- Ring tone uses Pioneer's profile setting `0x1de` and conversion table `206cc6a4`. The getter can report Off when profile access fails. The controller therefore checks profile readiness, bank 0 and Bluetooth state before reading, then checks the pairing guard and the old value again before toggling.
- The video format table at `20cd4650` and labels at `20cd43d0` map Auto, PAL, NTSC, PAL-M, PAL-N and SECAM to `1, 3, 2, 4, 5, 6`. Initialization at `20426ce4` populates the live flags. Material requires them to agree with the corresponding saved format. The camera row at `20db8810` has its own setter.
- AppRadio labels at `20cce010` match the conversion at `2050f578`. The stock setter updates system setting 61, then calls `203832c8` with 1 for Head unit or 0 for Phone. The controller requires Android mode 3 from `2037242c` and idle link state 0 from `203e051c`.
- Auto mix initialization at `20426d48` and the handler at `20507918` map the live flag to the saved 1 or 2. The receiver setter owns profile setting `0x30b` and backup setting 7. The controller verifies profile and backup availability and updates Pioneer's UI cache only after the saved setting agrees. It writes no raw profile bytes.
- Demo mode labels at `20cd4600` and the two paths at `20507de0` and `20507df8` identify the event and setting pairs. The controller rechecks the grant and observed value between the event and the setter.
- Driver position and Android Auto auto-launch are enabled by the model entries at `a008b47c` and `a008b480`. The UI reads them at `20512388` and `2051240c`. Labels at `20cce020` and `20cce030` identify the two states. The profile setters own settings `0x372` and `0x373`, including the conditional position notification and auto-launch event 188.
- The navigation mute handler matches the option order at `20ccdf40`. The conversion at `20510e58` maps 3, 2 and 1 to ATT, Mute and Off. The echo near `203d0368` updates system setting 234. This control leaves master volume, speaker mode and the current mute state alone.
- The AppRadio keyboard handler uses the 20 stock language codes at `20cd0070` and the paired label IDs at `20cd0090`. The getter at `2038ba14` reads system setting 38. The stock startup copy at `20426c30` and the setter at `20426728` establish the mapping to the live byte. Material rejects disagreement between the two readings.

### MIXTRAX and key illumination

The [receiver handler](../panel/port/avh811/mix.h) and [touch controls](../panel/src/ui/mix.rs) use the available options on the India model. The five MIXTRAX rows are enabled by the model table at `20cd3454`. Page 32 of the AVH-Z5190BT manual describes USB audio playback, the seven short-play intervals and the flash patterns. Material requires USB front 16, audio type 1 and a valid paused or playing state. Removing the drive or changing to video blocks dispatch. Selecting an effect or duration preserves the current MIXTRAX mode.

- Short playback uses codes 0 through 6 at `20cd45a0` for Off, 60, 90, 120, 150 and 180 seconds and Random. Telemetry adds one. The low four bits of system setting 63 hold duration. Bit 4 holds MIXTRAX mode.
- Display effects use 0 or 1 in the upper nibble of system setting 48, copied at `20426d0c`. The handler at `20502d54` updates this field without replacing the effect style in the lower nibble. Cut-in compares system setting 57 to the receiver status at offset `1c47a`.
- Short playback, cut-in and effect style send packet 22, subcommand 6. Pioneer includes both effect masks, playback mode and duration in each packet. The controller checks every flag from `1c474` to `1c480` in the active status bank returned by `20399fb4` and verifies agreement with the saved mode and cut-in flag. It suppresses all three controls if these checks fail.
- The stock Effect Setting window uses the button records at `20ce1890` and dispatches at `205d04ac`. The selection logic at `205cf7c8` recognizes 0 Standard, 1 Simple and 3 Custom, encoded as 1, 2 and 3 in telemetry. The saved Custom masks come from Pioneer's profile entries `0x322` and `0x323`. The calls at `205cf86c` through `205cf888` identify how the two masks are stored. Material checks the profile and valid bits before offering a style change.
- For Window 49, the 16-byte records at `a00c8e3c` and the original check marks establish the order Cross fade, Flanger 1, Echo 1, Loop, Phaser, Roll, Turntable, Flanger 2, Reverb and Echo 2. [Material](../panel/src/ui/mix.rs) uses action 150 to toggle one flag. The [controller](../panel/port/avh811/mix.h) calls `2038b5b8` or `20389cac` and `2038a484` for Custom style. It waits for the updated packet 22/6 masks. Save custom uses `202e5340` on the two existing profile fields only after the receiver confirms the edit. Recalling an old Custom profile cannot silently turn cut-in on. This path does not play the factory sample sounds.
- Flash pattern codes at `20cd4580` run from 0 through 15 in the order Sound 1–6, L-Pass 1–6, Random 1–3 and Off. The readback conversion starts at `2050ddfc`. Material labels L-Pass as Bass and adds one to the code for telemetry.
- The two key illumination tables at `20cd9ca8` and `20cd9d34` share seven 20-byte entries. The icon IDs 1600–1606 identify Blue, Red, Orange, Green, White, Custom and Rainbow. The mode byte at offset 14 gives `3, 0, 1, 2, 4, 11, 12`. The command at offset 16 gives `119, 116, 117, 118, 120, 127, 128`. The paths at `2055b6c8`, `2055b6e0` and `2055b71c` distinguish Rainbow, Custom and fixed colors. Only fixed colors send the additional packet 59.
- Color uses steps 0–111 and brightness uses 1–20. The stock readback at `20559d70` and `20559dc8` and slider conversions at `20559354` and `205593ac` establish these limits. Mode and color add one in telemetry. Brightness passes through unchanged. The controller waits for all three values at status offsets `1c57e` through `1c580`. The RGB preview is available on portable builds only.
- Page 37 of the AVH-Z5190BT manual describes holding Memo to store a custom color. The stock editor at `20559f64` assigns the Memo label (`087c`) to field 101. The group at `20cd9c7c` links the button images to control 121. The window callback at `20600d8c` routes held and released events to the two handlers above. They check elapsed milliseconds via `20423f44`. A short release at `20559300` sends command 130. A hold of at least 2,000 ms at `20559680` sends command 131 and suppresses recall on release.
- Material sends one request on release inside Memo. Action 154 uses target 1 for recall and 2 for save. The expected value packs Custom mode 12, color and brightness in that order from the low byte up. Task 31 independently times the hold and cancels on a sampled change to any of these values. The receiver callback at `203d0e04` supplies the live color and brightness. The packet builder reports dispatch only. No separate save acknowledgement was identified, so the screen shows live readings and never reports that a color was saved.

## Steering volume and setup

Park and apply the parking brake. Open **Settings → Steering wheel** (also reachable from the top bar on **Settings**) and press the wheel volume buttons one at a time. “Last key” shows the most recent volume, mute or ATT press received on that page. The faceplate can produce the same report. Test the wheel by itself. “No confirmed setup” means the controller could not verify the connection or button map.

**Wheel setup** lets you switch the steering connection (**With adapter**, **Direct 1**, **Direct 2**) and identify direct wheel buttons directly inside Material without opening Pioneer's Window 65. Changing the connection uses Pioneer's factory setters (`2038bebc` and `2038bed0`, action 159) after an uninterrupted two-second parked hold and preserves both saved assignment banks. On a direct profile, the `avh_wheel_stage` hook (`20460760`) observes the first raw type-4 input sample only while on Material's wheel screens, so you can press any wheel button (including previously unassigned `0x00` or `0xff` slots) and assign **Volume down**, **Volume up**, or any of the 14 Window 65 functions with a two-second parked hold. Recheck during music and a call. Pioneer chooses the active volume and handles repeats. Material never sends a second volume command.

## Steering playback controls

Pioneer maps physical inputs to functions before the Material dispatcher sees them. On Material Home, in the player and in settings, Left (8) and Right (9) request Previous and Next for Bluetooth, USB and disc, or Seek down and Seek up for radio. The current playback report must offer the corresponding control. A held button sends one command. Fast-forward and rewind on hold are unavailable in Material.

The controller claims the initial press and consumes its repeats and release. It uses the same Task 31 queue and route checks as touch. A change of phone, source or session, a delayed dispatch over 500 ms, or an interruption can cancel the request. Pioneer retains volume, mute, source, calls, projection and any unclaimed input. A missing steering map does not establish that a physical key reached the dispatcher. Check for key events in the exported log before changing assignments.

## Steering button assignments

In **System → Steering wheel → Button assignments**, select a learned key, choose its new function and hold **Apply** for two seconds. Release on the same control. The list updates from receiver feedback. The physical key still runs through the stock steering controller once. The edit changes its mapping.

The [editor](../panel/src/ui/steering.rs) supports fourteen functions from Window 65, including volume, source, direction keys and telephone controls. The [controller](../panel/port/avh811/steering.h) reads settings 81 and 82 through the same service used at `2044b7c8` and `2044b5e0`. A direct connection has mode 2 and a recognized family 1 or 2. With an adapter, an unknown family, absent data or no learned buttons, no assignment request is offered.

The stock callback at `2044b330` selects the function at byte 16 of a 28-byte row at `a0085d8c` and calls `204617f4` at `2044b3fc`. The table from `204605c8` contains two banks of 20 key IDs followed by 40 assignments. Both banks and the copy at offset 3659 from the pointer at `a040375c` must agree. Action 157 includes the slot, previous function and family. The stock service updates the mirror via `20383ad4` and `2038efd8`, requests store 10 and posts event 193. Material never writes a raw key table.

[ARM tests](../tools/native_wheel.rs) compare all fourteen original selections with the expected table, mirror and events. They exercise Material touches at 1,999 and 2,000 ms and interrupt a held edit by changing the brake, family, key ID and either copy of the map. Initial electrical calibration at `2044baac`, its timer and clearing the map remain outside this editor. Hardware button recognition and retention after restart still need a bench.

## Verification

Every change requires an active Material grant, valid source, idle Auto EQ, applied brake and clearance from Pioneer's phone, projection, pairing, camera, priority-window and volume-overlay checks. A settings press remembers its front source. During that press, a sampled loss of permission cancels the request even if the brake or source returns before release. The same check protects clock confirmation. MIXTRAX also cancels after a sampled loss of USB audio. A fresh tap starts another check. The controller never changes brake, reverse or other sensor state.

[Touch tests](../panel/src/home/native_inputs_tests.rs) cover both phone routes, live echoes, profile isolation, invalid choices, changing locks, all 20 keyboard options, the separate Source OFF step, 16 flash patterns and seven key modes. [ARM tests](../tools/native_ports.rs) drive the Task 31 drain against synthetic RAM and intercept outgoing service calls. They check both directions, missing banks, stale readings, invalid modes and preservation of camera settings. The [MIXTRAX and illumination tests](../tools/native_mix.rs) run the original packet builders and inspect the outgoing parameters for packet types 22, 40, 41 and 59. The Memo cases compare commands with the original editor at 1,999 and 2,000 ms and check that interrupted holds and releases outside the button produce no command. The tests also exercise the actual tap targets and held contacts, together with the [receiver clock tests](../tools/native_clock.rs). These tests cannot establish physical output, timing of receiver acknowledgements or persistence across ignition cycles. No physical receiver was exercised.
