# Pioneer AVH-Z5190BT (`CVJ2791-G`) Firmware Versioning & USB Updater Check

This document records the exact ARM32 disassembly of Pioneer's on-device USB firmware version check in `CVJ2791-G.avh` (India `/XNID` `8.11`) so future builds never hit **`Update File Version Error`** unexpectedly.

## 1. Why `"Update File Version Error"` Happens

When flashing a modified `8.11` image onto a receiver that already has `8.11` installed, Pioneer's USB updater rejects the file before entering the write stage with **`Update File Version Error`**.

Disassembly of `0x202e8f54` (AVH header/version validator in Part 0, bias `VMA = file_offset + 0x200fe600`) proves this is a strict forward-only check:

### Stage 1 — Container & Directory Validation (`0x202e8f54`–`0x202e91ac`, `r0 == 1`)
- Reads `0x1a00` bytes from file offset `0x00000000` into `0xad600000`.
- Verifies section mask `[0x30] & 0x40` (Part 0) and `[0x30] & 0x80` (Part 1).
- Part 0 checks:
  - `[0x1c8] == 0x800` (start), `[0x1cc] == 0x01f01200` (size).
  - Stores `[0x1d0]` (`0x0000032b` = `811`) into updater state `[0xa01b86e0 + 0x48]`.
  - Checks Part 0 header `[0x800] == 2`, block count `[0x80c] <= 512` (`31`), `(block_kib * blocks) << 10 == 0x1f00000` (31 MiB).
  - Checks Part 0 load map `[0x1850] == 0x20100000`, `[0x1854] == 0x1f00000`, `[0x1858] == 0x200`.
  - Copies 31 × 1 MiB word-sums from `[0x858..0x8d4]`.
- Part 1 (Linux) checks:
  - Stores `[0x1f0]` (`0x00000334` = `820`) into `[0xa01b86e0 + 0x58]` and formats it as `"08.20"` (`0x202e90ac`–`0x202e914c`).
- Confirmed by inspecting `0x00000000..0x00001a00`: **there are no hidden header CRCs or checksums** outside the 31 Part 0 word-sums (`0x858..0x8d3`) and 6 Part 1 word-sums (`0x1f01a58..0x1f01a6f`).

### Stage 2 — Product & Version Comparison (`0x202e91b0`–`0x202e92bc`, `r0 == 2`)
- Reads `0x30` (48) bytes from file offset `0x01f01900` (Part 0 META tail) into `0xad600000`.
- `0x202e91c4`: Compares 7 bytes of running ROM `0x21ffff10` (`"CVJ2791"`) vs USB `0xad600010` (`0x01f01910`). Must match (`== 0`).
- `0x202e91e8`: Checks USB `0xad600029[0,1,3,4]` (`0x01f01929`, `"08.11"`) are ASCII digits `'0'..'9'` (skipping `'.'` at index 2).
- `0x202e9224`: Calls signed lexicographic compare `0x20299d6c(usb_ver @ 0xad600029, running_ver @ 0x21ffff29, 5)` → returns `ver_cmp ∈ {-1, 0, +1}`.
- `0x202e9240`: Compares USB Part 1 Linux version `u32` (`[0x1f0]`) against running Linux version (`[0xa01b991c]`) → returns `linux_cmp ∈ {-1, 0, +1}`.
- `0x202e9274`–`0x202e9284`:
  ```c
  uint8_t score = (uint8_t)(linux_cmp + ver_cmp - 1);
  if (score > 1) {
      return 0; /* -> "Update File Version Error" */
  }
  ```

| `ver_cmp` (Part 0 `GERDAVER`) | `linux_cmp` (Part 1 `0x1f0`) | `(uint8_t)(linux_cmp + ver_cmp - 1)` | Updater Verdict |
|---|---|---|---|
| `0` (`08.11 == 08.11`) | `0` (`820 == 820`) | `255` (`> 1`) | **Reject (`Update File Version Error`)** |
| **`+1` (`08.12 > 08.11`)** | **`0` (`820 == 820`)** | **`0` (`<= 1`)** | **Accept** |
| `0` (`08.11 == 08.11`) | `+1` (`821 > 820`) | `0` (`<= 1`) | **Accept** |
| `+1` (`08.12 > 08.11`) | `+1` (`821 > 820`) | `1` (`<= 1`) | **Accept** |
| `-1` (older Part 0) | any | `253..255` (`> 1`) | **Reject** |
| `+1` (newer Part 0) | `-1` (older Part 1) | `255` (`> 1`) | **Reject** |

- On accept (`0x202e9288`), the updater copies the 5-byte version string (`"08.12"`) and 9-byte product string (`"CVJ2791-G"`) to the confirmation UI.

### Stage 3 — Full 31 MiB Word-Sum Verification (`0x202e92bc`–`0x202e9430`, `r0 == 3`)
- Streams all 31 MiB (`0x00001a00..0x01f01a00`) in 4 MiB chunks and verifies all 31 little-endian wrapping 32-bit word-sums against `[0x858..0x8d4]`.
- Because `0x01f01900..0x01f01a00` (META tail) sits at the end of **Block 30** (`0x01e01a00..0x01f01a00`), bumping `GERDAVER:08.11..` to `GERDAVER:08.12..` changes Block 30's sum at `0x000008d0`.

## 2. Exact Fields Changed by a Part 0 Version Bump

To bump a controller-only build from `8.11` to `MM.mm` (where `MM.mm > installed`, e.g. `8.12`, integer `v = MM*100 + mm = 812 = 0x0000032c`):

1. **`0x000001d0` (`u32 LE`)**: `0x0000032b` → `v` (`0x0000032c` for `8.12`). Outer directory Part 0 version.
2. **`0x0000183c` (`u32 LE`)**: `0x0000032b` → `v` (`0x0000032c` for `8.12`). Inner Part 0 subheader version (`APP + 0x103c`).
3. **`0x01f01929` (5 ASCII bytes)**: `"08.11"` → `"08.12"` inside `GERDAVER:08.12..`. Also read directly by Pioneer's **Settings → System Information → Firmware Information** (`0x202eaa4c`).
4. **`0x00000858..0x000008d3`**: Recompute all 31 Part 0 block word-sums (including Block 30 at `0x000008d0`).

### Fields Intentionally Left Unchanged
- **`0x000001f0` & `0x01f02a3c`** (`0x00000334` = `820`): Part 1 Linux version stays `820` so unchanged Linux partitions are not bumped.
- **`0x01f01910`** (`"CVJ2791-G\0"`): Model ID checked against running ROM `0x21ffff10`.
- **`0x0059b310`** (VMA `0x20699910`, `"08.11\xff"`): NOR flash settings-sector (`0x1bf`) format tag read by `0x2029d4a4`. Leaving it `"08.11\xff"` preserves user settings across updates.

## 3. Operational Consequences for Bench Testing

- **Monotonic sequence**: Once a bench unit flashes `8.12`, its running `0x21ffff29` becomes `"08.12"`. Every subsequent USB test image must increment the version (`8.13`, `8.14`, ..., up to `99.99`).
- **Returning to stock code via USB**: Pioneer's unmodified official `8.11` file will also hit `Update File Version Error` on a unit running `8.12` because `08.11 < 08.12`. Re-flashing stock controller code over USB from `8.12` requires packaging the unmodified stock controller code with a strictly higher version tag (e.g. `8.13`), whereas local `pioneer native-original` always reverses the candidate edits and version tag back to the exact pinned India `8.11` SHA-256 (`f7521771...`).
- **Unverified external bootloader**: Pre-Home flash-writing code resides in NOR flash outside `CVJ2791-G.avh` (`0x20000000..0x200fffff`). Updating both `0x1d0`, `0x183c`, and `0x1f01929` keeps every known Part 0 version field mutually consistent for both the UI validator and the flasher.

## 4. Exporting a Version-Bumped Bench Image

After `./build.sh receiver-native` produces and verifies `Builds/native-latest/CVJ2791-G.avh.candidate`:

```sh
cargo run --offline --locked --release -p pioneer -- native-export-version 8.12 Builds/AVH-Z5190BT-Material07-v8.12/CVJ2791-G.avh
```

To package unmodified stock controller code with a strictly higher version (for example, to return a bench unit running `8.12` to stock controller code over USB):

```sh
cargo run --offline --locked --release -p pioneer -- stock-export-version 8.13 Builds/AVH-Z5190BT-Stock-v8.13/CVJ2791-G.avh
```
