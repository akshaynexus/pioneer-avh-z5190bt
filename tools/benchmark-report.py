#!/usr/bin/env python3
"""Validate the Material guest trace and plot only completed matched runs."""
import argparse
import csv
import html
import json
import math
import re
from pathlib import Path
from statistics import median

KERNELS = {3: "3.14.19", 6: "6.18.71-avh-lab"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def quantile(values, q):
    return sorted(values)[math.ceil(len(values) * q / 100) - 1]


def trial(log, pair, version, moves=72, paced=False, paint=False):
    """Recompute the viewer totals from the raw event stream, fail closed."""
    lines = log.read_text().splitlines()

    def records(name, fields, count=1):
        raw = [line.split()[1:] for line in lines if line.startswith("AVH-" + name + " ")]
        require(len(raw) == count and all(len(row) == fields for row in raw),
                f"{log} incomplete {name} records")
        require(all(cell.isascii() and cell.isdecimal() for row in raw for cell in row),
                f"{log} invalid {name} values")
        return [list(map(int, row)) for row in raw]

    first = records("FIRST-FRAME", 1)[0][0]
    restored = records("RESTORED-FRAME", 1)[0][0]
    require(first > 0 and restored > 0, f"{log} missing startup")
    samples = records("EVDEV", 2, 24)
    require(all(i == index and us > 0 for i, (index, us) in enumerate(samples)), f"{log} invalid evdev trace")
    device = [t[1] for t in samples]
    presses = records("EVDEV-PRESS", 3, 24)
    require(all(i == index and down > 0 and up > 0 and down + up <= device[i]
                for i, (index, down, up) in enumerate(presses)), f"{log} invalid feedback trace")
    require(records("SCANOUT", 4)[0] == [24, *(quantile(device, q) for q in (50, 95, 100))],
            f"{log} inconsistent evdev total")
    device_moves = records("EVDEV-MOVE", 2, moves)
    require(all(i == index and us > 0 for i, (index, us) in enumerate(device_moves)),
            f"{log} invalid evdev motion trace")
    timings = [t[1] for t in device_moves]
    count, total_us, rate, middle, tail, worst, over, rss = records("EVDEV-FPS", 8)[0]
    require(count == len(timings) and total_us >= sum(timings)
            and rate == count * 1_000_000_000 // total_us
            and [middle, tail, worst] == [quantile(timings, q) for q in (50, 95, 100)]
            and over == sum(t * 60 > 1_000_000 for t in timings) and 0 < rss < 256 * 1024,
            f"{log} inconsistent evdev frame total")
    cpu_us = records("EVDEV-CPU", 1)[0][0]
    require(cpu_us > 0, f"{log} no Material process time")
    # Each run contains at least one second's worth of target frames.
    # Count real consecutive moves without dropping stalls at window edges.
    slowest = max(sum(timings[i:i + 60]) for i in range(count - 59))
    taps = records("TOUCH", 7, 62)
    for i, (index, x, y, total, down, frame, size) in enumerate(taps):
        require(i == index and x < 840 and y < 480 and 0 < down <= frame <= total
                and 0 < size <= 2 * 806400, f"{log} invalid tap {index}")
    times = [t[3] for t in taps]
    p50, p95, longest = (quantile(times, q) for q in (50, 95, 100))
    require(records("RESPONSE", 4)[0] == [len(times), p50, p95, longest],
            f"{log} tap results disagree")
    drag = records("DRAG", 5, 72)
    for i, (index, x, receive, size, present) in enumerate(drag):
        step = 12 - abs((i + 1) % 24 - 12)
        expected = max(298, min(638, 296 + (344 * step + 6) // 12))
        require(i == index and x == expected and 0 < receive <= present and 0 < size <= 806400,
                f"{log} invalid drag {index}")
    frames, elapsed, mfps, *percentiles, over60, over30, size = records("FRAMES", 10)[0]
    latencies = [d[2] for d in drag]
    require(frames == len(drag) and elapsed >= sum(d[4] for d in drag)
            and mfps == frames * 1_000_000_000 // elapsed
            and percentiles == [quantile(latencies, q) for q in (50, 95, 99, 100)]
            and [over60, over30] == [sum(d[4] * hz > 1_000_000 for d in drag) for hz in (60, 30)]
            and size == sum(d[3] for d in drag), f"{log} inconsistent frame total")
    signatures = [line.removeprefix("AVH-SWEEP-SHA256 ") for line in lines
                  if line.startswith("AVH-SWEEP-SHA256 ")]
    require(len(signatures) == 1 and re.fullmatch("[a-f0-9]{64}", signatures[0]),
            f"{log} missing EQ reference digest")
    row = dict(pair=pair, kernel=KERNELS[version], first_us=first, restored_us=restored,
               taps=len(taps), tap_p50_us=p50, tap_p95_us=p95, tap_max_us=longest,
               tap_p99_us=quantile(times, 99), down_p50_us=quantile([t[4] for t in taps], 50),
               down_p95_us=quantile([t[4] for t in taps], 95),
               tap_frame_p50_us=quantile([t[5] for t in taps], 50),
               tap_frame_p95_us=quantile([t[5] for t in taps], 95),
               tap_bytes=sum(t[6] for t in taps), frames=frames, sweep_us=elapsed,
               fps=mfps / 1000, drag_p50_us=percentiles[0], drag_p95_us=percentiles[1],
               drag_p99_us=percentiles[2], drag_max_us=percentiles[3],
               over_60hz=over60, over_30hz=over30, drag_bytes=size,
               press_p50_us=quantile([t[1] for t in presses], 50),
               press_p95_us=quantile([t[1] for t in presses], 95),
               release_p50_us=quantile([t[2] for t in presses], 50),
               release_p95_us=quantile([t[2] for t in presses], 95),
               evdev_p50_us=quantile(device, 50), evdev_p95_us=quantile(device, 95),
               evdev_max_us=max(device), evdev_frames=count, evdev_sweep_us=total_us,
               evdev_fps=rate / 1000, evdev_drag_p50_us=middle, evdev_drag_p95_us=tail,
               evdev_drag_max_us=worst, evdev_over_60hz=over, panel_rss_kib=rss,
               evdev_drag_p99_us=quantile(timings, 99), evdev_cpu_us=cpu_us / count,
               slowest_60_us=slowest)
    cadence, paint_times, tap_writes = [], [], []
    if paced:
        cadence = records("PACED-MOVE", 3, 240)
        slots, tick, missed, cpu = records("PACED-60", 4)[0]
        require(slots == len(cadence) and 0 < tick <= 1_000_000_000 and cpu > 0,
                f"{log} bad 60 Hz totals")
        end, late, streak, longest = 0, 0, 0, 0
        elapsed, delay, service = [], [], []
        for i, (index, issued, completed) in enumerate(cadence):
            due = i * 1_000_000_000 // 60
            require(i == index and max(end, due) <= issued < completed,
                    f"{log} invalid 60 Hz timestamps at {i}")
            end = completed
            elapsed.append(end - due)
            delay.append(issued - due)
            service.append(end - issued)
            is_late = end * 60 > (i + 1) * 1_000_000_000
            late += is_late
            streak = streak + 1 if is_late else 0
            longest = max(streak, longest)
        require(missed == late, f"{log} inconsistent 60 Hz misses")
        row.update(paced_slots=slots, paced_misses=late, paced_clock_ns=tick,
                   paced_ontime_fps=60 * (slots - late) / slots, paced_worst_streak=longest,
                   paced_cpu_us=cpu / slots, paced_elapsed_ns=end,
                   paced_issue_p95_ns=quantile(delay, 95), paced_service_p95_ns=quantile(service, 95),
                   paced_p50_ns=quantile(elapsed, 50), paced_p95_ns=quantile(elapsed, 95),
                   paced_p99_ns=quantile(elapsed, 99), paced_max_ns=max(elapsed))
    if paint:
        require(paced, "Paint tracing requires a paced run")
        tap_writes = records("PAINT-TAP", 3, 24)
        for (i, down, up), (j, down_ns, up_ns) in zip(presses, tap_writes):
            require(i == j and 0 < down_ns < (down + 1) * 1000 and 0 < up_ns < (up + 1) * 1000,
                    f"{log} paint outside acknowledged tap {i}")
        paint_times = records("PACED-PAINT", 4, 240)
        misses = 0
        segments = []
        for (i, issued, done), (j, dispatch, drawn, written) in zip(cadence, paint_times):
            due = i * 1_000_000_000 // 60
            require(i == j and issued <= dispatch <= drawn <= written <= done,
                    f"{log} paint outside acknowledged move {i}")
            misses += written * 60 > (i + 1) * 1_000_000_000
            segments.append((dispatch - issued, drawn - dispatch, written - drawn,
                             done - written, written - issued, written - due))
        row.update(paint_misses=misses, paint_ontime_fps=60 * (slots - misses) / slots)
        for key, readings in zip(("dispatch", "draw", "write", "check", "input_write", "due_write"),
                                 zip(*segments)):
            for q in (50, 95, 99):
                row[f"{key}_p{q}_ns"] = quantile(readings, q)
        for key, readings in zip(("press_write", "release_write"), list(zip(*tap_writes))[1:]):
            for q in (50, 95):
                row[f"{key}_p{q}_ns"] = quantile(readings, q)
    return row, signatures[0], taps, drag, samples, device_moves, presses, cadence, paint_times, tap_writes


def write_csv(path, fields, rows):
    with path.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(fields)
        writer.writerows(rows)


def panel(directory, pairs, gerda=False, frame_count=72, paced=False, paint=False):
    rows, taps, moves, scanout, signatures, paths = [], [], [], [], set(), set()
    schedule, paints, writes = [], [], []
    for pair in range(1, pairs + 1):
        versions = (3, 6) if pair % 2 else (6, 3)
        for v in ((6,) if gerda else versions):
            row, digest, touches, drag, samples, device_moves, presses, cadence, stages, taps_ns = trial(
                directory / f"{pair}-{v}.log", pair, v, frame_count, paced, paint)
            paths.add(tuple((t[1], t[2]) for t in touches))
            signatures.add(digest)
            rows.append(row)
            taps.extend([pair, KERNELS[v], *t] for t in touches)
            scanout.extend([pair, KERNELS[v], "tap", *t] for t in samples)
            scanout.extend([pair, KERNELS[v], "press", i, t] for i, t, _ in presses)
            scanout.extend([pair, KERNELS[v], "release", i, t] for i, _, t in presses)
            scanout.extend([pair, KERNELS[v], "move", *t] for t in device_moves)
            schedule.extend([pair, KERNELS[v], i, i * 1_000_000_000 // 60, issued, finished,
                             (i + 1) * 1_000_000_000 // 60, int(finished * 60 > (i + 1) * 1_000_000_000)]
                            for i, issued, finished in cadence)
            moves.extend([pair, KERNELS[v], *m] for m in drag)
            writes.extend([pair, KERNELS[v], *t] for t in taps_ns)
            paints.extend([pair, KERNELS[v], i, i * 1_000_000_000 // 60, issued, *s[1:], end,
                           (i + 1) * 1_000_000_000 // 60, int(s[-1] * 60 > (i + 1) * 1_000_000_000)]
                          for (i, issued, end), s in zip(cadence, stages))
    require(len(paths) == len(signatures) == 1, "Touch paths or sweep pixels disagree")
    (directory / "sweep.sha256").write_text(signatures.pop() + "\n")
    write_csv(directory / "times.csv", rows[0].keys(), [row.values() for row in rows])
    write_csv(directory / "touches.csv",
              ["pair", "kernel", "index", "x", "y", "total_us", "down_us", "frame_us", "bytes"], taps)
    write_csv(directory / "moves.csv",
              ["pair", "kernel", "index", "x", "frame_us", "bytes", "present_us"], moves)
    write_csv(directory / "evdev.csv", ["pair", "kernel", "gesture", "index", "scanout_us"], scanout)
    if paced:
        write_csv(directory / "paced.csv", ["pair", "kernel", "index", "due_ns", "issued_ns",
                                           "complete_ns", "deadline_ns", "late"], schedule)
    if paint:
        write_csv(directory / "paint.csv", ["pair", "kernel", "index", "due_ns", "issued_ns", "dispatch_ns",
                  "drawn_ns", "written_ns", "verified_ns", "deadline_ns", "late_write"], paints)
        write_csv(directory / "tap-writes.csv", ["pair", "kernel", "index", "press_ns", "release_ns"], writes)
    return rows


# Median of per-guest results gives every boot equal weight. Deadline
# fractions use every sample, including guests with zero misses.
UI = [
    ("evdev_fps", "Framebuffer drag", "fps", 1, True),
    ("evdev_over_60hz", "Over 16.67 ms · framebuffer", "%", 1, False),
    ("press_p50_us", "Touch to visible feedback", "ms", 1000, False),
    ("press_p95_us", "Touch to feedback · p95", "ms", 1000, False),
    ("release_p50_us", "Release to page", "ms", 1000, False),
    ("release_p95_us", "Release to page · p95", "ms", 1000, False),
    ("evdev_drag_p50_us", "Move to framebuffer", "ms", 1000, False),
    ("evdev_drag_p95_us", "Move to framebuffer · p95", "ms", 1000, False),
    ("evdev_drag_p99_us", "Move to framebuffer · p99", "ms", 1000, False),
    ("evdev_drag_max_us", "Worst move per run", "ms", 1000, False),
    ("slowest_60_us", "Slowest 60 successive moves", "s", 1_000_000, False),
    ("evdev_cpu_us", "Panel CPU time per move", "ms", 1000, False),
    ("panel_rss_kib", "Material resident memory", "MiB", 1024, False),
    ("fps", "Viewer drag", "fps", 1, True),
    ("drag_p50_us", "Move to frame", "ms", 1000, False),
    ("drag_p95_us", "Move to frame · p95", "ms", 1000, False),
    ("evdev_p50_us", "Linux input to framebuffer", "ms", 1000, False),
    ("evdev_p95_us", "Input to framebuffer · p95", "ms", 1000, False),
    ("tap_frame_p50_us", "Tap to changed frame", "ms", 1000, False),
    ("tap_p50_us", "Tap with profile commit", "ms", 1000, False),
    ("tap_p95_us", "Tap with commit · p95", "ms", 1000, False),
    ("down_p50_us", "Press acknowledgement", "ms", 1000, False),
    ("over_60hz", "Over 16.67 ms", "%", 1, False),
    ("over_30hz", "Over 33.33 ms", "%", 1, False),
    ("first_us", "First Home", "s", 1_000_000, False),
    ("restored_us", "Restored Home", "s", 1_000_000, False),
    ("drag_bytes", "Sweep video traffic", "MiB", 1_048_576, False),
]
PACED = [
    ("paced_ontime_fps", "Verified at 60 Hz", "fps", 1, True),
    ("paced_misses", "Late verifications", "%", 1, False),
    ("paced_p95_ns", "Scheduled to verified · p95", "ms", 1_000_000, False),
    ("paced_service_p95_ns", "Issued to verified · p95", "ms", 1_000_000, False),
    ("paced_issue_p95_ns", "Input scheduling delay · p95", "ms", 1_000_000, False),
    ("paced_worst_streak", "Longest late streak per run", "frames", 1, False),
    ("paced_p50_ns", "Scheduled to verified · p50", "ms", 1_000_000, False),
    ("paced_p99_ns", "Scheduled to verified · p99", "ms", 1_000_000, False),
    ("paced_max_ns", "Worst scheduled frame per run", "ms", 1_000_000, False),
    ("paced_cpu_us", "Panel CPU time at 60 Hz", "ms", 1000, False),
    ("paced_clock_ns", "Guest timer resolution", "ns", 1, False),
]
PAINT = [
    ("paint_ontime_fps", "Written at 60 Hz", "fps", 1, True),
    ("paint_misses", "Late framebuffer writes", "%", 1, False),
    ("input_write_p95_ns", "Motion to write · p95", "ms", 1_000_000, False),
    ("press_write_p50_ns", "Press to write", "ms", 1_000_000, False),
    ("release_write_p50_ns", "Release to write", "ms", 1_000_000, False),
    ("press_write_p95_ns", "Press to write · p95", "ms", 1_000_000, False),
    ("release_write_p95_ns", "Release to write · p95", "ms", 1_000_000, False),
    ("due_write_p95_ns", "Scheduled to write · p95", "ms", 1_000_000, False),
    ("due_write_p99_ns", "Scheduled to write · p99", "ms", 1_000_000, False),
    ("dispatch_p95_ns", "Input delivery · p95", "ms", 1_000_000, False),
    ("draw_p95_ns", "Draw · p95", "ms", 1_000_000, False),
    ("write_p95_ns", "Pack and write · p95", "ms", 1_000_000, False),
    ("check_p95_ns", "Observer after write · p95", "ms", 1_000_000, False),
]
SYSTEM = [
    ("boot_ms", "Kernel to workload", "s", 1000, False),
    ("free_kib", "Free memory", "MiB", 1024, True),
    ("ipc_p50_us", "128-byte IPC", "µs", 1, False),
    ("ipc_p99_us", "IPC · p99", "µs", 1, False),
    ("dsp_p50_us", "5 ms audio block", "µs", 1, False),
    ("dsp_p99_us", "Audio block · p99", "µs", 1, False),
    ("late_blocks", "Over 5 ms", "%", 1, False),
    ("alac24_ms", "24-bit ALAC", "s", 1000, False),
    ("aac_lc_ms", "AAC-LC", "s", 1000, False),
    ("alac24_wide_ms", "ALAC with widening", "s", 1000, False),
    ("aac_lc_wide_ms", "AAC with widening", "s", 1000, False),
]


def summarize(rows, metrics, gerda=False):
    values = {}
    for version, release in ({6: KERNELS[6]} if gerda else KERNELS).items():
        series = [r for r in rows if r["kernel"] == release]
        require(series and len(series) * (1 if gerda else 2) == len(rows), "Incomplete kernel comparison")
        group = {"runs": len(series)}
        for key, _, _, scale, _ in metrics:
            readings = [float(row[key]) for row in series]
            require(all(math.isfinite(v) and v >= 0 for v in readings), f"Bad {key}")
            if key in ("evdev_over_60hz", "over_60hz", "over_30hz", "late_blocks", "paced_misses", "paint_misses"):
                counter = {"late_blocks": "blocks", "evdev_over_60hz": "evdev_frames",
                           "paced_misses": "paced_slots", "paint_misses": "paced_slots"}.get(key, "frames")
                total = sum(int(row[counter]) for row in series)
                require(total > 0 and all(v.is_integer() and v <= int(r[counter]) for v, r in zip(readings, series)),
                        f"Invalid count for {key}")
                group[key] = 100 * sum(readings) / total
                group[key + "_count"] = int(sum(readings))
                group[counter] = total
            else:
                group[key] = median(readings)
        if "paced_misses" in group:
            # Use the same pooled denominator as the missed-deadline count.
            # A median of perfect runs can otherwise hide an entire stall.
            group["paced_ontime_fps"] = 60 * (group["paced_slots"] - group["paced_misses_count"]) / group["paced_slots"]
        if "paint_misses" in group:
            group["paint_ontime_fps"] = 60 * (group["paced_slots"] - group["paint_misses_count"]) / group["paced_slots"]
        values[version] = group
    return values


def read_rows(directory):
    with (directory / "times.csv").open(newline="") as f:
        return list(csv.DictReader(f))


def kernel_section(directory):
    """Check the matched kernel pair and the shared audio data before plotting."""
    inputs = (directory / "inputs.txt").read_text()
    machine = re.findall(r"^machine=vexpress-a9 cpu=cortex-a9 cores=([12]) memory=256MiB pairs=(\d+)$", inputs, re.M)
    workers = re.findall(r"^workers=(\d+) host_threads_per_trial=([12])$", inputs, re.M)
    require(len(machine) == len(workers) == 1 and workers[0][1] == machine[0][0],
            "Missing or conflicting kernel trial configuration")
    cores, pairs = map(int, machine[0])
    rows = read_rows(directory)
    require(1 <= pairs <= 99 and len(rows) == 2 * pairs and
            {(int(r["run"]), r["kernel"]) for r in rows} ==
            {(i, v) for i in range(1, pairs + 1) for v in KERNELS.values()}, "Missing or duplicated kernel pair")
    reference = (directory / "reference.txt").read_text().splitlines()
    require(sum(s.startswith("PCM ") for s in reference) == 5, "Missing PCM reference")
    for i in range(1, pairs + 1):
        versions = set()
        for k in range(2):
            log = (directory / f"{i}-{k}.log").read_text().splitlines()
            require([s for s in log if s.startswith(("PCM ", "stream_audio "))] == reference and
                    f"online_cpus {cores}" in log and "BENCH-PASS" in log, f"Bad kernel run {i}-{k}")
            versions.update(s[7:] for s in log if s.startswith("kernel "))
        require(versions == set(KERNELS.values()), f"Unmatched kernels in pair {i}")
    for row in rows:
        require(int(row["blocks"]) == 1000, "Incomplete DSP run")
        for key in ("ipc", "dsp"):
            quantiles = [float(row[f"{key}_{q}_us"]) for q in ("p50", "p95", "p99", "max")]
            require(0 < quantiles[0] and all(a <= b for a, b in zip(quantiles, quantiles[1:])),
                    f"Invalid {key} sample order")
    return (f"kernel-{cores}", f"Kernel and audio · {cores} application CPU{'s' if cores > 1 else ''}",
            f"VExpress · 256 MiB · {int(workers[0][0])} workers · matched PCM data", rows)


STYLE = """
*{box-sizing:border-box}body{margin:0;color:var(--foreground,#213041);font:14px/1.45 var(--font-sans,system-ui);font-variant-numeric:tabular-nums}
main{max-width:960px;margin:auto}p,small{color:var(--muted-foreground,#677587)}p{margin:6px 0 12px}
h2{font-size:17px;letter-spacing:-.3px;margin:14px 0 2px}
.row{display:grid;grid-template-columns:minmax(145px,1.3fr) repeat(2,minmax(88px,1fr)) 68px;align-items:center;gap:12px;padding:8px 0;border-bottom:1px solid var(--border,#d9dfe6)}
.val{display:grid;grid-template-columns:minmax(0,1fr) minmax(60px,auto);align-items:center;gap:8px;text-align:right;white-space:nowrap}
i{display:block;height:7px;border-radius:2px;background:var(--chart-2,#347999)}
.val:nth-child(3) i{background:var(--chart-1,#9961d3)}
.row>:last-child{text-align:right}.good{color:var(--success,#19754b)}.bad{color:var(--warning,#ac5616)}
.single{display:flex;justify-content:space-between;padding:6px 0;border-bottom:1px solid var(--border,#d9dfe6)}.key{font-size:12px;font-weight:600;text-align:right}.key span:first-child{text-align:left}
summary{cursor:pointer;font-weight:600;padding:10px 0}details{margin-bottom:6px}
@media(max-width:560px){body{font-size:12px}.row{grid-template-columns:minmax(88px,1.5fr) repeat(2,minmax(55px,1fr)) 49px;gap:4px}.val{display:flex;flex-direction:column-reverse;align-items:flex-end;gap:4px}.key{font-size:11px}h2{font-size:15px}}
"""


def chart(values, metrics):
    output = ['<div class="key row"><span>Median unless marked</span><span>Linux 3.14</span>'
              '<span>Linux 6.18</span><span>Change</span></div>']
    for i, (key, name, unit, divisor, higher) in enumerate(metrics):
        if i == 9:
            output.append('<details><summary>More measurements</summary>')
        a, b = (values[v][key] / divisor for v in (3, 6))
        scale = max(a, b, 0.000001)
        digits = 3 if key == "late_blocks" else (1 if max(a, b) >= 10 and not key.endswith("ontime_fps") else 2)
        output.append(f'<div class="row"><span>{html.escape(name)}</span>')
        for n in (a, b):
            output.append(f'<div class="val"><i style="width:{100*n/scale:.2f}%"></i>'
                          f'{n:.{digits}f} {unit}</div>')
        if a == b:
            label = "0%"
        elif unit == "%":
            label = f"{b-a:+.{digits}f} pp"
        else:
            label = f"{(b/a-1)*100:+.1f}%" if a else "—"
        cls = "" if a == b else "good" if (b > a) == higher else "bad"
        output.append(f'<b class="{cls}">{label}</b></div>')
    output.append("</details>")
    return "".join(output)


def gerda_chart(data, metrics):
    fps = data["evdev_fps"]
    achieved = data["evdev_frames"] - data["evdev_over_60hz_count"]
    total = data["evdev_frames"]
    cards = [f'<p><strong>{fps:.1f} FPS</strong> at the virtual framebuffer · '
             f'{achieved:,} of {total:,} moves within 16.67 ms</p>']
    if "paced_slots" in data:
        total = data["paced_slots"]
        cards.append(f'<p>60 Hz schedule · {total - data["paced_misses_count"]:,} of '
                     f'{total:,} positions verified before their deadlines</p>')
    for i, (key, name, unit, divisor, _) in enumerate(metrics):
        if i == 9:
            cards.append('<details><summary>More measurements</summary>')
        cards.append(f'<div class="single"><span>{html.escape(name)}</span><b>{data[key]/divisor:.2f} {unit}</b></div>')
    return "".join(cards) + "</details>"


def report(out, sections):
    info = {}
    parts = ['<!doctype html><html lang="en"><meta charset="utf-8">',
             '<meta name="viewport" content="width=device-width,initial-scale=1">',
             '<title>AVH Material · Linux comparison</title><style>', STYLE, '</style><main>']
    for name, title, context, rows in sections:
        metrics = SYSTEM if name == "kernel" or name.startswith("kernel-") else UI
        if "paced_slots" in rows[0]:
            metrics = PACED[:3] + UI + PACED[3:]
        if "paint_misses" in rows[0]:
            metrics = PAINT[:5] + metrics + PAINT[5:]
        data = summarize(rows, metrics, name == "gerda")
        info[name] = {"summary": data, "context": context}
        if name == "gerda":
            parts.append(f'<section><h2>{title}</h2><p>{data[6]["runs"]} runs · {context}</p>')
            parts.append(gerda_chart(data[6], metrics) + "</section>")
            continue
        pairs = data[3]["runs"]
        parts.append(f'<section><h2>{title}</h2><p>{pairs} paired runs · {context}</p>')
        if metrics is SYSTEM:
            parts.append(f'<p>Audio blocks over 5 ms per {data[3]["blocks"]:,} • '
                         f'Linux 3.14 <b>{data[3]["late_blocks_count"]:,}</b> · '
                         f'Linux 6.18 <b>{data[6]["late_blocks_count"]:,}</b></p>')
        parts.append(chart(data, metrics))
        parts.append("</section>")
    if all(name.startswith("kernel-") for name in info):
        parts.append('<small>ARM Cortex-A9 emulation. Time measurements favor smaller values. '
                     'Free memory was measured before launching Material. Compare within a CPU configuration. '
                     'The host runs more simultaneous guests for the one-CPU workload. '
                     'Late blocks count processing time above the budget, independently of playback buffering. '
                     'Bars share a scale within each row. Changes are relative to Linux 3.14.</small></main></html>')
    else:
        parts.append('<small>ARM Cortex-A9 in QEMU. '
                 'Each panel run covers 24 Linux input taps, 62 viewer taps, a framebuffer sweep, 72 viewer moves and 14 matched screens. '
                 'The paced test checks 240 deadlines from one clock origin. On-time FPS counts positions delivered within their own slots per second of schedule. '
                 'Written ends at the last framebuffer write. Verified adds the observer’s status reply and pixel readback. '
                 'The slowest 60 moves sum measured latencies. Framebuffer FPS includes uinput, completed writes, status and thumb readback. Viewer FPS includes pixel checks and SDL dummy presentation. Viewer latency ends '
                 'at the viewer decoder. Commit time includes settings persistence. '
                 'Bars share a scale within each row. Change is relative to Linux 3.14. '
                 'Deadline rates pool all samples. No physical display timing.</small></main></html>')
    (out / "metrics.json").write_text(json.dumps(info, indent=2, allow_nan=False) + "\n")
    (out / "performance.html").write_text("".join(parts))
    print(f"Benchmark report in {out}/performance.html")


def material(directory, rows):
    data = (directory / "inputs.txt").read_text().splitlines()
    lengths = {int(row["evdev_frames"]) for row in rows}
    require(len(lengths) == 1 and lengths <= {72, 720}, "Inconsistent framebuffer sweep")
    sweep = f"{lengths.pop()} consecutive framebuffer moves"
    if "linux_6_live_storage=nor" in data:
        return ("gerda", "Material UI · Linux 6 on Gerda", f"CPU 1 only · 156 MiB · read-only virtual NOR · {sweep}", rows)
    native = "linux_6_live_init=native" in data
    storage = "virtio" if "linux_6_live_storage=virtio" in data else "MMC"
    return ("native" if native else "stock",
            "Material UI · " + ("Linux 6 native startup" if native else "matched startup"),
            f"Two vCPUs · 256 MiB · Linux 3 stock init and MMC · Linux 6 {'native' if native else 'stock'} init and {storage} · {sweep}",
            rows)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("directory", type=Path)
    choice = ap.add_mutually_exclusive_group()
    choice.add_argument("--pairs", type=int, help="validate raw panel logs instead of a combined run")
    choice.add_argument("--kernels", type=Path, nargs="+", help="validated Linux 3/6 kernel comparison directories")
    ap.add_argument("--moves", type=int, choices=(72, 720), default=72)
    ap.add_argument("--gerda", action="store_true")
    ap.add_argument("--paced", action="store_true", help="require the separate 240-position 60 Hz trace")
    ap.add_argument("--paint", action="store_true", help="require in-service dispatch, draw and framebuffer timestamps")
    args = ap.parse_args()
    out = args.directory
    if args.kernels:
        sections = [kernel_section(path) for path in args.kernels]
        require(len({s[0] for s in sections}) == len(sections), "Duplicate CPU configuration")
        out.mkdir(parents=True, exist_ok=True)
    elif args.pairs is not None:
        require(1 <= args.pairs <= 99, "Expected 1 to 99 pairs")
        sections = [material(out, panel(out, args.pairs, args.gerda, args.moves, args.paced, args.paint))]
    else:
        paths = dict(line.split(maxsplit=1) for line in (out / "results.txt").read_text().splitlines())
        native, stock, kernel = (Path(paths[key + ".log"]) for key in ("panel-native", "panel-stock", "kernel"))
        gerda = Path(paths["panel-gerda.log"])
        for key in ("frames.sha256", "sweep.sha256"):
            require((native / key).read_bytes() == (stock / key).read_bytes() == (gerda / key).read_bytes(),
                    "Mismatched panel frames")
        sections = [material(path, read_rows(path)) for path in (gerda, native, stock)]
        require([s[0] for s in sections] == ["gerda", "native", "stock"], "Wrong panel init")
        sections.append(("kernel", "Kernel and audio", "identical ARM workload and input files", read_rows(kernel)))
    report(out, sections)


if __name__ == "__main__":
    main()
