# Wireless CarPlay and Android Auto

The Material 07 controller build keeps the stock Linux 820 image and wired projection. The separate [AIC8800D80 Linux overlay](../drivers/aic8800/README.md) configures Android Auto and experimental wireless CarPlay. A configured profile does not prove a phone can authenticate or project.

For the optional stock-kernel build, follow the [bench checklist](UNIT-TEST.md). The new Linux 823+ overlay answers the controller’s status requests over ISC service 16. The controller accepts a matching reply once, expires stale reports and leaves the display at unknown if no reply arrives. This link and the USB diagnostic export have been tested in software. The physical connection is still unverified.

## Linux 6 integrated projection

See [building and configuring the open-source receivers](../drivers/lts/projection/README.md).
The local CarPlay service now receives the actual local address from the
accepted Bluetooth connection. It keeps the persistent accessory ID separate
for the invitation. The board profile selects the provider for both the
Bluetooth bootstrap and media session. A missing or busy accessory prevents
the receiver from announcing a usable service. The 8.11 helper remains
a dependency for the Pioneer provider.

The second Linux 6 wireless guest tests local media and Material focus.
It requires Android Auto video, stereo, touch, a media key, disconnect and
return Home, then repeats those checks over USB. CarPlay without provisioning
must fail. The separate RTSP and media loopbacks cannot test an authorized
iPhone. The Linux 3.14 guest continues to exercise the original transport.

## Reuse wired CarPlay on CVJ2791-G 8.11

The [adapter profile](../drivers/aic8800/avh-wireless.json) selects `"carplay": "pioneer_wired"`. The receiver uses its own public identification fields and asks the original CarPlay library to handle a fresh challenge. No certificate, private key, serial number or saved pairing response is bundled in this profile. Apple describes the Bluetooth setup and Wi-Fi handoff in [Developing CarPlay Systems, Part 1](https://developer.apple.com/videos/play/wwdc2016/722/).

1. The [identity adapter](../linux-dap/avh_accessory.c) forwards `iapSetAccessoryInfo` to the stock middleware. On success it publishes only the receiver name, model, manufacturer, serial and two versions. The receiver checks the owner, mode and format of the record in RAM. A failed update clears it. The last accepted record is also kept in `/data/conf/avh-accessory`, readable only by root, and used when this start has none. The serial stays on the receiver and is used in iAP2 identification.
2. If **CarPlay setup needed** appears, start wired CarPlay with the iPhone, disconnect the cable and retry via Bluetooth. Once is enough: the saved record covers later restarts. This sequence still needs a bench test.
3. The phone may ask for identification and proof in either order. For the proof, the [ARM helper](../receiver/platform/wired-mfi.rs) calls the stock `libCoreUtils.so` functions `MFiPlatform_CopyCertificate` and `MFiPlatform_CreateSignature`. The library uses `/dev/i2c-3` and accepts a 20-byte challenge. The helper tries the exclusive lock used by wired iAP without waiting, releasing it between operations. It does not change chip power or probe other addresses.
4. **CarPlay authentication failed** means the chip was unavailable, busy, rejected the request or the phone refused authorization. Wired USB takes priority. The receiver sends network settings only after phone confirmation and after the Pioneer media helper owns the listener. This mode uses the stock Bonjour control client and does not invent a missing DNS-SD public key.

The real receiver must still supply its identity, power the chip, accept the challenge format and complete the wireless session with the phone. A pass in the emulator covers message flow and failure handling. It cannot confirm a successful chip response, iPhone acceptance, video, audio, controls or reconnect behavior.

## Run the wireless emulator

Run `./build.sh vm-wireless-test` from the repository root with the lab dependencies installed. It boots a read-only Linux 3.14.19 guest with virtual Bluetooth and Wi-Fi radios, then runs the host adapter tests. It does not export an update or access the car. Read [the generated report](../analysis/virtual-tests.json) and [the guest log](../out/vm/boot.log) after a successful run.

After [building Linux 6.18](../drivers/lts/README.md), run `./build.sh vm-wireless-6-test` or `./build.sh vm-wireless-compare`. The comparison builds one SquashFS, boots it on 3.14 first, then boots it on 6.18. Check that the `inputs_sha256` entries for `out/avh-lab.squashfs` match in the two reports. The [6.18 report](../analysis/virtual-tests-lts.json) and [its log](../out/vm/boot-lts.log) are separate from 3.14. The program checks each release, module setup, read-only root, three virtual radios, exact milestones and a clean end to the test.

On 6.18, a [test initramfs](../drivers/lts/wireless-init.sh) loads the matching kernel modules before starting the panel. The 3.14 modules in the shared filesystem are skipped. A USB 2.0 virtual root hub and its USB 3.0 companion can appear together. The Android bridge identifies the high-speed hub by its descriptor and still rejects duplicate high-speed hubs, unavailable ports and unsupported buses. Closing only the session's private socket releases its port. The test reuses the port and cancels before the first packet to verify cleanup.

The 6.18 wireless guest uses periodic timer ticks with `nohz=off highres=off`. Long idle periods occasionally stalled the virtual A9 with one-shot timers. The paired panel tests use periodic ticks on both kernels. The independent CPU and audio comparison keeps normal kernel timer settings.

* **Android Auto** starts the packaged `avh-receiver android` on a paired virtual Bluetooth socket. The simulated phone joins its 5 GHz network. Pioneer’s USB library exchanges AAP version frames through the virtual USB controller. The test checks that the status only changes to connected after two-way traffic and that disconnect releases the port.
* **CarPlay authentication** uses the packaged receiver with a temporary public identity fixture. It checks the six advertised fields over virtual RFCOMM and verifies rejection when identity or hardware is missing. A locked file in the isolated guest tests wired contention. An unlocked, non-I²C file tests rejection by the stock library. No simulated certificate is accepted.
* **CarPlay networking** runs separately. It waits for a usable IPv6 address, checks the listener and accepted socket belong to the Pioneer helper, then verifies that the selected virtual controller receives the connection request. This test exchanges setup messages only.

After the VM succeeds, `target/release/pioneer native-linux-check` verifies the Linux filesystem without writing an update. Check its profile summary. The packager requires a verified AIC build unless you explicitly set `AVH_WITHOUT_WIFI=1` to disable both wireless profiles. With an extracted, unmodified 8.11 root directory, `make -C linux-dap wireless-arm-test ARM_SYSROOT=/absolute/path/to/root` also compares the public metadata layout with Pioneer's own `iapSetiAP2IdentifyParameter` under QEMU.

Neither test authenticates a real phone, streams media or checks touch input through projection. The virtual radios do not exercise the USB adapter’s RF hardware. The [separate driver test](../drivers/aic8800/vexpress.sh) loads both modules in a guest using simulated USB identifiers.

## What is physically known

The India [AVH-Z5190BT manual](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf) describes wired phone projection. The [AVH-Z9190BT manual](https://pioneer-india.in/media/download-center/avh-z9190bt-user-manual.pdf) describes Bluetooth and Wi-Fi pairing. The [India product comparison](https://pioneer-india.in/media/download-center/avh-z9190bt-catalogue.pdf#page=6) also distinguishes the models. For the stock-hardware assessment of native integrated wireless CarPlay and Android Auto on the India AVH-Z5190BT (`CVJ2791-G` 8.11), see [NATIVE-WIRELESS.md](NATIVE-WIRELESS.md).

The downloaded 8.11 filesystem contains `bcm4339_sta.bin`, firmware version 6.37.39.15, and an NVRAM file explicitly labeled as a sample. It has generic Linux wireless support, a UART Bluetooth patch and USB-oriented projection components. The software scan did not establish a working Broadcom host driver, a populated SDIO radio, antenna, qualifying calibration or a Wi-Fi boot configuration for this unit. An existing Bluetooth connection alone cannot confirm Wi-Fi.

The Z9190BT reference image uses a different Android-based platform with an i.MX6 family processor, a Broadcom DHD stack, a different kernel and different transport APIs. Its wireless setup logic provided a comparison. No donor module or firmware was transplanted. The detailed comparison, when available, is in `reports/pioneer-wireless.json`. The receiver target here is the Panasonic `gerdac-hwe` ARM platform.

## Code and interfaces

1. **Internal radio** — `receiver/src/onboard.rs` requires one matching two-function SDIO card. BCM4335 and BCM4339 share the ID `02d0:4335`. The driver must identify the chip. An already configured device needs a matching driver, PHY and `wlan0`. When a validated board calibration digest is supplied, the program also checks the platform, stock blob and board NVRAM before asking the operating system to load its own driver. It rejects the sample. The reference modules are stored outside the kernel module search path. The AIC profile selects a dedicated USB interface instead of the internal radio.
2. **Access point** — `wifi.rs` uses nl80211, the installed supplicant in AP mode, WPA2-PSK/CCMP, per-session credentials and a private DHCP subnet. It checks that the selected 5 GHz channel is permitted by the PHY. Channel 36 at 5180 MHz was exercised in the virtual lab. No RF region override is used.
3. **Bluetooth** — The [native SPP adapter](../linux-dap/avh_bt_spp.c) registers the configured profiles with the Pioneer stack and checks link authorization. The guest uses an independent linked relay and virtual RFCOMM sockets. The host tests exercise callback handling separately. Actual Pioneer pairing and callback timing require a receiver.
4. **Android Auto** — `android.rs` handles the wireless setup messages and local TCP session. `aoa.rs` provides the virtual Android Open Accessory endpoint for the stock USB-oriented library. `vhci-hcd` is a software controller, with a private local transport. It is not a physical dongle. The 8.11 port selector recognizes USB 1 and 2. The guest verified version exchange through Pioneer `libaapsink`. It did not authenticate a real phone or stream its display, sound or input.
5. **CarPlay** — `carplay.rs` uses the real accessory coprocessor interface for an authorized session. The `invitation` handoff requires complete service metadata. The tested stock advertisement lacked the public key field. The `pioneer_bonjour` handoff uses the Pioneer controller APIs and the selected peer address. In the virtual test an unrelated controller was ignored and the selected peer received a connection request. These checks run separately from genuine MFi authentication. The Apple media library in the Pioneer image is named `libAirPlay`. The project adds no user-facing AirPlay casting mode.

## Board profiles and local controls

`fixtures/android-board.example.json` contains a test SSID, channel, a virtual Android port and `carplay: null`. The example disables Apple sessions. `avh-receiver validate BOARD.json` checks the data format without accessing a radio. A valid configuration cannot prove hardware availability.

For a separate authorized board integration, the explicit `carplay` object accepts `name`, `model`, `manufacturer`, `serial`, `hardware`, `firmware`, and one authentication source. Use either `"authentication": "pioneer_wired"` or a dedicated `mfi_bus`. Bus 3 is reserved for Pioneer. The `invitation` handoff also requires `instance` and a complete local service. The `pioneer_bonjour` handoff uses the actual peer address. Keep private board settings out of source control.

The `android` and `carplay` modes take an already authorized RFCOMM socket as standard input. The `pioneer` and `bluez` services own profile dispatch and session lifetimes. The `AVH_CONTROL` environment variable connects the panel to an existing local control socket. The panel can change admission for an available service. It cannot manufacture a pairing or start projection by changing a saved preference.

## Evidence needed for an end-to-end result

| Stage | Evidence still needed |
| --- | --- |
| Board | Exact regional board revision, populated radio and antenna, SDIO enumeration, matched kernel/driver and approved RF calibration |
| Bluetooth | Vendor integration for pairing, encryption, consent and callback lifetime with a real phone |
| Apple | Valid accessory session, usable discovery and handoff, actual Wi-Fi media plus touch, Siri, audio and location |
| Android | Real setup, authenticated media session through the Pioneer receiver, input, microphone and audio |
| Vehicle | Cold starts, reconnection, phone changes, reverse and call priority, suspend, shutdown and stock fallback |

No result in the VM counts as a real phone session. The two phone services can be configured together, subject to the session admission rules. The test uses virtual radios and scripted protocol peers entirely inside the guest.
