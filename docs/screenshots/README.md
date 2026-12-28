# Pioneer and Material side by side

For the new freestanding application see [all 90 Material 06 captures](../receiver/README.md).

[Project home](../../README.md) · [Settings map](../SETTINGS.md) · [Run the interface](../INSTALL.md) · [Install and restore on the bench](../RESTORE.md)

The three images on the left are Pioneer reference images. The right column shows Material 05 running on the virtual ARM receiver. Select any image to inspect it at full size. The 22 Material images in this gallery all use the 840 × 480 panel layout.

## Before and after

| Pioneer | Material 05 |
| --- | --- |
| **Home** | **Sources** |
| ![Pioneer product image showing playback, album artwork, a clock and the source bar](pioneer/home.png) | ![Material Home with six large source buttons and a vertical navigation rail](material/home.png) |
| The source bar sits below playback information. | Large source targets fill the main area. Equalizer, Subwoofer, Display and Settings stay on the left as you move between pages. |
| **System menu** | **Settings** |
| ![Pioneer settings tabs and scrolling System list](pioneer/system.png) | ![Two columns of named settings groups with subtitles and Favorites](material/settings.png) |
| Icon tabs lead to a scrolling list of settings. | Nine named groups organize 61 detailed pages. Pin up to 12 frequently used pages to Favorites. |
| **System information menu** | **System information** |
| ![Original Firmware Information, Firmware Update and Licence rows](pioneer/information.png) | ![Model, 8.11 reference, Material build and unverified update status on one page](material/information.png) |
| A separate menu entry opens Firmware Information. | The model, reference firmware and UI build appear together. The update entry states its verification status. The installed version on a physical receiver is unknown. |

The original Home image comes from the [AVH-Z5190BT product page](https://pioneer-india.in/consumer/display-audio-solutions/car-stereos/avh-z5190bt/) ([original PNG](https://pioneer-india.in/media/product-category/car/avh-z5190bt/avh_z5190bt_1.png)). Both System images are the original figures from [Pioneer India’s update guide, page 2](https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf#page=2). These three references illustrate the existing interface. Pioneer and other respective owners retain their rights. No photo or firmware dump from a customer's vehicle appears in this gallery.

## Sound and display in the ARM guest

The following frames came from the same running interface as the right column above. The test opens Sound, pins a page, adjusts EQ, then enables the subwoofer and raises its level one step.

| Sound settings | Pinned equalizer and presets |
| --- | --- |
| ![Sound menus for EQ, tone, balance, levels and saved settings](material/sound.png) | ![Equalizer and presets with the Favorites star selected](material/presets.png) |
| **Quick EQ after a drag** | **Subwoofer enabled** |
| ![Frequency curve above the quick bass, midrange and treble controls](material/equalizer.png) | ![Enabled subwoofer crossover, level, delay, width and phase controls](material/subwoofer.png) |
| **Separate day and night levels** | **Theme and clock** |
| ![Brightness controls with daytime at the maximum requested level](material/display.png) | ![Theme and clock options in the Material design](material/theme.png) |

A fresh profile opens in dark mode. The daylight value is a software request. These captures cannot establish the panel's actual luminance, refresh rate or touch sensitivity.

## Spatial audio in the ARM guest

| Spatial audio | Local Dolby Atmos controls |
| --- | --- |
| ![Spatial audio choices for Atmos, stereo and formats](material/spatial.png) | ![Local JOC playback mode, layout and speaker trims](material/atmos.png) |
| **Stereo soundstage** | **Audio formats** |
| ![Stereo width, ambience and rear delay adjustments](material/stereo.png) | ![Available audio input, speaker mix and stereo monitor paths](material/formats.png) |

The experimental local E-AC-3 JOC path renders a speaker mix that you can monitor in stereo. The test uses a local file. It establishes neither Apple Music Atmos delivery through CarPlay or Android Auto nor the receiver's physical speaker routing.

## Detailed settings rendered by the Rust panel

These nine images use the native renderer with controlled settings. They show additional menus outside the recorded guest session. Hardware-dependent controls still need their vehicle connections.

| Individual EQ bands | Save and load sound |
| --- | --- |
| ![Fine equalizer view for selecting one of thirteen frequency bands](panel/bands.png) | ![Save and load the current speaker settings, presets and spatial mix](panel/profiles.png) |
| **Crossovers** | **Speaker distances** |
| ![Front and rear crossover filter controls](panel/filters.png) | ![Speaker distances in centimetres from the listening position](panel/distances.png) |
| **Time alignment** | **Key illumination** |
| ![Timing correction and delay options](panel/timing.png) | ![Local preview of a custom physical key color](panel/keys.png) |
| **Brightness and dimmer** | **Touch response** |
| ![Dimmer selection and scheduling controls](panel/brightness.png) | ![Software touch tolerances and gesture controls](panel/touch.png) |

### Parking guides

![Parking guide layout preview with adjustable guide geometry](panel/guide.png)

This illustration has no live camera feed. It cannot be used for parking.

## Reproduce the images

Run the [full build](../BUILD.md) from the source root, then verify the captures.

```sh
./build.sh release
tools/screenshots.sh --check
```

The [viewer test](https://github.com/akshaynexus/pioneer-avh-z5190bt/blob/main/viewer/src/main.rs) captures UYVY frames supplied by the booted service through Pioneer’s media libraries. [The launcher](https://github.com/akshaynexus/pioneer-avh-z5190bt/blob/main/tools/run-boot.sh) converts them to PNG in `out/boot/`. [The panel](https://github.com/akshaynexus/pioneer-avh-z5190bt/blob/main/panel/src/main.rs) writes its own PNGs to `out/panel/`. After intentional design changes, inspect both sets, run `tools/screenshots.sh --update` and review the resulting Git diff. The script verifies the [reference checksums](pioneer/SHA256SUMS) and leaves the original Pioneer images untouched.
