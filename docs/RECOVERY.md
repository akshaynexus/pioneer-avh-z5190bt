# Recovery boundaries and return-to-stock guide (Pioneer AVH-Z5190BT)

> [!CAUTION]
> **No custom build in this repository is qualified for a physical receiver.** Material 07 test exports have run on one unit ([FLASHING.md](FLASHING.md#flashing-a-material-07-test-build)). Keep `Builds/native-latest/CVJ2791-G.avh.candidate`, `out/experimental-container/CVJ2791-G.avh`, and all Material build outputs off USB media, and never rename a `.candidate` file to `CVJ2791-G.avh`. That unit rejects a same-version reinstall. No user-executable recovery from a failure before Home has been established.

This guide summarizes verified official Pioneer India owner documentation, the practical recovery boundaries of a **Pioneer AVH-Z5190BT**, and what cannot be established without physical hardware confirmation and direct confirmation from Pioneer.

---

## Executive summary

* **Target variant and version are unconfirmed:** The front bezel (`AVH-Z5190BT`) does not establish the exact regional sales suffix (for example, `/XNID` versus another region) or the currently installed firmware version. Both remain unknown until verified directly on the receiver's chassis label and in **Home → Settings → System → System Information → Firmware Information**.
* **Ordinary Pioneer update path is original-only and requires a working controller:** Pioneer India's published USB firmware procedure applies strictly to unmodified official Pioneer firmware for the exact listed model and regional suffix, updating forward from an older version. It requires a healthy controller that boots into Pioneer's Home menu (vehicle parked, handbrake engaged, Source OFF, blank ≥ 2 GB FAT32 USB containing only the matching `.avh` file at root; see [FLASHING.md](FLASHING.md)).
* **If Home will not open**, the ordinary update menu is unavailable. Pioneer India’s cited owner guides also give no procedure for a same-version reinstall or downgrade. Acceptance of `8.11` over `8.11` remains unverified.

---

## Four distinct meanings of "recovery"

Discussions of rollback often conflate four separate mechanisms. Proving one does **not** prove the others:

| Meaning | Where it operates | Current status | What it proves — and what it cannot do |
| --- | --- | --- | --- |
| **1. Offline file reversal** | PC only | **Verified for one engineering build.** The reconstructed 56,409,088-byte file matched the pinned India 8.11 original byte for byte. | Confirms the build patch is reversible as a local file. **Cannot** write to a receiver or repair flash. |
| **2. In-RAM UI opt-out / handback** | Receiver RAM after normal boot | **Emulated only** ([NATIVE.md](NATIVE.md)); unverified on hardware. | Designed to stay stock or return to Pioneer Home via the 2 s grace window, touching Pioneer Home, tapping **Pioneer**, or fault retirement. **Depends on a working controller reaching Pioneer's Home UI** and does not rewrite flash. |
| **3. Same-version stock reinstall (`8.11 → 8.11`)** | Receiver USB Firmware Update menu | **Unproven and undocumented.** | Pioneer India's guide documents forward updates from older versions only, and `8.11` is currently the highest published India release for `AVH-Z5190BT`. Whether the unit accepts `8.11` over `8.11` is unknown. |
| **4. Recovery before Home loads** | During startup | **Unverified.** | Both Material’s return to Pioneer and the [documented update menu](#verified-official-pioneer-india-documentation) depend on reaching Home. |

## What you can verify now

Check the model and sales suffix on the label or packaging and the installed version in **Firmware Information** if Home is available. You can also [verify the official stock file](FLASHING.md#official-stock-update-only) on a PC without starting an update.

The [tested Material 07 build](NATIVE.md#measured-results) passed all 19 ARM scenarios, including the audio and daylight checks. All 122 package checksums matched. The file comparison verified reconstruction on a PC. Physical recovery remains unverified.

With a matching local build and `Builds/native-latest/` bundle, run these checks from the project root on Linux.

```sh
(cd Builds/native-latest && sha256sum --check SHA256SUMS) &&
./target/release/pioneer native-original
```

`native-original` reverses the bundle's edits on disk and verifies the pinned India 8.11 SHA-256. It writes or checks `Builds/AVH-Z5190BT-8.11-stock-reconstructed-f7521771fb45/CVJ2791-G.avh`. The command has no connection to a receiver. It cannot back up the installed firmware, restore the unit or establish that rollback works. Keep the output off USB.

---

## Verified official Pioneer India documentation

All links below were checked directly against Pioneer India's public web pages:

| Resource | Verified URL | What it establishes |
| --- | --- | --- |
| Product page | [Pioneer India AVH-Z5190BT](https://pioneer-india.in/consumer/display-audio-solutions/car-stereos/avh-z5190bt/) | Official India product listing and specifications. |
| Model firmware index | [AVH-Z5190BT Firmware Downloads](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/) | Lists `8.10` and `8.11`. The newer India release (Feb 4, 2019) remains the project base for `AVH-Z5190BT/XNID` (`CVJ2791-G.avh`, `8.11`). |
| Archived 8.10 update PDF | [Pioneer India update instructions, pp. 1–2](https://pioneer-india.in/media/download-center/update_instructions.pdf#page=1) | Both tables list `AVH-Z5190BT` → `CVJ2791.AVH` → `8.10`. The project has no verified download of the 8.10 payload. |
| Ver 8.11 release page | [AV Receivers Firmware Update (Ver 8.11)](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) | Maps `AVH-Z5190BT` to `CVJ2791-G.avh` (`8.11`) and lists three official fixes (Bluetooth Android power-down, one-letter iPod titles, Pixel 3 Android Auto recognition). |
| Official 8.11 update PDF | [AV-Receiver-17-18-firmware-Instructions.pdf](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf) | Maps `AVH-Z5190BT/XNID` → `CVJ2791-G.avh` (`8.11`) on pp. 1 and 3; requires checking version first (p. 2), blank ≥ 2 GB FAT32 USB with single root file, handbrake engaged, Source OFF, and Home → System → System Information → Firmware Update → Continue → Start (pp. 3–5); prohibits unlisted models; documents no same-version reinstall, downgrade, or pre-Home recovery. |
| Official Owner's Manual | [z2190-5190-series-owner-manual.pdf](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf) | Covers `AVH-Z5190BT` and `AVH-Z2190BT`: "In case of trouble" (p. 4), battery/yellow-lead memory erasure note (p. 5), microprocessor `RESET` pinhole (pp. 6–7), `[Restore Settings]` (pp. 35, 43), `[System Information]` / `[Firmware Update]` (p. 36), and Troubleshooting / Error Messages (pp. 54–56). |
| Pioneer India Support | [Pioneer India Reach Us](https://pioneer-india.in/reach-us/) | Official customer care: toll-free `1800-103-5787` (Mon–Fri, 9:00 AM–5:00 PM IST) and `pincustomercare@pioneer.com.sg`. |
| Authorized Service Centers | [Car Entertainment Service Centers](https://pioneer-india.in/stores/car-entertainment-services/) | Official directory of Pioneer India dealers and service centers. |

> [!NOTE]
> **Two verified inconsistencies on Pioneer India's pages:**
> 1. **8.10 listing (July 10, 2018).** The heading names Z-series models, the body names A-series models, and the CloudFront instructions link returned HTTP 403. The archived Pioneer India PDF independently confirms the historical filename. It gives no evidence that a receiver on `8.11` accepts a downgrade to `8.10`.
> 2. **8.11 update PDF page 2 version-check paragraph:** Step 6 mislabels A-series models (`AVH-A5190BT`, `AVH-A2190BT`) alongside `8.11`. Use the model-to-file tables on pages 1 and 3 (`AVH-Z5190BT/XNID` → `CVJ2791-G.avh` → `8.11`; `AVH-A5190BT/XNID` → `CVJ2796-I.avh` → `8.14`) and the Ver 8.11 release page.

---

## Documented owner actions vs. what cannot be established

### Published owner actions

| Action | Official source | Requires working Home menu? | What it does | Can it repair corrupted firmware? |
| --- | --- | --- | --- | --- |
| Ignition cycle outside an update (`ACC OFF` → `ACC ON`) | Owner's Manual (pp. 55–56) | No | Restarts volatile runtime state. | **No.** |
| Front-panel `RESET` pinhole (ignition OFF) | Owner's Manual (pp. 6–7) | No | Resets microprocessor and most user settings/recorded contents. | **No.** Does not reflash firmware. |
| Battery / yellow lead disconnection warning | Owner's Manual (p. 5) | No | Warns of user memory loss (some settings persist). | **No.** Do not disconnect power as a recovery measure. |
| `[Restore Settings]` → `[All Settings]` | Owner's Manual (pp. 35, 43) | **Yes** (+ handbrake) | Restores user settings to defaults. | **No.** |
| Official USB `[Firmware Update]` | Owner's Manual (p. 36); Update PDF (pp. 3–5) | **Yes** (+ handbrake, Source OFF) | Installs an official matching newer `.avh` file. | **Only if** Home is reachable and the receiver accepts the file. |
| Contact authorized Pioneer Service | Owner's Manual (pp. 4, 54); Update PDF (p. 6) | No | Escalation path documented by Pioneer when normal operation or an update fails. | **Unverified.** Actual capability (bench reflash vs. board replacement), eligibility, and cost—especially after unofficial firmware—must be confirmed directly with Pioneer. |

### Evidence boundaries (what cannot be established offline)

* **External update logic is absent from `CVJ2791-G.avh`:** The downloaded India `8.11` package (`firmware/CVJ2791-G.avh`, 56,409,088 bytes) contains a 31 MiB controller application payload plus a Linux payload. Stock lower-memory version/status handoff state sits outside that 31 MiB payload, and the receiver's pre-Home boot and update code is not contained in `CVJ2791-G.avh`. Offline inspection therefore cannot prove where every external updater component resides, what version-comparison or integrity/signature checks it enforces, or whether any undocumented recovery trigger exists.
* **Recovery before Home loads.** Pioneer India’s [owner’s manual, p. 36](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf#page=36) and [8.11 update guide, pp. 3–5](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf#page=3) describe updating through System Information. Neither describes an independent way for an owner to restore firmware if the receiver cannot reach Home.
* **No newer India release is currently published, and other models cannot be extrapolated:** `8.11` is currently the highest published India release for `AVH-Z5190BT` (whether Pioneer will ever publish another is unknown). Pioneer India explicitly prohibits applying firmware intended for any unlisted model or region, so firmware packages, downgrade rules, or recovery methods documented for other regional models or unrelated Pioneer architectures (such as internal-SD NEX models) cannot be extrapolated to `AVH-Z5190BT/XNID` and must never be cross-flashed onto it.
* **Missing physical acceptance proof:** Neither custom-image acceptance nor same-version stock (`8.11 → 8.11`) acceptance has been demonstrated on physical `AVH-Z5190BT` hardware.

---

## Decision guide

| Situation | Safe action today | What not to do |
| --- | --- | --- |
| **Confirmed `AVH-Z5190BT/XNID` on stock firmware older than `8.11`** | You may install unmodified official India `8.11` (`CVJ2791-G.avh`) following [FLASHING.md](FLASHING.md) and Pioneer's [update PDF](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf). | Do not cut power, touch the screen, or pull USB during flashing; do not use any `.candidate` or modified file. |
| **Confirmed `AVH-Z5190BT/XNID` already on stock `8.11`** | **Stop—no newer official India update is currently published.** Contact [Pioneer India support](https://pioneer-india.in/reach-us/) if troubleshooting or asking whether official reinstallation is supported. | Do not cross-flash firmware from another region or model (such as A-series or non-India Z-series), and do not assume `8.11 → 8.11` will reinstall. |
| **Unknown sales suffix or installed version** | **Stop.** Read the chassis label/packaging and **Settings → System → System Information → Firmware Information** first. | Do not assume `/XNID` or an older version from the front bezel alone. |
| **Evaluating Material 07 / 06 or the Linux workbench** | **Run offline on Linux only** ([NATIVE.md](NATIVE.md), [RECEIVER.md](RECEIVER.md), [RESTORE.md](RESTORE.md)). | Never copy `.candidate` or experimental `.avh` files onto USB, and never treat offline file reversal or in-RAM UI handback as physical recovery. |
| **Unit frozen, update error, or unable to reach Home** | 1. **During an active update:** wait; do not cut power or remove USB.<br>2. **After an update error if prompted to retry:** follow Pioneer's PDF (p. 5) and manual (p. 36) using a blank FAT32 USB containing only the verified unmodified official `.avh` for your exact model/suffix.<br>3. **Frozen outside an update:** try `ACC OFF` → `ACC ON`, or turn ignition OFF and press the `RESET` pinhole (manual p. 7).<br>4. **Still unable to reach Home or persistent error:** stop and contact Pioneer India or an authorized service center. | Do not cross-flash another model/region's firmware and do not attempt unverified procedures or unrelated SD-card recovery guides. |

---

## How to get real service confirmation

Before making any decision that relies on service recovery or stock reinstallation:

1. Record the exact model and sales suffix from the physical chassis label (or box/invoice) and the installed firmware version from **Home → Settings → System → System Information → Firmware Information**.
2. Contact [Pioneer India Customer Support](https://pioneer-india.in/reach-us/) (`1800-103-5787`, Mon–Fri 9:00 AM–5:00 PM IST, or `pincustomercare@pioneer.com.sg`) or an [authorized Pioneer India Service Center](https://pioneer-india.in/stores/car-entertainment-services/) to confirm real policies, capabilities, and cost in writing.

### Optional service inquiry template

> [!NOTE]
> **No message has been sent.** Fill in the bracketed placeholders below and send it yourself if you want direct confirmation from Pioneer India. Do not add private personal or vehicle identifiers until a support ticket requires them.

```text
To: pincustomercare@pioneer.com.sg
Subject: Firmware reinstallation and service recovery inquiry — <MODEL_AND_SUFFIX, e.g. AVH-Z5190BT/XNID>

Hello Pioneer India Customer Care,

I own a Pioneer <MODEL_AND_SUFFIX> currently showing firmware version <INSTALLED_VERSION> in System Information -> Firmware Information.

Could you please confirm:
1. The exact official India firmware file and latest published version for <MODEL_AND_SUFFIX>.
2. Whether Pioneer supports reinstalling the same official firmware version (for example, 8.11 over an already-installed 8.11) via the standard USB Firmware Update menu, or if only newer versions are accepted.
3. Whether an authorized Pioneer India Service Center near <CITY_AND_STATE> can recover/reprogram this model if a firmware update fails or the unit cannot reach the Home menu, and whether that service involves firmware reprogramming or mainboard replacement (along with applicable out-of-warranty service terms and approximate cost).

Thank you.
```

---

## Preparation and possible bench outcomes

**No custom installation is recommended.** Testing so far used one unit whose owner accepted the risk of losing it.

**Preparation.** Before considering a controlled professional evaluation, identify a matching spare by model, regional suffix, hardware revision and installed firmware. Confirm an independent recovery option for that revision with a qualified service provider, including how it would work if Home and the update menu were unavailable. No such option has been verified here.

**Outcomes to establish on the spare.** An authorized evaluation would need to determine whether the updater accepts the candidate, whether the receiver boots and operates normally, and whether it can be returned to verified stock operation. Physical checks would cover ignition cycles, display and touch, camera and call priority, steering-wheel controls and audio. Same-version stock reinstallation remains a separate unanswered question.

See [FLASHING.md](FLASHING.md) for the official unmodified `8.11` USB update steps, [NATIVE.md](NATIVE.md) for Material 07's local build boundaries, and [RESTORE.md](RESTORE.md) for the offline Linux workbench.
