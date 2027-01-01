# Phone projection music in the ARM lab

`avh-phone-audio` consumes raw, interleaved 48,000 Hz stereo S16_LE
on standard input. Each frame is a signed little-endian left sample
followed by the right sample. The producer supplies decoded PCM.
Phone negotiation, transport, decoding, resampling and call audio are
outside this tool.

## Build

From the repository root, point the executable script at a writable
guest directory and the extracted 8.11 tree from [stage.sh](../../stage.sh).

```sh
drivers/lts/projection/audio/build.sh "$ROOT" "$STOCK"
```

The script checks the stock library digests, reuses matching files already
in the guest, and installs missing libraries into a fresh guest. It uses
Clang, LLD and the project's ARM glibc 2.19 startup code. It installs
the ALSA-only `/bin/avh-phone-pcm`, the VM helper `/bin/avh-phone-audio`,
the private ALSA configuration, a 2,052-byte
fixture and the guest test. These libraries and the resulting guest are
for the private lab.

## Input verification

```sh
/bin/avh-phone-audio --check < /phone-audio/stereo.raw
```

This command reads through EOF without opening ALSA or ISC. The summary
for the included fixture is `mode=check frames=513 bytes=2052 fnv1a32=caf76982`.
The FNV-1a checksum covers exactly the input bytes and excludes slot padding.
Short reads are combined. Empty input, read errors and a trailing incomplete
frame fail. An invalid command returns 2.

The check also runs in ARM user emulation on a Linux build host.

```sh
qemu-arm -L "$ROOT" -E LD_LIBRARY_PATH=/lib "$ROOT/bin/avh-phone-audio" \
    --check < "$ROOT/phone-audio/stereo.raw"
```

## Emulated playback

The two opt-in commands below select only the existing
[music endpoints](../../../../linux-dap/avh_dap_alsa.c). The guest resolves
card zero by its ALSA ID `gerda0` even if VExpress has other sound cards.

| Guest command | Stock ALSA name |
| --- | --- |
| `/bin/avh-phone-audio --play android-auto < /phone-audio/stereo.raw` | `hw:0,2` |
| `/bin/avh-phone-audio --play carplay < /phone-audio/stereo.raw` | `hw:0,0` |

Playback requires the VExpress Cortex-A9 device tree, the
`avh_lts_vm=1` boot argument, the ISC and Gerda PCM modules in VM mode,
and the RAM peer at `/dev/gerda-peer0`. The program sets
`ALSA_CONFIG_PATH` itself. It rejects preloads, arbitrary PCM names and
other routes. It makes no mixer, gain or speaker mode changes.

The stock ARM ALSA library configures four 512-frame periods. Playback
starts at three periods or on drain for a short clip. The [Gerda PCM
driver](../../pcm/README.md) sends commands on ISC channel 2. The tool
checks the prepare packet, every slot and END, and supplies simulated
replies on channel 3 through the stock ISC library. Each 2,048-byte slot
is compared with the RAM peer, including silence after the last frame.
A failed write, underrun, packet error or sample mismatch fails the run.
After an interrupted stream, the next client takes the card's exclusive
ALSA open and clears stale messages on its two virtual channels.
Supply a continuous stream once playback starts.

## Guest regression

Run `/bin/sh /phone-audio/test.sh` after loading the virtual PCM and ISC
modules. `AVH-PHONE-AUDIO-PASS` checks the 513-frame input on both routes,
invalid input, route rejection, reopening after a truncated active stream,
and a 2,565-frame Android Auto pipe that crosses the ALSA buffer boundary.
The separate `--peer` process checks both short clips and all six slots of
the standalone player's pipe through the controller window.

`AVH-PHONE-XRUN-PASS` covers each route on the same open ALSA handle.
The VM helper's `--peer-xrun` mode feeds three periods into the ordinary
player, withholds new input, checks the first two slots and requires STOP.
It acknowledges STOP and supplies a different 513-frame clip. The player
uses stock `snd_pcm_recover` once on a write underrun. The peer requires
the first slot to restart at zero, followed by the padded tail and END.
The player summary counts all input bytes, including those accepted before
the deliberate underrun. The peer independently checks the actual samples.
An underrun at EOF or a failed drain is fatal.

Run `/bin/sh /phone-audio/test.sh --window` for 5.5 seconds of additional
CarPlay playback. A regular file made from 513 fixture copies lets the
peer identify and acknowledge each slot that the producer must reuse.
The peer checks 515 slots across the 1 MiB wrap, including silence after
the final stereo frame. Success requires 263,169 frames, 1,052,676 bytes,
checksum `8a966182` and `AVH-PHONE-WINDOW-PASS`. A pipe supplied to
`--peer` is limited to one window.

A separate VExpress run crossed the 1 MiB controller window with 512
copies of the fixture. It reported 262,656 frames, 1,050,624 bytes and
checksum `693c15c5`. These checks exercise the virtual music output.
No physical speaker or connected phone is involved.
