# Receiver time alignment on India 8.11

In **Speaker setup → Time alignment**, select **Front left** or **Front right** and wait for the receiver to confirm the seat. Enable alignment, then open **Speaker distances**. Each tap requests one 2.5 cm step. The screen shows the last receiver reading. The **Calculated delays** page estimates relative delays from eligible channels at 343 m/s. Extra sub delay and the portable profile's integer distances stay local.

When the mode is unknown, Material waits for a receiver reading and keeps adjustment locked. A recognized but locked mode displays its state without a toggle. Speaker mode remains read-only. Standard uses Front and Rear. Network uses High and Mid. Rear channels require full rear output in Standard mode. Subwoofer steps require the subwoofer to be enabled.

## Stock evidence

These are **file offsets** in the pinned India 8.11 `CVJ2791-G.avh`. Add `0x200fe600` for ARM addresses. The [manual](../analysis/Pioneer-AVH-Z5190BT-manual.pdf) describes the two eligible seats and 0–350 cm range on page 38. The audio specifications give 140 steps of 2.5 cm each.

| Behavior | Stock evidence |
| --- | --- |
| Seat and switch | `0x285d9c` and `0x285db4` read STSMNG + `0x1c4b1` and `0x1c4b0`. The seat test at `0x41d2ac` accepts 2 or 3, mapped to Material seats 1 and 2. |
| TA On or Off | The button at `0x41fb70` dispatches state 1 → 2 or 2 → 1 through `0x2860d0`. This sends audio key 23 for On and 24 for Off with flag 0. Keys 55 and 56 recall sound settings. |
| Live distances | `0x41fe48..0x41ff18` reads five unsigned getters and updates five UI fields. `0x41d8d0` multiplies steps by 25 for tenths of a centimetre. |
| Speaker configuration | `0x41c3e0` checks rear assignment in Standard mode. `0x41f7dc` and `0x41fafc` check the subwoofer. `0x41c2b0` blocks distance edits with TA off. |
| Step service | `0x41eb60` checks the speaker layout and the audio lock at `0x41eb18`, then calls `0x285fe8` with sub-ID 3, length 3, bytes `[0, speaker_mode - 1, step_code]` and flag 0. Selector 1 at `0x41ebcc` adjusts speaker levels. |

| Standard / Network | Getter | STSMNG field | Decrease / increase entry | Step codes |
| --- | --- | --- | --- | --- |
| Front left / High left | `0x285d84` | `0x1c4ab` | `0x41f55c` / `0x41f87c` | 0 / 1 |
| Front right / High right | `0x285d6c` | `0x1c4ac` | `0x41f690` / `0x41f9b0` | 2 / 3 |
| Rear left / Mid left | `0x285d54` | `0x1c4ad` | `0x41f5f0` / `0x41f910` | 4 / 5 |
| Rear right / Mid right | `0x285d3c` | `0x1c4ae` | `0x41f724` / `0x41fa44` | 6 / 7 |
| Subwoofer | `0x285d24` | `0x1c4af` | `0x41f7c4` / `0x41fae4` | 8 / 9 |

## Dispatch and feedback

Time alignment uses the same stage permission as balance and fader. The controller requires a ready audio stage, an idle measurement and an unlocked level editor. With Source OFF, distances can still be read. A stage lock during a press cancels the edit even if the stage recovers before release.

[The bridge](../panel/port/avh811/alignment.h) reads the stock getters twice. It discards inconsistent samples, masks unavailable channels and blocks editing during Auto EQ or external mode. Task 31 checks the speaker configuration, seat, initial value, queue availability and audio lock before sending. Operation 80 requests a specific TA state. Operation 81 requests a single step. Both carry the expected speaker mode, Material seat and original value in the low three bytes of the second argument, most significant first. Neither opens a window.

Only matching readback or a 1.5 second timeout releases the pending edit. A timeout permits a fresh tap. It never triggers a resend or changes the displayed distance. No startup, profile recall, reset or telemetry update synthesizes step requests.

## Reproduce the isolated checks

From the project root with the existing Unicorn library available, run the following commands.

```sh
work=$(mktemp -d)
rustc --edition=2021 -O -D warnings -L tools/lib tools/alignment-stock.rs -o "$work/stock"
LD_LIBRARY_PATH=tools/lib "$work/stock"
clang -std=c11 -Wall -Wextra -Werror -Wno-unused-function -O2 tools/alignment-check.c -o "$work/bridge"
"$work/bridge"
```

The [stock check](../tools/alignment-stock.rs) runs original ARM instructions in read-only guest code with synthetic RAM. It skips the control repaint and stops at the message queue. It checks the getters, seat predicate, limits, output locks, both switch messages and all 20 direction/layout packets. The [bridge check](../tools/alignment-check.c) exercises Material's C guards, including torn samples, stale edits, pending feedback and timeout. Panel tests cover touch targets, readback, reentry and local profile separation. These checks cannot establish acoustic output, hardware response latency or persistence across power cycles.
