# Material 06 on ARM

These are the **94 images returned by the compiled ARM application** through its board interface. Each capture is 840 × 480. The task handles taps, swipes, settings and rendering. An independent test caller supplies the clock, memory, display access and sample playback events. The actual receiver has yet to run this code.

## Before and after

| Pioneer reference | Material 06 application |
| --- | --- |
| ![Pioneer source screen](../screenshots/pioneer/home.png) | ![Dark Home with a navigation rail and six source targets](home.png) |
| ![Pioneer System menu](../screenshots/pioneer/system.png) | ![Settings with nine categories and Favorites](settings.png) |
| ![Pioneer information menu](../screenshots/pioneer/information.png) | ![Application and reference information](settings/info.png) |

The Pioneer images are credited in the [original comparison gallery](../screenshots/README.md). They come from the [product page](https://pioneer-india.in/consumer/display-audio-solutions/car-stereos/avh-z5190bt/) and [Pioneer’s instructions](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf#page=2).

## Sound and display

| Quick tuning | Fine tuning |
| --- | --- |
| ![Three wide EQ controls](equalizer.png) | ![The 125 Hz control after a vertical drag](bands.png) |
| ![Subwoofer frequency and level](subwoofer.png) | ![Spatial trims for decoded channels](settings/atmos.png) |
| ![Display controls with independent day and night modes](display.png) | ![Temporary high-contrast Sunlight mode](sunlight.png) |

Drag a band or select it and use the gain controls. One drag makes one undo step. The **Sunlight** button temporarily uses the maximum day request, a white background and high contrast. This tests the app’s color and control behavior. Actual backlight and refresh still require measurements from the display owner.

## Sources

The test caller supplies fictional track names and station numbers. The player waits for reported capabilities before it offers playback or tuning actions. The two projection screens show an unavailable receiver service. No phone, station or vehicle connection is implied.

| Bluetooth audio | USB audio |
| --- | --- |
| ![Bluetooth test track with playback and seek controls](bluetooth.png) | ![Paused USB test track](usb.png) |
| **FM** | **AM** |
| ![FM station and six presets](radio.png) | ![AM station with one empty preset](am.png) |

[Seek preview](seek.png) · [AUX](aux.png) · [Apple CarPlay](carplay.png) · [Android Auto](android-auto.png)

Open the disconnected views for [Bluetooth](bluetooth-offline.png), [radio](radio-offline.png), [USB](usb-offline.png) and [AUX](aux-offline.png).

## Every settings page

The [main settings screen](settings.png) leads to nine groups. Tap the star on a detail page to pin it to [Favorites](favorites.png). The app records settings locally. The [manual cross-reference](../SETTINGS.md) describes which functions need hardware.

| Group | Detailed pages |
| --- | --- |
| [Sound](settings/group-sound.png) | [Equalizer & presets](settings/eq.png) · [Fader & balance](settings/stage.png) · [Bass, loudness & tone](settings/tone.png) · [Source levels](settings/sources.png) · [Save & load sound](settings/profiles.png) · [More source levels](settings/other_levels.png) · [Playback volume](settings/volume.png) |
| [Spatial audio](settings/group-spatial.png) | [Dolby Atmos](settings/atmos.png) · [JOC speaker render](settings/joc_render.png) · [Stereo soundstage](settings/stereo.png) · [Audio formats](settings/formats.png) · [Crossover & delay](settings/music_filters.png) |
| [Speaker setup](settings/group-tuning.png) | [Speaker levels](settings/speakers.png) · [Time alignment](settings/timing.png) · [Speaker distances](settings/distances.png) · [Calculated delays](settings/delayview.png) · [Auto EQ & time alignment](settings/measure.png) · [Crossover filters](settings/filters.png) · [Output & muting](settings/speaker_output.png) · [Auto EQ & measurement](settings/autoeq.png) · [Network crossover](settings/network.png) |
| [Display & touch](settings/group-visual.png) | [Brightness & dimmer](settings/brightness.png) · [Picture adjustment](settings/picture.png) · [Picture by source](settings/source_picture.png) · [Theme & clock](settings/theme.png) · [Touch response](settings/touch.png) · [Screen format](settings/screen.png) · [Key illumination](settings/keys.png) · [Background & clock](settings/wallpaper.png) |
| [Phone & Bluetooth](settings/group-phones.png) | [Phone projection](settings/projection.png) · [Bluetooth devices](settings/bluetooth.png) · [Phone calls](settings/calls.png) · [Device information](settings/device.png) · [Device connections](settings/paired.png) · [Pairing & PIN](settings/pairing.png) · [Bluetooth memory](settings/bt_clear.png) · [Phone & guidance audio](settings/guidance.png) |
| [Sources & radio](settings/group-sources.png) | [Input & output](settings/input.png) · [Radio tuning](settings/radio.png) · [RDS & interrupts](settings/rds.png) · [MIXTRAX](settings/mix.png) · [Flash pattern](settings/flash.png) · [Alerts & audio](settings/interrupt.png) · [Tuner & station memory](settings/stations.png) |
| [Camera](settings/group-camera.png) | [Rear camera](settings/rear.png) · [Parking guide layout](settings/guide.png) · [Camera view](settings/camera_view.png) |
| [Video & DVD](settings/group-video.png) | [Video signal](settings/signal.png) · [DVD playback](settings/dvd.png) · [DVD languages](settings/languages.png) · [Photos & screen fit](settings/photos.png) · [Parental controls](settings/parent.png) · [DVD language codes](settings/codes.png) |
| [System](settings/group-system.png) | [System preferences](settings/general.png) · [Steering wheel](settings/wheel.png) · [System information](settings/info.png) · [Licenses](settings/licence.png) · [Restore settings](settings/reset.png) · [Date & time](settings/date_time.png) · [Set date and time](settings/set_clock.png) · [Firmware update](settings/update.png) · [Keyboard language](settings/keyboard_lang.png) · [Steering controls](settings/wheel_learn.png) · [Hardware & radio test](settings/diagnostics.png) · [Debug log](settings/debug_log.png) |

## Reproduce the captures

Run `./build.sh receiver` from the repository root. The build compares the generated images to every PNG here. See [the ARM integration guide](../RECEIVER.md), [C test caller](../../panel/tests/receiver_link.c) and [coordinate and capture program](../../panel/examples/receiver_capture.rs).
