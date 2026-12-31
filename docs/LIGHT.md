# CVJ2791-G 8.11 Brightness Service Integration

This document records the verified stock brightness/dimmer and RTC/date-time service ABIs in the pinned Indian `CVJ2791-G.avh` 8.11 controller image (`SHA-256: f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269`), the bounded C adapters in [light.h](../panel/port/avh811/light.h) and [clock.h](../panel/port/avh811/clock.h), their ARM32 CPU verification in [light-check.rs](../tools/light-check.rs) and [native_clock.rs](../tools/native_clock.rs), and explicit integration notes for `controller.c` and `controller.ld`.

## Verified 8.11 Controller Brightness Path

All addresses below use `XIP VMA = AVH file offset + 0x200fe600`.

### 1. Runtime brightness request (`stock_picture_adjust`)
* **Address**: AVH `0x219c3c` / XIP `0x2031823c`
* **ABI (AAPCS32)**: `uint32_t stock_picture_adjust(uint32_t kind, int32_t value, uint32_t condition)`
* **Stock caller**: UI task 31 (`0x31a5a8` -> `0x364db0` -> `0x363838` -> `0x364160`), immediately after `0x31a5a4` (`stock_drain` / `avh_drain`).
* **Behavior for `kind == 4` (dimmer), `value` in `1..48`, `condition == 2` (runtime update)**:
  1. Validates `kind <= 5` and signed `value` against the ROM bounds table at AVH `0x5b35ec` (entry 4: `min = 1`, `max = 48`, `bias = 255`). Out-of-range values return `0` without modifying state.
  2. Maps `step` (`1..48`) through the 48-byte ROM dimmer curve at AVH `0x5b3a60` (matching `DUTY` in [controls/src/lib.rs](../controls/src/lib.rs), `4..100`).
  3. Sets dimmer ramp mode `CTX[0x00] = 2` (user ramp) and stores the unclamped target duty in `CTX[0x0e]` (`int16_t`) inside the dimmer service context at `0xa01c3950`.
  4. Calls `0x21993c` (`dimmer_chg_duty_accept`, XIP `0x20317f3c`), which:
     * Rejects duty `> 100` (returns `0`).
     * Reads thermal zone `zone = CTX[0x18]` (`0..7`) and thermal cap `cap = *(int16_t *)(0xa01c3950 + 0xc8 + 4 * zone)`.
     * Clamps `duty = min(duty, cap)` — thermal limits are always enforced.
     * If `clamped == CTX[0x02]`, clears `CTX[0x00] = 0` and returns `1` without arming a timer.
     * Otherwise stores `CTX[0x02] = clamped` and, if `CTX[0x0a] == -1`, arms a 20 ms timer (`0x211474`) for callback `0x219a04` (XIP `0x20318004`) on timer task 15 (priority 2), returning `1`.
  5. Every 20 ms, task 15 executes `0x219a04`, reads live duty from `stock_backlight_duty()` (`0x284e44`), and issues sub-MCU step commands (`145` UP / `146` DOWN via `0x285238`) until actual duty equals `CTX[0x02]`, then clears `CTX[0x0a] = -1` and `CTX[0x00] = 0`.
  6. Every 1000 ms, task 15 executes `0x21a160` (started by `0x21a368` during task 31 startup at `0x31a3f0`), polls the thermal zone (`0x2750f8`, `1..8`), updates `CTX[0x18]`, re-clamps `CTX[0x0e]` against the new zone's cap, and smoothly ramps down or back up as temperature changes.

### 2. Why `stock_picture_adjust(4, step, 2)` rather than alternatives
* **Not `0x2e93a4` (Picture Adjustment menu setter)**: `0x2e93a4` writes keys `0x2bd`/`0x2be` (`storage = 2`) via `0x1e6d40` -> `0x2b292c` -> `0x2dedf4`, queuing sub-MCU backup NVRAM writes on every edit. That violates the storage contract in [material_home.h](../panel/port/material_home.h) (no implicit board storage writes; temporary Sunlight is never saved) and only affects whichever Day/Night bank `stock_dimmer_mode()` currently selects.
* **Not `0x21993c` directly**: Calling `0x21993c` directly skips updating `CTX[0x0e]` (the unclamped user target) and `CTX[0x00]`, so the next thermal zone update in `0x21a160` would revert the backlight to the previous stock target.
* **No register, PWM, GPIO, flash, or thermal-cap writes**: [light.h](../panel/port/avh811/light.h) only reads stock RAM (`volatile const`) for readiness/cap inspection and delegates every brightness change to `stock_picture_adjust(4, step, 2)`.

### 3. Live readback, illumination, and single-snapshot readiness guard
* **`stock_backlight_duty`** (AVH `0x284e44` / XIP `0x20383444`):
  * ABI: `uint32_t stock_backlight_duty(void)`
  * Pure RAM read via `0x29b9b4` (`*(uint8_t *)(sts + 0xd2)`), representing live sub-MCU reported backlight duty (`0..100`). **`0` is valid in readback** (e.g. Display Off / black backlight); values `> 100` are mapped to `AVH_LIGHT_UNKNOWN` (`UINT32_MAX`).
* **`stock_dimmer_mode`** (AVH `0x27406c` / XIP `0x2037266c`):
  * ABI: `uint32_t stock_dimmer_mode(void)`
  * Pure RAM read of `(*(uint8_t *)(0xa0403abc + 0x219) & 0x40)`: returns `1` (`MATERIAL_DAY`) when clear, `2` (`MATERIAL_NIGHT`) when set.
* **Single-snapshot readiness and thermal cap (`avh_light_sample_cap`)**:
  Both `avh_light_ready()` and `avh_light_thermal_cap()` read `zone = *(volatile const uint8_t *)(0xa01c3950 + 0x18)` **once**, validate `zone < 8` before indexing `0xa01c3950 + 0xc8 + 4 * zone`, and require:
  1. `*(uint8_t *)0xa0519654 == 1` (`0x364160` completed initial boot apply),
  2. `*(uint8_t *)0xa01c3969 == 1` (`CTX[0x19]`, dimmer boot init complete),
  3. `*(int16_t *)0xa01c395c >= 0` (`CTX[0x0c]`, 1000 ms thermal watch armed),
  4. `zone < 8`, and
  5. `1 <= cap <= 100` for that sampled zone.

## Adapter Responses vs. Daylight Ceiling vs. Unverified Physical Performance

### 1. Software adapter responses ([light.h](../panel/port/avh811/light.h))
* Request inputs are strictly bounded to the stock 48-step curve (`step` `1..48`, `duty` `4..100`).
* Requests **below the curve minimum (`0..3`, including `0` / Display Off)** or **above `100`** return `0` from `avh_light_step_for_duty()` and `AVH_LIGHT_INVALID` (`-2`) from `avh_light_apply_duty()` with **no stock call and no context mutation**.
* Return codes distinguish software outcomes only:
  * `AVH_LIGHT_OK` (`0`): stock service accepted the bounded request (`stock_picture_adjust` returned `1`).
  * `AVH_LIGHT_UNCHANGED` (`1`): already at the requested step/target (or nothing to restore); zero stock writes issued.
  * `AVH_LIGHT_NOT_READY` (`-1`): boot init, thermal watch, zone index, or cap table failed readiness validation.
  * `AVH_LIGHT_INVALID` (`-2`): null state, step outside `1..48`, or duty outside `4..100`.
  * `AVH_LIGHT_REJECTED` (`-3`): `stock_picture_adjust` returned `0`.
* An `AVH_LIGHT_OK` software return means the stock controller accepted the bounded request and scheduled its ramp/clamp logic; it is **not** a measurement of physical screen brightness.

### 2. Stock daylight ceiling & hard firmware limits
* Stock dimmer step `48` maps to duty `100`, which is the hard upper bound accepted by `0x21993c` (requests `> 100` are rejected).
* For `AVH-Z5190BT` (`class 4, variant 2`, defaults at AVH `0x5a6940`), the ROM thermal table already configures `100%` (`reduction = 0`) across all 8 thermal zones (other panel classes at `0x5a6c10` and `0x5a6ee0` derate hotter zones to `70%` and `30%`). Runtime EEPROM/board calibration caps and sub-MCU thermal/hardware protections remain active and are never bypassed.
* Sunlight's white high-contrast palette in Material Home is strictly a UI legibility preference and is separate from the physical backlight ceiling.
* **Display refresh rate**: No usable non-invasive panel refresh rate or VSYNC frequency telemetry exists in 8.11 (the stock VSYNC counter at `0xa0641d2c` read by `0x9cfe8` is reset to `0` twice per `stock_present` by `0x961e0`). Physical panel refresh remains unknown and is separate from Task 31's 17 ms stock UI loop timer; callers must keep passing `0` (unknown) for `refresh_millihz` in `material_display_report()`, and no CPU clock, LCD clock, IRQ, or display timing register is touched.
* **Touch sensitivity**: Separate from brightness; stock task 20 (`touch_ctl`, AVH `0x2133d4`) and Material Home software tap filtering/calibration remain unchanged.

#### Dark and Sunlight under the same simulated limit

The ARM32 test fixture captured these 840×480 frames from the native Display page in Unicorn, first with the default Dark palette and then after a simulated tap on **Sunlight**. Both views use two separate test inputs, a **100% backlight request** (48/48) and a **60% simulated thermal cap**. The settled readback is 60% in both.

| Dark · Daylight | Sunlight · Temporary daylight mode |
| --- | --- |
| ![Dark Display with a 100% request and a 60% thermal limit](screenshots/daylight/daylight.png) | ![Sunlight Display with the same 100% request and 60% thermal limit](screenshots/daylight/sunlight.png) |

The 60% cap is illustrative. The AVH-Z5190BT reference table allows 100% in all eight zones. The percentages describe backlight drive duty. Physical panel luminance remains unmeasured.

### 3. Unverified physical performance
* No Pioneer receiver is connected. Physical panel luminance (nits), daylight readability, LED driver current, sub-MCU PWM step execution/timing, thermal sensor response, and firmware update acceptance are **unverified** and require testing on real hardware.

## Verified 8.11 Read-Only RTC / Clock Adapter ([clock.h](../panel/port/avh811/clock.h))

### 1. Stock date/time getter (`stock_datetime_get`)
* **Address**: AVH `0x285064` / XIP `0x20383664`
* **ABI (AAPCS32)**: `void stock_datetime_get(uint8_t year[4], uint8_t month[2], uint8_t *wday, uint8_t day[2], uint8_t hour[2], uint8_t min[2])`
* **Behavior**: Pure read-only RAM copy (`32 B` stack) via `0x29b9b4` -> `0x29b704`, selecting STSMNG double-buffer slot `((*(uint8_t *)0xa0415160 & 0xf0) == 0) ? 1 : 0` and reading unpacked decimal digits at `0xa0415164 + slot * 0x21c78` (`+0x2c0..0x2c1` 24-hour hour, `+0x2c2..0x2c3` minute, `+0x2c4..0x2c7` 4-digit year, `+0x2c8..0x2c9` month, `+0x2ca..0x2cb` day, `+0x2cc` weekday). Boot initialization (`0x29c6e4`) fills `+0x2c0..0x2cb` with `0x0f` (`15`) as the unset sentinel. No dedicated RTC-valid flag or seconds byte exists in the snapshot.

### 2. Adapter API and validation guards ([clock.h](../panel/port/avh811/clock.h))
* **State & entry point**:
  * `struct avh_clock_state` (zero-initialized, owned by Task 31; no explicit init required).
  * `static inline uint32_t avh_clock_read(struct avh_clock_state *state, uint32_t now_ms)` (`80 B` static stack frame on ARM32).
  * Returns local minutes since `1970-01-01 00:00` (`1..=68374079` for `1970-01-01 00:01` through `2099-12-31 23:59`, matching [state/src/clock.rs](../state/src/clock.rs)), or `0` when unset, invalid, torn, or stale.
* **Safety & validity guarantees**:
  * **Zero writes**: never writes STSMNG, RTC, flash, display, or hardware registers and never calls `stock_clock_set` (`0x28bbfc`).
  * **Strict digit & calendar bounds**: rejects any digit `> 9` (including full or partial `0x0f` sentinels), years outside `1970..=2099`, invalid Gregorian dates/non-leap Feb 29, out-of-range hour/minute, and minute `0` (`1970-01-01 00:00`).
  * **STSMNG double-buffer consistency**: reads the volatile selector byte at `0xa0415160` before and after `stock_datetime_get()`, retrying up to 3 times on a mid-read flip and returning `0` if still torn.
  * **Wrap-safe staleness (`> 90000 ms`)**: if the decoded minute does not change for `> 90000 ms` (using unsigned `uint32_t` subtraction across rollover), `state->stale` latches and `avh_clock_read()` continues returning `0` across further rollovers until a real minute change occurs. Transient invalid/torn reads return `0` without resetting `last_change_ms` or reviving a frozen timestamp.

## Setting receiver time

The polling adapter above stays read-only. To change the clock, park, adjust **System → Date & time → Set date and time** and tap **Review**. Compare the two dates and times, then choose **Keep local** or **Set receiver**. If the receiver minute changes during review, review the new reading before applying. Only years 2000–2099 are eligible.

[Material](../panel/src/ui/receiver_clock.rs) sends action 90 with the target minute and the exact reading it showed. [Task 31](../panel/port/avh811/controller.c) checks permission, the active input and the current minute again. The stock editor at `206066d4` and handlers `20606a84` and `20606b20` establish the calendar arguments and direction sent to `stock_datetime_set` at `20383ba0`. A request clears the local offset to avoid applying it twice. The display follows subsequent readings even if the receiver declines the request.

[ARM clock tests](../tools/native_clock.rs) check the outgoing request. A successful dispatch cannot establish physical RTC retention.

## Integration Directions for `controller.c` and `controller.ld`

1. **`panel/port/avh811/controller.ld`**: Add the verified stock XIP symbol definitions:
   ```ld
   stock_picture_adjust = 0x2031823c;
   stock_backlight_duty = 0x20383444;
   stock_dimmer_mode    = 0x2037266c;
   stock_datetime_get   = 0x20383664;
   stock_datetime_set   = 0x20383ba0;
   ```
2. **`panel/port/avh811/controller.c`** (call only from Task 31 `avh_drain` on its stock stack, never from `avh_present` — which stock's `0x20333154` dispatcher executes synchronously on Task 31, nor hypothetically Task 30 — interrupts, or inside `avh_call`):
   * `#include "light.h"` and `#include "clock.h"`; store `struct avh_light_state light;` (initialized via `avh_light_reset(&state.light)`) and zero-initialized `struct avh_clock_state clock;` in `state`.
   * **Clock sampling & polling**: sample `avh_clock_read(&state.clock, now)` immediately before initial `material_native_start` and again when re-opening after a pause, passing `local` together with current `lights` (`avh_light_illumination()`). While visible with no touch contact held (`!pressed && !pending`), poll once per `1000 ms` (`AVH_CLOCK_POLL_MS`) and issue `material_clock(local, lights)` only when `local` or `lights` changes.
   * **No automatic brightness write on entry or invalid/stale RTC**: opening or re-opening Material Home (`OPEN` / `material_resume`), valid clock arrival, or clock loss/staleness must not automatically push a brightness level to the stock dimmer service; stock's existing brightness stays untouched until the user explicitly changes brightness, toggles Sunlight, or selects `Schedule`/`Headlights` dimmer trigger in the UI.
   * **Explicit UI brightness & armed schedule requests**: when an explicit user action produces `MATERIAL_LIGHT` (UI brightness edit, Day/Night switch, Sunlight toggle, or explicitly choosing `Schedule` / `Headlights` in `Dimmer trigger`), arm `light` and deliver bounded `stock_picture_adjust(4, step, 2)` on Task 31's stock stack (`16 B` adapter frame + `368 B` stock `0x219c3c` on Task 31's 24 KiB stack). Once armed by explicit `Schedule` selection, subsequent sunset/sunrise `material_clock` updates that emit `MATERIAL_LIGHT` also deliver bounded Day/Night dimmer requests while respecting stock thermal caps; invalid/stale clock transitions keep `schedule()` inactive and emit zero brightness changes.
   * **Read-only telemetry** uses the existing Task 31 polls. Illumination still goes through `material_clock(local, lights)`. With no held contact or pending frame, `avh_light_report` samples the dimmer before and after one live duty read. Display shows a thermal limit only when both samples agree on the initialized watch, zone, cap and higher stock request, the ramp is idle in both samples, and the clamped target and live duty equal the cap. A change to either duty or limit triggers `material_native_display_report(focus, actual, limit)`. Zero clears the limit, unknown duty remains `UINT32_MAX`, and refresh stays unknown. Handoff clears both readings.
   * **Retirement / yield**:
     * When retiring back to stock Pioneer Home (`MATERIAL_FACTORY`, `state.bypass`, or `abandon()` **while `owner() != 0`**): call `avh_light_restore_stock(&state.light)`. If Material Home never issued an explicit brightness change (`st.active == 0`) or stock's unclamped target already matches `0xa0d86c16`, `avh_light_restore_stock()` returns `AVH_LIGHT_UNCHANGED` with zero stock writes.
     * When `owner() == 0` (Display Off window 28, Rear Camera, Popup, or Service Mode): clear `light_armed`, call `avh_light_reset(&state.light)`, and do **not** call `stock_picture_adjust()`.

## Verification

Run the isolated CPU-only ARM32 test with an absent harness directory inside a fresh `mktemp -d` (requires local `firmware/CVJ2791-G.avh` and `tools/lib/libunicorn.so`, touches no shared build folders):

```sh
work=$(mktemp -d)
rustc --edition=2021 -L tools/lib -O -D warnings tools/light-check.rs -o "$work/light-check"
LD_LIBRARY_PATH=tools/lib "$work/light-check" "$work/harness" < firmware/CVJ2791-G.avh
rm -rf "$work"
```

Verified checks in [light-check.rs](../tools/light-check.rs):
* `light.h` compiles with `clang --target=armv7a-none-eabi -std=c11 -marm -mfloat-abi=soft -ffreestanding -fno-builtin -fno-stack-protector -fno-strict-aliasing -Werror -Wall -Wextra -Wpedantic -Wshadow -O2 -fstack-usage` (maximum adapter stack 40 bytes including the status report, no host path leakage).
* Compiled `avh_light_thermal_cap` performs exactly one volatile load of `CTX + 0x18` (`zone`) and rejects invalid zones (`8`, `9`, `15`, `255`) even when out-of-bounds cap memory contains plausible values.
* `avh_light_step_for_duty()` rejects `0..3` (including `0` / Display Off) and `> 100`; `avh_light_apply_duty()` / `avh_light_apply_step()` return `AVH_LIGHT_INVALID` with byte-for-byte zero mutation of `CTX`, `TIMER_TBL`, and adapter state.
* `avh_light_readback()` keeps `0` valid (`0..100` accepted; `> 100` returns `UINT32_MAX`) across both STSMNG slots (`0x284e44`).
* Read-only entry polling (`avh_light_readback`, `avh_light_illumination`), `avh_light_restore_stock()` when inactive or already matching `0xa0d86c16`, duplicate requests (`AVH_LIGHT_UNCHANGED`), and valid stock returns when `clamped == CTX[0x02]` issue zero unneeded writes or timers.
* All 48 steps (`1..48` <-> `4..100`), thermal clamping across all 8 zones, live derate/recovery in `0x21a160`, the 20 ms ramp loop (`0x219a04`, 70 UP / 70 DOWN simulated MCU steps), Day/Night illumination readback (`0x27406c`), and stock restore all pass against the real 8.11 code in `firmware/CVJ2791-G.avh`.

Verified checks in [native_clock.rs](../tools/native_clock.rs) (submodule of [native-check.rs](../tools/native-check.rs), executed against the real Task-31 controller build and stock `0x285064` / `0x219c3c` routines):
* `clock.h` compiles with `clang --target=armv7a-none-eabi -std=c11 -marm -mfloat-abi=soft -ffreestanding -fno-builtin -fno-stack-protector -fno-strict-aliasing -Werror -Wall -Wextra -Wpedantic -Wshadow -O2 -fstack-usage` (`80 B` static stack frame, zero host path leakage).
* Boot-unset `0x0f` and 9 invalid/partial-`0x0f`/non-BCD/out-of-range/non-leap/minute-0 dates keep `Schedule` disabled in `Dimmer trigger` with zero stock dimmer writes and zero STSMNG calendar writes.
* Valid leap-day RTC arrival (`2024-02-29 14:00`) while `Dimmer trigger` is open immediately repaints in place with zero prior dimmer writes, making `Schedule` selectable in place; explicit `Schedule` selection and subsequent sunset (`18:05`) / leap-rollover sunrise (`2024-03-01 07:05`, thermal zone 3 cap `70%`) transitions issue bounded Pioneer Day/Night requests (`(4, 48, 2)` and `(4, 14, 2)`) while preserving stock thermal clamping.
* Compact native Home clock at `(394, 42)` opens `Date & time` when RTC is valid, disappears when RTC becomes stale/invalid (Home stays on page 0 with no source taps), and reappears on recovery.
* Contact-held poll suppression (`PRESSED == 1`), STSMNG double-buffer mid-read selector flip retry (`slot 0 -> slot 1`), `> 90 s` staleness across `uint32_t` wrap, transient invalid (`0x0f`) without reviving a frozen timestamp, zero accidental brightness writes while invalid/frozen, pause/re-open immediate sampling (without implicit brightness push on re-open), zero `stock_clock_set` (`0x28bbfc`) calls, and zero STSMNG calendar RAM writes all pass.
