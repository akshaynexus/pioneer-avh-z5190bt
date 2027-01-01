#!/usr/bin/env python3
"""Regression cases for the measured guest trace and its export."""
import runpy
import tempfile
import unittest
from pathlib import Path

bench = runpy.run_path(str(Path(__file__).with_name("benchmark-report.py")))


def trace():
    yield "AVH-FIRST-FRAME 1245000"
    yield "AVH-RESTORED-FRAME 673000"
    yield "AVH-SWEEP-SHA256 " + "a" * 64
    for i in range(24):
        yield f"AVH-EVDEV {i} 19000"
        yield f"AVH-EVDEV-PRESS {i} 2000 15600"
    yield "AVH-SCANOUT 24 19000 19000 19000"
    for i in range(72):
        yield f"AVH-EVDEV-MOVE {i} 8000"
    yield "AVH-EVDEV-CPU 288000"
    yield "AVH-EVDEV-FPS 72 600000 120000 8000 8000 8000 0 5600"
    for i in range(62):
        yield f"AVH-TOUCH {i} 171 100 35400 500 32001 36"
    yield "AVH-RESPONSE 62 35400 35400 35400"
    sweep = [325, 353, 382, 411, 439, 468, 497, 525, 554, 583, 611, 638]
    sweep.extend(sweep[:-1][::-1] + [298])
    for i, x in enumerate(sweep * 3):
        yield f"AVH-DRAG {i} {x} 15400 44 17200"
    yield "AVH-FRAMES 72 1440000 50000 15400 15400 15400 15400 72 0 3168"


class CheckTrace(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.directory = Path(tmp.name)
        self.log = self.directory / "1-6.log"
        self.src = "\n".join(trace()) + "\n"
        self.log.write_text(self.src)
        (self.directory / "1-3.log").write_text(self.src)

    def test_valid(self):
        rows = bench["panel"](self.directory, 1)
        self.assertEqual(rows[0]["fps"], 50.0)
        self.assertEqual(rows[0]["evdev_fps"], 120.0)
        self.assertEqual(rows[1]["over_60hz"], 72)
        self.assertEqual(rows[1]["tap_frame_p50_us"], 32001)
        self.assertEqual(len((self.directory / "moves.csv").read_text().splitlines()), 145)
        bench["report"](self.directory, [("stock", "Matched", "QEMU", rows)])
        self.assertIn("50.0 fps", (self.directory / "performance.html").read_text())

    def test_kernel_identity_audio_and_cpu_counts(self):
        d = self.directory
        (d / "inputs.txt").write_text(
            "machine=vexpress-a9 cpu=cortex-a9 cores=1 memory=256MiB pairs=1\n"
            "workers=2 host_threads_per_trial=1\n")
        pcm = "".join(f"PCM track-{i} aa55\n" for i in range(5))
        (d / "reference.txt").write_text(pcm)
        metrics = "boot_ms free_kib ipc_p50_us ipc_p95_us ipc_p99_us ipc_max_us dsp_p50_us dsp_p95_us dsp_p99_us dsp_max_us late_blocks blocks alac24_ms aac_lc_ms alac24_wide_ms aac_lc_wide_ms"
        table = "run,kernel," + metrics.replace(" ", ",") + "\n"
        for i, version in enumerate(bench["KERNELS"].values()):
            log = d / f"1-{i}.log"
            text = f"kernel {version}\nonline_cpus 1\n{pcm}BENCH-PASS\n"
            log.write_text(text)
            table += f"1,{version},2300,240000,1,2,3,4,6,7,8,9,1,1000,10,20,30,40\n"
        (d / "times.csv").write_text(table)
        section = bench["kernel_section"](d)
        bench["report"](d, [section])
        self.assertIn("1 application CPU", (d / "performance.html").read_text())
        for token in ("aa55", "online_cpus 1", version, "BENCH-PASS"):
            log.write_text(text.replace(token, "wrong"))
            with self.assertRaises(ValueError):
                bench["kernel_section"](d)
        log.write_text(text)
        (d / "times.csv").write_text(table.replace(",6,7,8,9,", ",6,7,8,5,"))
        with self.assertRaises(ValueError):
            bench["kernel_section"](d)

    def test_sustained_gerda(self):
        src = self.src.replace("AVH-EVDEV-FPS 72 600000", "AVH-EVDEV-FPS 720 6000000")
        src += "".join(f"AVH-EVDEV-MOVE {i} 8000\n" for i in range(72, 720))
        self.log.write_text(src)
        rows = bench["panel"](self.directory, 1, True, 720)
        self.assertEqual(rows[0]["evdev_cpu_us"], 400)
        self.assertEqual(rows[0]["slowest_60_us"], 480000)
        (self.directory / "inputs.txt").write_text("linux_6_live_storage=nor\n")
        bench["report"](self.directory, [bench["material"](self.directory, rows)])
        self.assertIn("720 of 720", (self.directory / "performance.html").read_text())
        with self.assertRaises(ValueError):
            bench["panel"](self.directory, 1, True, 72)

    def test_absolute_frame_deadlines_and_trace_validation(self):
        # A late issue must count even if the renderer itself is fast.
        # A frame exactly on a rational deadline still fits.
        raw = []
        previous = 0
        for i in range(240):
            due = i * 1_000_000_000 // 60
            start = max(previous, due + (12_000_000 if 4 <= i < 7 else 0))
            end = start + 6_000_000
            if i == 2:
                end = 50_000_000
            raw.append(f"AVH-PACED-MOVE {i} {start} {end}\n")
            previous = end
        totals = "AVH-PACED-60 240 1 3 960000\n"
        self.log.write_text(self.src + "".join(raw) + totals)
        rows = bench["panel"](self.directory, 1, gerda=True, paced=True)
        self.assertEqual(rows[0]["paced_misses"], 3)
        self.assertEqual(rows[0]["paced_worst_streak"], 3)
        self.assertEqual(rows[0]["paced_ontime_fps"], 59.25)
        perfect = dict(rows[0], paced_misses=0, paced_ontime_fps=60)
        pooled = bench["summarize"](
            [perfect, perfect, rows[0]],
            [(name, "", "", 1, False) for name in ("paced_ontime_fps", "paced_misses")],
            gerda=True,
        )[6]
        self.assertEqual(pooled["paced_ontime_fps"], 59.75)
        self.assertEqual(pooled["paced_misses_count"], 3)
        self.assertEqual(rows[0]["paced_cpu_us"], 4000)
        self.assertEqual(len((self.directory / "paced.csv").read_text().splitlines()), 241)
        bench["report"](self.directory, [("gerda", "Gerda", "Single CPU", rows)])
        self.assertIn("237 of 240", (self.directory / "performance.html").read_text())
        paint = "".join(f"AVH-PAINT-TAP {i} 1500000 13123000\n" for i in range(24))
        for i, record in enumerate(raw):
            start = int(record.split()[2])
            paint += f"AVH-PACED-PAINT {i} {start + 1000000} {start + 2000000} {start + 4000000}\n"
        complete = self.src + "".join(raw) + totals + paint
        self.log.write_text(complete)
        rows = bench["panel"](self.directory, 1, gerda=True, paced=True, paint=True)
        self.assertEqual(rows[0]["paint_misses"], 0)
        self.assertEqual(rows[0]["paint_ontime_fps"], 60)
        self.assertEqual(rows[0]["input_write_p95_ns"], 4000000)
        self.assertEqual(rows[0]["release_write_p50_ns"], 13123000)
        self.assertEqual(len((self.directory / "paint.csv").read_text().splitlines()), 241)
        bench["report"](self.directory, [("gerda", "Gerda", "Single CPU", rows)])
        for bad in (
            complete.replace("AVH-PAINT-TAP 0 ", "AVH-PAINT-TAP 2 "),
            complete.replace("1500000 13123000", "3000000 13123000"),
            complete.replace("1000000 2000000 4000000", "1000000 2000000 7000000"),
            complete.replace("1000000 2000000 4000000", "3000000 2000000 4000000"),
            complete.replace("AVH-PACED-PAINT 0", "INVALID 0"),
        ):
            self.assertNotEqual(complete, bad)
            self.log.write_text(bad)
            with self.assertRaises(ValueError):
                bench["panel"](self.directory, 1, gerda=True, paced=True, paint=True)
        for bad in (
            raw[:-1] + [totals],
            raw + [totals.replace(" 3 ", " 0 ")],
            raw + [totals.replace(" 1 ", " 0 ")],
            raw + [totals, totals],
            raw[:1] + ["AVH-PACED-MOVE 1 1 19000000\n"] + raw[2:] + [totals],
            raw[:1] + ["AVH-PACED-MOVE 1 16666666 16666666\n"] + raw[2:] + [totals],
            raw[:6] + ["AVH-PACED-MOVE 6 100000000 118000000\n"] + raw[7:] + [totals],
        ):
            self.log.write_text(self.src + "".join(bad))
            with self.assertRaises(ValueError):
                bench["panel"](self.directory, 1, gerda=True, paced=True)

    def test_reject_unmatched_or_corrupt_traces(self):
        for old, new in [
            (" 2000 15600", " 2000 17600"), (" 288000", " 0"), (" 120000 ", " 130000 "), (" 171 100 ", " 173 100 "), ("AVH-EVDEV 0 ", "AVH-EVDEV 1 "), ("a" * 64, "b" * 64),
            (" 35400 500 ", " 35400 35401 "), ("AVH-DRAG 1 ", "AVH-DRAG 2 "),
            ("AVH-TOUCH 2 ", "AVH-TOUCH 3 "), (" 17200", " 11000"),
            (" 15400 44 ", " 15400 0 "), (" 50000 ", " 60000 "),
            (" 72 0 ", " 0 72 "), ("AVH-RESTORED-FRAME", "MISSING"),
        ]:
            with self.subTest(old=old):
                self.assertIn(old, self.src)
                self.log.write_text(self.src.replace(old, new, 1))
                with self.assertRaises(ValueError):
                    bench["panel"](self.directory, 1)


if __name__ == "__main__":
    unittest.main()
