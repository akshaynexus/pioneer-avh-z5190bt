# Sources and reusable projects

## Pioneer evidence

* [Pioneer India model downloads](https://pioneer-india.in/download-center/firmwares/avh-z5190bt/), [version 8.11](https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/) and [instructions](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf) establish the India base version and stock update procedure.
* [Z5190BT owner manual](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf), [Z9190BT manual](https://pioneer-india.in/media/download-center/avh-z9190bt-user-manual.pdf) and [catalogue comparison](https://pioneer-india.in/media/download-center/avh-z9190bt-catalogue.pdf#page=6) describe the controls and projection capabilities. The [Z9190BT release](https://pioneer-india.in/download-center/250/firmware-update-for-avh-z9190bt/) was examined as a reference only.
* [Pioneer's open-source information](https://www.oss-pioneer.com/car/multimedia/files/index.html) is the starting point for locating matching legal source releases. The upstream kernel in this project does not establish a match to the proprietary receiver kernel.

## Software used

| Source | Use in this project |
| --- | --- |
| [LIVI / pi-carplay](https://github.com/Ioniq3/pi-carplay/tree/3a2781f8b8a28806e8ebf583208d2b7383453053) | Selected setup message codecs, Wi-Fi helpers, accessory interface and SDP records. See `third_party/livi/NOTICE`, local modifications and GPL-3.0-or-later license |
| [OpenJOC](https://github.com/chyinan/OpenJOC) | Pinned Rust decoder and renderer crates 0.23.0 and a synthetic timing fixture. License and origin are in `fixtures/openjoc/` |
| [BlueZ](https://github.com/bluez/bluez) | Upstream 5.79 emulator sources compiled for the isolated test. See `drivers/bluez.mk`, `third_party/bluez/` and the [Profile API](https://bluez.readthedocs.io/en/latest/profile-api/) |
| [Linux 3.14.19](https://cdn.kernel.org/pub/linux/kernel/v3.x/linux-3.14.19.tar.xz) | ARM guest kernel, Broadcom SDIO modules and virtual USB controller. Kernel copying terms in `drivers/COPYING`. See [brcm80211](https://wireless.docs.kernel.org/en/latest/en/users/drivers/brcm80211.html) and [USB/IP](https://docs.kernel.org/usb/usbip_protocol.html) |
| [musl](https://musl.libc.org/), [Rust libm](https://github.com/rust-lang/libm) | ARM C headers, runtime and portable math support. See `third_party/musl/` and `third_party/libm/` |
| [Roboto](https://github.com/googlefonts/roboto-classic) and [Material Symbols](https://github.com/google/material-design-icons) | Embedded fonts and icon subset. See `third_party/material/SOURCES.md`, OFL and Apache license texts |
| [Rust SDL2](https://github.com/Rust-SDL2/rust-sdl2) | Window, touch events and PCM queue in the Linux desktop viewer. The receiver does not link against SDL2 |
| [W3C Audio EQ Cookbook](https://www.w3.org/TR/audio-eq-cookbook/) | Filter design reference for the Rust DSP |

The workspace and standalone codec lockfiles pin the Cargo dependency graph. The offline rebuild kit contains exact dependency sources and bundled license texts. The archive and package manifests record source versions and hashes. Original Pioneer material and separate closed interfaces remain subject to their own terms. Keep the complete build for private development. No redistribution permission or certification is represented.

## Other projects reviewed

* [aa-proxy-rs](https://github.com/aa-proxy/aa-proxy-rs) and [WirelessAndroidAutoDongle](https://github.com/nisargjhaveri/WirelessAndroidAutoDongle) illustrate Android transport and session lifecycles. Their hardware and images are not part of this build. The project targets the head unit's internal radio.
* [pioneer-firmware](https://github.com/LennartF22/pioneer-firmware) covers other Pioneer platforms. Its package layouts cannot be assumed to apply to the Z5190BT.
* [CamillaDSP](https://github.com/HEnquist/camilladsp), [biquad-rs](https://github.com/korken89/biquad-rs) and [Ambisonic](https://github.com/mbillingr/ambisonic) are useful references for signal routing, crossover design and spatial rendering. The project's cabin mixer is local Rust code.

## Projection and immersive audio

[Apple's wireless CarPlay session](https://developer.apple.com/videos/play/wwdc2017/717/) explains Bluetooth setup, user permission, Wi-Fi and Bonjour. [Google's wireless Android Auto requirements](https://support.google.com/androidauto/answer/6348019?hl=en-GB) describe compatible phones, head units and 5 GHz Wi-Fi. The [Android Open Accessory specification](https://source.android.com/docs/core/interaction/accessories/aoa) describes the USB accessory side.

[Dolby's automotive white paper](https://professional.dolby.com/globalassets/dolby-qualcomm-white-paper-1.pdf#page=12), [Google's in-car update](https://blog.google/products-and-platforms/platforms/android/android-in-cars-updates/) and [a newer Pioneer receiver](https://usa.pioneer/products/dmh-wt8000nex) provide context for capable vehicle hardware and apps. None establishes Apple Music Atmos support on the Z5190BT. The project's format probes and synthetic local-file tests are documented in [Engineering notes](ENGINEERING.md).
