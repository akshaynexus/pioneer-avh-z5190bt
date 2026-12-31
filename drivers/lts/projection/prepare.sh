#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Keep the GPL receiver in its own workspace, independent of the Linux 3 tools.
set -euo pipefail
[[ $# == 2 ]] || { echo "Usage: $0 NEW_DIRECTORY LIVI_REPOSITORY" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
rev=7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d
src=$(realpath -e "$2")
git -C "$src" cat-file -e "$rev^{commit}"
mkdir "$1"
dest=$(realpath "$1")
pkgs=(livi-{base,aa-stack,aa-proto,core-proto,crypto,cfg,cp,net,netstack,session-io,wifi,output-proto})
git -C "$src" archive "$rev" LICENSE NOTICE native/Cargo.toml \
    scripts/firmware/rootfs/etc/hostapd.conf "${pkgs[@]/#/native/crates/}" | tar -xf - -C "$dest"
cd "$dest/native"
# These are dependencies of the desktop, Android host and xtask, none of which
# run on the receiver. Leave the actual protocol and crypto crates pinned.
sed -i -e 's/members = \["crates\/\*", "xtask"\]/members = ["crates\/*"]/' \
    -e '/^description =/d' -e '/^homepage =/d' -e '/^authors =/d' \
    -e '/^\[patch.crates-io\]/,/^$/d' -e '/^nusb-android =/d' Cargo.toml
sed -i '/^nusb-android =/d' crates/livi-session-io/Cargo.toml
sed -i 's/^pub(crate) mod link;/pub mod link;/' crates/livi-aa-stack/src/lib.rs
sed -i 's/^pub(crate) async fn run</pub async fn run</' crates/livi-aa-stack/src/driver.rs
unit=crates/avh-projection
mkdir -p "$unit/src"
cp "$here/Cargo.toml" "$unit/"
cp "$here/Cargo.lock" .
cp "$here"/src/*.rs "$unit/src/"
# Use the very same adapter and single-exchange contract as wireless iAP2.
cp "$here"/../../../receiver/src/{adapter,wired_mfi}.rs "$unit/src/"
cp -r "$here/../../../third_party/livi/iap2-mfi" crates/
printf '\n[lints]\nworkspace = true\n' >> crates/iap2-mfi/Cargo.toml
for f in frame av consts session; do
    git -C "$src" show "$rev:native/crates/livi-aa/src/$f.rs" > "$unit/src/$f.rs"
done
sed -i '/^pub const TCP_PORT:/d' "$unit/src/consts.rs"
# Keep the framing engine. Supply standard WebPKI validation and a per-unit
# client identity. Never copy LIVI's built-in certificate or verifier.
git -C "$src" show "$rev:native/crates/livi-aa/src/tls.rs" |
    sed -n '1,10p;20,48p;48a include!("tls_config.rs");
        /^pub struct TlsEngine/,$ { /^#\[cfg(test)\]/,$!p; }' > "$unit/src/tls.rs"
grep -q '^pub struct TlsEngine' "$unit/src/tls.rs"
sed -i 's/from_mode(0o666)/from_mode(0o600)/g' "$unit/src/session.rs"
# Each process owns a single phone. A transport EOF must release the output
# even if the peer disappears without sending a protocol shutdown message.
sed -i -e '/^    let mut phone_open = true;/d' \
    -e 's/rd.read(\&mut buf), if phone_open =>/rd.read(\&mut buf) =>/' \
    -e '/^                Ok(0) => {$/,/^                }$/c\                Ok(0) => break,' \
    "$unit/src/session.rs"
if grep -q 'phone_open' "$unit/src/session.rs"; then exit 1; fi
# A temporary overlay must not disconnect a phone. The embedded receiver
# gives up its exclusive framebuffer only for an explicit, permanent exit.
video=crates/livi-aa-stack/src/channels/video.rs
grep -Fq 'VideoFocusMode::Native | VideoFocusMode::NativeTransient =>' "$video"
sed -i 's/VideoFocusMode::Native | VideoFocusMode::NativeTransient =>/VideoFocusMode::Native =>/' "$video"
# No microphone source is registered with the virtual receiver.
discovery=crates/livi-aa-stack/src/discovery.rs
sed -n '350p' "$discovery" | grep -q 'id: i32::from(ch::MIC_INPUT)'
sed -i -e '349,356d' -e 's/MediaSourceService, //' "$discovery"
"$here/prepare-cp.sh" "$dest/native" "$src"
# Drop workspace-only entries for packages excluded from this ARM build.
awk '
  FILENAME != "Cargo.toml" {
    if ($0 ~ /workspace[[:space:]]*=[[:space:]]*true/) {
      sub(/[.=[:space:]].*$/, "", $0)
      used[$0]=1
    }
    next
  }
  /^\[profile\./ {exit}
  /^\[/ {deps=($0=="[workspace.dependencies]")}
  !deps || $1 in used || !/^[a-zA-Z0-9_-]+ =/ {print}
' crates/*/Cargo.toml Cargo.toml > Cargo.linux
mv Cargo.linux Cargo.toml
