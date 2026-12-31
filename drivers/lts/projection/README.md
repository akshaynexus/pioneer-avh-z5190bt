# Android Auto and CarPlay on Linux 6

Based on LIVI by Lasse Heitgres (https://github.com/f-io/LIVI)

This GPL-3.0-or-later integration runs in the 6.18 ARM lab. The Linux 3.14
receiver and the stock AVH remain independent. [prepare.sh](prepare.sh) reads
commit `7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d` from a Git checkout.
Set `LIVI_SOURCE` to a local checkout containing that object for offline builds.
The selected protocol crates and the local adapters build with [Cargo.lock](Cargo.lock).
The build keeps the upstream notice and license with the lab binaries.

## Run the emulator

Run these from the project root on Linux in order.

```sh
./build.sh linux-6
./build.sh linux-6-test
./build.sh linux-6-gerda-test
./build.sh vm-wireless-6-test
./build.sh vm-wireless-gerda-6-test
```

The kernel lab runs the codec, USB and driver checks. Each wireless test also
boots a guest with the receiver, Material and virtual radio peers. The Gerda
configuration maps one online CPU to MPIDR 1 and limits RAM to 156 MiB.
Results are in `analysis/virtual-tests-lts.json` and
`analysis/virtual-tests-gerda.json`. The stock guest has its own report.
No test uses a connected phone, an external radio, or a USB update file.

| Path | What the test exercises | What still needs a bench |
| --- | --- | --- |
| Android Auto, wireless | Virtual Bluetooth setup, Wi-Fi link, TLS with separate test identities, H.264, stereo playback, touch, media keys and return to Material | Real phone trust, pairing, RF, sustained video and audio |
| Android Auto, wired | Linux AOA accessory driver, virtual USB gadget, transport negotiation, TLS, media, touch and disconnect | Host controller, cable and phone |
| CarPlay | RTSP discovery, rejection without an accessory, separate media tests using loopback streams | Licensed accessory, authorized iPhone and complete wireless handoff |
| Display and audio | Software H.264 decode, 800 × 480 viewport on an 840 × 480 framebuffer, 48 kHz stereo through ALSA | Physical VPU and panel ownership, microphone, timing, amplifier and speakers |

`avh-projection-lab` adds synthetic peers and temporary test identities.
`avh-projection` has no loopback mode. A working local decoder or a valid
certificate alone cannot establish a phone session. Both receivers keep
authentication enabled. The lab has no Atmos or object metadata input.

## Configure an authorized receiver

`avh-receiver check-projection BOARD.json` reads the selected radio and local
prerequisites. It does not start an access point or pair a phone. Inspect
`wifi`, `android_auto`, `android_usb`, `carplay` and the individual enabled
flags separately. A connected radio does not imply an active phone session.
See [board settings](../../../docs/WIRELESS.md#board-profiles-and-local-controls).

The optional `projection` object takes an absolute `state` directory and
boolean `android_auto`, `carplay` and `material_panel` fields. Install private
state outside the source tree, owned by the receiver account with directory
mode 0700 and files mode 0600. Only one process can own the directory.
Keep the receiver, projection program and media adapters together in a
trusted installation. Do not copy credentials into source archives.

* **Android Auto.** The receiver needs its own `receiver.pem`, matching
  `receiver.key` and authorized `phone-ca.pem`. It checks the peer against
  that trust store. Select integrated Android Auto or the legacy virtual
  port. For wired sessions, `usb-accessory.json` gives the enumerated
  `index` and the `phone_ip` identity. The driver and character device
  must agree before the receiver opens it.
* **CarPlay.** Provide the actual accessory identification in the board's
  `carplay` object and use the invitation handoff. The integrated media
  process owns the advertised instance. A separate instance or a second
  handoff conflicts with that owner. Use an authorized local LIVI helper
  on `mfi.sock` or the Pioneer provider below. Do not enable both.

### Pioneer wired accessory

The optional [adapter](src/cp_wired.rs) reuses [the factory helper](../../../receiver/platform/wired-mfi.rs).
It needs `"authentication":"pioneer_wired"` in the board profile and a
private `pioneer-mfi.json` containing only the board-confirmed seven-bit
`i2c_address` as an integer. Leave this file absent until the board's bus
and address have been verified. The provider does not scan addresses.
It checks Linux ARM, the bus 3 device, exclusive access, wired ownership
and the chip's read-only protocol version. The 8.11 helper accepts a
20-byte request. Only a compatible version 2 device can use this path.

The in-process socket only accepts its own process. The factory service
reads the accessory certificate and handles each challenge. An unsupported
device, busy wire, changed certificate or invalid request fails closed.
`pioneer_unavailable` means no usable Pioneer accessory was found.
`pioneer_certificate_available` means the initial read succeeded. The phone
still needs to authorize the session. The emulated receiver has no chip,
so the test requires an unavailable status, no service announcement and
no new pairing or identity files.
