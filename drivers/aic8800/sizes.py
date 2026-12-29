"""Report per-file XZ-6 streams independently of tar and SquashFS overhead."""
import lzma
from pathlib import Path

total = compressed = 0
print("    bytes      XZ-6  path")
for path in sorted(Path("rootfs").rglob("*")):
    if path.is_file():
        data = path.read_bytes()
        size = len(lzma.compress(data, preset=6))
        total += len(data)
        compressed += size
        print(f"{len(data):9} {size:9}  {path}")
print(f"{total:9} {compressed:9}  TOTAL (independent streams)")
print(f"{Path('aic8800.tar.xz').stat().st_size} bytes in aic8800.tar.xz")
