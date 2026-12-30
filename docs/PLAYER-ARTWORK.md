# Now Playing artwork

Run the Rust player with your own local PNG from the repository root.

```sh
cargo run --release --locked -p avh-panel --example player_cover -- cover.png player.png "Song title" "Artist"
```

Append `light`, `usb` or `thumb` to change the theme, select USB playback or
preview the compact artwork encoding. Use `home`, `eq` or `settings` to
inspect the same album palette on another screen. The `focus` option writes
the final image and time-stamped PNG frames of the cover transition.
The example supplies the playback
time, duration and capabilities. Keep personal artwork and exports outside
the source tree.

For an ARM capture, run the compact harness used by the
`native-compact-stress` build target with
`target/release/examples/compact_stress <harness-elf> --cover cover.png player.png "Song title" "Artist"`.
The harness sends the packed pixels to the ARM application and reads its
actual framebuffer under QEMU.

## Album colors and motion

The player upscales a smoothed 6 × 6 color sample of the cover behind
the player. The artwork comes into focus as the background gains color.
The title and controls stay sharp throughout. The current track's colors
also apply to the navigation rail, Home tile backgrounds, selection badges,
EQ and settings. Each Home source icon keeps its own colors as tracks change.
Changing sources, losing the cover or ending the session restores the saved palette.
Sunlight and high contrast keep their own colors and skip the blur.
See [Mac Now Playing](CONTROLLER-VM.md#mac-now-playing) for a live VM preview.

## Receiver integration

The current stock Bluetooth and USB status readers provide metadata.
They have no verified cover byte source. Until a media provider supplies
an image, the player uses a record illustration and the user's theme.
The harness supplies art independently of the radio.

The optional `material_cover` call in [material_home.h](../panel/port/material_home.h)
follows an accepted `material_playback` report. Pass its focus, session and
item together with the decoded 224 × 224 image packed into 25,088 bytes.
The [host encoder](../panel/src/artwork/encode.rs) shows the block
format. No full image decode is needed on the controller. The player
discards late or stale images and clears the cover on a track or session
change. The original 256-byte metadata record stays compatible.

The player selects a primary and a supporting hue by chroma and population.
The primary hue colors buttons, selected states and tracks together. The
supporting hue tints backgrounds, dividers and neutral text.
The [palette generator](../panel/tools/player-colors.cjs) precomputes 24
light and dark Tonal Spot pairs with Google's
[Material Color Utilities](https://github.com/material-foundation/material-color-utilities).
The controller uses the checked-in table and needs no JavaScript runtime.
Neutral images keep the user palette. High-contrast mode takes priority
over artwork colors.
