# DVD and photo playback settings

On the India AVH-Z5190BT with the native Material controller, park with the brake applied. Select Disc and wait for it to become active before opening DVD settings. Choose TV aspect, angle icon, automatic DVD playback or the default language for subtitles, audio or menus. **Other** opens a four-digit keypad. A language has two letters, each encoded as a decimal number from 01 to 26. English is 0514 and French is 0618. The disc determines which languages and aspect ratios it can play.

Photo interval is a separate receiver-wide setting. Choose **5 seconds**, **10 seconds**, **15 seconds** or **Manual**. For screen fit, select the actual video or photo source first. The portable gallery uses its own local preference. Material does not change parental PINs or enforce DVD ratings.

## Composite AV

When the AV input is selectable, an **AV** button appears at the top of Sources. It asks Pioneer for the input (`0x203d2ab4` with request 9, source 13) and Material stays on screen. Material has no video surface, so the picture stays in Pioneer’s window 3. Tap **Open video in Pioneer** to see it. That button replaces the clock while AV is playing. Pioneer applies its own parking rules to the picture. **Off** ends the source. See [AV and AUX routing](SOURCE-ROUTING.md).

## 8.11 controller contract

[Material](../panel/src/ui/video.rs) dispatches an explicit edit with the requested value and a stamp of the last reported value, front input and disc form. The [controller](../panel/port/avh811/video.h) checks its grant, model, source, brake and idle Auto EQ, validates both values and samples the receiver again before sending. DVD operations require a present, active and stable disc. Readback determines the displayed selection. Losing the source or brake during a press cancels it.

The 512-byte telemetry record contains subtitle, audio and menu language words at bytes 440, 442 and 444, followed by aspect, angle icon, autoplay and photo interval at bytes 446 to 449. Zero is unavailable. Language values use packed decimal bytes in the outgoing order, e.g. `05 14`. Menu IDs and addresses below refer to the unmodified CVJ2791-G controller.

| Setting | Stock selector | Packet |
| --- | --- | --- |
| TV aspect | `204dbad0`, label `0908` | Class 40, operations 104, 105 and 106 for 16:9, letterbox and pan & scan |
| Angle icon | `204dbb30`, label `0905` | Class 40, operations 95 and 96 for on and off |
| DVD autoplay | `204dba74`, label `0916` | Class 40, operations 101 and 102 for on and off |
| Slideshow interval | `20502920`, label `08d8` | Class 41, operation 6 with one byte `05`, `10`, `15` or `ff` |
| Subtitle, audio, menu | `2050a9a0`, `2050a858`, `2050a710` | Class 41, operations 1, 2 and 3 with two language bytes |

See tables at `20ccda70`, `20ccda80`, `20ccda90` and `20cd4670`. Receiver status decoding at `203d85cc..203d8758` and the getter paths use status offsets `1c551`, `1c555`, `1c557`, `1c558`, `1c570`, `1c574` and `1c578`.

[ARM integration tests](../tools/native_video.rs) exercise actual Material taps and original Pioneer selectors, capturing the outgoing messages before the physical send. They check both directions of the toggles, the aspect and interval mappings, all three language targets and changes in availability. [Host tests](../panel/src/home/native_video_tests.rs) cover code entry, feedback and rejected edits. Test media and receiver persistence remain unverified.

## Screen fit

While parked, open **Display & touch → Screen format** or **Video & DVD → Photos & screen fit**. The same control offers Full, Zoom and Normal for eligible video and Normal and Trim for USB photos. Music, an unknown source and an unready picture profile cannot change screen fit. Switching media while touching a choice cancels the edit.

Pioneer window 34 builds its option groups at `204279f8` and handles touches at `20426f5c`. The original mode codes are 2 for Full, 3 for Zoom, 1 for Normal and 7 for Trim. [Material](../panel/src/ui/video.rs) reads the current mode, group, media form and input from bytes 496–499. Action 158 carries the requested mode and the complete observed value. It never changes the source or suppresses the driving lock.

| Active picture | Stock route | Existing profile key |
| --- | --- | --- |
| Disc video | 0 | `263` |
| USB video | 1 | `264` |
| USB photos | 1 | `265` |
| AV video | 4 | `267` |
| AUX video | 5 | `268` |

The [controller](../panel/port/avh811/video.h) checks the stock route at `20462a18`, compares `20462fb8` with the saved profile and uses `20462ff4` on an eligible release. The setter resolves the source itself. No raw profile writes, camera profile or projection mode are used. [ARM tests](../tools/native_video.rs) compare the original and Material touches, profile bytes and outgoing video event on all five routes. They intercept the final notification, so actual scaling and retained settings still require physical testing.
