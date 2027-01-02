# Native Controller Startup and Memory Partitioning (AVH-Z5190BT India 8.11)

> [!WARNING]
> **Keep `CVJ2791-G.avh.candidate` off USB.** This engineering file is not an installable update. Hardware boot, abnormal restart, peak stock heap use, same-version updater acceptance and independent physical recovery remain unverified. See [the native run record](NATIVE.md) and [flashing limits](FLASHING.md).

This note documents the chosen startup and memory-reservation design for the Material 07 native controller link (`panel/port/avh811/`) on the pinned local India 8.11 (`CVJ2791-G`, `/XNID`) image, the measured evidence behind it, the alternatives evaluated, and the remaining limits.

## Chosen startup and memory design (Plan 1a — `0x1c0000` single boot reservation)

Material 07 uses a 2 MiB `0xFF`-filled XIP slot and five integration words outside it. One static constructor entry calls `avh_construct` before the kernel starts. Two UI hooks call `avh_dispatch` and `avh_drain`. Both presentation sites call `avh_present` synchronously on Task 31. After the reservation succeeds, `avh_construct` also adds four entries to the live L1 table in RAM (see below). Reset, the stock MMU and cache setup code, scatter copy, stock BSS/DATA initialization, the original constructor, Linux handoff, µITRON kernel/task creation, `STSMNG` code, stock allocator (`sbrk`), diagnostics, service RAM self-test, updater and bootloader remain unmodified.

* **Single pre-kernel reservation (`0x1d0038` = `1,900,600` bytes):** Inside `avh_construct`, before any µITRON task exists (single-threaded), Material runs the original stock constructor and makes **one** `stock_morecore(RESERVED_END - FIRST)` claim from the bottom of the 4.25 MiB (`4,452,664`-byte) stock C heap:
  * `FIRST` (`0xa11b0ec8`) → `LOCAL` (`0xa11b0f00`): alignment pad (56 bytes).
  * `LOCAL` (`0xa11b0f00`) → `STACK_TOP` (`0xa11c0f00`): 64 KiB for controller `.data`, `.bss`, and a 48 KiB private stack with a floor guard canary.
  * `STACK_TOP` (`0xa11c0f00`) → `RESERVED_END` (`0xa1380f00`): **`0x1c0000` (`1,835,008` bytes)** reserved Material arena, holding the `1,612,800`-byte full-screen 840 × 480 × 4 RGBA surface plus **`222,208` bytes** of non-surface Rust heap.
* **Exact claim validation.** `avh_construct` first checks that the stock heap break is zero and linker symbols match `LOCAL`, `STACK_TOP` and the 48 KiB stack floor. It checks that `stock_morecore(0x1d0038)` returns `FIRST` and leaves the break at `RESERVED_END`. A mismatch returns before copying Material data, clearing its BSS, writing the stack guard or publishing a new `state.cookie`.
* **Write-combining framebuffer window.** Stock maps the framebuffer as Device memory, so every pixel store is a separate bus write. `fb_map_wc` maps the same 4 MiB again at `0xb1a00000..0xb1e00000` as Normal non-cacheable memory (`0xa1a01c12 + (i << 20)`: section, `TEX=001 C=0 B=0`, AP full access, XN, S clear). It first checks that the MMU is on, TEX remap and the access flag are off, `TTBCR` is 0, `TTBR0` is the stock table, the four Device entries are the stock ones and the four new slots still hold the stock fault entries. If any check fails nothing is written, `state.fb_off` stays 0 and every copy uses the stock window. The stock entries never change. Nothing in the 2 MiB slot or the five integration words depends on this mapping.
* **No late allocation from stock.** Neither `panel/port/avh811/controller.ld` nor the packager’s checked stock service bindings include `stock_malloc`. Material uses the reserved arena after tasks start.
* **Late activation and 1 MiB stock heap guard:** Runtime checks (`reserved()`) require `brk >= RESERVED_END && brk <= LIMIT` (`0xa15effff`) and a valid cookie. On initial factory Home activation, Material waits through the 2-second grace window. If the user touches factory Home during that window, Material bypasses and retires with `state.arena == NULL`. Otherwise, `state.arena` is bound to `STACK_TOP` only when `brk >= RESERVED_END && brk <= LIMIT - KEEP` (`KEEP = 1 MiB`), preserving at least **1 MiB** of unextended stock C-heap headroom at initial activation without calling the allocator.
* **Remaining stock C heap:** **`2,552,064` bytes (~2.434 MiB)** remain available to stock firmware above `RESERVED_END`, allowing up to `1,503,487` bytes (~1.434 MiB) of stock C-heap growth before Home without tripping the 1 MiB activation guard.

## Memory evidence

### Compact ARM budget check

`panel/examples/compact_stress.rs` drives the compact ARM object through `panel/tests/compact_harness.c` under `qemu-arm`. The check exercises all 65 detail pages, 66 reachable choice lists, all 12 pins and repeated suspend/resume cycles. It requires more than 64 KiB of free arena space at peak and at most 40 KiB of the 48 KiB private stack.

Read `logs/compact-stress.log` for the actual render count, peak heap, non-surface bytes, remaining margin and stack usage. `logs/native-check.log` records the separate candidate CPU scenarios, including low-memory and guard faults. See [NATIVE.md](NATIVE.md) for the exact run. Neither harness measures the receiver’s peak stock heap use.

The earlier `0x240000` (2.25 MiB) budget covered Material 06’s broader suite, including custom wallpaper, persistence and PCM paths. That suite peaked at 2,003,108 bytes. The native reservation saves 512 KiB while retaining the full-screen surface.

### Live stock C-heap callers vs. unused 1.54 MiB diagnostic

Static call-graph audit of the 31 MiB controller image found **zero indirect function pointers** to `malloc`, `free`, `_malloc_r`, `_realloc_r`, `_calloc_r`, or `sbrk`, separating unused diagnostic code from live runtime callers:

* **Unused (0-caller) routines:** The previously flagged `1,612,800`-byte (`1.54 MiB`) RGB32 BMP screen dumper (`WriteYuv422PicToFile_32Bit`), its companion file-dump helper, `fopen`, and unreferenced canvas object allocators have **zero direct or indirect callers** in this release.
* **Live normal stock callers:**
  * `zlib` `inflate` (`~40 KiB` transient per active stream, freed on `inflateEnd`) for UI PNG/wallpaper decoding (UI task) and media/USB artwork (media task).
  * A small 23-node linked-list helper (`368` bytes transient).
  * Newlib `stdio` / `dtoa` small stream and formatting buffers.
  * C++ exception-handling slots only when an exception is thrown.
  * USB projection (CarPlay / Android Auto), camera, popups, radio, and Bluetooth use the Linux coprocessor, dedicated uncached video/DMA planes, or fixed kernel/driver pools rather than the stock C heap.
* **Headroom assessment:** Credible live normal stock demand is on the order of **100–250 KiB** transient. However, a strict worst-case stock high-water mark **cannot be statically proven** without on-device telemetry across all receiver modes.

### Offline synthetic-CPU validation

Isolated ARM32 Unicorn tests against the pinned local 8.11 image (no peripherals, no image edits) established:

1. Stock early startup zeroes stock BSS (including the C-heap break, graphics-ready flag, and framebuffer slot indices; the dirty flag lives in `.data` and initializes non-zero) while leaving C-heap DRAM unzeroed.
2. Replaying the single pre-kernel `0x1d0038` `stock_morecore` claim followed by four concurrent stock PNG `inflate` streams, list operations, and resident `stdio`/`dtoa` allocations leaves ~`2.43 MiB` of contiguous stock heap with zero corruption of the reserved block; even a synthetic stress workload combining `512 KiB` of resident allocations with the unused `1.54 MiB` diagnostic BMP buffer succeeds while keeping `[FIRST, RESERVED_END)` untouched.
3. Executing the unmodified stock service-mode RAM self-test overwrites the entire C-heap range via its uncached alias (`+128 MiB`), because the stock exclusion table stops before the C heap and resumes after it.
4. Every fixed-ID µITRON object creation call (`cre_*`) has a zero static ceiling in this release and returns `E_ID`.

## Alternatives evaluated and why not chosen

| Alternative | Why not chosen |
| --- | --- |
| **Previous 64 KiB early + `0x240000` lazy `stock_malloc`** | Stock C-allocator lock hooks are empty no-ops; calling `malloc` after tasks start risks racing concurrent stock C-heap callers (e.g., media artwork `inflate`), and the larger arena left only ~948 KiB pre-Home margin before tripping the 1 MiB guard. |
| **Leased stock UI/image pool (`NS_ImageCache`, `DS_G3_Memory`, `MPF`, fixed pools)** | No task-safe exclusive leasable image allocator exists: `NS_ImageCache` is an unlocked FIFO in uncached Device RAM shared with active 2D DMA; `DS_G3_Memory` is 256 B; static µITRON `MPF` pools max at 3,840 B; fixed driver pools max at 512 B. |
| **Task-exception (`def_tex`/`ras_tex`/`ref_tex`) mailbox + RWPI** | Repurposes the unused TEX pending mask, and prebuilt stable `libcore`/`liballoc` clobbers `r9` across 35 outbound/callback sites, making stable RWPI unsound. |
| **Editing stock `sbrk` bounds and self-test exclusion table** | Requires patching stock allocator and diagnostic tables outside the five integration words; unnecessary once `0x1c0000` fits cleanly via one pre-kernel `stock_morecore` claim with 2.43 MiB left for stock. |

## Remaining limitations and failure boundaries

* **Competing allocator risk removed for Material only:** Eliminating late `stock_malloc` ensures Material never races stock tasks inside newlib's unlocked allocator. Stock-to-stock concurrency between Pioneer's own C-heap callers (such as concurrent UI and media PNG decodes) is stock firmware behavior and remains unchanged.
* **Fixed per-boot opt-out cost:** Because the `1,900,600`-byte reservation happens once before tasks start, **`2,552,064` bytes of stock C heap remain even if the user opts out** during the 2-second grace window (`state.arena` stays `NULL` and Material retires, but the reservation is not returned to `sbrk`).
* **Pre-Home constructor window:** `avh_construct` still runs before µITRON tasks initialize, preserving the original 5-word integration footprint.
* **Service RAM self-test risk:** Because the stock service-mode RAM self-test is unmodified, running it in service mode overwrites the entire C-heap uncached alias, destroying both Material's reserved block and any stock C-heap state.
* **Abnormal restart.** Normal startup clears the stock break but leaves heap DRAM unzeroed. A failed constructor check does not explicitly invalidate a retained cookie. If an abnormal restart leaves both a stale cookie and a break inside the accepted range, `reserved()` alone cannot prove a fresh reservation. This restart path is unverified.

### Failure boundaries

* **Failure before Home:** Any fault in `avh_construct`, XIP slot mapping, or early UI/graphics hook entry occurs before factory Home accepts touch input.
* **Application retirement (RAM-only fallback):** Touching factory Home during the 2-second grace window, failing the 1 MiB activation guard, hitting a presentation timeout, or triggering a Rust panic retires Material in RAM for that boot only and returns control to stock Home. Tapping **Pioneer** only switches interfaces. Hold **HOME** or tap **Material UI** to return. This guard is **not** hardware recovery.
* **Full hardware recovery:** Neither startup guards nor RAM-only retirement can recover a non-booting receiver, repair an interrupted flash, or establish same-version (`8.11`) USB acceptance. Independent physical recovery remains a separate prerequisite before any hardware trial.
