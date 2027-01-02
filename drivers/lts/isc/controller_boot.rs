// SPDX-License-Identifier: GPL-2.0-only
// Execute Part 0 controller ROM (CPU 0) ISC initialization at 0x20101f0c in
// Unicorn, verify CPU 0 MMU shareable/WB-WA attributes, hand the generated
// 16 KiB control page and 8 KiB metadata prefix directly to stock Linux
// 3.14.19 iscdrv.ko, and verify iscdrv_mmap preserves cacheable vm_page_prot.
use super::*;

const BIAS: u32 = 0x200fe600;
const CPU0_ISC_INIT: u32 = 0x20101f0c;
const CPU0_ISC_INIT_END: u32 = 0x20102038;
const CPU0_CTRL_VA: u32 = 0x00204000;
const POOL_BASE: u32 = 0xa2000000;
const POOL_PAGES: u32 = 1536;
const META_BYTES: u32 = 8192;
const REMAP_PFN_RANGE: u32 = 0x1f001c;

fn u32_le(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

fn read_bytes(cpu: &Cpu, addr: u32, len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    // SAFETY: live Unicorn handle and bounded destination buffer.
    assert_eq!(
        unsafe { uc_mem_read(cpu.0, addr.into(), buf.as_mut_ptr(), len) },
        0
    );
    buf
}

// Verify Part 0 ROM's ARMv7 L1 MMU section table (0x2010022c..0x201002fc) and
// SCU/SMP enable (0x20100480..0x201004bc) prove identical WB-WA Shareable
// attributes for ISC control (PA 0x00104000 via VA 0x00204000) and the 6 MiB
// ISC shared pool (PA 0xa2000000..0xa2600000).
fn check_cpu0_mmu(avh: &[u8]) {
    let mut pos = (0x2010022c - BIAS) as usize;
    let mut entries = Vec::new();
    loop {
        let va_start = u32_le(avh, pos);
        if va_start == 0xffff_ffff {
            break;
        }
        let pa_start = u32_le(avh, pos + 4);
        let attr = u32_le(avh, pos + 8);
        let va_end = u32_le(avh, pos + 12);
        entries.push((va_start, va_end, pa_start, attr));
        pos += 12;
    }
    let find = |va: u32| {
        *entries
            .iter()
            .find(|&&(s, e, _, _)| va >= s && va < e)
            .unwrap()
    };
    // 0x0001100e: Section | B | C | TEX=001 | S=1 (Normal Inner/Outer WB-WA Shareable)
    // 0x00002002: Section | TEX=010 (Non-shareable Device)
    // 0x00012002: Section | TEX=010 | S=1 (Uncached alias of lower 124 MiB SDRAM)
    assert_eq!(find(0x0010_4000), (0x0010_0000, 0x0020_0000, 0x0010_0000, 0x0000_2002));
    assert_eq!(find(0x0020_4000), (0x0020_0000, 0x0030_0000, 0x0010_0000, 0x0001_100e));
    assert_eq!(find(0x6040_0000), (0x6000_0000, 0x7000_0000, 0x6000_0000, 0x0000_2002));
    assert_eq!(find(0xa200_0000), (0xa000_0000, 0xa800_0000, 0xa000_0000, 0x0001_100e));
    assert_eq!(find(0xadd0_0000), (0xa800_0000, 0xafc0_0000, 0xa000_0000, 0x0001_2002));
    assert_eq!(find(0xafc0_0000), (0xafc0_0000, 0xb000_0000, 0xafc0_0000, 0x0001_100e));
    // SCU enable at 0x20100480 (0x60000000) and ACTLR.SMP (bit 6) at 0x201004b4.
    assert_eq!(u32_le(avh, (0x20100480 - BIAS) as usize), 0xe3a0_0206); // mov r0, #0x60000000
    assert_eq!(u32_le(avh, (0x20100494 - BIAS) as usize), 0xe381_1001); // orr r1, r1, #1
    assert_eq!(u32_le(avh, (0x201004b4 - BIAS) as usize), 0xee11_0f30); // mrc p15, 0, r0, c1, c0, 1
    assert_eq!(u32_le(avh, (0x201004b8 - BIAS) as usize), 0xe380_0040); // orr r0, r0, #64
    assert_eq!(u32_le(avh, (0x201004bc - BIAS) as usize), 0xee01_0f30); // mcr p15, 0, r0, c1, c0, 1
}

// Run CPU 0's actual ARM32 ISC initialization (0x20101f0c..0x20102034) and
// return the generated 16 KiB control window and 8 KiB pool metadata prefix.
fn run_cpu0_isc_init(avh: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let cpu0 = Cpu::new(false);
    let code = &avh[(CPU0_ISC_INIT - BIAS) as usize..(CPU0_ISC_INIT_END - BIAS) as usize];
    cpu0.load(CPU0_ISC_INIT, code);
    cpu0.map(CPU0_CTRL_VA, 16384, 3);
    cpu0.map(POOL_BASE, META_BYTES as usize, 3);
    // Poison both windows before CPU 0 runs to verify full initialization.
    cpu0.write(CPU0_CTRL_VA, &[0xa5; 16384]);
    cpu0.write(POOL_BASE, &[0x5a; META_BYTES as usize]);
    cpu0.set(SP, OUT + 4080);
    cpu0.set(LR, STOP);
    assert_eq!(
        unsafe { uc_emu_start(cpu0.0, CPU0_ISC_INIT.into(), STOP.into(), 0, 100_000) },
        0
    );
    assert_eq!(cpu0.reg(PC), STOP);

    let ctrl = read_bytes(&cpu0, CPU0_CTRL_VA, 16384);
    let meta = read_bytes(&cpu0, POOL_BASE, META_BYTES as usize);

    // Control header: signature 0x1062, 2 CPUs, 8 KiB metadata prefix, locks zeroed.
    assert_eq!(u16::from_le_bytes(ctrl[0..2].try_into().unwrap()), 0x1062);
    assert_eq!(ctrl[2], 2);
    assert_eq!(u32_le(&ctrl, 4), META_BYTES);
    assert_eq!(&ctrl[8..12], &[0, 0, 0, 0]);
    let off0 = u16::from_le_bytes(ctrl[12..14].try_into().unwrap()) as usize;
    let off1 = u16::from_le_bytes(ctrl[14..16].try_into().unwrap()) as usize;
    assert_eq!((off0, off1), (0x0010, 0x2008));
    for (i, off) in [off0, off1].into_iter().enumerate() {
        assert_eq!(ctrl[off], 1u8 << i);
        assert_eq!(ctrl[off + 1], 1);
        assert_eq!(u16::from_le_bytes(ctrl[off + 2..off + 4].try_into().unwrap()), 0x1fec);
        assert_eq!(u16::from_le_bytes(ctrl[off + 4..off + 6].try_into().unwrap()), 0);
        assert_eq!(u16::from_le_bytes(ctrl[off + 6..off + 8].try_into().unwrap()), 0);
        assert_eq!(u32_le(&ctrl, off + 8), POOL_BASE);
    }
    assert_eq!(off1 + 12 + 0x1fec, 16384);

    // Metadata header: 4 KiB pages (shift 12), 1536 pages (6 MiB), 1534 free pages from page 2.
    assert_eq!(u16::from_le_bytes(meta[0..2].try_into().unwrap()), 12);
    assert_eq!(u16::from_le_bytes(meta[2..4].try_into().unwrap()), POOL_PAGES as u16);
    assert_eq!(u16::from_le_bytes(meta[4..6].try_into().unwrap()), 768);
    assert_eq!(u16::from_le_bytes(meta[8..10].try_into().unwrap()), 2); // link[0].prev
    assert_eq!(u16::from_le_bytes(meta[10..12].try_into().unwrap()), 2); // link[0].next
    assert_eq!(u16::from_le_bytes(meta[16..18].try_into().unwrap()), 0); // link[2].prev
    assert_eq!(u16::from_le_bytes(meta[18..20].try_into().unwrap()), 0); // link[2].next
    assert_eq!(u16::from_le_bytes(meta[20..22].try_into().unwrap()), 1534); // link[3].prev
    assert_eq!(
        u16::from_le_bytes(meta[8 + 1535 * 4..8 + 1535 * 4 + 2].try_into().unwrap()),
        1534
    );
    (ctrl, meta)
}

pub fn verify(code: &[u8], avh_path: &str, out_path: &str) {
    let avh = std::fs::read(avh_path).unwrap();
    check_cpu0_mmu(&avh);
    let (ctrl, meta) = run_cpu0_isc_init(&avh);

    // Hand CPU 0's exact output to stock Linux 3.14.19 iscdrv.ko in a fresh CPU.
    let c = Cpu::new(false);
    c.load(0x100000, code);
    c.load(0x1f0000, &0xe12f_ff1eu32.to_le_bytes().repeat(8));
    c.map(0x200000, 0x80000, 3);
    c.write(CONTROL, &ctrl);
    c.write(MEM, &meta);

    let (rc, mut calls) = c.with_code_hook(
        0x100e1c,
        0x100e1c,
        |_| c.set(R0 + 3, 1), // CPU 1 affinity
        || trace(&c, 0x100d7c, [0; 4], None),
    );
    assert_eq!(rc, 0);
    assert_eq!(calls.len(), 8);
    // Stock iscdrv.ko maps PA 0x00104000 (16 KiB) and PA 0xa2000000 (8 KiB from
    // control->bytes) with MT_MEMORY_RW (10, Normal WB-WA Shareable) and the
    // doorbell page 0x60400000 with MT_DEVICE (0).
    for ((pc, [base, size, kind, _]), expected) in calls.drain(..3).zip([
        (0x0010_4000, 16384, 10),
        (POOL_BASE, META_BYTES, 10),
        (0x6040_0000, 4096, 0),
    ]) {
        assert_eq!((pc, base, size, kind), (IOREMAP, expected.0, expected.1, expected.2));
    }
    assert_eq!(c.get(DRIVER + 0x4a34), CONTROL + 0x0010);
    assert_eq!(c.get(DRIVER + 0x4a38), CONTROL + 0x2008);
    assert_eq!((c.get(CONTROL + 0x0010) >> 8) & 0xff, 1);
    assert_eq!((c.get(CONTROL + 0x2008) >> 8) & 0xff, 3);

    // Execute stock iscdrv_mmap (+0x0f8) and verify it forwards vma->vm_page_prot
    // unmodified (no pgprot_writecombine) to remap_pfn_range.
    const VMA: u32 = OUT + 0x100;
    const PROT: u32 = 0x0000_075f; // synthetic PAGE_SHARED sentinel
    c.write(VMA, &[0; 0x60]);
    c.write(VMA + 0x00, &0x5000_0000u32.to_le_bytes()); // vm_start
    c.write(VMA + 0x04, &0x5000_2000u32.to_le_bytes()); // vm_end (8 KiB)
    c.write(VMA + 0x24, &PROT.to_le_bytes()); // vm_page_prot
    c.write(VMA + 0x4c, &((POOL_BASE >> 12) + 2).to_le_bytes()); // vm_pgoff
    let mut mmap_args = None;
    let mmap_rc = c.with_code_hook(
        REMAP_PFN_RANGE,
        REMAP_PFN_RANGE,
        |_| {
            mmap_args = Some((
                c.reg(R0),
                c.reg(R0 + 1),
                c.reg(R0 + 2),
                c.reg(R0 + 3),
                c.get(c.reg(SP)),
            ));
            c.set(R0, 0);
        },
        || call(&c, 0x1000f8, [0, VMA, 0, 0]),
    );
    assert_eq!(mmap_rc, 0);
    assert_eq!(
        mmap_args,
        Some((VMA, 0x5000_0000, (POOL_BASE >> 12) + 2, 0x2000, PROT))
    );

    // Emit CPU 0's raw 1536-page initial metadata followed by stock iscdrv.ko
    // transitions across the full 6 MiB pool (first=2, 1534 usable pages) for
    // table-test.c to verify word-for-word against drivers/lts/isc/table.h.
    const TABLE_BYTES: usize = 8 + (POOL_PAGES as usize) * 4 + 6 * 4 * (POOL_PAGES as usize / 32);
    assert_eq!(TABLE_BYTES, 7304);
    const ENTRIES: [u32; 6] = [0x10108c, 0x101158, 0x10124c, 0x10137c, 0x101468, 0x10151c];
    const ATTACHED0: u32 = MEM + 8 + POOL_PAGES * 4 + 2 * (POOL_PAGES / 32 * 4);
    let mut out = Vec::new();
    out.extend_from_slice(&meta[..TABLE_BYTES]);

    let mut step = |cmd: u32, page: u32, count: u32| -> u32 {
        c.write(OUT, &page.to_le_bytes());
        c.write(OUT + 4, &(count * 4096).to_le_bytes());
        let result = if cmd <= 6 {
            call(&c, ENTRIES[cmd as usize - 1], [OUT, count * 4096, 0, 0])
        } else {
            let addr = ATTACHED0 + (cmd - 7) * (2 * POOL_PAGES / 32 * 4) + page / 32 * 4;
            let mask = 1u32 << (page % 32);
            let word = (c.get(addr) & !mask) | (count * mask);
            c.write(addr, &word.to_le_bytes());
            0
        };
        let p = c.get(OUT) & 0xffff;
        if cmd == 3 && result == 0 {
            assert_eq!(c.get(OUT + 8), POOL_BASE + p * 4096);
        }
        let errno: i32 = match (cmd, result) {
            (5 | 6, _) | (_, 0) => 0,
            (_, -3) => -16,
            (_, -4) => -12,
            _ => panic!("unexpected boot-pool cmd {cmd} result {result}"),
        };
        for v in [cmd, p, count, errno as u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&read_bytes(&c, MEM, TABLE_BYTES));
        p
    };

    // Exhaustive full-pool boundary: 1535 pages fails (-ENOMEM), 1534 succeeds at page 2.
    assert_eq!(step(1, 0, 1535), 0);
    let full = step(1, 0, 1534);
    assert_eq!(full, 2);
    step(3, full, 1534);
    step(5, full, 1534);
    step(2, full, 1534); // EBUSY while attached
    step(4, full, 1534);
    step(6, full, 1534);
    step(2, full, 1534);

    // Multi-block splits, peer CPU 0 holds, and two-sided merges across 1536 pages.
    let a = step(1, 0, 30);
    let b = step(1, 0, 500);
    let d = step(1, 0, 1004);
    assert_eq!((a, b, d), (2, 32, 532));
    assert_eq!(step(1, 0, 1), 0);
    step(7, b, 1); // CPU 0 attached
    step(2, b, 500); // EBUSY
    step(7, b, 0);
    step(2, a, 30);
    step(2, d, 1004);
    step(2, b, 500); // two-sided merge back to single 1534-page run at page 2
    assert_eq!(step(1, 0, 1534), 2);
    step(2, 2, 1534);

    std::fs::write(out_path, out).unwrap();
}
