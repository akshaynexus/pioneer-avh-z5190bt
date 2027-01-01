# SPDX-License-Identifier: LGPL-2.1-or-later
"""Host-only packet boundaries, independent pixel reference and paired results."""
import csv
from fractions import Fraction
import hashlib
import json
from pathlib import Path
import re
import statistics
import struct
import subprocess
import sys
import zlib

WIDTH = 840
HEIGHT = 480
RATE = 60
FRAMES = 120
BUDGET_US = FRAMES * 1_000_000 // RATE


def require(condition, message):
    if not condition:
        raise ValueError(message)


def probe(path, entries):
    return json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-threads", "1", "-select_streams", "v:0",
        "-show_entries", entries, "-of", "json", path,
    ]))


def panel(frame):
    """Independent limited-range BT.601 conversion for the Linux 6 virtual FB."""
    luma = WIDTH * HEIGHT
    output = bytearray(luma * 2)
    for y in range(HEIGHT):
        for x in range(WIDTH):
            i = y * WIDTH + x
            chroma = luma + (y // 2) * (WIDTH // 2) + x // 2
            level = 298 * (frame[i] - 16)
            u = frame[chroma] - 128
            v = frame[chroma + luma // 4] - 128
            r = min(255, max(0, (level + 409 * v + 128) >> 8))
            g = min(255, max(0, (level - 100 * u - 208 * v + 128) >> 8))
            b = min(255, max(0, (level + 516 * u + 128) >> 8))
            pixel = (r >> 3) | ((g >> 2) << 5) | ((b >> 3) << 11)
            struct.pack_into("<H", output, 2 * i, pixel)
    return output


def reference(clip):
    frame_bytes = WIDTH * HEIGHT * 3 // 2
    checksum = 1
    unique = set()
    with subprocess.Popen([
        "ffmpeg", "-nostdin", "-v", "error", "-threads", "1", "-i", clip,
        "-pix_fmt", "yuv420p", "-fps_mode", "passthrough", "-f", "rawvideo", "-",
    ], stdout=subprocess.PIPE) as decoder:
        for index in range(FRAMES):
            frame = decoder.stdout.read(frame_bytes)
            require(len(frame) == frame_bytes, f"Short frame {index}")
            checksum = zlib.adler32(frame, checksum)
            unique.add(zlib.crc32(frame))
        require(not decoder.stdout.read(1), "Unexpected extra decoded data")
        require(decoder.wait() == 0, "Reference decoder failed")
    require(len(unique) == FRAMES, "The moving fixture contains repeated pictures")
    return f"{checksum:08x}", frame


def fixture(guest, results, render):
    clip = guest / "clip.h264"
    info = probe(clip, "stream=width,height,time_base,profile,has_b_frames:frame=pict_type")
    stream, = info["streams"]
    require((stream["width"], stream["height"]) == (WIDTH, HEIGHT),
            f"Unexpected geometry: {stream}")
    require(stream["profile"] == "High" and not stream["has_b_frames"],
            "Expected low-delay H.264 High without B frames")
    types = "".join(frame["pict_type"] for frame in info["frames"])
    require(types == ("I" + "P" * 59) * 2, "Expected two GOPs of one I and 59 P pictures")
    # Raw AVC demuxers can report the field clock (120 Hz) as r_frame_rate.
    # Require the exact duration of every progressive picture instead.
    tick = Fraction(stream["time_base"])
    packets = probe(clip, "packet=pos,size,duration")["packets"]
    require(len(packets) == FRAMES, "Expected one access unit per picture")
    offset = 0
    with (guest / "packets").open("wb") as sizes:
        for packet in packets:
            size = int(packet["size"])
            require(tick * int(packet["duration"]) == Fraction(1, RATE),
                    f"Invalid frame duration at byte {offset}")
            require(int(packet["pos"]) == offset and 0 < size <= 1 << 20,
                    f"Invalid access unit at byte {offset}")
            sizes.write(struct.pack("<I", size))
            offset += size
    require(offset == clip.stat().st_size, "Packet lengths do not span the clip")
    checksum, last = reference(clip)
    (guest / "expected").write_text(
        f"AVH-VIDEO width={WIDTH} height={HEIGHT} frames={FRAMES} adler32={checksum}\n")
    metadata = dict(stream, frames=FRAMES, rate=f"{RATE}/1", encoded_bytes=offset, deadline_us=BUDGET_US,
                    i_frames=types.count("I"), p_frames=types.count("P"), adler32=checksum,
                    source_sha256=hashlib.sha256(clip.read_bytes()).hexdigest())
    if render:
        expected = panel(last)
        (guest / "expected.rgb565").write_bytes(expected)
        metadata["final_rgb565_sha256"] = hashlib.sha256(expected).hexdigest()
    (results / "fixture.json").write_text(json.dumps(metadata, indent=2) + "\n")


def trial(results, pair, side, checksum, isolated=None):
    suffix = "" if isolated is None else f"-{isolated}"
    path = results / f"guest-{pair}-{side}{suffix}.log"
    lines = path.read_text(errors="replace").splitlines()
    require(lines.count("AVH-VIDEO-SUSTAINED-PASS") == 1, f"Incomplete guest: {path}")
    headers = [line.split() for line in lines if line.startswith("AVH-VIDEO-KERNEL ")]
    require(len(headers) == 1 and len(headers[0]) == 3, f"Invalid kernel identity: {path}")
    _, kernel, cpus = headers[0]
    if isolated is None:
        target, version = kernel, ("3.14.", "6.")[side]
        modes = ("direct", "gst") if pair % 2 == 0 else ("gst", "direct")
    else:
        target, version = ("baseline", "candidate")[side], "6."
        modes = (("direct", "gst")[isolated],)
        require([line for line in lines if line.startswith("AVH-VIDEO-TARGET ")] ==
                [f"AVH-VIDEO-TARGET {target}"], f"Unexpected sink: {path}")
        require(lines.count("AVH-VIDEO-RENDER-PASS") == 1 and
                lines.count("AVH-PROJECTION-FRAME") == 1, f"Incomplete render: {path}")
    require(kernel.startswith(version) and cpus in ("1", "2"),
            f"Unexpected kernel or CPU count: {path}")
    expected = f"AVH-VIDEO width={WIDTH} height={HEIGHT} frames={FRAMES} adler32={checksum}"
    require([line for line in lines if line.startswith("AVH-VIDEO ")] == [expected] * len(modes),
            f"Incorrect decoded pictures: {path}")
    samples = [line for line in lines if line.startswith("AVH-VIDEO-RUN ")]
    require(len(samples) == len(modes), f"Unexpected path count: {path}")
    rows = []
    for slot, line in enumerate(samples):
        match = re.fullmatch(
            r"AVH-VIDEO-RUN path=(direct|gst) elapsed_us=(\d+) decoder_kib=(\d+) "
            r"parser_kib=(\d+) decoder_cpu_us=(\d+) parser_cpu_us=(\d+)", line)
        require(match, f"Invalid result: {line}")
        mode = match[1]
        require(mode == modes[slot], f"Unexpected order: {path}")
        elapsed, decoder_kib, parser_kib, decoder_cpu, parser_cpu = map(int, match.groups()[1:])
        require(elapsed and decoder_kib and decoder_cpu, f"Missing decoder accounting: {path}")
        require(bool(parser_kib) == bool(parser_cpu) == (mode == "gst"),
                f"Missing or spurious parser accounting: {path}")
        rows.append(dict(pair=pair + 1, target=target, kernel=kernel, cpus=int(cpus),
                         path=mode, order=slot + 1,
                         frames=FRAMES, adler32=checksum, elapsed_us=elapsed,
                         deadline_us=BUDGET_US, slack_us=BUDGET_US - elapsed,
                         met_deadline=int(elapsed <= BUDGET_US),
                         throughput_fps=round(FRAMES * 1_000_000 / elapsed, 3),
                         decoder_peak_kib=decoder_kib, parser_peak_kib=parser_kib,
                         decoder_cpu_us=decoder_cpu, parser_cpu_us=parser_cpu))
    return rows


def report(results, runs, cores, render):
    metadata = json.loads((results / "fixture.json").read_text())
    require(render == ("final_rgb565_sha256" in metadata), "Fixture and test type differ")
    rows = [row for pair in range(runs) for side in range(2)
            for isolated in ((0, 1) if render else (None,))
            for row in trial(results, pair, side, metadata["adler32"], isolated)]
    require({row["cpus"] for row in rows} == {cores}, "Mismatched online CPU counts")
    kernels = sorted({row["kernel"] for row in rows})
    require(len(kernels) == (1 if render else 2), "Kernel versions changed between trials")
    targets = ("baseline", "candidate") if render else kernels
    with (results / "runs.csv").open("w", newline="") as output:
        writer = csv.DictWriter(output, fieldnames=rows[0].keys())
        writer.writeheader()
        writer.writerows(rows)

    summary = []
    comparisons = []
    for mode in ("direct", "gst"):
        groups = []
        for target in targets:
            group = [row for row in rows if row["target"] == target and row["path"] == mode]
            groups.append(group)
            elapsed = [row["elapsed_us"] for row in group]
            median = statistics.median(elapsed)
            summary.append(dict(target=target, kernel=group[0]["kernel"], path=mode, runs=len(group),
                                deadlines_met=sum(row["met_deadline"] for row in group),
                                elapsed_us_median=median, elapsed_us_min=min(elapsed),
                                elapsed_us_max=max(elapsed), slack_us_median=BUDGET_US - median,
                                throughput_at_median_fps=round(FRAMES * 1_000_000 / median, 3),
                                decoder_peak_kib_max=max(row["decoder_peak_kib"] for row in group),
                                parser_peak_kib_max=max(row["parser_peak_kib"] for row in group)))
        deltas = [new["elapsed_us"] - old["elapsed_us"] for old, new in zip(*groups)]
        delta_key = "candidate_minus_baseline_us" if render else "linux6_minus_linux3_us"
        comparisons.append({"path": mode, delta_key: deltas,
                            "paired_delta_us_median": statistics.median(deltas)})

    data = dict(fixture=metadata, online_cpus=rows[0]["cpus"], summary=summary, paired=comparisons)
    (results / "summary.json").write_text(json.dumps(data, indent=2) + "\n")
    for s in summary:
        print(f"{s['target']} {s['path']} median {s['elapsed_us_median'] / 1000:.1f} ms, "
              f"{s['deadlines_met']}/{runs} clip deadlines met, "
              f"peak KiB decoder={s['decoder_peak_kib_max']} parser={s['parser_peak_kib_max']}")
    print(f"Verified {len(rows)} complete software decodes, {FRAMES} frames each, "
          f"Adler-32 {metadata['adler32']}")


if __name__ == "__main__":
    if sys.argv[1] == "fixture":
        fixture(Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4] == "render")
    elif sys.argv[1] == "report":
        report(Path(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]), sys.argv[5] == "render")
    else:
        raise SystemExit("Run sustained.sh to build and verify a matched pair")
