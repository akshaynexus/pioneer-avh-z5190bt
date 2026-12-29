# AGENTS.md — Pioneer AVH-Z5190BT (`CVJ2791-G`) Material Firmware

Engineering rules, verified disassembly invariants, and hard safety limits for all agents and contributors working in this repository.

---

## 1. Pioneer USB Updater Version-Bump Rule (CRITICAL — Prevents `"Update File Version Error"`)

Pioneer's on-device USB updater (`0x202e8f54` in `CVJ2791-G.avh`, Part 0 controller ROM) **rejects same-version and older-version packages** with **`Update File Version Error`**. Flashing an `8.11` build onto a head unit already running `8.11` will always fail before writing.

### Verified Updater Logic (`0x202e91b0`–`0x202e9288`)
1. **Model check (`0x202e91c4`)**: Compares 7 bytes of USB Part 0 META `0x01f01910` against running ROM `0x21ffff10` (`"CVJ2791"`). Must match exactly.
2. **ASCII digit check (`0x202e91e8`)**: Checks USB Part 0 META `0x01f01929..0x01f0192e` (`"XX.XX"`, skipping `.` at offset 2) are ASCII `'0'..'9'`.
3. **Version comparison (`0x202e9224`–`0x202e9284`)**:
   - `ver_cmp = sign(memcmp(usb_meta_ver[0x01f01929..+5], running_rom[0x21ffff29..+5]))` ∈ `{-1, 0, +1}`
   - `linux_cmp = sign(cmp_u32(usb_hdr[0x000001f0], running_linux_ver))` ∈ `{-1, 0, +1}`
   - Acceptance rule: `(uint8_t)(linux_cmp + ver_cmp - 1) <= 1`
   - Therefore:
     - `08.11` over `08.11` (with Linux `820 == 820`): `(uint8_t)(0 + 0 - 1) = 255 > 1` → **REJECTED (`Update File Version Error`)**.
     - `08.12` over `08.11` (with Linux `820 == 820`): `(uint8_t)(0 + 1 - 1) = 0 <= 1` → **ACCEPTED** (and Part 1 Linux is not needlessly bumped).
     - Any downgrade (`ver_cmp == -1` or `linux_cmp == -1`) → **REJECTED**.

### Exact Offsets to Bump for Part 0 (`8.11` → `8.12`, `8.13`, ...)
There are **no hidden header checksums** in `0x00000000..0x00001a00`. When bumping Part 0 to version `MM.mm` (integer `v = MM*100 + mm`, e.g. `8.12` → `812` = `0x0000032c`):

| File Offset | Field | Stock `8.11` | Bumped `8.12` | Notes |
|---|---|---|---|---|
| `0x000001d0` | Outer directory Part 0 version (`u32 LE`) | `0x0000032b` (`811`) | `0x0000032c` (`812`) | Keep in sync with META for bootloader consistency |
| `0x0000183c` | Part 0 inner subheader version (`u32 LE`) | `0x0000032b` (`811`) | `0x0000032c` (`812`) | `APP + 0x103c` |
| `0x01f01929` | Part 0 tail META `GERDAVER:XX.XX..` (5 ASCII bytes) | `08.11` | `08.12` | Checked by updater (`0x202e9224`) AND shown in Pioneer **Firmware Information** (`0x202eaa4c`) |
| `0x000008d0` | Part 0 Block 30 word-sum (`u32 LE`) | stock sum | recomputed | `0x01f01929` is inside Block 30 (`0x1e01a00..0x1f01a00`); all 31 Part 0 word-sums at `0x858..0x8d3` must be recomputed |

### Fields That MUST NOT Be Changed During a Controller-Only Version Bump
- **`0x000001f0` & `0x01f02a3c`** (`0x00000334` = `820`): Part 1 Linux version. Leave at `820` when Linux payload is unchanged.
- **`0x01f01910`** (`"CVJ2791-G\0"`): Product model identifier. Must stay `"CVJ2791-G"`.
- **`0x0059b310`** (VMA `0x20699910`, `"08.11\xff"`): NOR settings-sector (`0x1bf`) schema tag checked by `0x2029d4a4`. Leaving it `"08.11\xff"` avoids erasing user NVRAM settings on boot.
- **Monotonic rule**: Every subsequent test flash onto a unit running `8.12` must use a strictly higher version (`8.13`, `8.14`, ...). Even a USB return-to-stock-code image on a unit running `8.12` requires a higher version number (e.g. `8.13` with stock controller code), while `pioneer native-original` always reconstructs the exact pinned stock `8.11` SHA-256 locally.

See [docs/VERSIONING.md](docs/VERSIONING.md) for the complete disassembly reference.

---

## 2. Hard Speaker & Hardware Safety Invariants (P0 — Never Violate)

Verified from stock `CVJ2791-G.avh` ARM32 disassembly:

1. **NEVER use `stock_audio_cmd(61/62, 0)` for Rear/Subwoofer output!**
   - `61` / `62` are the **Standard / Network speaker-mode wizard commands**. Invoking them live can damage tweeters/speakers in 3-way Network mode.
   - **Correct Rear / Subwoofer output commands**: **`67` (Rear)** and **`68` (Subwoofer)**, ONLY when `stock_ext_mode() == 0 && stock_front_source() == 1 (Source OFF) && stock_speaker_mode() == 1 (Standard)`.
2. **NEVER expose live Standard ↔ Network speaker-mode switching in Material UI.**
   - Keep Speaker Mode strictly **read-only** (`stock_speaker_mode()` at `0x20383d40`: `1=Standard`, `2=Network`) with guidance to use Pioneer's Restore Settings procedure per Pioneer manual pp. 8 & 35.
3. **Auto EQ command IDs & getters**:
   - **NEVER use `29`/`30` for Auto EQ On/Off** (those enter/leave microphone-monitoring context).
   - **Correct Auto EQ On/Off**: **`11` (On)** / **`12` (Off)** via `stock_audio_cmd`.
   - **Correct getters**:
     - `0x203843cc` (`stock_autoeq_enabled`): `1=Off`, `2=On`
     - `0x203843e4` (`stock_autoeq_mic`): `1=Disconnected`, `2=Connected` (NOT Auto EQ enabled!)
     - `0x203843fc` (`stock_autoeq_measured`): `1=Not Measured`, `2=Measured`
     - `0x20384414` (`stock_autoeq_status`): measurement/error status
     - `0x203744f4` (`stock_parking_brake`): `2=Applied`, `1=Released`
   - **Auto EQ Measurement launch**: open Pioneer stock window **ID `45`** (`stock_win_open(45, 110, 0, 0)`) only when parked + Source OFF + mic connected.
4. **Time Alignment & Sound Setting Save/Load**:
   - **NEVER use `55`/`56` as a TA On/Off toggle!** In stock `CVJ2791-G`, `54` = Save Sound Settings, `55` = Load Saved Sound Settings, `56` = Load Auto EQ & TA Settings, `57` = Load Initial, `82` = Load My Car.
   - Read TA mode from `0x203843b4` (`stock_ta_mode`) or open Pioneer's TA window **ID `63`** (`stock_win_open(63, 110, 0, 0)`).
5. **NVRAM / Persistence Safety**:
   - **NEVER write undocumented keys to `stock_sys_set` (`0x2038f064`)** or squat the 300-byte sub-MCU backup mirror; no keys in `1..249` are proven unused.
   - **Safe Day/Night dimmer persistence**: `0x203e79a4(profile, field 6=Day | 7=Night, step 1..48)` ONLY when `0x202e44b8() == 1`, using a valid profile from `0x205d526c()`, clamped `1..=48`, coalesced on slider release, and **NEVER called for Sunlight**.
   - Custom Material-only preferences (Favorites, tile order, theme) stay honestly session-only until a dedicated Linux `/data` ISC service exists.

---

## 3. Memory, Alignment & ABI Constraints

- **Address bias**: `Controller ARM VMA = AVH file offset + 0x200fe600` (Part 0 payload starts at file `0x1a00`, mapped to `0x2010_0000`).
- **XIP slot**: `2 MiB` (`0x20e00000..0x21000000`, file `0xd01a00..0xf01a00`).
- **LOCAL RAM (`.data + .bss`)**: **16 KiB hard limit** (`0xa11b0f00..0xa11b4f00`).
  - Keep large Rust globals (`APP: Mutex<Option<Box<Home>>>` in `panel/src/home/abi.rs`, `PARSED: [Once<Box<FontRef>>; 3]` in `panel/src/draw.rs`) heap-boxed onto the ARENA — never inline large structs/arrays in `.data`/`.bss`.
  - Never put large temporary buffers in C `.bss` or inside `avh_drain`. Put large C scratch buffers in `__attribute__((noinline))` helper functions.
- **Private Rust stack**: `48 KiB` (`0xa11b4f00..0xa11c0f00`); compact stress cap `<= 40 KiB`.
- **Rust ARENA**: `0x1c0000` (`1,835,008 B`); compact stress requires `>= 64 KiB` free after RGBA surface.
- **Task 31 stock stack**: `24 KiB`. Check `logs/controller.su` after C changes.
- **Strict alignment**: All ARM32 objects and `controller.elf` MUST compile with `-mno-unaligned-access` and pass `llvm-readelf -A` (`Tag_CPU_unaligned_access: None`).
- **No late `stock_malloc`**: Only the single early `stock_morecore(0x1d0038)` reservation in `avh_construct` is allowed.

---

## 4. Build, Verification & Subagent Workflow

- **Never modify stock `firmware/CVJ2791-G.avh`** (pinned SHA-256 `f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269`).
- **Never run two Cargo invocations concurrently** in the same workspace (avoid lock contention / SIGTERM across subagents). Pair a C/disassembly worker with at most one Cargo worker at a time.
- **Full native build & checks**:
  ```sh
  ./build.sh receiver-native
  (cd Builds/native-latest && sha256sum --quiet --check SHA256SUMS)
  cargo run --offline --locked --release -p pioneer -- native-original
  cargo clippy --offline --all-targets --all-features -- -D warnings
  ```
- **Version-bumped test image export** (when flashing over `8.11` or a prior Material build on the test unit):
  ```sh
  cargo run --offline --locked --release -p pioneer -- native-export-version 8.12 Builds/AVH-Z5190BT-Material07-v8.12/CVJ2791-G.avh
  ```
  (Increment monotonically for each subsequent flash: `8.12`, `8.13`, `8.14`, .... For returning a unit running `8.12` to stock controller code over USB, use `pioneer stock-export-version 8.13 <out.avh>`.)
  `native-export-version` verifies `Builds/native-latest/image.json`, updates only `0x000001d0`, `0x0000183c`, `0x01f01929` (`GERDAVER:MM.mm`), and Part 0 Block 30 sum `0x000008d0`, then re-verifies all 37 container word-sums.
- **Fast transfer to `rogstrixlaptop` USB (`PIONEER`, FAT32)**:
  Use delta-sync with checksum verification (avoid slow `scp` and avoid plain `rsync` without `--checksum`, which skips equal-size `.avh` files):
  ```sh
  rsync -z --no-whole-file --inplace --checksum <local.avh> rogstrixlaptop:/home/akshay/Pioneer-Material07-test/CVJ2791-G.avh
  ```
  Always verify SHA-256 directly off the mounted FAT32 USB before unmounting.
