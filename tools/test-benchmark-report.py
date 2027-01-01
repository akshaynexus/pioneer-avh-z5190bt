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
        self.assertEqual(rows[1]["over_60hz"], 72)
        self.assertEqual(rows[1]["tap_frame_p50_us"], 32001)
        self.assertEqual(len((self.directory / "moves.csv").read_text().splitlines()), 145)
        bench["report"](self.directory, [("stock", "Matched", "QEMU", rows)])
        self.assertIn("50.0 fps", (self.directory / "performance.html").read_text())

    def test_reject_unmatched_or_corrupt_traces(self):
        for old, new in [
            (" 171 100 ", " 173 100 "), ("a" * 64, "b" * 64),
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
