// SPDX-License-Identifier: GPL-2.0-only
// Differential ARM lab. Loads relocatable objects (stock 3.14 modules and the
// 6.18 port objects) next to the stock kernel image, routes external kernel
// symbols to Rust closures and records MMIO. Include after tools/arm_cpu.rs.
// Nothing here maps host memory or a device.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub const EXTERNS: u32 = 0x7000_0000;
pub const EXTERN_SPAN: u32 = 0x100;
const EXTERN_SLOTS: u32 = 1024;
pub const HEAP: u32 = 0x6000_0000;
const HEAP_LEN: u32 = 16 << 20;
pub const STACK_TOP: u32 = 0x5001_0000;
pub const HALT: u32 = 0x5fff_0000;

/// One observable action of the code under test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Read(u32, u32, u32),
    Write(u32, u32, u32),
    Call(&'static str, Vec<u32>),
}

/// Device model for one modelled register window. Returns the value a read
/// observes, or None to keep whatever RAM holds.
pub type Model = Box<dyn FnMut(u32, u32, Option<u32>) -> Option<u32>>;

struct Window {
    base: u32,
    len: u32,
    tag: u32,
    model: Option<Model>,
}

type Hook = Rc<RefCell<dyn FnMut(&mut Ctx) -> u32>>;

struct State {
    names: Vec<String>,
    patched: HashMap<u32, String>,
    hooks: HashMap<String, Hook>,
    windows: Vec<Window>,
    events: Vec<Event>,
    unknown: Vec<String>,
    heap: u32,
}

/// Register and memory access from inside an external call.
pub struct Ctx {
    uc: Handle,
    state: *mut State,
}
impl Ctx {
    pub fn arg(&self, n: usize) -> u32 {
        let mut v = 0u32;
        // SAFETY: live handle, bounded register and stack reads.
        unsafe {
            if n < 4 {
                uc_reg_read(self.uc, R0 + n as i32, &mut v);
            } else {
                let mut sp = 0u32;
                uc_reg_read(self.uc, SP, &mut sp);
                uc_mem_read(
                    self.uc,
                    u64::from(sp) + 4 * (n as u64 - 4),
                    (&mut v as *mut u32).cast(),
                    4,
                );
            }
        }
        v
    }
    pub fn lr(&self) -> u32 {
        let mut v = 0u32;
        // SAFETY: live handle and register.
        unsafe { uc_reg_read(self.uc, LR, &mut v) };
        v
    }
    pub fn get(&self, addr: u32) -> u32 {
        let mut b = [0u8; 4];
        self.bytes(addr, &mut b);
        u32::from_le_bytes(b)
    }
    pub fn bytes(&self, addr: u32, out: &mut [u8]) {
        // SAFETY: out is a live bounded buffer.
        let rc = unsafe { uc_mem_read(self.uc, addr.into(), out.as_mut_ptr(), out.len()) };
        assert_eq!(rc, 0, "guest read {addr:#x}+{}", out.len());
    }
    pub fn vec(&self, addr: u32, len: u32) -> Vec<u8> {
        let mut v = vec![0; len as usize];
        if len != 0 {
            self.bytes(addr, &mut v);
        }
        v
    }
    pub fn cstr(&self, addr: u32) -> String {
        let mut s = Vec::new();
        for i in 0..256 {
            let mut b = [0u8; 1];
            self.bytes(addr + i, &mut b);
            if b[0] == 0 {
                break;
            }
            s.push(b[0]);
        }
        String::from_utf8_lossy(&s).into_owned()
    }
    pub fn write(&self, addr: u32, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        // SAFETY: bytes is a live bounded buffer.
        let rc = unsafe { uc_mem_write(self.uc, addr.into(), bytes.as_ptr(), bytes.len()) };
        assert_eq!(rc, 0, "guest write {addr:#x}+{}", bytes.len());
    }
    pub fn set(&self, addr: u32, v: u32) {
        self.write(addr, &v.to_le_bytes());
    }
    pub fn alloc(&mut self, len: u32) -> u32 {
        // SAFETY: state outlives every emulation that can reach a hook.
        let state = unsafe { &mut *self.state };
        let p = state.heap;
        state.heap += len.max(1).next_multiple_of(64);
        assert!(state.heap <= HEAP + HEAP_LEN, "guest heap exhausted");
        self.write(p, &vec![0; len as usize]);
        p
    }
    pub fn event(&mut self, event: Event) {
        // SAFETY: as above.
        unsafe { (*self.state).events.push(event) };
    }
}

extern "C" fn extern_call(uc: Handle, address: u64, _size: u32, user: *mut c_void) {
    let at = address as u32;
    let state = user.cast::<State>();
    // SAFETY: state lives as long as the Lab which installed this hook.
    let (name, hook) = unsafe {
        let s = &*state;
        let name = match s.patched.get(&at) {
            Some(n) => n.clone(),
            None => {
                let slot = at.wrapping_sub(EXTERNS);
                if !slot.is_multiple_of(EXTERN_SPAN) || slot / EXTERN_SPAN >= s.names.len() as u32 {
                    return;
                }
                s.names[(slot / EXTERN_SPAN) as usize].clone()
            }
        };
        let hook = s.hooks.get(&name).cloned();
        (name, hook)
    };
    let mut ctx = Ctx { uc, state };
    let ret = match hook {
        Some(h) => (h.borrow_mut())(&mut ctx),
        None => {
            // SAFETY: as above.
            unsafe { (*state).unknown.push(name.clone()) };
            // SAFETY: stops the emulation which is calling this hook.
            unsafe { uc_emu_stop(uc) };
            return;
        }
    };
    // SAFETY: live handle.
    unsafe {
        uc_reg_write(uc, R0, &ret);
    }
}

extern "C" fn window_access(
    uc: Handle,
    event: i32,
    address: u64,
    size: i32,
    value: i64,
    user: *mut c_void,
) {
    // SAFETY: state lives as long as the Lab which installed this hook.
    let state = unsafe { &mut *user.cast::<State>() };
    let addr = address as u32;
    let Some(w) = state
        .windows
        .iter_mut()
        .find(|w| addr >= w.base && addr < w.base + w.len)
    else {
        return;
    };
    let off = addr - w.base + w.tag;
    let size = size as u32;
    if event == 17 {
        let v = value as u32 & (u32::MAX >> (32 - 8 * size.min(4)));
        if let Some(m) = w.model.as_mut() {
            m(addr - w.base, size, Some(v));
        }
        state.events.push(Event::Write(off, size, v));
    } else {
        let mut b = [0u8; 4];
        if let Some(v) = w.model.as_mut().and_then(|m| m(addr - w.base, size, None)) {
            // SAFETY: at most four bytes inside the mapped window.
            unsafe { uc_mem_write(uc, address, v.to_le_bytes().as_ptr(), size.min(4) as usize) };
        }
        // SAFETY: as above.
        unsafe { uc_mem_read(uc, address, b.as_mut_ptr(), size.min(4) as usize) };
        state
            .events
            .push(Event::Read(off, size, u32::from_le_bytes(b)));
    }
}

/// `System.map` of the stock image, recovered from its kallsyms tables.
pub struct Symbols(Vec<(u32, String)>);
impl Symbols {
    pub fn of(image: &[u8]) -> Self {
        Symbols(kallsyms::read(image))
    }
    pub fn at(&self, name: &str) -> u32 {
        let mut hits = self.0.iter().filter(|s| s.1 == name);
        let a = hits.next().unwrap_or_else(|| panic!("no stock symbol {name}")).0;
        assert!(hits.next().is_none(), "ambiguous stock symbol {name}");
        a
    }
}

#[path = "kallsyms.rs"]
mod kallsyms;

pub struct Object {
    symbols: HashMap<String, (u32, u32)>,
}
impl Object {
    /// Address of a defined symbol. Thumb functions keep their low bit.
    pub fn sym(&self, name: &str) -> u32 {
        self.symbols
            .get(name)
            .unwrap_or_else(|| panic!("missing symbol {name}"))
            .0
    }
    pub fn size(&self, name: &str) -> u32 {
        self.symbols[name].1
    }
    pub fn has(&self, name: &str) -> bool {
        self.symbols.contains_key(name)
    }
}

pub struct Lab {
    pub cpu: Cpu,
    state: *mut State,
    next_base: u32,
}
impl Drop for Lab {
    fn drop(&mut self) {
        // SAFETY: allocated by Box::into_raw and no emulation is running.
        drop(unsafe { Box::from_raw(self.state) });
    }
}

fn le16(d: &[u8], o: usize) -> u32 {
    u32::from(u16::from_le_bytes(d[o..o + 2].try_into().unwrap()))
}
fn le32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

impl Lab {
    pub fn new() -> Self {
        let cpu = Cpu::new(false);
        let state = Box::into_raw(Box::new(State {
            names: Vec::new(),
            patched: HashMap::new(),
            hooks: HashMap::new(),
            windows: Vec::new(),
            events: Vec::new(),
            unknown: Vec::new(),
            heap: HEAP,
        }));
        cpu.map(EXTERNS, (EXTERN_SLOTS * EXTERN_SPAN) as usize, 7);
        cpu.map(HEAP, HEAP_LEN as usize, 3);
        cpu.map(STACK_TOP - 0x10000, 0x10000, 3);
        cpu.map(HALT, 4096, 5);
        let mut hook = 0;
        // SAFETY: the callback's state outlives the handle's use.
        let rc = unsafe {
            uc_hook_add(
                cpu.0,
                &mut hook,
                4,
                extern_call as *mut c_void,
                state.cast(),
                u64::from(EXTERNS),
                u64::from(EXTERNS + EXTERN_SLOTS * EXTERN_SPAN - 1),
            )
        };
        assert_eq!(rc, 0);
        let mut lab = Lab {
            cpu,
            state,
            next_base: 0x1000_0000,
        };
        lab.defaults();
        lab
    }

    fn st(&self) -> &mut State {
        // SAFETY: owned allocation; callers never keep two live borrows.
        unsafe { &mut *self.state }
    }

    /// The stock 3.14.19 ARM image at its link address, with zeroed BSS.
    pub fn kernel(&mut self, image: &[u8]) {
        const BASE: u32 = 0xc000_8000;
        self.cpu.map(0xc000_0000, 16 << 20, 7);
        self.cpu.write(BASE, image);
    }

    pub fn ctx(&self) -> Ctx {
        Ctx {
            uc: self.cpu.0,
            state: self.state,
        }
    }
    pub fn alloc(&self, len: u32) -> u32 {
        self.ctx().alloc(len)
    }
    pub fn string(&self, s: &str) -> u32 {
        let p = self.alloc(s.len() as u32 + 1);
        self.ctx().write(p, s.as_bytes());
        p
    }
    pub fn get(&self, addr: u32) -> u32 {
        self.ctx().get(addr)
    }
    pub fn set(&self, addr: u32, v: u32) {
        self.ctx().set(addr, v);
    }
    pub fn write(&self, addr: u32, b: &[u8]) {
        self.ctx().write(addr, b);
    }
    pub fn read(&self, addr: u32, len: u32) -> Vec<u8> {
        self.ctx().vec(addr, len)
    }

    /// Intercept a function inside the loaded kernel image. The first
    /// instruction becomes `bx lr`, reached after the named hook has run.
    pub fn intercept(&mut self, at: u32, name: &str) {
        let at = at & !1;
        self.cpu.write(at, &0xe12f_ff1eu32.to_le_bytes());
        self.st().patched.insert(at, name.into());
        let mut hook = 0;
        // SAFETY: the callback's state outlives the handle's use.
        let rc = unsafe {
            uc_hook_add(
                self.cpu.0,
                &mut hook,
                4,
                extern_call as *mut c_void,
                self.state.cast(),
                u64::from(at),
                u64::from(at),
            )
        };
        assert_eq!(rc, 0);
        self.cpu.flush_tb();
    }

    /// Supply an external kernel function.
    pub fn hook(&mut self, name: &str, f: impl FnMut(&mut Ctx) -> u32 + 'static) {
        self.st()
            .hooks
            .insert(name.into(), Rc::new(RefCell::new(f)));
    }
    /// Log calls with their first `args` arguments and return `ret`.
    pub fn log(&mut self, name: &'static str, args: usize, ret: u32) {
        self.hook(name, move |c| {
            let v = (0..args).map(|i| c.arg(i)).collect();
            c.event(Event::Call(name, v));
            ret
        });
    }
    pub fn ignore(&mut self, names: &[&str]) {
        for name in names {
            self.hook(name, |_| 0);
        }
    }
    /// Address at which an external symbol is reached.
    pub fn external(&mut self, name: &str) -> u32 {
        let s = self.st();
        let i = match s.names.iter().position(|n| n == name) {
            Some(i) => i,
            None => {
                s.names.push(name.into());
                assert!(s.names.len() <= EXTERN_SLOTS as usize);
                let i = s.names.len() - 1;
                // bx lr, reached after the code hook has run.
                let at = EXTERNS + i as u32 * EXTERN_SPAN;
                self.cpu.write(at, &0xe12f_ff1eu32.to_le_bytes());
                i
            }
        };
        EXTERNS + i as u32 * EXTERN_SPAN
    }

    /// A modelled register window. `tag` is added to logged offsets so that
    /// two separately mapped banks remain distinguishable in one trace.
    pub fn window(&mut self, base: u32, len: u32, tag: u32, model: Option<Model>) {
        let pages = (len as usize).next_multiple_of(4096);
        self.cpu.map(base, pages, 3);
        self.st().windows.push(Window {
            base,
            len,
            tag,
            model,
        });
        let mut hook = 0;
        // SAFETY: the callback's state outlives the handle's use.
        let rc = unsafe {
            uc_hook_add(
                self.cpu.0,
                &mut hook,
                (1 << 10) | (1 << 11),
                window_access as *mut c_void,
                self.state.cast(),
                u64::from(base),
                u64::from(base + len - 1),
            )
        };
        assert_eq!(rc, 0);
        self.cpu.flush_tb();
    }

    /// Load one relocatable ELF32 ARM object and resolve its relocations.
    pub fn load(&mut self, elf: &[u8]) -> Object {
        assert_eq!(&elf[..5], b"\x7fELF\x01");
        assert_eq!(le16(elf, 18), 40, "not ARM");
        let shoff = le32(elf, 32) as usize;
        let shentsize = le16(elf, 46) as usize;
        let shnum = le16(elf, 48) as usize;
        let shstrndx = le16(elf, 50) as usize;
        let sh: Vec<[u32; 10]> = (0..shnum)
            .map(|i| std::array::from_fn(|j| le32(elf, shoff + i * shentsize + 4 * j)))
            .collect();
        let text = |off: usize| {
            let end = off + elf[off..].iter().position(|&b| b == 0).unwrap();
            std::str::from_utf8(&elf[off..end]).unwrap()
        };
        let secname: Vec<&str> = sh
            .iter()
            .map(|s| text(sh[shstrndx][4] as usize + s[0] as usize))
            .collect();
        let base = self.next_base;
        let mut addr = vec![0u32; shnum];
        let mut end = base;
        for (i, s) in sh.iter().enumerate() {
            // SHF_ALLOC
            if s[2] & 2 != 0 {
                end = end.next_multiple_of(s[8].max(4));
                addr[i] = end;
                end += s[5];
            }
        }
        // The top 16 KiB holds branch veneers to external symbols.
        let size = ((end - base) as usize + 0x14000).next_multiple_of(0x10000);
        let mut veneer = base + size as u32 - 0x4000;
        let mut veneers = HashMap::new();
        self.cpu.map(base, size, 7);
        self.next_base += (size as u32).next_multiple_of(0x100_0000);
        for (i, s) in sh.iter().enumerate() {
            // SHT_NOBITS is already zero.
            if s[2] & 2 != 0 && s[1] != 8 && s[5] != 0 {
                self.cpu
                    .write(addr[i], &elf[s[4] as usize..(s[4] + s[5]) as usize]);
            }
        }
        let symtab = (0..shnum).find(|&i| sh[i][1] == 2).unwrap();
        let strtab = sh[sh[symtab][6] as usize][4] as usize;
        let count = sh[symtab][5] / 16;
        let mut values = vec![(0u32, false); count as usize];
        let mut symbols = HashMap::new();
        let mut common = end + 64;
        for n in 1..count {
            let o = sh[symtab][4] as usize + 16 * n as usize;
            let name = text(strtab + le32(elf, o) as usize);
            let value = le32(elf, o + 4);
            let size = le32(elf, o + 8);
            let info = elf[o + 12];
            let shndx = le16(elf, o + 14) as usize;
            let resolved = match shndx {
                0 if name.is_empty() => 0,
                0 => {
                    let a = self.external(name);
                    values[n as usize] = (a, true);
                    continue;
                }
                0xfff1 => value,
                0xfff2 => {
                    common = common.next_multiple_of(value.max(4));
                    let a = common;
                    common += size;
                    a
                }
                _ if shndx < shnum => addr[shndx] + value,
                _ => value,
            };
            values[n as usize] = (resolved, false);
            if !name.is_empty() && !name.starts_with('$') && info & 0xf != 3 {
                symbols.insert(name.to_string(), (resolved, size));
            }
        }
        for s in &sh {
            // SHT_REL against an allocated section.
            let target = s[7] as usize;
            if s[1] != 9 || sh[target][2] & 2 == 0 || secname[target].starts_with(".ARM.ex") {
                continue;
            }
            for r in 0..s[5] / 8 {
                let o = (s[4] + 8 * r) as usize;
                let (off, info) = (le32(elf, o), le32(elf, o + 4));
                let (sym, kind) = ((info >> 8) as usize, info & 0xff);
                let place = addr[target] + off;
                let (mut value, external) = values[sym];
                // Calls cannot reach the stubs directly. `ldr pc` also
                // interworks back to the ARM stub from Thumb code.
                if external && matches!(kind, 10 | 28 | 29 | 30) {
                    let thumb = matches!(kind, 10 | 30);
                    value = *veneers.entry((value, thumb)).or_insert_with(|| {
                        let at = veneer;
                        veneer += 8;
                        let load: u32 = if thumb { 0xf000_f8df } else { 0xe51f_f004 };
                        self.cpu.write(at, &load.to_le_bytes());
                        self.cpu.write(at + 4, &value.to_le_bytes());
                        at | u32::from(thumb)
                    });
                }
                self.relocate(kind, place, value, secname[target]);
            }
        }
        Object { symbols }
    }

    fn relocate(&self, kind: u32, place: u32, value: u32, sec: &str) {
        let c = self.ctx();
        let half = |a: u32| {
            let mut b = [0u8; 2];
            c.bytes(a, &mut b);
            u32::from(u16::from_le_bytes(b))
        };
        match kind {
            0 | 40 => {}
            // ABS32 and TARGET1
            2 | 38 => c.set(place, c.get(place).wrapping_add(value)),
            // REL32
            3 => c.set(place, c.get(place).wrapping_add(value).wrapping_sub(place)),
            // PREL31
            42 => {
                let w = c.get(place);
                let v = (w.wrapping_add(value).wrapping_sub(place)) & 0x7fff_ffff;
                c.set(place, (w & 0x8000_0000) | v);
            }
            // ARM CALL / JUMP24
            28 | 29 => {
                let w = c.get(place);
                let addend = ((w << 8) as i32 >> 6) as u32;
                let off = value.wrapping_add(addend).wrapping_sub(place);
                if value & 1 != 0 {
                    assert_eq!(kind, 28, "ARM tail call to Thumb in {sec}");
                    c.set(
                        place,
                        0xfa00_0000 | ((off & 2) << 23) | ((off >> 2) & 0x00ff_ffff),
                    );
                } else {
                    c.set(place, (w & 0xff00_0000) | ((off >> 2) & 0x00ff_ffff));
                }
            }
            // Thumb CALL / JUMP24
            10 | 30 => {
                let (hi, lo) = (half(place), half(place + 2));
                let s = (hi >> 10) & 1;
                let i1 = ((lo >> 13) & 1) ^ s ^ 1;
                let i2 = ((lo >> 11) & 1) ^ s ^ 1;
                let mut addend = (s << 24)
                    | (i1 << 23)
                    | (i2 << 22)
                    | ((hi & 0x3ff) << 12)
                    | ((lo & 0x7ff) << 1);
                if s != 0 {
                    addend |= 0xfe00_0000;
                }
                let arm = value & 1 == 0;
                let from = if arm && kind == 10 { place & !3 } else { place };
                let off = value.wrapping_add(addend).wrapping_sub(from) & !1;
                let s = (off >> 24) & 1;
                let j1 = ((off >> 23) & 1) ^ s ^ 1;
                let j2 = ((off >> 22) & 1) ^ s ^ 1;
                let hi = 0xf000 | (s << 10) | ((off >> 12) & 0x3ff);
                let mut lo = (lo & 0xd000) | (j1 << 13) | (j2 << 11) | ((off >> 1) & 0x7ff);
                if kind == 10 {
                    lo = if arm { lo & !0x1000 & !1 } else { lo | 0x1000 };
                } else {
                    assert!(!arm, "Thumb tail call to ARM code in {sec}");
                }
                c.write(place, &(hi as u16).to_le_bytes());
                c.write(place + 2, &(lo as u16).to_le_bytes());
            }
            // ARM MOVW/MOVT
            43 | 44 => {
                let w = c.get(place);
                let imm = ((w >> 4) & 0xf000) | (w & 0xfff);
                let addend = imm as u16 as i16 as u32;
                let mut v = value.wrapping_add(addend);
                if kind == 44 {
                    v >>= 16;
                }
                c.set(
                    place,
                    (w & 0xfff0_f000) | ((v & 0xf000) << 4) | (v & 0xfff),
                );
            }
            // Thumb MOVW/MOVT
            47 | 48 => {
                let (hi, lo) = (half(place), half(place + 2));
                let imm = ((hi & 0xf) << 12)
                    | (((hi >> 10) & 1) << 11)
                    | (((lo >> 12) & 7) << 8)
                    | (lo & 0xff);
                let addend = imm as u16 as i16 as u32;
                let mut v = value.wrapping_add(addend);
                if kind == 48 {
                    v >>= 16;
                }
                let hi = (hi & 0xfbf0) | ((v >> 12) & 0xf) | (((v >> 11) & 1) << 10);
                let lo = (lo & 0x8f00) | (((v >> 8) & 7) << 12) | (v & 0xff);
                c.write(place, &(hi as u16).to_le_bytes());
                c.write(place + 2, &(lo as u16).to_le_bytes());
            }
            _ => panic!("unsupported ARM relocation {kind} in {sec}"),
        }
    }

    /// Call a function. Returns r0; the trace is available from `take`.
    pub fn call(&mut self, entry: u32, args: &[u32]) -> u32 {
        self.run(entry, HALT, args)
    }

    /// Run from `entry` until `stop`, allowing bounded partial routines.
    pub fn run(&mut self, entry: u32, stop: u32, args: &[u32]) -> u32 {
        let sp = STACK_TOP - 0x400 - 4 * args.len().saturating_sub(4).next_multiple_of(2) as u32;
        self.cpu.set(SP, sp);
        self.cpu.set(LR, HALT);
        for (n, &a) in args.iter().enumerate() {
            if n < 4 {
                self.cpu.set(R0 + n as i32, a);
            } else {
                self.set(sp + 4 * (n as u32 - 4), a);
            }
        }
        self.resume(entry, stop);
        self.cpu.reg(R0)
    }

    /// Continue with the current registers.
    pub fn resume(&mut self, entry: u32, stop: u32) {
        // SAFETY: live handle; all hooks borrow state owned by self.
        let rc = unsafe { uc_emu_start(self.cpu.0, entry.into(), stop.into(), 5_000_000, 3_000_000) };
        let pc = self.cpu.reg(PC);
        if let Some(name) = self.st().unknown.pop() {
            panic!("unmodelled external call: {name} (entry {entry:#x})");
        }
        if rc != 0 || pc != stop & !1 {
            let events = &self.st().events;
            let tail = &events[events.len().saturating_sub(12)..];
            eprintln!("last of {} events: {tail:x?}", events.len());
        }
        assert_eq!(rc, 0, "ARM fault: entry {entry:#x}, PC {pc:#x}");
        assert_eq!(pc, stop & !1, "instruction limit: entry {entry:#x}, PC {pc:#x}");
    }

    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut self.st().events)
    }

    /// Generic C library and kernel helpers with no driver-visible effect.
    fn defaults(&mut self) {
        self.ignore(&[
            "__stack_chk_fail_unused",
            "__gnu_mcount_nc",
            "arm_heavy_mb",
        ]);
        for name in ["memcpy", "__memcpy", "memmove", "__aeabi_memcpy"] {
            self.hook(name, |c| {
                let v = c.vec(c.arg(1), c.arg(2));
                c.write(c.arg(0), &v);
                c.arg(0)
            });
        }
        for name in ["memset", "__memset", "mmioset"] {
            self.hook(name, |c| {
                let v = vec![c.arg(1) as u8; c.arg(2) as usize];
                c.write(c.arg(0), &v);
                c.arg(0)
            });
        }
        self.hook("__memzero", |c| {
            let v = vec![0; c.arg(1) as usize];
            c.write(c.arg(0), &v);
            c.arg(0)
        });
        self.hook("memcmp", |c| {
            let n = c.arg(2);
            match c.vec(c.arg(0), n).cmp(&c.vec(c.arg(1), n)) {
                std::cmp::Ordering::Less => u32::MAX,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            }
        });
        self.hook("strcmp", |c| {
            match c.cstr(c.arg(0)).cmp(&c.cstr(c.arg(1))) {
                std::cmp::Ordering::Less => u32::MAX,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            }
        });
        self.hook("strlen", |c| c.cstr(c.arg(0)).len() as u32);
    }
}

/// Print the first divergence instead of two very long traces.
pub fn same_trace(stock: &[Event], port: &[Event], what: &str) {
    if stock == port {
        return;
    }
    let n = stock
        .iter()
        .zip(port)
        .take_while(|(a, b)| a == b)
        .count();
    let from = n.saturating_sub(3);
    panic!(
        "{what}: traces diverge at event {n} of {}/{}\n stock: {:x?}\n  port: {:x?}",
        stock.len(),
        port.len(),
        &stock[from..(n + 4).min(stock.len())],
        &port[from..(n + 4).min(port.len())]
    );
}
