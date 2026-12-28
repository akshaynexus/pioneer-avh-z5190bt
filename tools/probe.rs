//! CPU-only checks of known display, audio and SquashFS routines from 8.11.
//! The host passes the checked stock image or kernel and the candidate Linux
//! filesystem through stdin. No I/O is provided
//! to emulated code. No firmware boot, target access, code patches or external calls.
use std::{
    ffi::c_void,
    fs,
    io::{self, Read},
    process::Command,
    ptr,
};

mod xz;
type Handle = *mut c_void;
#[link(name = "unicorn")]
extern "C" {
    fn uc_open(arch: i32, mode: i32, handle: *mut Handle) -> i32;
    fn uc_close(uc: Handle) -> i32;
    fn uc_mem_map(uc: Handle, addr: u64, size: usize, perms: u32) -> i32;
    fn uc_mem_write(uc: Handle, addr: u64, data: *const u8, size: usize) -> i32;
    fn uc_mem_read(uc: Handle, addr: u64, data: *mut u8, size: usize) -> i32;
    fn uc_reg_write(uc: Handle, reg: i32, value: *const u32) -> i32;
    fn uc_reg_read(uc: Handle, reg: i32, value: *mut u32) -> i32;
    fn uc_emu_start(uc: Handle, begin: u64, until: u64, timeout: u64, count: usize) -> i32;
}
const SP: i32 = 12;
const LR: i32 = 10;
const PC: i32 = 11;
const R0: i32 = 66;
const STOP: u32 = 0xf00000;
const STACK: u32 = 0xe00800;
const OUT: u32 = 0xe00000;
struct Cpu(Handle);
impl Drop for Cpu {
    fn drop(&mut self) {
        unsafe {
            uc_close(self.0);
        }
    }
}
impl Cpu {
    fn new(thumb: bool) -> Self {
        let mut u = ptr::null_mut();
        // SAFETY: Unicorn 2.x ABI. The wrapper owns the sole handle, closes it
        // once, and passes only live u32 registers and bounded Rust buffers.
        assert_eq!(unsafe { uc_open(1, if thumb { 16 } else { 0 }, &mut u) }, 0);
        let cpu = Self(u);
        cpu.map(OUT, 4096, 3); // data + stack, read/write without execute
        cpu
    }
    fn map(&self, addr: u32, len: usize, perms: u32) {
        assert_eq!(unsafe { uc_mem_map(self.0, addr.into(), len, perms) }, 0);
    }
    fn write(&self, addr: u32, bytes: &[u8]) {
        assert_eq!(
            unsafe { uc_mem_write(self.0, addr.into(), bytes.as_ptr(), bytes.len()) },
            0
        );
    }
    fn load(&self, addr: u32, bytes: &[u8]) {
        let page = addr & !4095;
        let size = (bytes.len() + (addr - page) as usize + 4095) & !4095;
        self.map(page, size, 5); // read/execute in guest
        self.write(addr, bytes);
    }
    fn set(&self, reg: i32, value: u32) {
        assert_eq!(unsafe { uc_reg_write(self.0, reg, &value) }, 0);
    }
    fn reg(&self, reg: i32) -> u32 {
        let mut val = 0;
        assert_eq!(unsafe { uc_reg_read(self.0, reg, &mut val) }, 0);
        val
    }
    fn get(&self, addr: u32) -> u32 {
        let mut buf = [0u8; 4];
        assert_eq!(
            unsafe { uc_mem_read(self.0, addr.into(), buf.as_mut_ptr(), 4) },
            0
        );
        u32::from_le_bytes(buf)
    }
    fn call(&self, start: u32, stop: u32, args: &[u32]) {
        self.set(SP, STACK);
        self.set(LR, STOP | (start & 1));
        for (n, &value) in args.iter().enumerate() {
            self.set(R0 + n as i32, value)
        }
        let result = unsafe { uc_emu_start(self.0, start.into(), stop.into(), 100_000, 1024) };
        assert_eq!(
            (result, self.reg(PC)),
            (0, stop),
            "emulator stopped at unexpected address"
        );
    }
}
fn read(name: &str) -> Vec<u8> {
    let out = Command::new("tools/bin/unsquashfs")
        .args(["-cat", "analysis/resources/rootfs.squashfs", name])
        .output()
        .unwrap();
    assert!(out.status.success());
    out.stdout
}
fn airplay() {
    // AirPlayAudioFormatToASBD takes a 64-bit format, a descriptor and optional bit depth.
    let data = read("usr/lib/libAirPlay.so");
    let c = Cpu::new(true);
    c.load(0x19884, &data[0x19884..0x19c0c]);
    let mut s = String::from(
        "single_bit,return_code,sample_rate_hz,format_tag,channels,bits_per_channel,decoded_bits\n",
    );
    let mut layouts = [0; 3];
    for bit in 0..64 {
        let flag = 1u64 << bit;
        c.write(OUT, &[0; 80]);
        c.call(
            0x19885,
            STOP,
            &[flag as u32, (flag >> 32) as u32, OUT, OUT + 64],
        );
        let rc = c.reg(R0) as i32;
        if rc != 0 {
            s += &format!("{bit},{rc},,,,,\n");
            continue;
        }
        let channels = c.get(OUT + 24);
        let tag = c.get(OUT + 4).to_be_bytes();
        let fourcc = String::from_utf8_lossy(&tag);
        s += &format!(
            "{bit},0,{},{fourcc},{channels},{},{}\n",
            c.get(OUT),
            c.get(OUT + 28),
            c.get(OUT + 64)
        );
        assert!((1..=2).contains(&channels));
        layouts[channels as usize] += 1;
    }
    assert!(layouts[1] > 0 && layouts[2] > 0);
    fs::write("analysis/carplay-formats.csv", s).unwrap();
    println!(
        "AirPlayAudioFormatToASBD, 64 single-bit inputs, {} mono and {} stereo, none above two.",
        layouts[1], layouts[2]
    );
}
fn android() {
    let data = read("usr/lib/libaapsink.so");
    let c = Cpu::new(true);
    c.load(0x35bf28, &data[0x35bf28..0x35bf64]);
    // Rejected cases branch to the diagnostic block before calling external syslog.
    let mut s = String::from("input_channels,outcome\n");
    for n in 0..=16 {
        if n <= 2 {
            c.call(0x35bf29, STOP, &[n]);
            assert_eq!(c.reg(R0), n);
            s += &format!(
                "{n},{}\n",
                if n == 0 {
                    "default sentinel"
                } else {
                    "accepted"
                }
            );
        } else {
            c.call(0x35bf29, 0x35bf50, &[n]);
            assert_eq!(c.reg(R0 + 1), 0x39224c);
            assert!(data[0x39224c..].starts_with(b"Invalid AAP_AUDIO_CHANNELS"));
            s += &format!("{n},invalid-channel path\n");
        }
    }
    fs::write("analysis/android-channels.csv", s).unwrap();
    println!("Android Auto channel helper accepts 1 and 2. Values 3 through 16 route to the error block.");
    // ControllerWrapper::setPhysicalTransport dispatches to PipeTransport::enableUsbPort.
    // Stop before the external logger, and verify the diagnostic string it received.
    c.load(0x36ebd8, &data[0x36ebd8..0x36eec8]);
    let mut report = String::from("selector,port_to_type_result,selector_path,diagnostic_offset\n");
    for n in 0..=255 {
        c.call(0x36ebd9, STOP, &[OUT, n]);
        let converted = c.reg(R0);
        assert_eq!(converted, if matches!(n, 1 | 2) { n } else { 255 });
        let (exit, label, needle) = match n {
            0 => (0x36ee5c, "disabled", "All USB ports is disabled"),
            1 => (0x36ee6a, "usb1", "USB1 port is enabled"),
            2 => (0x36ee78, "usb2", "USB2 port is enabled"),
            3 => (
                0x36ee86,
                "unsupported multiple ports",
                "NOT support multiple",
            ),
            _ => (0x36ee96, "unsupported selector", "NOT support undefined"),
        };
        c.call(0x36ee29, exit, &[OUT, n]);
        let ptr = c.reg(R0 + 1) as usize;
        let text = data[ptr..].split(|x| *x == 0).next().unwrap();
        assert!(std::str::from_utf8(text).unwrap().contains(needle));
        report += &format!("{n},{converted},{label},{ptr:#x}\n");
    }
    fs::write("analysis/android-transport.csv", report).unwrap();
    println!("Checked Android Auto transport values 0 to 255. The valid selections switch USB off or select USB1 or USB2.");
}
fn screen(data: &[u8]) {
    const BASE: u32 = 0x20100000 - 0x1a00;
    const CTX: u32 = 0xa01c3950;
    let c = Cpu::new(false);
    c.load(BASE + 0x21a3b8, &data[0x21a3b8..0x21a3e4]);
    c.load(BASE + 0x5b3a60, &data[0x5b3a60..0x5b3a90]);
    c.load(BASE + 0x219964, &data[0x219964..0x219998]);
    c.load(BASE + 0x272364, &data[0x272364..0x2723a0]);
    c.map(CTX & !4095, 4096, 3);
    c.write(STACK + 4, &STOP.to_le_bytes());
    for i in 0..=255 {
        c.call(BASE + 0x21a3b8, STOP, &[i]);
        let expected = if (1..=48).contains(&i) {
            data[0x5b3a5f + i as usize]
        } else {
            255
        };
        assert_eq!(c.reg(R0), expected as u32);
    }
    for index in 0..8u32 {
        c.write(CTX + 24, &[index as u8]);
        let cap = 100 - 10 * index;
        c.write(CTX + 200 + 4 * index, &cap.to_le_bytes());
        for requested in [0, 4, 49, 70, 88, 96, 100, 101, 255] {
            let exit = if requested > 100 { 0x219978 } else { 0x219998 };
            c.call(BASE + 0x219964, BASE + exit, &[0, 0, 0, 0, requested]);
            if requested <= 100 {
                assert_eq!(c.reg(R0 + 4), requested.min(cap))
            }
        }
    }
    for class in 1..=11 {
        c.call(BASE + 0x272364, BASE + 0x2723a0, &[class, 0, 0, 0, OUT]);
        let bytes = c.get(OUT).to_le_bytes();
        assert_eq!(bytes, [8, 30, 224, 1]);
        assert_eq!(
            c.get(OUT + 4) & 65535,
            if class == 3 || class == 4 { 840 } else { 800 }
        );
    }
    println!("Checked all 256 dimmer indices, 72 limit cases with synthetic state and 11 CarPlay display classes at 30 fps.");
}
fn models(stock: &[u8]) {
    // Run only the table lookup. Stop at the first external call, before I/O.
    const B: u32 = 0x20100000 - 0x1a00;
    const MODEL: u32 = 0xa05bbca0;
    const POINTER: u32 = 0xa01923e0;
    let c = Cpu::new(false);
    for (a, end) in [
        (0x5526cc, 0x552f2c),
        (0xc0a154, 0xc0a498),
        (0x1e6dc8, 0x1e6e28),
        (0x1e5e4c, 0x1e5eb8),
        (0x272364, 0x2723a0),
    ] {
        c.load(B + a, &stock[a as usize..end])
    }
    c.map(MODEL & !4095, 4096, 3);
    c.map(POINTER & !4095, 4096, 3);
    let mut csv=String::from("table_offset,model,class,variant,screen_config_width,screen_config_height,max_fps,defaults_offset");
    for i in 2..36 {
        csv += &format!(",field_{i:02x}")
    }
    csv.push('\n');
    let mut found = false;
    for entry in (0xc0a154..0xc0a2c4).step_by(8) {
        let class = stock[entry] as u32;
        let variant = stock[entry + 1] as u32;
        c.write(MODEL, &[0; 48]);
        c.call(B + 0x552714, B + 0x552f10, &[class, variant]);
        let ptr = c.get(MODEL + 36);
        assert_eq!(
            ptr,
            u32::from_le_bytes(stock[entry + 4..entry + 8].try_into().unwrap())
        );
        let name = &stock[(ptr - B) as usize..];
        let name =
            std::str::from_utf8(&name[..name.iter().position(|&b| b == 0).unwrap()]).unwrap();
        c.call(B + 0x5526cc, STOP, &[]);
        assert_eq!(c.reg(R0), class);
        c.call(B + 0x1e6dc8, B + 0x1e6e28, &[class]);
        let defaults = c.get(POINTER) - B;
        c.call(B + 0x272364, B + 0x2723a0, &[class, 0, 0, 0, OUT]);
        let width = c.get(OUT + 4) & 65535;
        let height = c.get(OUT) >> 16;
        let fps = c.get(OUT) >> 8 & 255;
        csv += &format!("{entry:#x},{name},{class},{variant},{width},{height},{fps},{defaults:#x}");
        for i in 2..36 {
            csv += &format!(",{}", c.get(MODEL + i) & 255)
        }
        csv.push('\n');
        if name == "AVH-Z5190BT" {
            assert_eq!(
                (class, variant, width, height, fps, defaults),
                (4, 2, 840, 480, 30, 0x5a6940)
            );
            found = true;
        }
    }
    assert!(found);
    fs::write("analysis/model-profiles.csv", csv).unwrap();
    println!("Ran 46 model profiles. Z5190BT maps to (4, 2), 840x480 CarPlay at 30 fps, panel defaults at AVH 0x5a6940.");
}
fn main() {
    let mut stock = Vec::new();
    io::stdin().read_to_end(&mut stock).unwrap();
    if std::env::args().nth(1).as_deref() == Some("--xz") {
        return xz::check(&stock);
    }
    assert_eq!(stock.len(), 56409088);
    airplay();
    android();
    screen(&stock);
    models(&stock);
}
