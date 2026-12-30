# Bluetooth pairing on the India AVH-Z5190BT

In Material, open **Phone & Bluetooth → Pairing**. When parked with the brake applied and Bluetooth idle, **Change Bluetooth PIN** opens a masked keypad. Enter 1–8 digits, tap **Next**, repeat them and tap **Set PIN**. The same keypad is available from **Pair a phone**. A mismatch clears both entries. Back, a lost Home grant or a report that disables editing discards the edit.

The receiver's legacy PIN is distinct from the code shown for Secure Simple Pairing (SSP). For SSP, start pairing from your phone and compare the digits in Pioneer's prompt with the phone. Approve only a request you initiated with matching digits. Material reports pairing in progress when Home still owns the screen. It never accepts, declines or closes the priority prompt.

## Evidence from stock 8.11

Addresses below are ARM VMAs in the pinned India `CVJ2791-G.avh`. Subtract `0x200fe600` to find the file offset. The [receiver manual](../analysis/Pioneer-AVH-Z5190BT-manual.pdf) describes PIN Code Input on page 10.

| Path | Disassembly evidence |
| --- | --- |
| PIN keypad | `ui_ws_bt_pincode.c` at `0x2047b8ac` rejects an empty entry at `0x2047b99c`, checks the eight-digit limit at `0x2047ba30` and calls `0x2036bf68` at `0x2047b9c0`. The stock memory-clear path at `0x2036e434` supplies a zero-padded ASCII default to the same setter. |
| Receiver PIN setter | `0x2036bf68` zero-fills 16 bytes, copies eight input bytes, updates the receiver's own saved PIN and posts group 16, type 9, command 4 through `0x2036b270`. Material calls this wrapper once and never writes settings keys directly. The setter returns 1 after posting. The separate Bluetooth sequence at `0x2025729c` calls the adapter setter at `0x20282b28`. A later result is handled at `0x2025a17c`. |
| Pairing phase | `0x20251e24` checks the adapter's isPairing result and encodes 2 in bits 4–6. The status handler at `0x203ba8cc` loads the conversion table from `0x206d0818`. At `0x203ba9b0..0x203ba9e4` it converts raw 0 → 1 and 2 → 3 at offset `0x480` of the control bank from `0x20393328`. The UI at `0x2046ee9c` handles 3 as pairing in progress. Only idle phase 1 permits editing. |
| Numeric comparison | `0x2046eb98..0x2046ec48` checks other priority windows before showing popup 175. Its handler at `0x2046ee44` calls `0x2036e3ac` for acceptance. That helper chooses a three-byte command 36 or normal command 33 depending on receiver state. Decline runs through `0x2046deac` and normal command 34. Neither UI request carries an immutable request identifier. |
| Consent boundary | The pairing callback at `0x2025b464` saves the current remote address separately and forwards the method and comparison digits. The reply paths at `0x202572f0`, `0x20257310` and `0x202573b4` resolve the current pending address when calling `0x20289da4`. Replaying an earlier tap could therefore answer a replacement request. No Material SSP response opcode is exposed. |

## Bridge and failure behavior

The [editor](../panel/src/ui/pairing.rs) keeps temporary input in fixed buffers, wipes them on cancellation or transfer, and starts cloned previews empty. The [ABI](../panel/src/home/native_bridge.rs) copies eight bytes directly into the two little-endian output words for action 62. This bypasses the ordinary action queue. No PIN, comparison digits or remote address enter Material's settings, telemetry or logs through this path. The receiver's own setter controls its persistence.

The [controller](../panel/port/avh811/pairing.h) validates decimal ASCII and trailing zeros. It rechecks the brake, Bluetooth state, call slots, camera, projection, source and interrupt guards, current Home ownership and focus before invoking the setter. It clears the eight transfer bytes on rejection or return and bypasses action logging. Unknown status, a busy receiver or a lost grant can prevent a change. There is no retry. The UI reports the change as unconfirmed because no verified acknowledgement ties a Bluetooth result to this submission.

## Verification

Run the isolated controller tests from the repository root with a host C compiler.

```sh
clang -std=c11 -Wall -Wextra -Werror -O2 tools/pairing-check.c -o /tmp/avh-pairing-check
/tmp/avh-pairing-check
```

[Native tests](../panel/src/home/native_pairing_tests.rs) cover touch targets, masking, repeated entry, stale focus, profile isolation, one-shot transfer and interruptions. The C tests cover all 256 phase values, lengths, invalid padding, competing routes, priority, ownership and erasure. These checks cannot establish module acceptance, PIN persistence across ignition cycles, live SSP timing or physical display priority. Those require a separate authorized hardware evaluation.
