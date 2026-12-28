#!/usr/bin/env bash
# Copied to the top of each build directory.
set -euo pipefail
cd "$(dirname "$0")"
[[ -f SHA256SUMS && -f reports/container-tests.json ]] || {
    echo 'Run the copy inside a completed build or use ./build.sh replay in the project.' >&2;exit 2;
}
exec 9>out/vm/.test.lock
flock -n 9 || { echo 'The guest is already running.' >&2;exit 1; }
echo 'Verifying this build before booting the read-only ARM guest.'
sha256sum --quiet --check SHA256SUMS
tools/boot-vm.sh --startup
tools/boot-vm.sh --container
echo 'The packaged filesystem passed in QEMU. Physical flashing and phone projection remain unverified.'
