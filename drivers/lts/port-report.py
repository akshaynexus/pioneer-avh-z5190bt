#!/usr/bin/env python3
"""Join the stock driver inventory to actual Linux 6 lab results."""
import argparse
from collections import Counter
import csv
from html import escape
import json
from pathlib import Path


# Describe specific evidence for every partial port. A marker is local to
# its log. A second test run in the same log is significant for reloads.
GUESTS = ("boot.log", "gerda-boot.log")
REGISTERS, ROM = "board/registers.log", "board/rom.log"
PORTS = [
    ("ISC", "iscdrv", "Stock libcom workers, message queues, slot wakeups and rollback",
     "Live peer, shared memory ownership and interrupts",
     {GUESTS: "ISC-MESSAGES ISC-COM ISC-SLOT ISC-IPC ISC-HANDOFF ISC-ROLLBACK ISC-MAP-GUARD ISC-RELOAD",
      "gerda-boot.log": "ISC-RESERVED"}),
    ("PCM audio", "gerda_pcm", "Stock ALSA playback, delayed microphone startup, capture and xrun recovery",
     "DMA, clocks, real capture and output",
     {GUESTS: "PCM AUDIO24 AUDIO-BRIDGE PHONE-XRUN PHONE-ALSA", "gerda-boot.log": "PCM-RESERVED"}),
    ("Video", "vpu", "Stock OpenMAX, GStreamer, 120 AVC submissions per load and software pixels",
     "Physical decode, interrupts, buffers and display timing",
     {GUESTS: "VPU-AVC VPU-OMX VPU-GST VPU-SOFTWARE VPU-STREAM VPU-STREAM VPU-IRQ VPU-RECOVERY VPU-RELOAD",
      "gerda-boot.log": "VPU-RESERVED"}),
    ("USB gadget", "panasonic_udc g_carplay g_iap2 usb_f_iap2",
     "Panasonic model, iAP2, two-way NCM data, USB audio and reset",
     "Physical ports, phone enumeration and end-to-end sessions",
     {GUESTS: "UDC UDC-IRQ UDC-IAP2 UDC-NCM-DATA UDC-NCM-RELEASE UAC2 USB"}),
    ("USB host", "ehci-hcd", "Stock power, pin and setup register traces, port power files and module reload",
     "Physical ports, PHY tuning, DMA through the L2 cache and over-current",
     {"board/ehci.log": "GERDA-EHCI-REFERENCE", "board/rootfs.log": "LTS-MODULES LTS-HUB"}),
    ("Android accessory", "aoa-acs aoa-hid", "Bulk and HID traffic, stalls, suspend and reset",
     "Phone compatibility, reconnects and sustained traffic",
     {GUESTS: "AOA AOA-HALT AOA-PM AA-USB"}),
    ("Ethernet", "smsc911x", "Stock bridge operations and UDP bursts across two module loads",
     "PHY, bus timing and interrupt polarity",
     {"board/smsc.log": "GERDA-SMSC911X-BRIDGE",
      ROM: "GERDA-MDIO GERDA-SMSC911X-UDP GERDA-SMSC911X-UDP GERDA-SMSC911X"}),
    ("GPIO", "gpio-gerdac", "Boot pins, bank operations, interrupt handling and power latch logic",
     "Pin routing and electrical behavior",
     {REGISTERS: "GERDA-BOOT-PINS GERDA-GPIO-BANKS GERDA-GPIO",
      ROM: "GERDA-GPIO-IRQ GERDA-GPIO-VECTOR GERDA-GPIO-SMP GERDA-GPIO-CDEV GERDA-GPIO-SYSFS"}),
    ("I²C", "i2c-mn", "Channel 3 transfers, rate controls, timeouts and resume",
     "Input clock, pin routing and attached devices",
     {GUESTS: "I2C-CONTROL I2C-IO I2C-IRQ I2C-RECOVERY I2C-PM I2C-RELOAD"}),
    ("NOR flash", "nor-mn", "Read-only boot, modelled programs, erase and recovery",
     "Physical chip timing and power-loss behavior",
     {"board/machine.log": "GERDA-ROOT",
      "board/nor.log": "GERDA-NOR-POLICY GERDA-NOR-READ GERDA-NOR-PROGRAM GERDA-NOR-RECOVERY GERDA-NOR-DATA"}),
    ("Serial", "8250_mn", "UART, SIOEXT, TTY transfers and interrupts",
     "Physical pins, flow control and sustained baud rates",
     {REGISTERS: "GERDA-UART GERDA-SIOEXT",
      ROM: "GERDA-UART-TTY GERDA-SIOEXT-TTY GERDA-SERIAL-IRQ"}),
]


def verify(root):
    with (root / "driver-coverage.tsv").open(newline="") as f:
        rows = list(csv.DictReader(f, delimiter="\t"))
    counts = Counter(r["classification"] for r in rows)
    if (Counter(r["stock_type"] for r in rows) != {"module": 35, "builtin": 128}
            or len({r["stock_path"] for r in rows}) != len(rows)
            or any(not r["build_evidence"] for r in rows)):
        raise ValueError("Incomplete or duplicated stock inventory")
    partial = [Path(r["stock_path"]).stem for r in rows if r["classification"] == "partial-port"]
    if sorted(partial) != sorted(mod for _, mods, *_ in PORTS for mod in mods.split()):
        raise ValueError("Reconcile partial ports with the 8.11 inventory")
    logs, areas = {}, []
    for name, mods, tested, remaining, checks in PORTS:
        evidence = {}
        for files, markers in checks.items():
            for filename in (files if isinstance(files, tuple) else (files,)):
                if filename not in logs:
                    logs[filename] = Counter((root / filename).read_text(errors="replace").splitlines())
                needed = Counter(f"AVH-{m}-PASS" for m in markers.split())
                missing = needed - logs[filename]
                if missing:
                    raise ValueError(f"{filename} lacks {dict(missing)} for {name}")
                evidence.setdefault(filename, {}).update(needed)
        areas.append(dict(area=name, stock=mods.split(), tested=tested, evidence=evidence,
                          hardware_verified=False, outstanding=remaining))
    return dict(entries=len(rows), stock="CVJ2791-G 8.11", counts=counts, areas=areas)


def render(data):
    c = data["counts"]
    kinds = [
        ("Upstream", sum(c[k] for k in ("upstream-module", "upstream-builtin", "upstream-feature")), 2),
        ("Renamed or library", c["renamed"] + c["library-only"], 3),
        ("Partial", c["partial-port"], 1),
        ("Retired API", c["retired-api"], 4),
    ]
    if sum(n for _, n, _ in kinds) != data["entries"]:
        raise ValueError("Unrecognized driver classification")
    bar = "".join(f'<i style="flex:{n};background:var(--chart-{color},var(--c{color}))"></i>'
                  for _, n, color in kinds)
    legend = "".join(f'<span><b style="color:var(--chart-{color},var(--c{color}))">{n}</b> {name}</span>'
                     for name, n, color in kinds)
    rows = "".join(
        f'<tr><th scope="row">{escape(a["area"])}<small>{len(a["stock"])} '
        f'{"entry" if len(a["stock"]) == 1 else "entries"}</small></th>'
        f'<td>{escape(a["tested"])}</td><td>{escape(a["outstanding"])}</td></tr>'
        for a in data["areas"])
    return f"""<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Gerda • Linux 6 driver coverage</title><style>
body{{margin:0;font:14px/1.45 var(--font-sans,system-ui);color:var(--foreground,#213041)}}
main{{--c1:#9354ce;--c2:#047c80;--c3:#4563b4;--c4:#b76514;max-width:900px;margin:auto}}
h2{{font-size:17px;margin:12px 0 4px}}small,p{{font-size:12px;color:var(--muted-foreground,#647282);display:block}}
p{{margin:5px 0 12px}}.bar,.legend{{display:flex;gap:2px}}.bar{{height:13px;border-radius:4px;overflow:hidden}}
.legend{{flex-wrap:wrap;gap:5px 18px;margin-top:6px;font-size:13px}}.legend b{{font-size:16px}}
table{{width:100%;border-collapse:collapse;table-layout:fixed;font-size:13px;text-align:left}}
th,td{{border-bottom:1px solid var(--border,#ddd);padding:8px 10px 8px 0;vertical-align:top;overflow-wrap:anywhere}}
th:first-child{{width:22%}}td:last-child{{padding-right:0}}small{{font-weight:400}}
@media(max-width:490px){{table{{font-size:12px}}th,td{{padding-right:6px}}}}
</style><main><h2>Linux 6 coverage of {data['entries']} factory kernel entries</h2>
<p>Stock 8.11 uses Linux 3.14.19. The Linux 6.18.71 inventory maps 35 modules and 128 built-ins. A build match alone cannot confirm hardware support.</p>
<div class="bar" aria-hidden="true">{bar}</div><div class="legend">{legend}</div>
<h2>What the partial ports can do</h2>
<p>Each row requires passing logs for the listed software paths. The physical board has not been tested.</p>
<table><thead><tr><th>Port</th><th>Passed in emulation</th><th>Still needs hardware</th></tr></thead>
<tbody>{rows}</tbody></table><p>The six retired entries are five kernel crypto interfaces and one networking interface. The physical touch sensor, LCD refresh and live wireless sessions remain unverified.</p></main></html>"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    data = verify(args.root)
    html = render(data)
    dest = args.output or args.root
    dest.mkdir(parents=True, exist_ok=True)
    (dest / "ports.json").write_text(json.dumps(data, indent=2) + "\n")
    (dest / "ports.html").write_text(html)
    print(f"Verified emulation records for {data['counts']['partial-port']} partial ports across {len(data['areas'])} areas")


if __name__ == "__main__":
    main()
