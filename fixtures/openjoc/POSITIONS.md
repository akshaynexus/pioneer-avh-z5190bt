# JOC speaker position fixtures

`left.ec3` and `right.ec3` are synthetic test signals generated locally with
[OpenJOC v0.23.0's openjoc-ffmpeg test helpers](https://github.com/chyinan/OpenJOC/blob/de203ad22c22a11e19aa8d99c2a20a1f8711baf9/crates/openjoc-ffmpeg/src/lib.rs)
under the [Apache 2.0 license](LICENSE). They contain no recorded, commercial
or OEM audio. They are deliberately quiet. Check samples digitally.

Each file is one 8,192-byte access unit from a modified
`standard_idx234_access_unit(3, 1)` generator. The independent five-channel
frame uses initial exponent 13 for the five bed channels, retaining zero bit
allocation for those bands. The dependent frame uses the original 15-row
JOC payload. In `common_profile_oamd`, keep the leading LFE and slots 6–15
inactive. Make slots 1–5 active, with one update at sample zero, zero ramp,
0 dB gain, default priority and room-anchored points at y = z = 0. Use the
continued element size encoding from `active_object_oamd`. Only the five
horizontal coordinates differ, x = 0 for left and x = 62 for right.

To reproduce the continuous downmix-index-3 benchmark, generate consecutive
units with sequence counts 1 through 32. For this exact fixture only, the
10-bit sequence count occupies bits 5–14 of the big-endian word at byte
8098. The following creates the same input without building the generator.

```python
from pathlib import Path
unit = bytearray(Path("fixtures/openjoc/left.ec3").read_bytes())
with open("continuous.ec3", "xb") as stream:
    for n in range(1, 33):
        unit[8098:8100] = (0x8017 | (n << 5)).to_bytes(2, "big")
        stream.write(unit)
```

Repeating a single unit without incrementing the count resets the reconstruction
timeline. Such input is useful for testing short output rejection and invalid
for measuring sustained throughput.
