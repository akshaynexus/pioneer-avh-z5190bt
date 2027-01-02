# Native player artwork on 8.11

With a live USB audio session, Material can use a cover that Pioneer
announces for the player. A track change clears the previous cover. Joining
a track after its announcement can leave the record illustration visible.
The controller never requests a rescan or writes a stock image slot.

## Evidence in CVJ2791-G

These addresses are ARM virtual addresses in the pinned India build.

* The media handler at `0x20369024` checks the USB track near `0x203698c8`,
  gets a spare slot, marks completion with `0x20371fac` and reports a USB
  cover via `0x2038863c`. The iPod path uses `0x203811a8`. The UI wrapper
  at `0x204618c0` delivers kind `0x15` with the event and data pointer.
* The USB consumer at `0x20564df8` checks event `0x10f` and status byte 1.
  When the spare is pending, the stock window flips slots with `0x20371ea4`.
  Material forwards the original event intact and uses only the pending,
  current and spare getters at `0x20371f88`, `0x20371fc4` and `0x20372060`.
* The [reader](../panel/port/avh811/art.h) accepts only the two slots at
  `0xa036d698` and `0xa036d698 + 0x4b010`. Each record includes little-endian
  format and payload length at offsets 8 and 12. USB format 1 carries JPEG
  at offset 16. The iPod control at `0x205bf4a0` uses event `0x1fc` with
  format 4 JPEG or 2/3 RGB565 at offset 33. The decoder accepts these records
  only under the same USB audio gate. Separate iPod routing is unverified.

## Bounds and fallback

The controller consumes a single announcement with a fresh playback
snapshot. The common status bank from `0x20393328` holds the folder
and file numbers at offsets `0x2ac` and `0x2ae`. The comparison at
`0x20369880` ignores the folder when byte `0x2d2` is nonzero. Material
uses the same identity to reject an announcement deferred across a file or
session change, even when the displayed tags are identical.
[The bridge](../panel/src/home/art.rs) checks focus, session and
track, snapshots the bounded record into its private drawing surface and
compares it to the slot again before publishing. It repaints that surface
even on decoder failure. The slot pointer and event data never enter
persistent player state.

The [JPEG decoder](../panel/src/artwork/jpeg.rs) bounds either dimension
to 1600 pixels and holds up to 24 KiB of image planes at once. It produces a
224 × 224 thumbnail in the same 25,088-byte block format as the VM.
Progressive JPEG uses the first interleaved DC scan for a coarse preview.
Unsupported encodings, including PNG, invalid lengths, torn records and
explicit clears leave the record illustration.

Host tests use synthetic images and altered records. The compact stress
test exercises the decoder on ARM. The [stock controller case](../tools/native_sources.rs)
feeds synthetic events into guest RAM and checks the resulting pixels and
stock slot selector. Device timing and visual quality remain unverified.

## Bluetooth

This needs the Linux overlay (version 825 or later). Stock Linux shows the
record illustration.

Stock `libbt_stack.so` opens the AVRCP cover art channel by itself when the
phone's service record advertises it (`SupportedFeatures` bit 8). The stock
daemon never asks for the art: it requests metadata attributes 1 to 7 and
omits 8, the cover art handle. The [overlay hook](../linux-dap/avh_avrcp_art.h)
adds attribute 8 for such a phone, keeps that attribute away from the daemon,
and downloads the linked thumbnail with `BtAvGetLinkedThumbnailReq`.

The [controller](../panel/port/avh811/bt_art.h) asks for the image in windows of
32 88-byte chunks over the existing `0xd4` service 16 messages
([format](../linux-dap/avh_art.h)). The [player](../panel/src/home/bt_art.rs)
assembles at most 48 KiB in its arena and decodes it with the USB artwork
decoder. A track change hides the image until the phone has named the new
track's handle; tracks sharing a handle reuse the image already sent.
Phones often announce a track before its picture is ready. While the player is
open, the hook asks again after 0.4, 1, 2, 4, 7, 12 and 20 seconds until the
phone names a new handle, and retries a failed download.

Host, ARM and QEMU tests use a mock stack. No phone or receiver has run this
path. Android needs AVRCP version 1.6 selected in Developer options. Whether
any iPhone sends art over Bluetooth is unverified.
