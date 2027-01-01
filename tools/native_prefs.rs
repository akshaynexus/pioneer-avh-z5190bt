//! Preference save and restore across two boots of the packaged controller.
//! Only the ISC send and the Linux replies are substituted. The record, the
//! restore and the repainted Home all come from the shipped ARM code.
//! Submodule of `tools/native_services.rs`.
use super::super::{DIRTY, OUT, R0};
use super::{return_byte, Board, B, ISC_SEND, LINUX_VERSION};
use std::cell::RefCell;

const SERVICE_16: u32 = 0xa00c_c040 + 4 * 16;
const REPLY: u32 = OUT + 0x400;
const LOAD: u8 = 1;
const SAVE: u8 = 2;
const OK: u8 = 0;
const EMPTY: u8 = 1;
// Calls a restore must never make.
const STOCK_SYS_SET: u32 = 0x2038_f064;
const FORBIDDEN: [u32; 6] = [
    STOCK_SYS_SET,
    B + super::STOCK_AUDIO_CMD,
    B + super::STOCK_AUDIO_VALUE,
    B + super::STOCK_PIC_ADJUST,
    super::DIMMER_PERSIST,
    0x2038_3ba0, // stock_datetime_set
];

struct Boot {
    b: Board,
    sent: RefCell<Vec<Vec<u8>>>,
}

impl Boot {
    fn new(image: &[u8], state: u32) -> Self {
        let b = Board::init(image, state);
        b.d.put(LINUX_VERSION, 823);
        return_byte(&b.d, ISC_SEND, 0);
        Self {
            b,
            sent: Default::default(),
        }
    }

    /// The Linux diagnostics feed shares this command with preference frames.
    fn watch<T>(&self, f: impl FnOnce() -> T) -> T {
        let d = &self.b.d;
        let sent = &self.sent;
        d.with_code_hook(
            ISC_SEND,
            ISC_SEND,
            |_| {
                let (service, op, len) = (d.reg(R0), d.reg(R0 + 1), d.reg(R0 + 2) as usize);
                assert!(len <= 120);
                let p = d.bytes(d.reg(R0 + 3), len);
                if service == 0 && op == 0xd4 && len == 16 && p.starts_with(b"AVD1") {
                    return;
                }
                assert_eq!((service, op, &p[..4]), (0, 0xd4, &b"PRF1"[..]));
                sent.borrow_mut().push(p);
            },
            f,
        )
    }

    fn tick(&self, ms: u32) {
        self.watch(|| self.b.tick(ms));
    }

    fn advance(&self, times: impl Iterator<Item = u32>) {
        self.watch(|| {
            for ms in times {
                self.b.tick(ms);
                if self.b.s(DIRTY) != 0 {
                    self.b.present(1, true);
                }
                assert_eq!(self.b.s(super::super::DISABLED), 0);
            }
        })
    }

    fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.sent.borrow_mut())
    }

    /// Deliver a Linux reply to the handler the controller registered.
    fn reply(&self, request: &[u8], status: u8, record: &[u8]) {
        let d = &self.b.d;
        let handler = d.get(SERVICE_16);
        assert!((super::super::XIP_START..super::super::XIP_END).contains(&handler));
        let payload = if record.is_empty() { 16 } else { 104 };
        let mut message = vec![0; 6 + payload];
        message[..6].copy_from_slice(&[16, 0, 0xd4, 0, payload as u8, 0]);
        message[6..14].copy_from_slice(&[
            b'P',
            b'R',
            b'F',
            b'1',
            request[4] | 0x80,
            request[5],
            record.len() as u8,
            status,
        ]);
        message[14..14 + record.len()].copy_from_slice(record);
        d.write(REPLY, &message);
        d.run(handler - B, 0, &[REPLY]);
    }

    fn tap(&self, ms: u32, x: u32, y: u32) -> Vec<u8> {
        self.watch(|| {
            self.b.tap(ms, x, y);
            self.b.present(1, true)
        })
    }
}

pub(crate) fn verify(image: &[u8], state: u32) -> String {
    // First boot: nothing stored. The store is written once, then the user
    // rearranges two Home tiles by touch.
    let first = Boot::new(image, state);
    first.watch(|| first.b.start());
    let stock_home = first.b.present(0, true);
    first.advance([3100].into_iter());
    let mut sent = first.take();
    assert_eq!(sent.len(), 1);
    let load = sent.remove(0);
    assert_eq!((load.len(), load[4], load[6]), (16, LOAD, 0));
    first.reply(&load, EMPTY, &[]);
    first.advance([3200, 5300].into_iter());
    let mut sent = first.take();
    assert_eq!(sent.len(), 1, "an empty store is written once");
    let save = sent.remove(0);
    assert_eq!((save.len(), save[4], save[6]), (104, SAVE, 96));
    assert_eq!(&save[8..14], b"AVHP\x01\x60");
    assert_eq!(&save[16..22], &[0, 1, 2, 3, 4, 5], "default tile order");
    first.reply(&save, OK, &[]);
    first.advance([5400].into_iter());

    first.tap(6000, 758, 42); // Edit
    first.tap(6300, 222, 176); // first tile
    first.tap(6600, 694, 372); // last tile
    let edited = first.tap(6900, 758, 42); // Done
    assert_eq!(first.b.s(super::super::PAGE), 0);
    assert!(edited != stock_home, "the tiles did not move");
    assert!(first.take().is_empty(), "saved before two quiet seconds");
    first.advance((7100..11000).step_by(100));
    let mut sent = first.take();
    assert_eq!(sent.len(), 1, "one coalesced write");
    let save = sent.remove(0);
    assert_eq!(&save[16..22], &[5, 1, 2, 3, 4, 0]);
    let record = save[8..].to_vec();
    first.reply(&save, OK, &[]);
    first.advance((11000..20000).step_by(500));
    assert!(first.take().is_empty(), "an unchanged record was rewritten");
    first.b.check_stack();

    // Second boot: Linux returns that record.
    let second = Boot::new(image, state);
    second.watch(|| second.b.start());
    assert!(second.b.present(0, true) == stock_home);
    second.advance([3100].into_iter());
    let load = second.take().remove(0);
    second.reply(&load, OK, &record);
    let d = &second.b.d;
    let mut forbidden = 0;
    // One hook range per boundary: any call is a failure.
    fn guard(d: &super::super::Cpu, at: &[u32], count: &mut u32, f: &mut dyn FnMut()) {
        match at.split_first() {
            None => f(),
            Some((&a, rest)) => {
                let mut here = 0;
                d.with_code_hook(a, a, |_| here += 1, || guard(d, rest, count, f));
                *count += here;
            }
        }
    }
    guard(d, &FORBIDDEN, &mut forbidden, &mut || second.tick(3200));
    assert_eq!(
        forbidden, 0,
        "restoring preferences touched hardware or stock settings"
    );
    assert!(
        second.watch(|| second.b.present(1, true)) == edited,
        "restored Home differs from the saved one"
    );
    second.advance((3300..15000).step_by(300));
    assert!(
        second.take().is_empty(),
        "the restored record was written back"
    );
    second.b.check_stack();

    // Stock Linux: nothing is sent and no service slot is taken.
    let stock = Boot::new(image, state);
    stock.b.d.put(LINUX_VERSION, 820);
    stock.watch(|| stock.b.start());
    stock.b.present(0, true);
    stock.advance((3100..20000).step_by(500));
    assert!(stock.take().is_empty());
    assert_eq!(stock.b.d.get(SERVICE_16), 0);
    "Material preferences: one write to an empty store, a coalesced save after a touch edit, pixel-identical restore on a second boot with no stock or hardware call, and silence on stock Linux passed.".into()
}
