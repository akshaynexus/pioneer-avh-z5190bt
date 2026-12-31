# Phone volume for CarPlay, Android Auto and AppRadio

In Material Home, open **Settings → Phone & Bluetooth → Phone & guidance audio**.
With a connected projection session in the background, tap **−** or **+** once
per step. **Mute prompts** and **Unmute prompts** control the same guidance
channel. The meter shows the receiver's last reported level, from 0 to 31.
It keeps that reading while a request is pending. A missing reply never
triggers another request. During an active AppRadio Mode + mix, this page
shows **App audio**. Its **Mute app** and **Unmute app** controls affect
the same secondary channel while the receiver routes app audio there.

**Music during prompts** links to the receiver's navigation interruption
setting. **AppRadio sound** links to the choice of phone or head unit.
Both use the existing [receiver settings](NATIVE-INPUTS.md) and their
parking and connection checks. If the receiver routes audio to the phone
or selects main volume, the AppRadio controls stay locked. Material can
adjust an active mix but cannot turn mixing on or off. The portable
preview retains its own saved percentages.

## India AVH-Z5190BT, CVJ2791-G 8.11

The Pioneer manual describes separate main and guidance volume on pages
44–46 and AppRadio mixing on pages 15–16. The addresses below are ARM
virtual addresses. Subtract `0x200fe600` for the AVH file offset.

- The volume menu's classifier at `0x20528ff4` returns 2 when either
  `0x20463730` (Android Auto) or `0x2036fc14` (CarPlay) returns 1. This
  path also handles a connected phone while Home owns the display.
  The front-source exclusion at `0x2052987c` covers 3, 4, 5, 7 and 30.
- The meter reads `0x203845c8`, byte `0x475` of the bank returned by
  `0x20393328`. The receiver status handler at `0x203b9578` takes bits
  0–5 of byte `0x1d` and rejects values above 31. The menu scales this
  channel across 31 steps at `0x2052a108`.
- Mute reads `0x2038451c`, byte `0x1c493` of the display bank. The
  receiver status handler at `0x203d8b38` decodes bit 6 of byte `0x12`
  through the table at `0x206d2504`. The resulting codes are 1 for clear
  and 2 for muted. The volume menu tests code 2 at `0x20529de0`.
- AppRadio follows the menu checks at `0x20529d54`. Both projection
  reports must be zero. The receiver reports kind 1 or 2 at
  `0x203e04fc`. Kind 2 additionally needs a valid configuration bank
  with `0x20383114() == 0` for head unit sound. The stock classifier
  `0x20528ff4` must return 2. With neither projection active it can only
  do this when `0x20402cd0() == 0` and `0x20383720() == 2`. Any other
  reading blocks all three actions, including the master mute branch
  at `0x2052c33c`.

| Material action | First argument | Stock menu dispatch block | Stock audio command |
| --- | --- | --- | --- |
| 130 | +1 | `0x2052c8b0` | `78, 0` |
| 130 | −1 | `0x2052c9bc` | `79, 0` |
| 131 | Target mute code, 1 or 2 | `0x2052c320` | `6, 0` |

The [guidance controller](../panel/port/avh811/guidance.h) sends one
class 45 command through `0x20384660`. The second argument of each
Material action is the four-byte reading at telemetry offset 436.
From low to high the bytes are level, mute code, route (3 for CarPlay, 4
for Android Auto, 5 or 6 for the two AppRadio kinds) and revision.
Zero for the whole word means
unavailable. A valid reading with revision zero means an outstanding
command. The controller polls for a change to the affected field every
125 ms for up to 1.5 seconds. On timeout it takes a fresh reading.

The [Material screen](../panel/src/ui/guidance.rs) and Task 31 check the
active page, observed reading and range. Task 31 also rechecks the Home
grant, front source, exclusive projection, call and interrupt flags, camera,
priority windows, volume overlay and Auto EQ state. A change observed
during a hold invalidates the gesture, even if the old value returns by
release. No action falls back to master volume or mute.

The [ARM test](../tools/native_guidance.rs) drives physical-coordinate
touches, executes the three stock dispatch blocks and checks class 45
packets at `0x2036b270` before transmission. It supplies simulated
readbacks for all four routes and tests missing replies, interruptions,
main volume selection, output routing, phone changes during a press,
stale touches and endpoints. Hardware confirmation of audibility and
timing is still needed.

## Android Auto music level

While parked, play music in Android Auto and return to Material. Open
**Settings → Sound → Source levels → Android Auto**. One tap requests a
1 dB change relative to FM, within −4 to +4 dB. The slider waits for
receiver feedback. Master volume and guidance level have separate controls.

The India 8.11 selector at `0x205d9df0` checks Android Auto first at
`0x205da018` for front source 16. It selects group 24 for Android Auto
and groups 13 or 14 for USB media. The group 24 getter at `0x205da3cc`
reads the signed active level from `STSMNG_DISP + 0x1c4b2`. The stock
write at `0x205da970` issues class 46, command 6, length 1.

The [ARM test](../tools/native_guidance.rs) compares that packet with
a tap in Material. It switches routes in both directions during a press,
including a switch back before release. A change in the observed level,
foreground, call, navigation prompt, brake or authorization cancels the
Android Auto request. A rejected tap leaves the next edit based on the
confirmed value. This test uses simulated receiver feedback. It does
not establish phone connectivity, wireless projection or hardware gain.
