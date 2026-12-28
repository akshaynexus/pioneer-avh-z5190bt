//! Run the stock 8.11 ARM Linux 3.14.19 SquashFS XZ decoder in a process-local
//! CPU. Use emulated memory for slab/page allocations and buffer_heads. No
//! device I/O, no bootloader, no patches and no kernel code on the host CPU.
use super::{uc_emu_start, uc_mem_read, Cpu, LR, PC, R0, SP, STACK, STOP};
use std::{ffi::c_void, ptr};
#[link(name = "lzma")]
extern "C" {
    fn lzma_stream_buffer_decode(
        limit: *mut u64,
        flags: u32,
        allocator: *const c_void,
        src: *const u8,
        pos: *mut usize,
        n: usize,
        dst: *mut u8,
        done: *mut usize,
        size: usize,
    ) -> i32;
}
const BASE: u32 = 0xc0008000;
const TABLE: u32 = 0xc044d3e8;
const SLAB: u32 = 0xc00a14ec;
const PAGES: u32 = 0xc007ab1c;
const VMALLOC: u32 = 0xc009c0d4;
// Synthetic guest RAM with independent input, output and allocator regions.
const SB: u32 = 0x1000000;
const OPTIONS: u32 = SB + 0x1000;
const STREAM: u32 = SB + 0x2000;
const DEC: u32 = SB + 0x3000;
const LZMA: u32 = SB + 0x4000;
const DICT: u32 = SB + 0x10000;
const INPUT: u32 = SB + 0x30000;
const OUTPUT: u32 = SB + 0x60000;
const HEADS: u32 = SB + 0x80000;
const PTRS: u32 = SB + 0x83000;
const ACTOR: u32 = SB + 0x84000;
const OUT_PAGES: u32 = SB + 0x85000;
const BLOCK: usize = 131072;
const MAGIC: &[u8] = b"\xfd7zXZ\0";
fn put(c: &Cpu, addr: u32, value: u32) {
    c.write(addr, &value.to_le_bytes())
}
fn cpu_run(c: &Cpu, from: u32, to: u32) {
    // Unmodified code, bounded wall time. Only pinned image bytes and
    // compiler-generated SquashFS streams are used.
    let code = unsafe { uc_emu_start(c.0, from.into(), to.into(), 5_000_000, 0) };
    assert_eq!(
        (code, c.reg(PC)),
        (0, to),
        "Unexpected decoder stop from {from:#x} at {:#x}",
        c.reg(PC)
    );
}
fn enter(c: &Cpu, func: u32, args: &[u32], allocations: &[(u32, u32)]) {
    c.set(SP, STACK);
    c.set(LR, STOP);
    for (n, &v) in args.iter().enumerate() {
        if n < 4 {
            c.set(R0 + n as i32, v)
        } else {
            put(c, STACK + 4 * (n as u32 - 4), v)
        }
    }
    // Provide memory at the actual Linux allocator entry points. Resume at
    // the return address. These are the only external services supplied.
    let mut pc = func;
    for &(allocator, buffer) in allocations {
        cpu_run(c, pc, allocator);
        if allocator == VMALLOC {
            assert_eq!(c.reg(R0), BLOCK as u32)
        }
        if allocator == PAGES {
            assert_eq!(c.reg(R0 + 1), 3)
        }
        c.set(R0, buffer);
        pc = c.reg(LR);
    }
    cpu_run(c, pc, STOP);
}
fn decoder(kernel: &[u8]) -> Cpu {
    assert_eq!(kernel.len(), 6_225_768);
    let c = Cpu::new(false);
    c.load(BASE, kernel);
    c.map(0xc064c000, 4096, 3); // empty slab cache table in kernel BSS
    c.map(SB, 0x90000, 3);
    // struct squashfs_decompressor, fs/squashfs/decompressor.h. ID 4,
    // supported, named "xz", with real comp_opts/init/uncompress functions.
    assert_eq!(
        [0, 4, 8, 12, 16, 24].map(|i| c.get(TABLE + i)),
        [0xc01550c0, 0xc0155020, 0xc0155000, 0xc0154e20, 4, 1]
    );
    assert_eq!(c.get(c.get(TABLE + 20)) & 0xffffff, 0x7a78);
    put(&c, SB + 0x68, BLOCK as u32);
    enter(&c, c.get(TABLE + 4), &[SB, 0, 0], &[(SLAB, OPTIONS)]);
    assert_eq!((c.reg(R0), c.get(OPTIONS)), (OPTIONS, BLOCK as u32));
    enter(
        &c,
        c.get(TABLE),
        &[SB, OPTIONS],
        &[(SLAB, STREAM), (SLAB, DEC), (PAGES, LZMA), (VMALLOC, DICT)],
    );
    assert_eq!((c.reg(R0), c.get(STREAM)), (STREAM, DEC));
    put(&c, ACTOR, OUT_PAGES);
    put(&c, ACTOR + 4, 32);
    put(&c, ACTOR + 8, BLOCK as u32);
    for i in 0..32 {
        put(&c, OUT_PAGES + 4 * i, OUTPUT + 4096 * i)
    }
    c
}
fn decompress(c: &Cpu, encoded: &[u8], offset: usize, block: usize, expected: &[u8]) {
    // The allocator, buffer_head and page actor layout match the code in
    // fs/squashfs/xz_wrapper.c. Exercise both Linux storage granularities.
    let first = offset % block;
    let count = (first + encoded.len()).div_ceil(block);
    assert!(count <= 129);
    put(c, SB + 4, block as u32);
    c.write(INPUT + first as u32, encoded);
    for i in 0..count as u32 {
        let head = HEADS + i * 64;
        put(c, PTRS + i * 4, head);
        put(c, head + 28, INPUT + i * block as u32);
        put(c, head + 56, 1);
    }
    let size = expected.len();
    put(c, ACTOR + 12, 0);
    enter(
        c,
        c.get(TABLE + 12),
        &[
            SB,
            STREAM,
            PTRS,
            count as u32,
            first as u32,
            encoded.len() as u32,
            ACTOR,
        ],
        &[],
    );
    assert_eq!(c.reg(R0) as usize, size, "ARM output length at {offset:#x}");
    for i in 0..count as u32 {
        assert_eq!(c.get(HEADS + i * 64 + 56), 0)
    }
    let mut out = vec![0; size];
    // SAFETY: mapped guest output and a live host vector of exactly size bytes.
    assert_eq!(
        unsafe { uc_mem_read(c.0, OUTPUT.into(), out.as_mut_ptr(), size) },
        0
    );
    assert!(out == expected, "ARM output differs at {offset:#x}");
}
pub fn check(input: &[u8]) {
    let shard: usize = std::env::args().nth(2).unwrap().parse().unwrap();
    let jobs: usize = std::env::args().nth(3).unwrap().parse().unwrap();
    assert!(shard < jobs && jobs <= 32);
    let (kernel, image) = input.split_at(6_225_768);
    assert_eq!(&image[0..4], b"hsqs");
    assert_eq!(&image[12..16], &(BLOCK as u32).to_le_bytes());
    assert_eq!(&image[20..22], &4u16.to_le_bytes());
    assert_eq!(
        u16::from_le_bytes(image[24..26].try_into().unwrap()) & (1 << 10),
        0
    );
    let used = u64::from_le_bytes(image[40..48].try_into().unwrap()) as usize;
    assert!(used <= image.len());
    let cpu = decoder(kernel);
    let mut expected = vec![0; BLOCK];
    for (index, p) in image[..used]
        .windows(MAGIC.len())
        .enumerate()
        .filter_map(|(i, w)| (w == MAGIC).then_some(i))
        .enumerate()
    {
        if index % jobs != shard {
            continue;
        }
        let src = &image[p..used];
        let (mut n, mut size, mut limit) = (0, 0, 16u64 << 20);
        // SAFETY: disjoint bounded slices. liblzma returns the byte length
        // of one complete stream. Require CRC32 and check the ARM result.
        assert_eq!(&src[6..8], &[0, 1]);
        let code = unsafe {
            lzma_stream_buffer_decode(
                &mut limit,
                0,
                ptr::null(),
                src.as_ptr(),
                &mut n,
                src.len(),
                expected.as_mut_ptr(),
                &mut size,
                BLOCK,
            )
        };
        assert_eq!(code, 0, "Host XZ stream at {p:#x}");
        assert!((1..=BLOCK).contains(&size) && (1..=BLOCK).contains(&n));
        for granularity in [1024, 4096] {
            decompress(&cpu, &src[..n], p, granularity, &expected[..size]);
        }
        println!("{index} {p} {n} {size}");
    }
}
