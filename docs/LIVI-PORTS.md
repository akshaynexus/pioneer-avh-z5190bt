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

## Phone volume, video and stereo tuning

These changes share one application implementation across both branches.
For the controller features use the matching Linux overlay with Part 1 version
822 or newer. A version number alone cannot add the Linux services. A
controller-only candidate leaves them unavailable.

**Bluetooth audio** shows Phone −/+ and a percentage in the player header
after a streaming peer advertises AVRCP event 13 and reports a level.
Each tap asks the phone for one step of up to 8/127. A report from the
phone updates the display without issuing a volume command. The steering
wheel and the receiver's volume buttons still adjust the car's master gain.
Calls and projection do not route through this control. LIVI's
[vehicle volume service](https://github.com/f-io/LIVI/blob/7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d/native/crates/livi-cp/src/vehicle_state/volume.rs)
uses a different interface from the one available here. We have no evidence
of a matching bidirectional CarPlay or Android Auto mixer on this unit.

The [controller](../panel/port/avh811/phone_volume.h) requests VOL1 snapshots
over ISC while Bluetooth music owns the source. The [Linux adapter](../linux-dap/avh_avrcp_volume.h)
preserves stock AV events and the notification mask, then accepts a step
only against the same single-use stream revision. A level of zero is valid.
Unknown levels remove the controls. The controller claims reply service 16
only while vacant, checks sequence and CRC, and expires readings in 1.2 s.
Peer credentials restrict the private socket to the daemon UID. Stock 8.11
must be checked on a bench for daemon credentials, service ownership and
remote notification support before relying on this path.

**Crossover & delay** adds a stereo high-pass from 25 to 125 Hz with
Linkwitz-Riley or Butterworth response, automatic or 12/24 dB per octave
slopes, and independent left and right delays from 0 to 8 ms in 0.1 ms
steps. Start with the defaults off. These affect music reaching the PCM
processor. Pioneer retains individual speaker routing and protection.
The controller checks the Standard speaker configuration, Auto EQ,
full-range output and factory alignment before enabling the relevant controls.

**Video** keeps the existing receiver-owned projection pipelines. Both
already use the OpenMAX H.264 decoder. The [new input API](../receiver/platform/avh-video.h)
accepts complete timed H.264 access units for an owner that has an exclusive
video grant. It requires the real VPU and the appropriate GStreamer plug-ins.
Transport fragments and data from a shared display cannot be fed to that
decoder. The emulator verifies parsing and linking of a stopped pipeline.
It cannot measure hardware decoding performance or establish a new display grant.

Run `tools/phone-volume-check.sh`, `make -C linux-dap test`,
`make -C linux-dap arm-test wireless-arm-test ARM_SYSROOT=/path/to/extracted-8.11` and
`tools/video-h264-check.sh` for the controller, mock phone and stock plug-in
tests. No phone, display or car is controlled by these tests.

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
at 44100 or 48000 Hz. It passes float samples to the live mixer, reloads
the same settings file and keeps the input rate. The existing `stereo`,
`2.1`, `4.1` and `sub` modes write interleaved S16LE. The cabin mixer
produces any extra channels. There is no object metadata in this path.

### 24-bit stereo output

Select `stereo24` for a sink expecting ALSA S24_LE. Each frame contains
two little-endian four-byte slots, left then right. Each slot contains
a sign-extended 24-bit sample. Packed three-byte samples and 32-bit
full-scale PCM need conversion before use with this format.

```sh
avh-audio airplay settings.json alac24 48000 stereo24 < frames.bin > music.s24le
avh-audio stream settings.json 48000 stereo24 < input.s16le > mix.s24le
```

LIVI's [player](https://github.com/f-io/LIVI/blob/7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d/native/crates/livi-audio/src/player.rs#L193-L211)
converts the decoded stream to 48 kHz S16LE. Our [output stage](../audio/src/live.rs)
keeps float precision through mixing, including the existing 0.19 input
gain. It rounds each channel once and saturates to −8388608 through
8388607. This preserves quiet ALAC24 samples that would round to zero
at 16 bits. The `stream` command still reads S16LE, so its wider output
can retain low-level mix changes only. Neither route opens a sound device.

### What each Linux test covers

| Command or build | Audio path exercised |
| --- | --- |
| `./build.sh linux-3-test` | Runs the isolated comparison workload on 3.14.19. |
| `./build.sh linux-6`, then `./build.sh linux-6-test` | Builds and replays the [driver lab](../drivers/lts/README.md). The guest checks the ALSA packet reference and six known ALAC24 samples. The [playback test](../drivers/lts/pcm/README.md#decoded-stereo-playback) then sends decoded audio through stock ALSA and the music DSP to the virtual Gerda peer. Look for `AVH-PCM-PASS`, `AVH-AUDIO24-PASS` and `AVH-AUDIO-BRIDGE-PASS`. |
| [`drivers/lts/pcm/check-userspace.sh`](../drivers/lts/pcm/check-userspace.sh) | With both VM kernels built, runs the same ARM decoder, stock ALSA file plugin and production DSP on 3.14.19 and 6.18.71. Both must produce byte-identical S24_LE with processing bypassed and with left/right delays of five and ten samples. |
| `AVH_RUNS=1 ./build.sh linux-compare` | Boots the same [comparison image](../tools/compare-kernels.sh) on both kernels. It times [the music DSP](../tools/kernel-workload.c) on 48 kHz stereo S24_LE blocks. Separate processes decode ALAC24 and AAC-LC through the Rust mixer to files. The test compares output checksums, checks 24-bit range and checks that low bits survive. |
| Optional 3.14.19 [receiver overlay](../src/stage.rs) | Preloads [the ALSA interceptor](../linux-dap/avh_dap_alsa.c) into the stock music clients and receives controller settings over ISC. See [native audio](NATIVE-AUDIO.md). |

The comparison benchmark feeds the C processor a generated signal
separately from decoded audio. The two playback tests connect the
decoder to the production ALSA preload library in a test client. Only
the Linux 6 driver lab also verifies DAP2 transport, configuration
readback, PCM packets and the virtual Gerda buffer. Both VMs leave
physical playback and live phone sessions unverified.

### Codec regression tests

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
# To compare the S16LE routes on both kernels, append out/lts.
```

## Other candidates

LIVI also supports phone screen mirroring, instrument-cluster directions,
USB radio and a vehicle data API. Mirroring needs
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

## Stereo high-pass preview

In **Crossover & delay**, drag the graph horizontally to preview a cutoff.
Release to apply the nearest supported frequency from 25 to 125 Hz. Tap
**Cutoff** for an exact value or **Off**. The graph follows the same
receiver locks as the list. When the high-pass is locked, the panel shows
the reason and keeps the selected setting. The two delay sliders use
separate alignment checks.

The [Material graph](../panel/src/ui/music.rs) adapts the logarithmic plot
idea from LIVI's [equalizer](https://github.com/f-io/LIVI/blob/7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d/native/crates/livi-base/src/eq.rs#L348-L368).
It calculates the stereo high-pass magnitude for 48 kHz PCM from 20 to
320 Hz. At the cutoff, Linkwitz-Riley gives about −6 dB and Butterworth
about −3 dB. Auto selects 24 dB per octave for this stage. With the cutoff
off, an active Bass Enhancer supplies its 40 Hz Butterworth cut. Selecting
a cutoff replaces that cut. Other effects and physical speaker response
are outside the preview.

Run `cargo test --offline --locked -p avh-panel --lib menu::music` to
check drag, cancellation and locks, and compare the plot against the
[Rust mixer's](../controls/src/dsp/cabin.rs) impulse response at every
cutoff, curve and slope.

## Navigation volume

LIVI's [vehicle volume model](https://github.com/f-io/LIVI/blob/7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d/native/crates/livi-cp/src/vehicle_state/volume.rs#L7-L28)
treats navigation, media, phone and voice assistant volume separately.
Material applies that distinction to Pioneer's verified guidance channel.
**Phone & guidance audio** shows 0–31 and a mute control for the active
CarPlay, Android Auto or AppRadio mix. Both kernel variants share the same
controller path. See [guidance volume](NATIVE-GUIDANCE.md) for the
stock handlers, readback checks and the limits on AppRadio mixing.

The [Android Auto music control](NATIVE-GUIDANCE.md#android-auto-music-level)
uses the receiver’s source level relative to FM. It leaves ordinary USB
audio, phone volume and navigation prompts separate. A change while a tap
is held cancels the adjustment, even if Android Auto reconnects before
release.
