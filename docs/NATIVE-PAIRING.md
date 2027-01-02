# Bluetooth pairing and hands-free dialing on the India AVH-Z5190BT

In Material, open **Phone & Bluetooth → Pairing**. When parked with the brake applied and Bluetooth idle, **Change Bluetooth PIN** opens a masked keypad. Enter 1–8 digits, tap **Next**, repeat them and tap **Set PIN**. The same keypad is available from **Pair a phone**. A mismatch clears both entries. Back, a lost Home grant or a report that disables editing discards the edit.

The receiver's legacy PIN is distinct from the code shown for Secure Simple Pairing (SSP). For SSP, start pairing from your phone. Material covers the screen with the six digits and asks whether to pair. Tap **Pair** only if the phone shows the same code and you started the request. **Don't pair** refuses it. The screen then shows the result for three seconds. Nothing else can be touched while the question is open. After 60 seconds without an answer Material refuses the request.

Pioneer's own popup appears only when one of its screens is in front, or when Material loses Home for two seconds before you answer. An incoming call or the camera takes priority over the question.

## Parked direct dial

Open **Phone & Bluetooth → Phone → Dial pad** with the parking brake applied,
one registered hands-free phone connected and the receiver idle. Check the
displayed phone, enter 2–32 decimal digits, then choose **Review**. Use
**Edit number** to correct the number. Only **Place call** submits it.
The review and confirmation controls occupy different areas. International
prefix symbols, service codes, extensions and in-call tone entry are unavailable.

Material discards the entry on Back, loss of the Home grant, a changed
phone or an interrupted route. The [dial editor](../panel/src/ui/dial.rs)
keeps a fixed buffer and clears it after one transfer. The number stays out
of profiles, telemetry, action history and Material logs. Pioneer retains
its own last-number buffer for redial. A request can be rejected between the
last tap and dispatch. Check the phone for the result. Material never retries.

## Evidence from stock 8.11

Addresses below are ARM VMAs in the pinned India `CVJ2791-G.avh`. Subtract `0x200fe600` to find the file offset. The [receiver manual](../analysis/Pioneer-AVH-Z5190BT-manual.pdf) describes PIN Code Input on page 10.

| Path | Disassembly evidence |
| --- | --- |
| PIN keypad | `ui_ws_bt_pincode.c` at `0x2047b8ac` rejects an empty entry at `0x2047b99c`, checks the eight-digit limit at `0x2047ba30` and calls `0x2036bf68` at `0x2047b9c0`. The stock memory-clear path at `0x2036e434` supplies a zero-padded ASCII default to the same setter. |
| Receiver PIN setter | `0x2036bf68` zero-fills 16 bytes, copies eight input bytes, updates the receiver's own saved PIN and posts group 16, type 9, command 4 through `0x2036b270`. Material calls this wrapper once and never writes settings keys directly. The setter returns 1 after posting. The separate Bluetooth sequence at `0x2025729c` calls the adapter setter at `0x20282b28`. A later result is handled at `0x2025a17c`. |
| Pairing phase | `0x20251e24` checks the adapter's isPairing result and encodes 2 in bits 4–6. The status handler at `0x203ba8cc` loads the conversion table from `0x206d0818`. At `0x203ba9b0..0x203ba9e4` it converts raw 0 → 1 and 2 → 3 at offset `0x480` of the control bank from `0x20393328`. The UI at `0x2046ee9c` handles 3 as pairing in progress. Only idle phase 1 permits editing. |
| Numeric comparison | `0x2046eb98..0x2046ec48` checks other priority windows before showing popup 175. Its handler at `0x2046ee44` calls `0x2036e3ac` for acceptance. That helper chooses a three-byte command 36 or normal command 33 depending on receiver state. Decline runs through `0x2046deac` and normal command 34. Neither UI request carries an immutable request identifier. |
| Consent boundary | The pairing callback at `0x2025b464` saves the current remote address separately and forwards the method and comparison digits. The reply paths at `0x202572f0`, `0x20257310` and `0x202573b4` resolve the current pending address when calling `0x20289da4`. Replaying an earlier tap could therefore answer a replacement request. Material gives each question a new serial, accepts one answer per serial and compares the displayed digits with Pioneer's buffer immediately before sending it. |
| Message path | `0x203ceab0` posts interface message `0x1bb` for a question and `0x2036f908` posts `0x1ae` for a phase. Base window 21 receives both at `0x20405110`. Its calls at `0x20405fe8` and `0x20405fd4` now reach `avh_pair_prompt` and `avh_pair_result` in [pair_prompt.h](../panel/port/avh811/pair_prompt.h), which call the original functions when Material is not in front. |
| Comparison digits | `0x2036bd88` returns the digits in the status bank. The accept helper `0x2036e3ac` and refusal command 34 are the ones behind Pioneer's own **Yes** and **No** at `0x2046ee44`. |
| Direct-number entry | The stock keypad at `0x20474fe8` caps input at 32 characters. The confirmation path at `0x20475194` checks call status, strips the cursor with `0x20474570` and calls `0x2036cbec` at `0x204751c8`. The status check at `0x2040683c` consults HFP state and the phone connection byte at control bank offset `0x485`. |
| Selected registration | The wrapper copies 33 bytes, replaces the last byte with the handset selected by `0x2036b600` at offset `0x4dc`, copies 32 bytes to the Pioneer redial buffer at `0xa036d650`, and posts group 16, type 9, command 0 via `0x2036b270`. The HFP selectors at `0x2036bcc4` and `0x2036bf10` compare this registration with the slots at offsets `0x4b3` and `0x4b4`. |

The [controller](../panel/port/avh811/dial.h) uses the idle HFP state to
hand out a ticket containing a route revision, the registration generation
and the selected slot. Active calls have separate serials. Immediately before
submission it rechecks the full registration fingerprint, selection, HFP
connection, brake, call slots, pairing phase, camera, projection and Home
grant. It rejects ambiguous phones and clears the transfer buffer even when
a late change blocks the request.

The stock phone list at `0x20478bc4` builds a 136-byte request for source
7 and list type `0x1a`–`0x1f`, then calls the shared media list service
at `0x203e5a0c`. The request contains no registration identity. Two
selection paths at `0x20583190` use stock window rows based at
`0xa0520b64` with stride `0x2c` and a number at offset 2.
A snapshot tying names and numbers to the displayed
registration while Material owns Home has yet to be verified. Material leaves
contacts and call history with Pioneer and never scans stale list memory.

## Bridge and failure behavior

The [editor](../panel/src/ui/pairing.rs) keeps temporary input in fixed buffers, wipes them on cancellation or transfer, and starts cloned previews empty. The [ABI](../panel/src/home/native_bridge.rs) copies eight bytes directly into the two little-endian output words for action 62. This bypasses the ordinary action queue. No PIN or remote address enters Material's settings, telemetry or logs through this path. The one-time comparison digits are in the telemetry snapshot while the question is on screen. They are never logged or saved. The receiver's own setter controls its persistence.

The [controller](../panel/port/avh811/pairing.h) validates decimal ASCII and trailing zeros. It rechecks the brake, Bluetooth state, call slots, camera, projection, source and interrupt guards, current Home ownership and focus before invoking the setter. It clears the eight transfer bytes on rejection or return and bypasses action logging. Unknown status, a busy receiver or a lost grant can prevent a change. There is no retry. The UI reports the change as unconfirmed because no verified acknowledgement ties a Bluetooth result to this submission.

## Verification

Run the isolated controller tests from the repository root with a host C compiler.

```sh
clang -std=c11 -Wall -Wextra -Werror -O2 tools/pairing-check.c -o /tmp/avh-pairing-check
/tmp/avh-pairing-check
```

The [ARM dial fixture](../tools/native_ports.rs) drives the keypad and intercepts the stock call boundary in guest memory. It tests a released brake, pairing, two phones, a changed selection and a replacement registration with the same displayed name. No real phone or radio participates.

[Native tests](../panel/src/home/native_pairing_tests.rs) cover touch targets, masking, repeated entry, stale focus, profile isolation, one-shot transfer and interruptions. The C tests cover all 256 phase values, lengths, invalid padding, competing routes, priority, ownership and erasure. These checks cannot establish module acceptance, PIN persistence across ignition cycles, live SSP timing or physical display priority. Those require a separate authorized hardware evaluation.
