// SPDX-License-Identifier: GPL-2.0-only
// Cross-check PCM shared Audio DMA ring ownership between Part 0 controller
// ROM (CPU 0), stock Linux 3.14.19 gerda_pcm.ko, and the stock 8.11 FDT.
include!("../../../tools/arm_cpu.rs");

const BIAS: u32 = 0x200fe600;
const DMA_HELPER: u32 = 0x2013_7b48;
const DMA_HELPER_END: u32 = 0x2013_7cbc;
const DMA_MMIO: u32 = 0x9c04_5000;
const PCM_TEXT: u32 = 0x10000;

fn u32_le(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

fn u32_be(bytes: &[u8], off: usize) -> u32 {
    u32::from_be_bytes(bytes[off..off + 4].try_into().unwrap())
}

// Verify Part 0 ROM table (0x20670a40..0x20670a77) matches stock gerda_pcm.ko
// gerda_resources_phy (.data+0x364) for all five audio windows, and that the
// 4 MiB PCM pool is strictly disjoint from CPU 0 internal audio buffers, ISC
// control/pool, VPU, Linux System RAM (stock FDT), and the 4 MiB image region.
fn check_memory_map(avh: &[u8], pcm_data: &[u8]) {
    let p0_pair = |vma: u32| -> (u32, u32) {
        let off = (vma - BIAS) as usize;
        (u32_le(avh, off), u32_le(avh, off + 4))
    };

    // Part 0 ROM table: playback windows at 0x20670a60..0x20670a77,
    // capture windows at 0x20670a40..0x20670a4f.
    let p0_windows = [
        p0_pair(0x2067_0a60), // gerda0 playback 0
        p0_pair(0x2067_0a68), // gerda1 playback 1
        p0_pair(0x2067_0a70), // gerda2 playback 2
        p0_pair(0x2067_0a40), // gerda3 capture 0
        p0_pair(0x2067_0a48), // gerda4 capture 1
    ];
    let expected = [
        (0xa5a0_0000u32, 0x0010_0000u32),
        (0xa5b0_0000, 0x0010_0000),
        (0xa5c0_0000, 0x0010_0000),
        (0xa5d0_0000, 0x0008_0000),
        (0xa5d8_0000, 0x0008_0000),
    ];
    assert_eq!(p0_windows, expected);

    // Match all 5 stock gerda_pcm.ko resource records at .data+0x364 (stride 28).
    let mut cursor = expected[0].0;
    for (i, &(base, size)) in expected.iter().enumerate() {
        let off = 0x364 + i * 28;
        let start = u32_le(pcm_data, off);
        let end = u32_le(pcm_data, off + 4);
        let flags = u32_le(pcm_data, off + 12);
        assert_eq!((start, end - start, flags), (base, size, 0x200));
        assert_eq!(start, cursor);
        cursor = end;
    }
    assert_eq!(cursor, 0xa5e0_0000);

    // Controller-internal audio buffers at 0x20670a50..0x20670a5f stay outside PCM.
    let internal0 = p0_pair(0x2067_0a50);
    let internal1 = p0_pair(0x2067_0a58);
    assert_eq!(internal0, (0xa519_bc00, 0x0001_b000));
    assert_eq!(internal1, (0xa51b_6c00, 0x0001_b000));

    // Confirm stock FDT at 0x225ea00 declares Linux RAM 0xa6000000 + 0x09c00000.
    let fdt = &avh[0x225_ea00..0x225_ea00 + 0x9d8];
    assert_eq!(u32_be(fdt, 0), 0xd00d_feed);
    let needle = [0xa6u8, 0x00, 0x00, 0x00, 0x09, 0xc0, 0x00, 0x00];
    assert!(fdt.windows(needle.len()).any(|w| w == needle));

    // Verify pairwise disjointness across the Gerda-C physical memory map.
    let regions: [(&str, u32, u32); 8] = [
        ("isc-control", 0x0010_4000, 0x0000_4000),
        ("isc-pool", 0xa200_0000, 0x0060_0000),
        ("ctrl-audio-0", internal0.0, internal0.1),
        ("ctrl-audio-1", internal1.0, internal1.1),
        ("vpu-pool", 0xa53a_0000, 0x002f_c000),
        ("pcm-pool", 0xa5a0_0000, 0x0040_0000),
        ("linux-ram", 0xa600_0000, 0x09c0_0000),
        ("boot-image", 0xafc0_0000, 0x0040_0000),
    ];
    for i in 0..regions.len() {
        let (na, sa, la) = regions[i];
        let ea = sa.checked_add(la).unwrap();
        for &(nb, sb, lb) in &regions[i + 1..] {
            let eb = sb.checked_add(lb).unwrap();
            assert!(ea <= sb || eb <= sa, "overlap between {na} and {nb}");
        }
    }
}

// Run CPU 0's Audio DMA helper (0x20137b48) in Unicorn and prove it converts
// uncached VA aliases (0xada00000..0xade00000) to physical 0xa5a00000..0xa5e00000
// before programming the Audio DMA registers at 0x9c045a20/0x9c045c00.
fn check_cpu0_audio_dma(avh: &[u8]) {
    let cpu = Cpu::new(false);
    let code = &avh[(DMA_HELPER - BIAS) as usize..(DMA_HELPER_END - BIAS) as usize];
    cpu.load(DMA_HELPER, code);
    cpu.map(DMA_MMIO, 0x1000, 3);

    // Case 1: Playback ring mode (ch=0, bit 2 set in 0x9c045a20), uncached VA 0xada00000 -> PA 0xa5a00000.
    cpu.write(DMA_MMIO, &[0; 0x1000]);
    cpu.write(DMA_MMIO + 0xa20, &4u32.to_le_bytes());
    cpu.set(R0, 0);
    cpu.set(R0 + 1, 0xada0_0000);
    cpu.set(R0 + 2, 0x0010_0000);
    cpu.set(SP, OUT + 4080);
    cpu.set(LR, STOP);
    // Stop at 0x20137c78 right after writing the DMA registers and trigger word.
    assert_eq!(
        unsafe { uc_emu_start(cpu.0, DMA_HELPER.into(), 0x2013_7c7c, 0, 200) },
        0
    );
    assert_eq!(cpu.reg(PC), 0x2013_7c7c);
    assert_eq!(cpu.get(DMA_MMIO + 0xc00), 0xa5a0_0000);
    assert_eq!(cpu.get(DMA_MMIO + 0xc04), 0xa5b0_0000);
    assert_eq!(cpu.get(DMA_MMIO + 0x850), 0x8000_0101);

    // Case 2: Capture ring mode (ch=4, bit 2 set in 0x9c045a24 + 4*0x40), uncached VA 0xadd00000 -> PA 0xa5d00000.
    cpu.write(DMA_MMIO, &[0; 0x1000]);
    cpu.write(DMA_MMIO + 0xa24 + 4 * 0x40, &4u32.to_le_bytes());
    cpu.set(R0, 4);
    cpu.set(R0 + 1, 0xadd0_0000);
    cpu.set(R0 + 2, 0x0008_0000);
    cpu.set(SP, OUT + 4080);
    cpu.set(LR, STOP);
    assert_eq!(
        unsafe { uc_emu_start(cpu.0, DMA_HELPER.into(), 0x2013_7c7c, 0, 200) },
        0
    );
    assert_eq!(cpu.reg(PC), 0x2013_7c7c);
    assert_eq!(cpu.get(DMA_MMIO + 0xc00 + 4 * 0x40), 0xa5d0_0000);
    assert_eq!(cpu.get(DMA_MMIO + 0xc04 + 4 * 0x40), 0xa5d8_0000);
    assert_eq!(cpu.get(DMA_MMIO + 0x850), 0x8000_1010);
}

// Run stock gerda_pcm.ko's ioremap setup paths (+0x668 capture, +0x7f4 playback)
// in Unicorn and prove all 5 windows request MT_DEVICE (type = 0, uncached).
fn check_linux_pcm_ioremap(pcm_text: &[u8], pcm_data: &[u8]) {
    let cpu = Cpu::new(false);
    cpu.load(PCM_TEXT, pcm_text);
    const CARD: u32 = OUT + 0x100;
    const STREAM: u32 = OUT + 0x200;
    const PHYS: u32 = OUT + 0x300;
    const RAM: u32 = OUT + 0x340;

    for id in 0..5u32 {
        let off = 0x364 + (id as usize) * 28;
        let expected_base = u32_le(pcm_data, off);
        let expected_size = u32_le(pcm_data, off + 4) - expected_base;
        cpu.write(OUT, &[0; 4096]);
        cpu.write(PHYS, &pcm_data[off..off + 8]);
        cpu.write(CARD + 0x28, &STREAM.to_le_bytes());
        cpu.write(STREAM, &PHYS.to_le_bytes());
        cpu.write(STREAM + 4, &RAM.to_le_bytes());
        cpu.set(R0 + 4, CARD);
        cpu.set(R0 + 5, 0); // capture open enters +0x668 with r5 == 0
        cpu.set(SP, OUT + 4080);
        let (start, stop) = if id < 3 { (0x7f4, 0x808) } else { (0x668, 0x67c) };
        assert_eq!(
            unsafe {
                uc_emu_start(
                    cpu.0,
                    (PCM_TEXT + start).into(),
                    (PCM_TEXT + stop).into(),
                    0,
                    32,
                )
            },
            0
        );
        assert_eq!(cpu.reg(PC), PCM_TEXT + stop);
        assert_eq!(
            (cpu.reg(R0), cpu.reg(R0 + 1), cpu.reg(R0 + 2)),
            (expected_base, expected_size, 0)
        );
    }
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let avh = std::fs::read(&args[1]).unwrap();
    let pcm_text = std::fs::read(&args[2]).unwrap();
    let pcm_data = std::fs::read(&args[3]).unwrap();
    check_memory_map(&avh, &pcm_data);
    check_cpu0_audio_dma(&avh);
    check_linux_pcm_ioremap(&pcm_text, &pcm_data);
    println!("AVH-PCM-OWNERSHIP-PASS");
}
