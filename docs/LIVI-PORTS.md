# LIVI feature audit for the AVH-Z5190BT

Source inspection of [f-io/LIVI at 7c2c06b](https://github.com/f-io/LIVI/tree/7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d/native/crates).
LIVI paths below are relative to `native/crates/`. No phone, receiver or
speaker output was tested.

| Feature | Evidence in LIVI | Implication for Pioneer |
| --- | --- | --- |
| AirPlay 2 | `livi-cp/src/airplay.rs:38–59,155–171` distinguishes realtime and buffered formats. `livi-cp/src/airplay/buffered.rs:21–44,200–248` schedules TCP audio from sender timestamps. `livi-cp/src/airplay/ptp.rs:5–20` follows PTP on UDP 319/320 with local-time fallback. | A separate receiver, disabled by default in `livi-core-proto/src/config.rs:803`. Requires networking, discovery, pairing, timing and a decoder. It cannot activate wireless projection by itself. |
| Wireless CarPlay and Android Auto | `livi-helper/src/wireless.rs:127–173` handles separate Bluetooth services. `livi-core/src/system/wifi_ap.rs:27–60` manages AP demand. `livi-wifi/src/lib.rs:246` uses nl80211. | Useful session and reconnect design. Both branches need working Bluetooth service access, Wi-Fi AP support, IP connectivity and compatible phone sessions. CarPlay still needs accessory authentication. |
| Multichannel and Atmos | `livi-cp/src/airplay.rs:112–171` advertises AAC-LC 5.1/7.1 for 48 kHz buffered AirPlay. `livi-cp/src/stack/setup.rs:225–252` handles CarPlay AAC stereo, mono Opus and PCM. `livi-aa-stack/src/protocol.rs:919–924` sets Android Auto media to 48 kHz stereo. `livi-audio/src/player.rs:35–50,194–210` requests stereo S16LE at 48 kHz after decoding. | No Atmos object decoder, JOC renderer or discrete multichannel speaker path found. Multichannel AAC input and 24-bit ALAC acceptance do not establish either. The LIVI sink would also reduce our existing 24-bit PCM path to 16 bits. |
| Stereo tuning | `livi-base/src/eq.rs:7–42,312–425` implements two-channel biquads, crossover shapes, per-channel delay and a response plot. `livi-audio/src/player.rs:471–482,656–658` applies the filter to decoded PCM. | Reusable filter and UI concepts wherever our code receives PCM. Independent speaker routing still needs the Pioneer DSP. |
| Gapless playback | `livi-audio/src/file.rs:62–79,146–174` creates a playbin3 decoder and signals end of stream. `livi-core/src/local.rs:507–539` then advances the queue. `livi-output/src/audio.rs:320–346` replaces the file decoder. | No sample-accurate next-track preloading or padding trim found in this local playback path. Phone playback transitions depend on the sender. |
| Display tuning | `livi-ui-model/src/settings/calibration.rs:84–107` supplies RGB and grayscale test patterns. `livi-compositor/src/drm.rs:606–633` and `livi-compositor/src/render.rs:109–110` use a DRM gamma table or shader. `livi-core/src/system/backlight.rs:13–61` uses Linux backlight devices. | Our Material UI runs on a separate controller. Linux display settings cannot raise the panel's maximum brightness or refresh rate. |

## Changes shared by both kernels

- [Android Auto](../receiver/src/android.rs) sends the Wi-Fi frequency using
  the repeated proto2 varint form in `livi-aa-proto/proto/wireless_setup.proto`.
  The guest accepts both this form and the older packed form. Setup checks
  the version, start and association replies for signed status values.
  Failures can now distinguish Wi-Fi being off, an incompatible channel,
  a pending prompt, rejected credentials and other session errors.
- [CarPlay](../receiver/src/carplay.rs) keeps the Wi-Fi session alive when
  Bluetooth closes after the handoff was fully sent. An offer queued in
  memory is insufficient. The receiver still checks the actual IPv6 socket.
  [Service discovery](../receiver/src/bonjour.rs) retries a missing local
  service once after 250 ms. Other failures are reported immediately.
- [Bass Enhancer](../linux-dap/avh_dap_dsp.c) uses a fourth-order Butterworth
  high-pass at 40 Hz on processed music. The [Rust mixer](../controls/src/dsp/dolby.rs)
  follows the same response. Enabling it leaves the low EQ bands, Loudness
  and Pioneer Bass Boost alone. Existing saved values may have been set
  manually, so they are preserved. At 48 kHz in Custom, the ARM mock sink
  measured −19.86 dB at 20 Hz and +3.24 dB at 65 Hz. These are digital filter
  measurements. Cabinet resonance, driver excursion and in-car sound vary.
- [Display → Day colors](../panel/src/ui/daylight.rs) adds a gray ramp, RGB
  bars, midtones, contrast, warmth and reset. Only the daytime Material
  palette changes. Camera footage, phone projection, panel timing and
  thermal backlight limits stay under their existing controls. Reset colors
  before exporting a tuned settings file to an older, strict profile reader.

## Buffered audio on Linux 3.14.19 and 6.18.71

[The optional decoder](../audio/src/airplay.rs) starts where LIVI calls
[`AirplayMedia::push_buffered`](https://github.com/f-io/LIVI/blob/7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d/native/crates/livi-core/src/projection/airplay.rs#L355-L384).
It needs an authorized receiving service to do discovery, pairing, timing,
network buffering and session handling. No listener or service is enabled
by this build. The receiver will not appear as an AirPlay speaker.

Use one process per format and session. At the scheduled audio callback,
write a four-byte big-endian length followed by one complete raw stereo
access unit to the process's stdin. This is a local pipe format. Do not
send RTP, ADTS headers or MP4 containers to it. Lengths must be 1–65536.
The decoder accepts 352-sample ALAC (16/24-bit) or AAC-LC (1024 samples)
at 44100 or 48000 Hz. It passes float samples to the existing live mixer,
reloads the same settings file and writes interleaved S16LE at the input
rate. Select `stereo`, `2.1`, `4.1` or `sub` for local output. Extra channels
come from the existing cabin mixer. There is no object metadata in this path.

```sh
cargo test --locked -p avh-audio --features airplay
cargo build --locked -p avh-audio --features airplay
tools/test-airplay.sh target/debug/avh-audio
```

The script uses FFmpeg, ffprobe, xxd and GNU coreutils to generate
independent left and right tones, extract raw access units, check output
lengths and reject silent or duplicated channels. To replay on ARM, provide
one or more VExpress directories with `zImage` and `vexpress-v2p-ca9.dtb`.
Use the pinned local 8.11 image, cpio, unsquashfs and qemu-system-arm.
The test creates a temporary initramfs with the original BusyBox. It
compares PCM checksums between kernels without networking or block devices.

```sh
rustup target add armv7-unknown-linux-musleabihf
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
cargo build --release --locked -p avh-audio --features airplay --target armv7-unknown-linux-musleabihf
tools/test-airplay-vm.sh target/armv7-unknown-linux-musleabihf/release/avh-audio out/vm
# To compare both kernels, append a second path pointing to the LTS build's out/lts.
```

## Other candidates

LIVI also supports phone screen mirroring, instrument-cluster directions,
bidirectional volume, USB radio and a vehicle data API. Mirroring needs
a real video decode and presentation path. Cluster and vehicle features
need working vehicle data and display interfaces. DAB+ would require a
compatible tuner. See [upstream capabilities](https://github.com/f-io/LIVI/blob/7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d/README.md).
LIVI's separate OS image targets different hardware. Its full service
stack depends on Tokio, GStreamer and platform helpers, and its UI uses
Slint. The AVH keeps the separate Material controller and stock radio.

Based on LIVI by Lasse Heitgres (https://github.com/f-io/LIVI)

See the [local notice](../third_party/livi/NOTICE) and the
[upstream terms](https://github.com/f-io/LIVI/blob/7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d/NOTICE).
The optional ALAC and AAC decoders use Symphonia 0.5.5 (MPL-2.0).
