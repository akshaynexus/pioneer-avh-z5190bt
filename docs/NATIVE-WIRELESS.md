# Native Wireless CarPlay and Android Auto Assessment · Pioneer AVH-Z5190BT (`CVJ2791-G` 8.11)

> [!IMPORTANT]
> **Bottom line:** Stock Pioneer AVH-Z5190BT India firmware (`CVJ2791-G`, version `8.11`) does **not** support native integrated wireless Apple CarPlay or wireless Android Auto, and cannot enable either feature from the shipped software image alone. Pioneer India documents the AVH-Z5190BT as a wired-USB CarPlay and Android Auto receiver with Bluetooth 4.1, and static inspection of the stock 8.11 firmware finds no configured Wi-Fi driver, no Wi-Fi device-tree bindings, no qualified RF calibration, and no wireless projection services.

This assessment describes the original unit. The optional [AIC8800D80 USB adapter overlay](../drivers/aic8800/README.md) uses the stock Bluetooth stack with a separate Wi-Fi adapter. Its default receiver profile selects Android Auto and [CarPlay using the wired accessory](WIRELESS.md#reuse-wired-carplay-on-cvj2791-g-811). Neither phone session has been verified on a physical receiver.

---

## 1. Commercial Summary

* **Product positioning:** Pioneer India's official documentation positions the **AVH-Z5190BT** for **wired USB** Apple CarPlay and Android Auto alongside built-in Bluetooth for hands-free calling and audio streaming. Built-in Wi-Fi for wireless CarPlay and Wi-Fi mirroring was reserved for the higher-tier **AVH-Z9190BT**, which uses a different hardware and software platform.
* **What stock firmware supports:** Static inspection of the official India 8.11 firmware update (`CVJ2791-G.avh`) shows a USB-only CarPlay and Android Auto stack, a Bluetooth-only controller patch (`BCM20713A1`), and no working Wi-Fi driver or access-point service. Unreferenced Broadcom Wi-Fi firmware and sample calibration files left in the filesystem are disabled SDK remnants with no matching driver or boot path.
* **Boundary of this conclusion:** No physical AVH-Z5190BT receiver was opened, probed, or measured for this review. This report establishes what Pioneer India publishes and what the stock 8.11 firmware configures; it does not claim a physical teardown proof of every component on every regional board revision.

---

## 2. Official Pioneer India Primary Sources

All links below were verified directly against Pioneer India's public pages and PDFs:

* **Product page:** [Pioneer India AVH-Z5190BT](https://pioneer-india.in/consumer/display-audio-solutions/car-stereos/avh-z5190bt/) — lists Apple CarPlay, Android Auto, AppRadio Mode +, USB/CD/BT playback, and built-in Bluetooth; lists no Wi-Fi or wireless projection capability.
* **Download index & firmware release:** [AVH-Z5190BT Download Center](https://pioneer-india.in/download-center/product/avh-z5190bt/) and [AV Receivers Firmware Update (Ver 8.11)](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) — publish the official owner's manual and map `AVH-Z5190BT` to `CVJ2791-G.avh` version `8.11`.
* **Owner's manual:** [AVH-Z5190BT / AVH-Z2190BT Owner's Manual (PDF)](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf) (also indexed via the [manual download entry](https://pioneer-india.in/download-center/193/owners-manual-for-avh-z5190bt/)):
  * **Apple CarPlay (p. 44) and Android Auto (pp. 45–46):** Both starting procedures require connecting a compatible smartphone to the receiver via USB.
  * **Specifications (pp. 62–63):** Lists Bluetooth 4.1 certified (Power Class 2, +4 dBm max, 2,400–2,483.5 MHz) and USB 1.1/2.0 (1.5 A max). No Wi-Fi / IEEE 802.11 specification or 5 GHz band is listed.
* **Official India comparison catalogue:** [Pioneer India AVH-Z9190BT / AV Players Catalogue (PDF, page 6)](https://pioneer-india.in/media/download-center/avh-z9190bt-catalogue.pdf#page=6) (PDF page 6, printed spread pages 17–18, *AV Players Comparison Chart*):
  * Under **AVH-Z5190BT**: `Media` is `DVD/CD/USB/AUX/BT`, `Wireless Mirroring via Wi-Fi for ANDROID devices` is `-`, `USB interface` is `Rear`, `Android Auto` is `Yes`, `Apple CarPlay` is `Yes (USB only)`, and `Bluetooth` is `Yes`.
  * Under **AVH-Z9190BT** on the same chart: `Wireless Mirroring via Wi-Fi for ANDROID devices` is `Yes`, `Apple CarPlay` is `Yes (Wifi & USB)`, and `USB interface` is `Rear x 2`.
* **Wireless-capable sibling reference:** Pioneer India's [AVH-Z9190BT User Manual (PDF)](https://pioneer-india.in/media/download-center/avh-z9190bt-user-manual.pdf) and [AVH-Z9190BT Firmware Update](https://pioneer-india.in/download-center/250/firmware-update-for-avh-z9190bt/) cover a separate NXP i.MX6 / Android / Linux `3.0.35` platform with a Wi-Fi driver and wireless projection services; its binaries and drivers are not compatible with the AVH-Z5190BT ARM Linux `3.14.19` platform.

---

## 3. Reproducible Stock Firmware Findings (Configured State Only)

The findings below come exclusively from static inspection of the pinned Pioneer India `8.11` update container (`CVJ2791-G.avh`, 56,409,088 bytes, SHA-256 `f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269`), which contains an ARM Linux `3.14.19` kernel, a 2,520-byte flattened device tree, a 563-file SquashFS root filesystem, and a separate application controller image. These results describe **configured firmware contents**, not observed runtime telemetry from a live receiver.

| Subsystem | Verified Stock `CVJ2791-G` 8.11 State | Reproducible Reference |
| --- | --- | --- |
| **Configured Bluetooth patch** | The Bluetooth vendor configuration (`etc/bluetooth/bt_vendor.conf`) points to a UART-attached patch (`etc/bluetooth/bt_patch.hcd`, 24,006 bytes) targeting the Broadcom `BCM20713A1` automotive Bluetooth-only controller family (2.4 GHz Bluetooth transceiver/baseband with no integrated 802.11 radio). | SHA-256 `1fa49e8cf21c51f28d4276b9246d9aebcf3180b145cdcfe06416617110c9aae6` |
| **Unreferenced Wi-Fi firmware leftovers** | `lib/firmware/` contains `bcm4339_sta.bin` (588,903 bytes, firmware version `6.37.39.15`), `bcm4339.txt` (3,642 bytes, explicitly marked as a Murata sample NVRAM with unset country and regulatory codes), and an unused `BCM89335` Bluetooth patch (43,087 bytes). The root `init` script leaves both Qualcomm and Broadcom evaluation driver-load commands disabled and commented out; `bcmdhd.ko`, `brcmfmac.ko`, `wlan.ko`, `brcm_patchram_plus`, and `hciattach_qca` are absent from the image. | `bcm4339_sta.bin`: `35f3487c4f289b6277119e22a9d7dd89c4cc608d9dbdc810859cf6d09d72c679`<br>`bcm4339.txt`: `e3845b723c44b71dd53e3020dbe16728439ef1362da89da85f2fa2f431e53300`<br>`BCM89335` patch: `5324a87291914e5a8b1e4dfb11a1653468f335c1a52ba838bbd2529aaa997946` |
| **Device tree** | The 2,520-byte DTB at container offset `0x225ea00` (`panasonic,gerdac-hwe`) defines CPU, cache, interrupt controller, timers, clocks, memory, NOR flash partitions, and two serial UARTs. It contains no MMC/SDIO host node, no Wi-Fi device node, and no WLAN power/reset/wake bindings. | DTB at `0x225ea00` in `CVJ2791-G.avh` |
| **Kernel & loadable modules** | Linux `3.14.19` includes `cfg80211`, `mac80211`, `rfkill`, the MMC core and Panasonic’s `gerdac-mmc` host driver. The host driver contains an SDIO interrupt handler and a startup message for registered `SDIF` interfaces. The stock device tree has no Wi-Fi binding. The built-in and loadable module records show no Wi-Fi radio driver or `sdio:` module alias. They also lack `vhci-hcd.ko`. | Decoded kernel SHA-256 `6d860716b2c902fb57602b41706d247da892de866803eb72eddf9298fc4b3fc2`; `lib/modules/3.14.19/modules.builtin` and `modules.alias` |
| **Network services** | `etc/network/interfaces` configures loopback only, and boot scripts under `etc/init.d/` start no Wi-Fi daemon or access point. `hostapd`, `iw`, and `iwconfig` are absent. `usr/sbin/wpa_supplicant` and a minimal placeholder `etc/wpa_supplicant.conf` exist in the image but are not started by boot scripts. | `etc/network/interfaces`, `etc/init.d/`, `usr/sbin/` |
| **CarPlay & Android Auto stack** | Stock `usr/lib/libaapsink.so` links `libusb_bulk_transfer` for USB transport and shows no wireless Android Auto transport markers. Stock CarPlay (`usr/bin/funcmng`, `g_carplay.ko`, `usb_f_ncm.ko`, `usr/bin/airplayclient`) initializes a USB NCM network interface (`usb0`). Static scans of all 563 rootfs files and the full `CVJ2791-G.avh` container found zero literal hits for the Android Auto Wireless Bluetooth RFCOMM UUID (`4de17a00-52cb-11e6-bdf4-0800200c9a66`) or the Wireless CarPlay Bluetooth SDP UUID (`ec884348-cd41-40a2-9727-575d50bf1fd3`). | Full-image and rootfs scan of `CVJ2791-G.avh` |

---

### Factory kernel logs

Stock 8.11 starts `syslogd` and `klogd`. Its `funcmng` application references a factory USB export helper, `/usr/bin/dump_log_to_usb`. The helper copies `kern_ddr.log`, `user_ddr.log`, `intercpu_ddr.log` and any saved logs to USB, then clears the receiver copies after a successful export. The stock owner manual provides no log-export menu procedure. Material firmware triggers this export via ISC `SYSTEM 0xd1` (**Settings -> System -> System information -> Export logs to USB**), confirmed live on a physical AVH-Z5190BT unit running `v8.12`.

The [Linux 823+ diagnostic overlay](UNIT-TEST.md) replaces that export with a numeric snapshot. Only the original factory export has the copying and deletion behavior above.

An authorized service technician can look for `gerdac-mmc`, `SDIF`, `mmc`, `sdio`, `brcm` and `wlan` in a boot log. An `SDIF` registration shows that a host controller started. An SDIO device ID identifies an enumerated function and can guide radio identification. The device ID `02d0:4335` is shared by BCM4335 and BCM4339. The factory export helper has SHA-256 `0d46306bfc25aed0a942d6a4a05fc57cd4f7f9764c9665eca4f28fa3f5cf506b`.

### USB Wi-Fi Adapter Audit (`AIC 88M80` / `AIC8800D80`)

A real USB Wi-Fi 6 adapter (`AIC 88M80`, dual-band 2.4/5 GHz, 500 mA) was inspected and mode-switched on a host Linux machine:

* **Initial storage state:** `1111:1111` (manufacturer `AIC`, product `88M80`, USB mass-storage virtual CD-ROM).
* **Verified mode-switch sequence:** Dual vendor SCSI CBW commands (`0xf3` followed by `0xf2`) re-enumerate the dongle cleanly to **`a69c:8d80`** (`aicsemi AIC Wlan`, endpoints `0x01 OUT` / `0x82 IN`), which transitions to **`a69c:8d81`** once `aic_load_fw.ko` + `aic8800_fdrv.ko` load firmware.
* **Stock Linux `3.14.19` feasibility & ABI-verified driver build (`drivers/aic8800/`):** Static inspection of the decoded stock kernel (`6,225,768` bytes, vermagic `3.14.19 SMP mod_unload ARMv7 p2v8 `, module descriptor `0x178`) confirms built-in USB core, `usb-storage`, `cfg80211`, `mac80211`, `rfkill`, `firmware_class`, and loadable `ehci-hcd.ko`. `drivers/aic8800/build.sh` now cross-compiles `aic_load_fw.ko` (68 kernel symbols, 0 missing) and `aic8800_fdrv.ko` (198 kernel + 8 loader symbols, 0 missing) with exact stock vermagic and `struct module` layout (376 B, init +216, exit +368), structure layouts recovered from stock kernel code (`unit-abi.config`, `unit-abi.patch`, checked by `unit_abi.c`), loaded via `insmod` in a QEMU VExpress `3.14.19` guest with the same layout, alongside the 4.9 KiB ARMv7 hard-float `aic-modeswitch` helper, U02 firmware set, and non-blocking `S75avh-wifi` / `avh-wifi-setup.sh` watcher (~0.63 MiB in XZ SquashFS). `native-export-linux-dap` requires the verified driver build unless `AVH_WITHOUT_WIFI=1` explicitly disables Wi-Fi. Physical USB probing, RF operation, `hostapd` 5 GHz AP, and wireless CarPlay/Android Auto pairing/handoff remain separate work requiring hardware testing. `radio-check` and `avh-receiver` recognize all three `AIC8800D80` USB states.

## 4. Verification Limits (Configured Firmware vs. Observed Hardware)

* **Configured firmware is not runtime telemetry:** Static inspection proves what `CVJ2791-G.avh` 8.11 configures and packages, not what happens during live boot on a physical receiver. No real AVH-Z5190BT unit was powered on, logged, or RF-measured for this assessment.
* **Scope limit of Bluetooth firmware evidence:** Confirming that `etc/bluetooth/bt_patch.hcd` targets the Bluetooth-only `BCM20713A1` shows that the configured Bluetooth controller does not provide Wi-Fi. By itself, it does not rule out a separate, unconfigured Wi-Fi chip on an uninspected PCB.
* **Scope limit of sibling FCC evidence:** North American sibling models (such as the `AVH-2400NEX` series) reference `FCC ID: EW4C95` (`IC: 4250A-C95`), a Mitsumi 2402–2480 MHz Bluetooth HCI module (`C95`) certified under FCC Part 15C. That regulatory filing applies to the certified Bluetooth module in those North American models; it does not directly establish the exact radio module part number, suffix revision, or board population of an India `AVH-Z5190BT`, nor does it exclude a separate uninspected radio component.
* **Virtual lab tests do not prove hardware capability:** The QEMU VExpress Linux `3.14.19` tests described in [WIRELESS.md](WIRELESS.md) run against virtual radios (`mac80211_hwsim`), guest reference drivers, and scripted peers. They do not verify physical Wi-Fi silicon, RF calibration, Bluetooth daemon integration, MFi authentication, or real smartphone projection on an AVH-Z5190BT.

---

## 5. What Evidence Would Change This Assessment

This assessment would be revised only if direct primary evidence on an identified India `AVH-Z5190BT` unit established **all** of the following:

1. **Board and radio confirmation:** Direct physical inspection or manufacturer documentation for the exact India `AVH-Z5190BT` suffix/revision confirming a populated 5 GHz-capable IEEE 802.11 radio, RF front-end, and antenna wired to an active host bus.
2. **Observed device runtime enumeration:** Live boot logs or hardware measurements from an actual receiver showing the host bus and Wi-Fi device enumerating cleanly at runtime.
3. **Qualified RF calibration and compliance:** Board-specific, legally compliant RF calibration data (replacing the unqualified sample NVRAM) suitable for India 5 GHz operation.
4. **Kernel and driver compatibility:** Working device-tree bindings and an ABI-matched Wi-Fi driver for the stock Linux `3.14.19` kernel (plus any kernel-matched virtual USB controller required if bridging a USB-only Android Auto library).
5. **Authorized projection and vehicle integration:** Integration with Pioneer's Bluetooth stack for paired/encrypted session handoff, complete Apple MFi and Wi-Fi CarPlay handoff (including required DNS-SD metadata), authenticated Android Auto wireless transport, and end-to-end validation with real iOS and Android phones across ignition, reverse-camera, and call-priority transitions.
