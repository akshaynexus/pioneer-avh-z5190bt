// SPDX-License-Identifier: GPL-2.0-only
// Execute the ARM 8.11 bus rate, xfer and IRQ routines on bounded RAM.
include!("../../../tools/arm_cpu.rs");
include!("cases.rs");
#[path = "../stock_image.rs"]
mod stock_image;

const BASE: u32 = 0xc0008000;
const ADAPTER: u32 = OUT + 0x80;
const STATE: u32 = OUT + 0x200;
const MSG: u32 = OUT + 0x300;
const BUF: u32 = OUT + 0x400;
const MMIO: u32 = OUT + 0x600;
const IRQ: u32 = 0x270dac;
const CONTROL: u32 = 0x270b50;
const RATE: u32 = 0x270954;
const XFER: u32 = 0x271648;
const TIMER: u32 = 0x271960;

#[derive(Default)]
struct Bus {
    regs: [u32; 20],
    busy: bool,
    next: u8,
    fixture: u16,
    poll: usize,
    events: usize,
    log: Vec<u32>,
}
impl Bus {
    fn read(&mut self, off: u32) -> u32 {
        const SETTLING: [u32; 7] = [0x1001, 1, 0x101, 1, 5, 5, 1];
        let value = match off {
            0x38 => 5, // both FIFOs ready for clock programming
            0x2c if self.fixture == SETTLE && self.poll < SETTLING.len() => {
                self.poll += 1;
                SETTLING[self.poll - 1]
            }
            0x2c if self.fixture == NO_BUSY || (self.fixture == RX_RELEASE && self.events > 1) => 1,
            0x20 => {
                self.events += 1;
                match self.fixture {
                    SPURIOUS if self.events == 1 => 0,
                    LATE_NACK if self.events > 1 => 0x402,
                    _ => self.regs[8],
                }
            }
            0x2c => {
                if self.busy {
                    0x103
                } else {
                    1
                }
            }
            0x04 => {
                let n = self.next;
                self.next = self.next.wrapping_add(1);
                0xa0 + n as u32
            }
            _ => self.regs[(off / 4) as usize],
        };
        self.log.push((off << 16) | value);
        value
    }
    fn write(&mut self, cpu: &Cpu, off: u32, val: u32) {
        self.log.push(0x80000000 | (off << 16) | val);
        self.regs[(off / 4) as usize] = val;
        if off == 4 && val & 256 != 0 {
            self.busy = true;
            self.fixture = ((val & 255) >> 1) as u16;
            self.events = 0;
            // Model a slave with an inverted address bit on REV_DIR_ADDR
            // transfers. The recorded bus value remains the actual ARM write.
            let reverse = (cpu.get(STATE + 44) >> 16) & u32::from(REV_DIR_ADDR) != 0;
            self.regs[8] = match val & 255 {
                0xaa | 0xab => 0x402, // inject address NACK
                v if (v & 1 == 1) ^ reverse => 0x810,
                _ => 0x600,
            };
        }
    }

    // During the synchronous wait, deliver the IRQ routine on its own stack.
    // Restore the interrupted context, leaving the real handler's stores intact.
    fn complete(&mut self, cpu: &Cpu) {
        let saved: Vec<_> = (R0..R0 + 13)
            .chain([SP, LR, 3])
            .map(|r| (r, cpu.reg(r)))
            .collect();
        for _ in 0..64 {
            cpu.set(R0, 144);
            cpu.set(R0 + 1, ADAPTER);
            cpu.set(SP, OUT + 3072);
            self.run(cpu, IRQ);
            assert_eq!(cpu.reg(R0), 1);
            if cpu.get(STATE + 12) == 1 {
                break;
            }
            if self.fixture == PROGRESS && self.events == 1 {
                // The first byte reached the buffer before timeout. Run
                // the actual 8.11 callback and require timer renewal.
                assert_eq!(cpu.get(STATE + 60), 1 << 16);
                cpu.set(R0, STATE);
                self.run(cpu, TIMER);
                assert_eq!(cpu.get(STATE + 60), 1 << 16 | 1);
                assert_eq!(cpu.get(STATE + 12), 0);
            }
        }
        assert_eq!(cpu.get(STATE + 12), 1);
        for (r, v) in saved {
            cpu.set(r, v);
        }
    }

    fn run(&mut self, cpu: &Cpu, entry: u32) {
        cpu.set(LR, STOP);
        let mut pc = entry;
        for _ in 0..12000 {
            match pc {
                // Read/write wrappers take an offset and serialize each access.
                0x2707d4 | 0x27082c => {
                    assert_eq!(cpu.reg(R0), STATE);
                    let off = cpu.reg(R0 + 1) & 0x7c;
                    if pc == 0x2707d4 {
                        cpu.set(R0, self.read(off));
                    } else {
                        self.write(cpu, off, cpu.reg(R0 + 2));
                    }
                    pc = cpu.reg(LR) - BASE;
                    continue;
                }
                0x2709ac | 0x270bbc => cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1)),
                // i2c_mn_control: adapter lock/unlock and access to a simulated
                // user word. The pointer check itself still runs on ARM.
                0x270b9c | 0x270be4 | 0x270bf4 | 0x270c0c | 0x270c1c | 0x270c70 => {}
                0x270bdc => {
                    assert_eq!(cpu.reg(R0), BUF);
                    cpu.write(BUF, &cpu.reg(R0 + 2).to_le_bytes());
                    cpu.set(R0, 0);
                }
                0x270c50 => {
                    assert_eq!((cpu.reg(R0 + 1), cpu.reg(R0 + 2)), (BUF, 4));
                    cpu.write(cpu.reg(R0), &cpu.get(BUF).to_le_bytes());
                    cpu.set(R0, 0);
                }
                0x271448 => self.complete(cpu),
                // Timer tail calls to add_timer and wake_up. The decision
                // to renew or time out runs entirely in the stock callback.
                0x2719c8 | 0x271a08 => return,
                0x271674 | 0x27169c | 0x2716ec | 0x2719dc | 0x2719f0 => cpu.set(R0, 0),
                // Delay, local IRQ mask, locking, timer and wake-up helpers.
                0x270a78 | 0x271558 | 0x271564 | 0x271598 | 0x2715c4 | 0x2713b8 | 0x2713c0
                | 0x2713ec | 0x2713fc | 0x27160c | 0x2714d8 | 0x270ef4 | 0x270f04 | 0x270f18 => {
                    cpu.set(R0, 0)
                }
                _ => {
                    let ret = unsafe { uc_emu_start(cpu.0, (BASE + pc).into(), STOP.into(), 0, 1) };
                    assert_eq!(ret, 0, "8.11 I2C at {pc:x}");
                    // The START and continuation paths also use direct stores.
                    match pc {
                        0x2715a0 | 0x2713f0 => self.write(cpu, 4, cpu.get(MMIO + 4)),
                        0x2715b8 => self.write(cpu, 0, cpu.get(MMIO)),
                        _ => {}
                    }
                    if cpu.reg(PC) == STOP {
                        return;
                    }
                    pc = cpu.reg(PC) - BASE;
                    assert!((0x2707cc..0x271a0c).contains(&pc), "external helper {pc:x}");
                    continue;
                }
            }
            pc += 4;
        }
        panic!("execution bound at {pc:x}");
    }
}

fn stalled_timer(cpu: &Cpu) {
    let mut bus = Bus::default();
    cpu.write(STATE, &[0; 128]);
    cpu.write(STATE + 54, &1u16.to_le_bytes()); // one received byte
    cpu.write(STATE + 62, &1u16.to_le_bytes()); // armed
    for expected in [0, -110i32] {
        cpu.set(SP, OUT + 3072);
        cpu.set(R0, STATE);
        bus.run(cpu, TIMER);
        assert_eq!(cpu.get(STATE + 56) as i32, expected);
        assert_eq!(cpu.get(STATE + 12), u32::from(expected != 0));
        assert_eq!(cpu.get(STATE + 60) & 0xffff, 1);
    }
    assert_eq!(cpu.get(STATE + 60) >> 16, 0);
}

// Verify the 25 MHz I2C timing clock and channel-3 clock gate across the
// stock FDT (0x225ea00), Linux 3.14.19 Image, and Part 0 controller ROM.
fn verify_clock_provider(avh: &[u8], image: &[u8]) {
    let le32 = |buf: &[u8], off: usize| u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
    let be32 = |buf: &[u8], off: usize| u32::from_be_bytes(buf[off..off + 4].try_into().unwrap());
    let rom32 = |vma: usize| le32(avh, vma - 0x200f_e600);
    let rom16 = |vma: usize| {
        let off = vma - 0x200f_e600;
        u16::from_le_bytes(avh[off..off + 2].try_into().unwrap())
    };
    // Stock FDT defines aclk = 50 MHz and pclk = 100 MHz (pclk / 4 = 25 MHz).
    assert_eq!(be32(avh, 0x225e_a00), 0xd00d_feed);
    assert_eq!(be32(avh, 0x225e_e24), 50_000_000);
    assert_eq!(be32(avh, 0x225e_e8c), 100_000_000);
    // Stock Linux i2c_mn_set_busrate hardcodes 25,000,000 Hz (0x017d7840).
    assert_eq!(le32(image, 0x27099c), 0xe307_0840); // movw r0, #0x7840
    assert_eq!(le32(image, 0x2709a4), 0xe340_017d); // movt r0, #0x17d
    // Part 0 boot init writes 0xafe2 to 0x9c010090 (bit 6 = ch3 gate, bit 15 = bus gate).
    assert_eq!(rom32(0x2010_1b74), 0xe30a_1fe2); // movw r1, #0xafe2
    assert_eq!(rom32(0x2010_1b78), 0xe583_1090); // str  r1, [r3, #0x90]
    // Part 0 I2C clock-gate routine enables ch2/3 via 0x9c010090 |= 0x8000 | (8 << ch).
    assert_eq!(rom32(0x2015_1170), 0xe592_8090);
    assert_eq!(rom32(0x2015_1174), 0xe388_8902); // orr r8, r8, #0x8000
    assert_eq!(rom32(0x2015_1178), 0xe3a0_a008); // mov r10, #8
    assert_eq!(rom32(0x2015_117c), 0xe188_831a); // orr r8, r8, r10, lsl r3
    assert_eq!(rom32(0x2015_1180), 0xe582_8090);
    // Part 0 I2C divider calculator also uses 25,000,000 Hz, and its 100 kHz
    // table entry matches DIV=250, HIGH=118, LOW=118, HOLD=7; ch3 IRQ = 144.
    assert_eq!(rom32(0x20d1_9b8c), 0xe307_0840);
    assert_eq!(rom32(0x20d1_9b90), 0xe340_017d);
    let t100 = 0x2067_3394 + 6 * 8;
    assert_eq!(
        (rom16(t100), rom16(t100 + 2), rom16(t100 + 4), rom16(t100 + 6)),
        (250, 118, 118, 7)
    );
    assert_eq!(avh[0x2067_3364 + 3 * 12 + 4 - 0x200f_e600], 144);
    assert_eq!(rom32(0x2067_331c), 0x9c05_9100);
    assert_eq!(rom32(0x2067_3360), 0x9c05_914c);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let avh = std::fs::read(&args[1]).unwrap();
    let image = stock_image::uncompress(&avh);
    verify_clock_provider(&avh, &image);
    let cpu = Cpu::new(false);
    cpu.load(BASE, &image);
    assert_eq!(cpu.get(BASE + 0x5b7c48), BASE + 0x5ccbf0);
    assert_eq!(cpu.get(BASE + 0x5ccbf4), 3);
    assert_eq!(cpu.get(BASE + 0x5ccc54), BASE + 0x5ccce0);
    assert_eq!(cpu.get(BASE + 0x5ccce0), 0x9c059100);
    assert_eq!(cpu.get(BASE + 0x5ccce4), 144);
    assert_eq!(cpu.get(BASE + 0x5ccce8), 10);
    assert_eq!(cpu.get(BASE + 0x5de358), BASE + XFER);
    let mut out = Vec::new();
    for msgs in std::iter::once(Vec::new()).chain(cases()) {
        cpu.write(OUT, &[0; 4096]);
        for (ptr, v) in [
            (ADAPTER + 12, STATE),
            (ADAPTER + 32, 250),
            (STATE + 4, MMIO),
            (STATE + 8, 144),
        ] {
            cpu.write(ptr, &v.to_le_bytes());
        }
        let mut bus = Bus {
            fixture: msgs.first().map_or(0, |m| m.addr),
            ..Bus::default()
        };
        cpu.set(SP, OUT + 4080);
        if msgs.is_empty() {
            cpu.set(R0, STATE);
            cpu.set(R0 + 1, 10);
            bus.run(&cpu, RATE);
        } else {
            for (i, m) in msgs.iter().enumerate() {
                let p = MSG + 12 * i as u32;
                let buf = BUF + 64 * i as u32;
                cpu.write(p, &m.addr.to_le_bytes());
                cpu.write(p + 2, &m.flags.to_le_bytes());
                cpu.write(p + 4, &(m.data.len() as u16).to_le_bytes());
                cpu.write(p + 8, &buf.to_le_bytes());
                cpu.write(buf, &m.data);
            }
            cpu.set(R0, ADAPTER);
            cpu.set(R0 + 1, MSG);
            cpu.set(R0 + 2, msgs.len() as u32);
            bus.run(&cpu, XFER);
        }
        let rc = cpu.reg(R0) as i32;
        assert_eq!(
            rc,
            if msgs.iter().any(|m| {
                !m.data.is_empty()
                    && (matches!(m.addr, 0x55 | LATE_NACK)
                        || (m.addr == NO_BUSY && m.flags & IGNORE_NAK == 0))
            }) {
                -121
            } else {
                msgs.len() as i32
            }
        );
        out.extend_from_slice(&rc.to_le_bytes());
        out.extend_from_slice(&(bus.log.len() as u32).to_le_bytes());
        for val in bus.log {
            out.extend_from_slice(&val.to_le_bytes());
        }
        for (i, m) in msgs.iter().enumerate() {
            for n in 0..m.data.len() {
                out.push(cpu.get(BUF + 64 * i as u32 + n as u32) as u8);
            }
        }
    }
    let mut bus = Bus::default();
    cpu.write(OUT + 8, &(OUT + 4096).to_le_bytes()); // thread_info.addr_limit
    for (cmd, arg) in controls() {
        cpu.set(SP, OUT + 4080);
        cpu.set(R0, ADAPTER);
        cpu.set(R0 + 1, cmd);
        cpu.set(R0 + 2, if cmd == SET_RATE { arg } else { BUF });
        cpu.write(BUF, &arg.to_le_bytes());
        bus.run(&cpu, CONTROL);
        out.extend_from_slice(&cpu.reg(R0).to_le_bytes());
        out.extend_from_slice(&cpu.get(BUF).to_le_bytes());
        out.extend_from_slice(&(bus.log.len() as u32).to_le_bytes());
        for val in bus.log.drain(..) {
            out.extend_from_slice(&val.to_le_bytes());
        }
    }
    stalled_timer(&cpu);
    std::fs::write(&args[2], out).unwrap();
}
