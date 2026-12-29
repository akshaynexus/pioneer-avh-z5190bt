# ARM receiver dependency notices

These tables cover the normal dependency graph of the `avh-panel` static library.
The crate links identify the exact crates.io releases in the workspace
`Cargo.lock`. The middle column reproduces each package's Cargo license field.
The last column links the original files by upstream filename. Packages with
byte-identical files share one copy.

## ARM target

```sh
cargo tree --locked --offline -p avh-panel --target armv7a-none-eabi --edges normal,no-proc-macro
```

The three local packages `avh-panel`, `avh-controls` and `avh-state` have no
license specified in their manifests. The notices here cover dependencies only.

| Crate and version | Cargo license | Upstream files |
| --- | --- | --- |
| [ab_glyph 0.2.33](https://crates.io/crates/ab_glyph/0.2.33) | Apache-2.0 | [LICENSE](ab_glyph-LICENSE.txt) |
| [ab_glyph_rasterizer 0.1.10](https://crates.io/crates/ab_glyph_rasterizer/0.1.10) | Apache-2.0 | [LICENSE](ab_glyph-LICENSE.txt) |
| [arrayref 0.3.9](https://crates.io/crates/arrayref/0.3.9) | BSD-2-Clause | [LICENSE](arrayref-LICENSE.txt) |
| [arrayvec 0.7.9](https://crates.io/crates/arrayvec/0.7.9) | MIT OR Apache-2.0 | [LICENSE-APACHE](arrayvec-LICENSE-APACHE.txt), [LICENSE-MIT](arrayvec-LICENSE-MIT.txt) |
| [bytemuck 1.25.2](https://crates.io/crates/bytemuck/1.25.2) | Zlib OR Apache-2.0 OR MIT | [LICENSE-APACHE](bytemuck-LICENSE-APACHE.txt), [LICENSE-MIT](bytemuck-LICENSE-MIT.txt), [LICENSE-ZLIB](bytemuck-LICENSE-ZLIB.txt) |
| [cfg-if 1.0.5](https://crates.io/crates/cfg-if/1.0.5) | MIT OR Apache-2.0 | [LICENSE-APACHE](arrayvec-LICENSE-APACHE.txt), [LICENSE-MIT](cfg-if-LICENSE-MIT.txt) |
| [core_maths 0.1.1](https://crates.io/crates/core_maths/0.1.1) | MIT | [LICENSE](core_maths-LICENSE.txt) |
| [itoa 1.0.19](https://crates.io/crates/itoa/1.0.19) | MIT OR Apache-2.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt) |
| [libm 0.2.16](https://crates.io/crates/libm/0.2.16) | MIT | `licenses/libm.txt` |
| [linked_list_allocator 0.10.6](https://crates.io/crates/linked_list_allocator/0.10.6) | Apache-2.0/MIT | [LICENSE-APACHE](linked_list_allocator-LICENSE-APACHE.txt), [LICENSE-MIT](linked_list_allocator-LICENSE-MIT.txt) |
| [log 0.4.35](https://crates.io/crates/log/0.4.35) | MIT OR Apache-2.0 | [LICENSE-APACHE](arrayvec-LICENSE-APACHE.txt), [LICENSE-MIT](log-LICENSE-MIT.txt) |
| [memchr 2.8.4](https://crates.io/crates/memchr/2.8.4) | Unlicense OR MIT | [COPYING](memchr-COPYING.txt), [LICENSE-MIT](memchr-LICENSE-MIT.txt), [UNLICENSE](memchr-UNLICENSE.txt) |
| [owned_ttf_parser 0.25.3](https://crates.io/crates/owned_ttf_parser/0.25.3) | Apache-2.0 | [LICENSE](ab_glyph-LICENSE.txt) |
| [serde 1.0.230](https://crates.io/crates/serde/1.0.230) | MIT OR Apache-2.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt) |
| [serde_core 1.0.230](https://crates.io/crates/serde_core/1.0.230) | MIT OR Apache-2.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt) |
| [serde_json 1.0.157](https://crates.io/crates/serde_json/1.0.157) | MIT OR Apache-2.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt) |
| [spin 0.9.9](https://crates.io/crates/spin/0.9.9) | MIT | [LICENSE](spin-LICENSE.txt) |
| [strict-num 0.1.1](https://crates.io/crates/strict-num/0.1.1) | MIT | [LICENSE](strict-num-LICENSE.txt) |
| [tiny-skia 0.11.4](https://crates.io/crates/tiny-skia/0.11.4) | BSD-3-Clause | [LICENSE](tiny-skia-LICENSE.txt) |
| [tiny-skia-path 0.11.4](https://crates.io/crates/tiny-skia-path/0.11.4) | BSD-3-Clause | [LICENSE](tiny-skia-LICENSE.txt) |
| [ttf-parser 0.25.1](https://crates.io/crates/ttf-parser/0.25.1) | MIT OR Apache-2.0 | [LICENSE-APACHE](arrayvec-LICENSE-APACHE.txt), [LICENSE-MIT](ttf-parser-LICENSE-MIT.txt) |
| [zmij 1.0.23](https://crates.io/crates/zmij/1.0.23) | MIT | [LICENSE-MIT](serde-LICENSE-MIT.txt) |

The kit's `licenses/libm.txt` is the crate's `LICENSE.txt` copied from
`third_party/libm/LICENSE.txt`. [Additional math notices](libm-headers.txt)
reproduce source headers from `src/math/{acos,atan,exp,k_tan,exp2,cbrt}.rs`
in that order. The `exp2f.rs` notice matches `exp2.rs`. The
[rasterizer header](ab_glyph_rasterizer-header.txt) comes from
`ab_glyph_rasterizer/src/raster.rs`.

Additional copyright lines from the two tiny-skia crates' source headers,
with repeated lines shown once, accompany their [shared license](tiny-skia-LICENSE.txt).

```text
// Copyright 2006 The Android Open Source Project
// Copyright 2008 The Android Open Source Project
// Copyright 2009 The Android Open Source Project
// Copyright 2011 Google Inc.
// Copyright 2011 The Android Open Source Project
// Copyright 2012 Google Inc.
// Copyright 2014 Google Inc.
// Copyright 2016 Google Inc.
// Copyright 2018 Google Inc.
// Copyright 2020 Yevhenii Reizner
```

## Host procedural macro

Using `--edges normal` in the command above also shows the following crates.
Cargo builds this branch for the host to expand Serde derives during compilation.

| Crate and version | Cargo license | Upstream files |
| --- | --- | --- |
| [proc-macro2 1.0.107](https://crates.io/crates/proc-macro2/1.0.107) | MIT OR Apache-2.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt) |
| [quote 1.0.47](https://crates.io/crates/quote/1.0.47) | MIT OR Apache-2.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt) |
| [serde_derive 1.0.230](https://crates.io/crates/serde_derive/1.0.230) | MIT OR Apache-2.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt) |
| [syn 3.0.10](https://crates.io/crates/syn/3.0.10) | MIT OR Apache-2.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt) |
| [unicode-ident 1.0.27](https://crates.io/crates/unicode-ident/1.0.27) | (MIT OR Apache-2.0) AND Unicode-3.0 | [LICENSE-APACHE](serde-LICENSE-APACHE.txt), [LICENSE-MIT](serde-LICENSE-MIT.txt), [LICENSE-UNICODE](unicode-ident-LICENSE-UNICODE.txt) |

## Rust target libraries

The `armv7a-none-eabi` sysroot supplied with [Rust 1.100.1](https://github.com/rust-lang/rust/tree/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/library)
contains `core`, `alloc` and `compiler_builtins`. These notices come from that
toolchain. Recheck them when changing toolchains.

* `core` and `alloc` — [Apache-2.0](rust-Apache-2.0.txt) OR [MIT](rust-MIT.txt).
  Copyright: The Rust Project Developers (see https://thanks.rust-lang.org)
* `library/core/src/unicode` except `mod.rs` — [Unicode-3.0](rust-Unicode-3.0.txt).
  Copyright: 1991-2024 Unicode, Inc
* `library/stdarch/crates/core_arch` — [LICENSE-MIT](core_arch-LICENSE-MIT.txt)
  and [LICENSE-APACHE](arrayvec-LICENSE-APACHE.txt).
* `library/portable-simd/crates/core_simd` — [LICENSE-MIT](core_simd-LICENSE-MIT.txt)
  and `LICENSE-APACHE` (identical to `third_party/material/LICENSE`, packaged as
  `licenses/LICENSE`).
* `compiler_builtins` 0.1.160 — [compiler-builtins/LICENSE.txt](compiler-builtins-LICENSE.txt)
  includes the LLVM exception and compiler-rt notices. The bundled
  `compiler-builtins/libm/LICENSE.txt` matches `licenses/libm.txt`.

The first two entries use the in-tree notices from
`share/doc/rust/COPYRIGHT-library.html` and texts from `share/doc/rust/licenses/`.
The other files come from `lib/rustlib/src/rust/library/` under `rustc --print sysroot`.
