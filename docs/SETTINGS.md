# Finding settings in Material

[Browse every settings page from the Material 06 ARM build](receiver/README.md#every-settings-page). The same menu catalog is used by the previous Linux workbench and browser. The freestanding build adds source controls and reports actual capabilities separately.

In the receiver app, **Display → Sunlight** temporarily uses high contrast, a light palette and the highest daytime request. Exit returns to the saved choices. Sunlight is unavailable during the night profile or when headlights are reported on. The display shows hardware feedback only if the owner provides it. A source’s playback controls appear after its service reports support.

**New profiles use Dark at full daytime brightness.** Change the palette under **Settings → Display & touch → Theme & clock → Appearance**. Follow dimmer switches between the light and dark palettes. The sun or moon on Home switches between light and dark colors. This leaves brightness unchanged and overrides Follow dimmer. Open **Display** to choose Day or Night and adjust its brightness. The default daylight request is 48 of 48. The physical backlight has not been measured.

## Start with sound

1. Open **Settings → Spatial audio → Dolby Atmos**. In Material 06 select Multichannel for already decoded speaker PCM, or stereo for two channels. In the separate Linux player select Auto · JOC for a local raw E-AC-3 JOC file, or Off · stereo for conventional playback. Select a 5.1.4 or 5.1 render before starting the next track. Adjust Center and Surrounds while listening. Height mix applies to 5.1.4.
2. Open **Stereo soundstage** for width, ambience, rear delay and seat. Reset soundstage returns those four controls to their defaults. **Audio formats** describes the available paths. A stereo source has no Atmos objects to recover.
3. Use the **Equalizer** and **Subwoofer** rail shortcuts. In Material 06 drag a frequency up or down, then release for a single undo step. Under **Sound → Equalizer & presets**, compare presets A and B. Copy replaces the other preset, including its bass settings, and selects it. Undo works within the current session. Use **Save & load sound** to keep a full tuning setup for later recall.
4. Tap a star to pin a detailed page. Reopen it under **Settings → Favorites**. Up to 12 pages fit. Reorder the main sources with **Edit** on the home screen.

The Linux ARM player and the desktop command-line tool render local JOC files. The freestanding controller accepts previously decoded 5.1 and 5.1.4 channels. The browser exports the same preferences and auditions stereo. The desktop sends the cabin mix to two speakers. The physical amplifier and Apple Music over CarPlay and Android Auto remain unverified. See [how to play a local file](INSTALL.md) and [the audio path](ENGINEERING.md).

## Cross-reference

The [Pioneer India owner’s manual](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf) uses printed page numbers. The table groups the documented settings by their new locations. It covers all 61 detailed pages, with 72 choice lists and 273 rows including links, status and repeated controls. Favorites and the main shortcuts are separate.

A saved preference can be edited and recalled even when a source is disconnected. Device status and operations that require a receiver stay read-only. There is no claim of equivalent factory behavior, identical DSP curves or coverage of undocumented service functions. Neither the profile nor the browser export holds a Bluetooth PIN, an Apple account or a DVD lock code.

| Manual pages | Under Settings | Pages in the redesign | What you can use |
| --- | --- | --- | --- |
| 37 | Sound | Equalizer & presets | 13 bands, two editable presets, curve selection, copy and session undo. The included curves are approximations. |
| 37–39 | Sound | Fader & balance · Bass, loudness & tone | Balance, fade, seat, bass and level controls affect the local mixer. Processing is independent of Pioneer’s DSP. |
| 38 | Sound | Source levels · More source levels | Source offsets use FM as the reference. Physical source selection requires the receiver. |
| 38 | Sound | Save & load sound | Save and recall one complete sound setup locally. Auto EQ results require microphone integration. |
| 16, 44–46 | Sound | Playback volume | Media gain and mute affect local playback. Phone guidance depends on a connected receiver. |
| Added | Spatial audio | Dolby Atmos · Stereo soundstage · Audio formats | Choose the speaker layout and adjust channel trims, stereo width, ambience and rear delay. Formats describes the signal path. |
| 38–40 | Speaker setup | Speaker levels · Time alignment · Speaker distances · Calculated delays · Crossover filters | Adjust levels, crossover and time alignment for local 4.1. The Subwoofer shortcut provides level, polarity, cutoff and bypass. |
| 38–40 | Speaker setup | Auto EQ & time alignment · Auto EQ & measurement | Select measurement position or tune manually. No microphone run or Auto EQ result is simulated. |
| 8, 33, 37–40 | Speaker setup | Output & muting · Network crossover | Store speaker mode, crossover targets and mute preferences. The local monitor uses the standard cabin mix. Network wiring and amplifier routing require the unit. |
| 35–36 | Display & touch | Brightness & dimmer · Picture adjustment · Picture by source | Day and night levels, light trigger, timer, contrast and source picture banks. The UI previews the settings. Physical backlight control needs the board. |
| 28, 37 | Display & touch | Theme & clock · Key illumination · Background & clock | Set appearance, accent, clock, illumination colors and backgrounds. Home can display a local image. Real key LEDs require the unit. |
| 35, 43 | Display & touch | Touch response · Screen format | Adjust tap filtering, calibrate and select video fit. Physical panel refresh is unknown. |
| 44–46 | Phone & Bluetooth | Phone projection | Driver side, Android Auto launch preference and the two projection entry points. A real phone link is unavailable in the guest. |
| 10–11 | Phone & Bluetooth | Bluetooth devices · Device connections · Pairing & PIN · Bluetooth memory · Device information | Store connection preferences and inspect status. Discovery, registration, PIN and clearing memory require the Bluetooth service. |
| 11–13, 16, 44–46 | Phone & Bluetooth | Phone calls · Phone & guidance audio | Store call, contact order, ringtone, voice, navigation and AppRadio preferences. Real calls and interrupts need the receiver. |
| 13, 15, 33 | Sources & radio | Input & output | Choose source availability, USB MTP and inputs. Physical switching and external AV depend on the receiver. |
| 20–21 | Sources & radio | Radio tuning · RDS & interrupts · Alerts & audio · Tuner & station memory | Store tuning steps, local sensitivity, RDS, alerts, program type and band. Scanning and station memory need the tuner. |
| 32 | Sources & radio | MIXTRAX · Flash pattern | Store MIXTRAX playback, effects and illumination choices. The Pioneer effects engine is unavailable. |
| 33–34, 42 | Camera | Rear camera · Parking guide layout · Camera view | Set polarity, video and guide preferences. The guide mock-up cannot calibrate a real camera. |
| 42 | Video & DVD | Video signal | Select video standards for each input. Physical signal detection needs the receiver. |
| 40–41 | Video & DVD | DVD playback · DVD languages · Parental controls · DVD language codes | Disc preferences, aspect, languages and numeric codes. Child-lock PIN and enforcement stay on the receiver. |
| 41, 43 | Video & DVD | Photos & screen fit | Choose slide timing and image fit for the receiver. |
| 33–35, 44–46 | System | System preferences · Keyboard language · Steering wheel · Steering controls | Beep, demonstration, keyboard, driver position and steering preferences. Button learning requires the steering interface. |
| 35 | System | Restore settings | Reset local sound, display or the complete local profile. This cannot erase a physical receiver. |
| 36–37 | System | System information · Licenses · Firmware update | Inspect build provenance, credits and availability. Update status distinguishes the India base from the unread vehicle firmware. |
| 43 | System | Date & time · Set date and time | Set date, time, clock format and visibility, or follow the current system clock. |

## How coverage is checked

Both interfaces read `state/pages.json`. The coverage test compares every page with `state/coverage.json` and this table. It rejects a missing, duplicated or renamed page. The native tests exercise navigation and touch regions. The offline browser tests check the same pages and lists at widths of 840, 728, 600, 475 and 360 pixels. At 840 and 360 pixels the option test selects 339 choices, checks 36 switches and 53 sliders and opens all 12 favorite slots. Those checks establish software coverage. A camera feed, tuner, phone link, actual amplifier outputs and the updater still need hardware tests.
