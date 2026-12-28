//! One state per single-threaded wasm instance. No host callbacks or shared memory.
use super::Controls;
use core::{
    cell::{Cell, UnsafeCell},
    mem::MaybeUninit,
};
#[cfg(target_feature = "atomics")]
compile_error!("Browser controls require single-threaded WebAssembly.");
struct Instance(UnsafeCell<Controls>);
// SAFETY: the target cannot share mutable memory between workers. No imports can re-enter a call.
unsafe impl Sync for Instance {}
static INSTANCE: Instance = Instance(UnsafeCell::new(Controls::new()));
fn with<T>(f: impl FnOnce(&mut Controls) -> T) -> T {
    // SAFETY: entry points below only access state inside one synchronous call.
    unsafe { f(&mut *INSTANCE.0.get()) }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
macro_rules! get {
    ($($name:ident $(($arg:ident))?),*)=>{$(
        #[no_mangle] pub extern "C" fn $name($($arg:usize)?)->i32{
            with(|s|s.$name($($arg)?) as i32)
        }
    )*}
}
macro_rules! set {
    ($($name:ident($($arg:ident:$t:ty),*)),*)=>{$(
        #[no_mangle] pub extern "C" fn $name($($arg:$t),*){
            with(|s|s.$name($($arg),*))
        }
    )*}
}
get!(
    hz(i),
    gain(i),
    slot,
    undo_ready,
    night,
    step,
    request,
    source_at(i),
    active_source
);
get!(sub, cutoff, frequency, trim, reversed, delay, width);
#[no_mangle]
pub extern "C" fn duty_for(step: usize) -> i32 {
    i32::from(super::DUTY[step.clamp(1, 48) - 1])
}
#[no_mangle]
pub extern "C" fn group(a: usize, b: usize) -> i32 {
    with(|s| s.group(a, b))
}
set!(move_group(a: usize, b: usize, gain: i32));
set!(recipe(i: usize), copy_slot());
#[no_mangle]
pub extern "C" fn picture(rgb: u32, b: i32, c: i32, s: i32, h: i32, t: i32) -> u32 {
    super::picture_sample(rgb, b, c, s, h, t)
}
set!(
    set_sub(on: i32),
    set_cutoff(i: i32),
    set_trim(v: i32),
    set_reversed(v: i32),
    set_delay(v: i32),
    set_width(v: i32),
    reset_bass()
);
set!(
    reset_all(),
    select_slot(n: usize),
    change(a: usize, b: usize, d: i32),
    flatten(),
    undo(),
    clear_undo(),
    set_step(n: i32),
    swap_sources(a: usize, b: usize),
    choose_source(i: usize)
);
#[no_mangle]
pub extern "C" fn set_night(value: i32) {
    with(|s| s.set_night(value != 0))
}

use super::{
    dsp::cabin::{Mixer, Scene},
    Tuning,
};
const BLOCK: usize = 128;
struct Active {
    dsp: Mixer,
    solo: bool,
    bypass: bool,
}
impl Active {
    fn monitor(&mut self, l: f32, r: f32) -> [f32; 2] {
        if self.bypass {
            [l * self.dsp.output_gain, r * self.dsp.output_gain]
        } else {
            self.dsp.tick(l, r).monitor(self.solo)
        }
    }
}
struct Audio {
    scene: Scene,
    samples: [f32; 2 * BLOCK],
    now: Option<Active>,
    previous: Option<Active>,
    fade: u32,
    duration: u32,
}
struct AudioCell {
    ready: Cell<bool>,
    inner: UnsafeCell<MaybeUninit<Audio>>,
}
// SAFETY: one single-threaded instance per audio processor, as for INSTANCE.
unsafe impl Sync for AudioCell {}
// Keep both banks of delay memory in zero-fill memory, instead of shipping
// two 60 KiB mostly-empty serialized Option values with every offline UI.
static AUDIO: AudioCell = AudioCell {
    ready: Cell::new(false),
    inner: UnsafeCell::new(MaybeUninit::uninit()),
};
fn with_audio<T>(f: impl FnOnce(&mut Audio) -> T) -> T {
    // SAFETY: these functions never call out to JS or recurse. No shared
    // memory. The initialization flag is published only after the write.
    let cell = unsafe { &mut *AUDIO.inner.get() };
    if !AUDIO.ready.get() {
        cell.write(Audio {
            scene: Scene::FLAT,
            samples: [0.; 2 * BLOCK],
            now: None,
            previous: None,
            fade: 0,
            duration: 0,
        });
        AUDIO.ready.set(true);
    }
    // SAFETY: ready implies fully initialized. This storage is never moved.
    f(unsafe { cell.assume_init_mut() })
}
#[no_mangle]
pub extern "C" fn set_band(index: usize, value: i32) {
    if index >= 13 || !(-12..=12).contains(&value) || value % 2 != 0 {
        return;
    }
    with(|s| {
        let mut t = s.tuning();
        t.gains[index] = value as i8;
        s.apply(t)
    })
}
#[no_mangle]
pub extern "C" fn audio_buffer() -> *mut f32 {
    with_audio(|a| a.samples.as_mut_ptr())
}
#[no_mangle]
pub extern "C" fn speaker_field(index: usize, value: i32) {
    if let Ok(value) = i16::try_from(value) {
        with_audio(|a| {
            if let Some(v) = a.scene.0.get_mut(index) {
                *v = value
            }
        });
    }
}
#[no_mangle]
pub extern "C" fn audio_config(rate: u32, bypass: i32, solo: i32) -> i32 {
    let t = with(|s| s.tuning());
    let Some(dsp) = Mixer::new(
        rate,
        if bypass != 0 { Tuning::FLAT } else { t },
        with_audio(|a| a.scene),
    ) else {
        return 0;
    };
    with_audio(|a| {
        a.previous = a.now.take();
        a.now = Some(Active {
            dsp,
            solo: solo != 0 && t.sub_enabled,
            bypass: bypass != 0,
        });
        a.duration = rate / 40; // 25 ms crossfade avoids a discontinuity on a preset change.
        a.fade = if a.previous.is_some() { a.duration } else { 0 };
    });
    1
}
#[no_mangle]
pub extern "C" fn audio_process(n: usize) -> i32 {
    if n > BLOCK {
        return 0;
    }
    with_audio(|a| {
        let Some(now) = a.now.as_mut() else { return 0 };
        for i in 0..n {
            let (l, r) = (a.samples[i], a.samples[i + BLOCK]);
            let mut y = now.monitor(l, r);
            if a.fade > 0 {
                let old = a.previous.as_mut().unwrap().monitor(l, r);
                let x = a.fade as f32 / a.duration as f32;
                for j in 0..2 {
                    y[j] += x * (old[j] - y[j])
                }
                a.fade -= 1;
            }
            a.samples[i] = y[0];
            a.samples[i + BLOCK] = y[1];
        }
        1
    })
}
