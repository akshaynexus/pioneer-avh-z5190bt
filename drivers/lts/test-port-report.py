#!/usr/bin/env python3
"""The lab must reject incomplete emulation evidence and inventory drift."""
from collections import defaultdict
from pathlib import Path
import runpy
import tempfile
import unittest

report = runpy.run_path(str(Path(__file__).with_name("port-report.py")))


class PortReport(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        rows = ["stock_type\tstock_path\tclassification\tbuild_evidence"]
        logs = defaultdict(list)
        for _, modules, _, _, checks in report["PORTS"]:
            for module in modules.split():
                rows.append(f"module\t{module}.ko\tpartial-port\tport.o")
            for files, markers in checks.items():
                for path in (files if isinstance(files, tuple) else (files,)):
                    logs[path].extend(f"AVH-{m}-PASS" for m in markers.split())
        rows.extend(f"module\tother{i}.ko\tupstream-module\tf.ko" for i in range(21))
        rows.extend(f"builtin\tbuiltin{i}.ko\tupstream-builtin\tb.o" for i in range(128))
        self.inventory = self.root / "driver-coverage.tsv"
        self.inventory.write_text("\n".join(rows) + "\n")
        for path, lines in logs.items():
            (self.root / path).parent.mkdir(exist_ok=True)
            (self.root / path).write_text("\n".join(lines) + "\n")

    def test_requires_both_guests_and_reload(self):
        data = report["verify"](self.root)
        self.assertTrue(all(not r["hardware_verified"] for r in data["areas"]))
        self.assertIn("163 factory", report["render"](data))
        for name, marker in [("boot.log", "AVH-PCM-PASS"), ("gerda-boot.log", "AVH-ISC-IPC-PASS"),
                             ("boot.log", "AVH-ISC-COM-PASS"), ("gerda-boot.log", "AVH-VPU-STREAM-PASS"),
                             ("board/rom.log", "AVH-GERDA-SMSC911X-UDP-PASS")]:
            file = self.root / name
            good = file.read_text()
            file.write_text(good.replace(marker, marker + "-SKIPPED", 1))
            with self.assertRaisesRegex(ValueError, marker):
                report["verify"](self.root)
            file.write_text(good)

    def test_rejects_unmatched_partial_port(self):
        self.inventory.write_text(self.inventory.read_text().replace("vpu.ko", "other_vpu.ko"))
        with self.assertRaisesRegex(ValueError, "partial ports"):
            report["verify"](self.root)


if __name__ == "__main__":
    unittest.main()
