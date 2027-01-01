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


def trial(log, pair, version):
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
               over_60hz=over60, over_30hz=over30, drag_bytes=size)
    return row, signatures[0], taps, drag


def write_csv(path, fields, rows):
    with path.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(fields)
        writer.writerows(rows)


def panel(directory, pairs):
    rows, taps, moves, signatures, paths = [], [], [], set(), set()
    for pair in range(1, pairs + 1):
        for v in ((3, 6) if pair % 2 else (6, 3)):
            row, digest, touches, drag = trial(directory / f"{pair}-{v}.log", pair, v)
            paths.add(tuple((t[1], t[2]) for t in touches))
            signatures.add(digest)
            rows.append(row)
            taps.extend([pair, KERNELS[v], *t] for t in touches)
            moves.extend([pair, KERNELS[v], *m] for m in drag)
    require(len(paths) == len(signatures) == 1, "Touch paths or sweep pixels disagree")
    (directory / "sweep.sha256").write_text(signatures.pop() + "\n")
    write_csv(directory / "times.csv", rows[0].keys(), [row.values() for row in rows])
    write_csv(directory / "touches.csv",
              ["pair", "kernel", "index", "x", "y", "total_us", "down_us", "frame_us", "bytes"], taps)
    write_csv(directory / "moves.csv",
              ["pair", "kernel", "index", "x", "frame_us", "bytes", "present_us"], moves)
    return rows


# Median of per-guest results gives every boot equal weight. Deadline
# fractions use every sample, including guests with zero misses.
UI = [
    ("fps", "Continuous EQ drag", "fps", 1, True),
    ("drag_p50_us", "Move to frame", "ms", 1000, False),
    ("drag_p95_us", "Move to frame · p95", "ms", 1000, False),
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


def summarize(rows, metrics):
    values = {}
    for version, release in KERNELS.items():
        series = [r for r in rows if r["kernel"] == release]
        require(series and len(series) * 2 == len(rows), "Incomplete kernel comparison")
        group = {"runs": len(series)}
        for key, _, _, scale, _ in metrics:
            readings = [float(row[key]) for row in series]
            require(all(math.isfinite(v) and v >= 0 for v in readings), f"Bad {key}")
            if key in ("over_60hz", "over_30hz", "late_blocks"):
                counter = "blocks" if key == "late_blocks" else "frames"
                total = sum(int(row[counter]) for row in series)
                group[key] = 100 * sum(readings) / total
                group[key + "_count"] = int(sum(readings))
                group[counter] = total
            else:
                group[key] = median(readings) / scale
        values[version] = group
    return values


def read_rows(directory):
    with (directory / "times.csv").open(newline="") as f:
        return list(csv.DictReader(f))


STYLE = """
*{box-sizing:border-box}body{margin:0;color:var(--foreground,#213041);font:14px/1.45 var(--font-sans,system-ui);font-variant-numeric:tabular-nums}
main{max-width:960px;margin:auto}p,small{color:var(--muted-foreground,#677587)}p{margin:6px 0 12px}
h2{font-size:17px;letter-spacing:-.3px;margin:14px 0 2px}
.row{display:grid;grid-template-columns:minmax(145px,1.3fr) repeat(2,minmax(88px,1fr)) 68px;align-items:center;gap:12px;padding:8px 0;border-bottom:1px solid var(--border,#d9dfe6)}
.val{display:grid;grid-template-columns:minmax(0,1fr) minmax(60px,auto);align-items:center;gap:8px;text-align:right;white-space:nowrap}
i{display:block;height:7px;border-radius:2px;background:var(--chart-2,#347999)}
.val:nth-child(3) i{background:var(--chart-1,#9961d3)}
.row>:last-child{text-align:right}.good{color:var(--success,#19754b)}.bad{color:var(--warning,#ac5616)}
.key{font-size:12px;font-weight:600;text-align:right}.key span:first-child{text-align:left}
summary{cursor:pointer;font-weight:600;padding:10px 0}details{margin-bottom:6px}
@media(max-width:560px){body{font-size:12px}.row{grid-template-columns:minmax(88px,1.5fr) repeat(2,minmax(55px,1fr)) 49px;gap:4px}.val{display:flex;flex-direction:column-reverse;align-items:flex-end;gap:4px}.key{font-size:11px}h2{font-size:15px}}
"""


def chart(values, metrics):
    output = ['<div class="key row"><span>Median unless marked</span><span>Linux 3.14</span>'
              '<span>Linux 6.18</span><span>Change</span></div>']
    for i, (key, name, unit, _, higher) in enumerate(metrics):
        if i == 6:
            output.append('<details><summary>More measurements</summary>')
        a, b = (values[v][key] for v in (3, 6))
        scale = max(a, b, 0.000001)
        digits = 3 if key == "late_blocks" else (1 if max(a, b) >= 10 else 2)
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


def report(out, sections):
    info = {}
    parts = ['<!doctype html><html lang="en"><meta charset="utf-8">',
             '<meta name="viewport" content="width=device-width,initial-scale=1">',
             '<title>AVH Material · Linux comparison</title><style>', STYLE, '</style><main>']
    for name, title, context, rows in sections:
        metrics = SYSTEM if name == "kernel" else UI
        data = summarize(rows, metrics)
        info[name] = {"summary": data, "context": context}
        pairs = data[3]["runs"]
        parts.append(f'<section><h2>{title}</h2><p>{pairs} paired runs · {context}</p>')
        parts.append(chart(data, metrics))
        parts.append("</section>")
    parts.append('<small>ARM Cortex-A9 in QEMU · two vCPUs per guest · 256 MiB. '
                 'Each run covers 62 taps, 72 changed EQ frames and 14 matched screens. '
                 'FPS includes pixel checks and SDL dummy presentation. Frame latency ends '
                 'at the viewer decoder. Commit time includes settings persistence. '
                 'Bars share a scale within each row. Change is relative to Linux 3.14. '
                 'Deadline rates pool all samples. No physical display timing.</small></main></html>')
    (out / "metrics.json").write_text(json.dumps(info, indent=2, allow_nan=False) + "\n")
    (out / "performance.html").write_text("".join(parts))
    print(f"Material report in {out}/performance.html")


def material(directory, rows):
    data = (directory / "inputs.txt").read_text().splitlines()
    native = "linux_6_live_init=native" in data
    storage = "virtio" if "linux_6_live_storage=virtio" in data else "MMC"
    return ("native" if native else "stock",
            "Material UI · " + ("Linux 6 native startup" if native else "matched startup"),
            f"Linux 3 stock init and MMC · Linux 6 {'native' if native else 'stock'} init and {storage}",
            rows)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("directory", type=Path)
    ap.add_argument("--pairs", type=int, help="validate raw panel logs instead of a combined run")
    args = ap.parse_args()
    out = args.directory
    if args.pairs is not None:
        require(1 <= args.pairs <= 99, "Expected 1 to 99 pairs")
        sections = [material(out, panel(out, args.pairs))]
    else:
        paths = dict(line.split(maxsplit=1) for line in (out / "results.txt").read_text().splitlines())
        native, stock, kernel = (Path(paths[key + ".log"]) for key in ("panel-native", "panel-stock", "kernel"))
        for key in ("frames.sha256", "sweep.sha256"):
            require((native / key).read_bytes() == (stock / key).read_bytes(), "Mismatched panel frames")
        sections = [material(path, read_rows(path)) for path in (native, stock)]
        require([s[0] for s in sections] == ["native", "stock"], "Wrong panel init")
        sections.append(("kernel", "Kernel and audio", "identical ARM workload and input files", read_rows(kernel)))
    report(out, sections)


if __name__ == "__main__":
    main()
