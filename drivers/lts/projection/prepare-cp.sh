#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Adapt the staged copy only. LIVI's pairing, MFi and crypto stay unchanged.
set -euo pipefail
[[ $# == 2 ]] || { echo "Usage: $0 STAGED_NATIVE LIVI_REPOSITORY" >&2; exit 2; }
native=$(realpath -e "$1")
src=$(realpath -e "$2")
rev=7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d
unit=$native/crates/avh-projection/src
cp=$native/crates/livi-cp/src
[[ -d $unit && $native != "$src/native" ]]
tmp=$(mktemp -d "$native/.avh-cp.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
git -C "$src" archive "$rev" native/crates/{livi-screen-stream/src/lib.rs,livi-audio/src/stream.rs,livi-video/src/nal.rs} |
    tar -xf - -C "$tmp" --strip-components=2

# Use the real LIVI wire parsers without their desktop GLib/GStreamer adapters.
# The screen sink moves with a Tokio task and must be Send.
sed -e '/^#\[cfg(test)\]/,$d' -e 's/use livi_video::nal::/use super::nal::/' \
    -e 's/^pub trait ScreenSink {/pub trait ScreenSink: Send {/' \
    "$tmp/livi-screen-stream/src/lib.rs" > "$unit/cp_screen.rs"
sed -e '/^fn aac_freq_index/,$d' -e '/^pub use livi_output_proto::audio::/d' \
    "$tmp/livi-audio/src/stream.rs" > "$unit/cp_audio.rs"
sed '/^#\[cfg(test)\]/,$d' "$tmp/livi-video/src/nal.rs" > "$unit/cp_nal.rs"
grep -q '^pub trait ScreenSink: Send' "$unit/cp_screen.rs"
grep -q '^    pub fn push_resent' "$unit/cp_audio.rs"
grep -q '^pub fn detect_codec' "$unit/cp_nal.rs"

# The appliance accepts one H.264 display and the 48 kHz PCM music profile.
# Omit voice, telephony, mic and compression offers from the discovery plist.
sed -i -e '/^        base(100, None),/,/^        base(102, Some("default")),/c\        base(100, Some("media")),' \
    -e '/^    let pcm_voice = /,/^}/c\    let pcm_media = if is48 { 0x8000 } else { 0x800 };\n    Value::Array(vec![f(100, "media", pcm_media, None)])\n}' \
    -e '/^            Value::String("vocoderInfo".into()),/d' \
    -e '/^        hid::telephony_device(\&main_uuid),/d' \
    -e 's/^        CARPLAY_FEATURES$/        CARPLAY_FEATURES \& !(livi_core_proto::features::AUDIO_FORMAT_3 | livi_core_proto::features::AUDIO_UNENCRYPTED)/' \
    "$cp/info.rs"
# Preserve the existing pair-verify checks before applying narrower output
# limits. A failed socket bind must never be returned as a successful SETUP.
sed -i -e '/^        let (port, receiver) = self.ctx.media.open_screen/i\        if cluster { return Err("no secondary display".into()); }' \
    -e '/^        let (port, receiver) = self.ctx.media.open_screen/a\        if port == 0 { return Err("screen listener unavailable".into()); }' \
    -e '/^        let fmt = int(sd.get("audioFormat"));/a\        if kind != STREAM_MAIN_AUDIO || fmt != 0x8000 || profile.kind != AudioKind::Media || int(sd.get("dataPort")) != 0 {\n            return Err("only 48 kHz stereo PCM media output is available".into());\n        }' \
    -e '/^        let opened = self.ctx.media.open_audio/a\        if opened.data_port == 0 || opened.control_port == 0 { return Err("audio listener unavailable".into()); }' \
    "$cp/stack/setup.rs"
# Decode and validate the full response body during the loopback self-test.
sed -i 's/^pub(crate) mod bplist;/pub mod bplist;/' "$cp/lib.rs"
grep -q 'only 48 kHz stereo PCM media output' "$cp/stack/setup.rs"
grep -q 'no secondary display' "$cp/stack/setup.rs"
grep -q 'Value::Array(vec!\[f(100, "media", pcm_media, None)\])' "$cp/info.rs"
