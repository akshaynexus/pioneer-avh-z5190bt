# Finding settings in Material

Material 07 (native India 8.11 controller link), Material 06 (portable ARM application), the earlier Linux workbench (05), and the browser preview share the same settings catalog. What each setting actually drives depends on the target.

## Material 07 · native controller behavior

The [receiver audit](MATERIAL-PARITY.md) covers all 65 settings pages. It distinguishes receiver controls, session preferences, and actions that open a Pioneer screen.

**Opening or resuming Material sends no sound or brightness changes.** It reads the active Custom EQ, subwoofer, balance, fader and tone settings when available. Audio edits can reach Pioneer immediately. Leaving Material does not undo them. Physical results and what Pioneer retains after reboot remain unverified.

Tap **Pioneer** for the factory interface. Tap **Material UI** on factory Home or the expanded AV grid, or hold **HOME** to return after priority screens clear. Touching Home during the boot delay is a separate bypass. See [native behavior](NATIVE.md).

### Keeping preferences across restarts

The standard controller package keeps Material preferences in memory for this boot. With the matching **Linux overlay 823 or later**, open **Display & touch → Theme & clock** or **Touch response**. The note changes when the receiver confirms persistent storage. If the note says changes last for this session, you can still use all the controls.

Material saves up to 12 **Favorites**, source tile order, theme, accent, contrast, Day colors, built-in backgrounds, clock display, date order, local time offset, keyboard layout, touch filtering and calibration. It leaves the receiver clock untouched. An active Schedule keeps its current clock offset when a saved profile arrives.

Edits are grouped after two quiet seconds. Consecutive writes wait at least five seconds after the previous confirmation. Power loss before a save completes can discard recent edits. With no writable storage or no service reply, the controller keeps working in memory and retries. A RAM-backed data partition stays session-only.

The [preference service](NATIVE.md#material-preference-service) excludes audio, speaker routing, picture banks, dimmer mode, brightness, Sunlight, PINs and pairing data. The service and controller have been tested separately in emulation. A physical restart remains unverified.

### Sound and speaker setup

* **Sound → Source levels → Android Auto** adjusts music from −4 to +4 dB relative to FM while parked. Keep the music playing and return to Material. Phone calls, navigation prompts and the full projection screen pause editing. Android Auto and ordinary USB playback share one input. The active row follows the receiver’s confirmed level.
* **Sound → More source levels → AM radio** adjusts the active AM source from −4 to +4 dB while parked. The receiver supplies the starting value. Changing bands cancels a pending adjustment. FM is fixed at 0 dB.

* **Equalizer** on the rail and **Sound → Equalizer & presets → Graphic equalizer** open the same graph. Tap a band to select it without changing gain. Drag vertically and release, or nudge **Gain** with −/+ in 2 dB steps. Use **Quick controls** to move a group together. If you edit again or tap **Undo** before Pioneer confirms the previous gains, Material waits for confirmation, then merges the edit with the latest curve. Untouched bands keep their live values.
* **Active preset** maps A to Custom1 and B to Custom2. Switching selects the preset and reads its confirmed curve without overwriting it. Edits from a factory preset first select the chosen Custom slot. **Flat** zeros all 13 bands. Choosing a curve in **Sound profiles** replaces all bands with a Material approximation. **Copy to other preset** overwrites the other curve and selects it. **Undo**, when available, reverses one tuning edit and can update Pioneer.
* **Subwoofer** on the rail controls on/off, **Crossover** (25–250 Hz), **Level** (−24 to +10 dB) and **Phase** across both presets. Turn it on to adjust them. Pioneer must confirm each 1 dB step. If you tap **Undo** mid-adjustment, Material waits for the last step before reversing. One sequence stops after 34 steps total, counting both directions.
* **Speaker setup → Crossover filters → Sub low-pass slope** shows **Unknown or unlisted** with neither choice selected when Material lacks a matching slope. To keep the current slope, adjust only **Crossover**. Material preserves any valid slope, even an unlisted one. To replace it, turn the subwoofer on and choose **12 dB/oct** or **24 dB/oct**. This keeps the current cutoff.
* Three **Speaker setup** shortcuts open **Subwoofer**. **Speaker levels → Subwoofer level** shows dB, **Crossover filters → Subwoofer cutoff & phase** shows Hz and **Time alignment → Extra sub delay** shows ms. All three show **Off** when the subwoofer is disabled. **Delay** and **Width** stay local.
* **Sound → Fader & balance** requires valid readings and Pioneer’s permission. Standard mode with rear speakers allows **Balance (Pioneer)** and **Fader (Pioneer)**. Network mode or a rear output assigned to the subwoofer allows balance only. Editing one axis preserves the other, even if it is locked outside ±15. **Center the sound** zeros both axes, including out-of-range values. **Center balance** leaves the fader alone. Both actions also reset **Listening position (local)** and **Stereo ambience (local)**.
* **Sound → Bass, loudness & tone** offers **Bass boost** (levels 0–6), **Loudness** (Off, Low, Mid, High), **Auto level control** and **Sound Retriever** (each Off, Mode 1 or Mode 2). **Unavailable** means the row lacks a valid live reading. **Locked by Pioneer** means the receiver is blocking edits. Each explicit change requests only that setting. **Preamp (local)** stays in this session.
* If Pioneer confirms one **Bass boost** change while you hold **+** again, release to request the next step. If Material detects a lock on tone, fader or balance during a press, release and try again once the control is available. The interrupted press won’t send a change.
* **Sound → Save & load sound** keeps one session copy. **Load saved sound** and **Restore initial sound** can send a full EQ curve and subwoofer changes. So can **Reset speaker tuning** and **Restore all preferences** under **System → Restore settings**. Loading applies a slope only if both the saved and current slopes are known. Resets leave an unknown or unlisted slope alone. These actions preserve Pioneer’s tone, balance, fader and edit restrictions. They cannot factory-reset the unit. See [native audio controls](NATIVE-AUDIO.md).

### Display, dimmer and clock

The default appearance is **Dark** with Day at 48/48 and Night at 14/48. **Display & touch → Theme & clock → Appearance** controls the palette independently. The Home sun/moon button overrides **Follow dimmer**.

1. Open **Display** on the rail. Select **Day** or **Night** and adjust each level. Either button selects **Manual**. Brightness edits request a new level from Pioneer. **Sunlight** temporarily requests 48 with a light, high-contrast palette. **Exit sunlight** restores your choices. Night mode or a Night illumination report disables Sunlight.
2. Under **Display & touch → Brightness & dimmer → Dimmer trigger**, choose **Headlights** to follow Pioneer’s reported Day/Night mode or **Schedule** to follow Material time. Give **Night starts** and **Day starts** different times. Selecting either trigger requests the current level. Reselect it after returning from Pioneer to resume automatic requests.
3. Open **System → Date & time → Set date and time**. Adjust the local offset, then choose **Review → Keep local** or [**Set receiver**](LIGHT.md#setting-receiver-time) while parked. **Use receiver clock** clears the offset. An invalid clock or a minute that stays unchanged for over 90 seconds pauses scheduling without changing brightness.

**Set maximum** selects Manual Day and requests Pioneer’s highest stock step, **48/48**, even when the slider already shows 48. **Backlight request** shows Material’s target. **Reported backlight** shows Pioneer’s live drive duty or **No readback** if unavailable. Material cannot force a higher output or change the panel refresh rate, which remains unknown.

The simulated **Thermal limit · 60%** example shows a cap on backlight drive duty. Panel luminance is unmeasured. The AVH-Z5190BT reference table allows 100% in all eight [thermal zones](LIGHT.md). Pioneer retains control of the active limit.

The label appears only after the dimmer has initialized and the brightness ramp has stopped. Stable readings must show that Pioneer’s cached request exceeds the active cap and that both the clamped target and live duty equal that cap. A lower reading alone never triggers the label. If the limit ends or the readings become unavailable or inconsistent, the next report clears it. Reports wait while a touch is held or a frame awaits display. Leaving Material clears the readings.

**Picture by source** keeps picture adjustments local. Editing or clearing the active source’s **Dimmer** override or resetting display preferences can request a brightness change from Pioneer.

### Sources and phone projection

On **Phone**, open [**Phone & guidance audio**](NATIVE-GUIDANCE.md) to change the receiver's prompt volume for CarPlay or Android Auto. During an active AppRadio mix, the same controls adjust app audio. Each step or mute change waits for the receiver's reply. Other sources keep their existing master volume.

Select **Bluetooth**, **Radio**, **USB**, **Disc** or **AUX** on Sources. Material follows the active input and displays the available transport controls. AUX playback stays on the attached device. If the AV input is available, **AV** at the top of Sources selects it and **Open video in Pioneer** shows the [picture](NATIVE-VIDEO.md#composite-av). [Radio](NATIVE-RADIO.md) supports preset recall, hold to store, Best Stations Memory and FM program type search. A search that finds nothing says **No other station found**.

**Settings → Steering wheel** (also reachable directly from the top bar on **Settings**) shows volume, mute, playback and tuning feedback. On Material screens, Left and Right skip tracks or seek radio stations once per press. Volume, mute and other buttons retain their Pioneer behavior. Park with the parking brake applied and open [**Wheel setup**](NATIVE-INPUTS.md#steering-volume-and-setup) to switch the steering connection (**With adapter**, **Direct 1**, **Direct 2**) or press any direct wheel button (including unassigned keys) and assign **Volume down**, **Volume up**, or any of the 14 functions directly inside Material with a two-second hold. For an overview of all learned direct keys, open [**Button assignments**](NATIVE-INPUTS.md#steering-button-assignments).

**Phone & Bluetooth** lets you change the [Bluetooth PIN](NATIVE-PAIRING.md) while parked. Enter it twice and confirm. Start pairing on your phone and tap **Pair** in Material if both show the same code. Material shows **Answer**, **Decline** and **Hang up** for a single hands-free call when it owns the screen. If the phone or call changes, release and tap again. Pioneer retains priority for its own call windows.

**Phone & Bluetooth → Phone projection** reports USB status. Tap **Apple CarPlay** or **Android Auto** here or on **Sources** to [open an existing, permitted wired session](SOURCE-ROUTING.md). If the connected status screen remains visible, tap **Open USB session** to retry.

**Wi-Fi** opens receiver diagnostics. **USB** opens phone setup. The stock Linux 820 image reports **USB only**. A higher version alone leaves Wi-Fi status unknown. A detected adapter still needs a working driver and network. **Available** means the receiver can begin pairing. **Phone connected** confirms a network link. The message changes from **Waiting for projection** to **Wireless projection active** only on a matching app confirmation. A missing status feed appears as **Status unknown**. The display controller on physical hardware still lacks a verified wireless status feed. See [wireless limits](NATIVE-WIRELESS.md).

**Spatial audio → Listening presets** applies stereo EQ and tone settings across sources. Choose **Off** to bypass the preset. **Phone audio** lists the supported formats for Apple CarPlay, Android Auto and Bluetooth. A phone’s Atmos badge cannot confirm Atmos decoding on the receiver.

On builds with the optional Linux stereo processor (Linux 821 or later), **Intelligent EQ** sends the selected preset to that processor. The menu order is **Off**, **Detailed**, **Balanced**, **Warm**. Their [processor IDs](../linux-dap/avh_dap_cfg.h) are 0, 5, 1 and 2 respectively. Stock Linux 820 skips this command.

**Spatial audio → Crossover & delay** adjusts music on the Linux 822 stereo processor. Start with both delays at zero and the high-pass off. If full-range speakers rattle on low notes, try 40 Hz with Linkwitz-Riley and Auto. Compare at the same volume before increasing the cutoff. The stereo filter requires both Pioneer high-pass switches and the subwoofer off. For a separate subwoofer, use Pioneer’s speaker filters. Changing a delay moves that side of the stereo image later in 0.1 ms steps. Pioneer time alignment takes priority. [See the audio routing and lock conditions](NATIVE-AUDIO.md#stereo-processing-on-linux).

### Other settings by category

See the [complete settings inventory](MATERIAL-PARITY.md#settings-inventory) for receiver support and limits by category. **Sound → Playback volume** follows receiver volume and mute. Source trim applies to the active input only.

**USB → Files** and **Disc → Track list** let you open folders, page through results and select tracks. The [browser](NATIVE-FILES.md) supports ordinary USB audio, audio CDs and eligible data discs. For photos or video use [**Screen fit**](NATIVE-VIDEO.md#screen-fit) on either **Display & touch → Screen format** or **Video & DVD → Photos & screen fit**.

**Sources & radio → MIXTRAX** has ten editable effects. Play or pause USB music, choose an effect and wait for its check mark. **Save custom** stores confirmed choices. For the physical buttons, tap **Memo** to recall or hold for two seconds to save a Custom color. See [receiver settings](NATIVE-INPUTS.md).

**Speaker setup → Time alignment** lets you select a front seat and adjust [speaker distances](TIME-ALIGNMENT.md) in 2.5 cm steps. Wait for the reading to change. For Auto EQ, park, apply the brake, switch the source off and connect the measurement mic. Review the setup in Material. Confirm the seat and control the measurement in Pioneer.

**Camera** controls the input, polarity, video format and guide visibility. Live video uses the factory camera screen. Reverse takes priority. The guide layout is an illustration.

**System → System information → Firmware update** shows readiness and a review screen. **Open System Information** opens Pioneer’s System Information after the brake and Source OFF checks pass. You can return without starting an update. The Pioneer updater owns USB validation and installation. Keep engineering candidates off USB.

## Material 06, browser preview, and earlier Linux workbench (05)

[Browse every settings page from the Material 06 ARM build](receiver/README.md#every-settings-page). In Material 06, the browser preview, and the earlier Linux workbench (05), preferences are saved in a portable JSON profile (or browser export) with no Pioneer controller service calls:

* **Theme & Display**: New profiles start in Dark mode at full daytime request (`48` of `48`). Change palette under **Settings → Display & touch → Theme & clock → Appearance** or via the Home sun/moon toggle (which overrides Follow dimmer without changing brightness). Hardware duty and refresh appear only when a host/board caller reports them; **Sunlight** exits back to saved choices and never saves itself.
* **Local sound & Atmos clips**: Under **Settings → Spatial audio → JOC speaker render**, Material 06 accepts already decoded 5.1 or 5.1.4 PCM channels via its audio API, while the earlier Linux workbench (`avh-audio`) decodes local raw E-AC-3 JOC clips (`Auto · JOC` or `Off · stereo`, 5.1.4 or 5.1 before starting the next track, with live Center, Surrounds, and Height mix trims). **Stereo soundstage** adjusts width, ambience, rear delay, and seat locally (`Reset soundstage` restores defaults); a stereo mix has no Atmos objects to recover. The browser previews settings and auditions stereo only. See [INSTALL.md](INSTALL.md) and [ENGINEERING.md](ENGINEERING.md).
* **Shortcuts & organization**: Drag a band on the Material 06 EQ curve and release for one session undo step, compare or copy presets A and B under **Sound → Equalizer & presets**, star up to 12 pages into **Settings → Favorites**, and reorder Home source tiles with **Edit**.

## Cross-reference

The [Pioneer India owner’s manual](https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf) uses printed page numbers. The table groups the shared settings pages. The catalog contains 293 rows including links, status and repeated controls. Favorites and the main rail shortcuts are separate. See **Material 07 · native controller behavior** above for which controls invoke Pioneer 8.11 stock services.

Preferences can be edited even when a source is disconnected, while receiver-only status rows stay read-only. Neither profiles nor browser exports store a Bluetooth PIN, Apple account, or DVD lock code.

| Manual pages | Under Settings | Pages in the redesign | What you can use |
| --- | --- | --- | --- |
| 37 | Sound | Equalizer & presets | 13 bands, two editable presets, curve selection, copy and session undo. The included curves are approximations. |
| 37–39 | Sound | Fader & balance · Bass, loudness & tone | Balance, fade, seat, bass and level controls affect the local mixer. Processing is independent of Pioneer’s DSP. |
| 38 | Sound | Source levels · More source levels | Source offsets use FM as the reference. Physical source selection requires the receiver. |
| 38 | Sound | Save & load sound | Save and recall one complete sound setup locally. Auto EQ results require microphone integration. |
| 16, 44–46 | Sound | Playback volume | Media gain and mute affect local playback. Phone guidance depends on a connected receiver. |
| Added | Spatial audio | Stereo effects · Listening presets · Stereo soundstage · Phone audio · Crossover & delay | Apply a stereo preset, adjust the soundstage, tune filters and check phone input capabilities. |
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

All targets read `state/pages.json`. The Rust coverage test (`state/src/catalog.rs`) verifies every page against `state/coverage.json`, rejecting missing, duplicated, or renamed entries. Native tests exercise navigation and touch hitboxes across 65 pages and 79 option lists. The browser checks cover widths from 840 down to 360 pixels. Physical hardware behavior still requires bench testing on a receiver.
