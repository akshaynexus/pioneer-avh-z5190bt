//! Material is a first-class BusyBox service. It renders its own Home screen
//! before any display client connects. No direct accesses to panel registers.
use super::mapped::Channel;
use super::phone::Frames;
use super::{open, refresh, reply, Event, Page, Result, Session};
use crate::screen::{Display, Touch};
use avh_state::{
    boot::{monotonic_ns, Command as Request, DIR, SETTINGS, SOCKET},
    connection::local,
    uyvy,
};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, FileTypeExt, MetadataExt},
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
    },
    path::Path,
    process::{self, Command, Stdio},
    time::{Duration, Instant},
};
const APP: &str = "/opt/avh-lab/avh-panel";

struct Lease {
    _directory: File,
}
fn private() -> Result<()> {
    let meta = fs::symlink_metadata(DIR)?;
    // SAFETY: geteuid has no arguments or memory effects.
    if !meta.is_dir() || meta.mode() & 0o777 != 0o700 || meta.uid() != unsafe { libc::geteuid() } {
        return Err("Refusing non-private panel directory".into());
    }
    Ok(())
}
impl Lease {
    fn acquire() -> Result<Option<Self>> {
        match fs::DirBuilder::new().mode(0o700).create(DIR) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
        private()?;
        let dir = File::open(DIR)?;
        // SAFETY: the directory descriptor remains open while the server runs.
        if unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::WouldBlock {
                Ok(None)
            } else {
                Err(e.into())
            };
        }
        if let Ok(old) = fs::symlink_metadata(SOCKET) {
            if !old.file_type().is_socket() {
                return Err("Invalid panel socket path".into());
            }
            fs::remove_file(SOCKET)?;
        }
        Ok(Some(Self { _directory: dir }))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = fs::remove_file(SOCKET);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Waiting,
    Virtual,
    Granted(u8, u8),
    Surface,
    Video,
    Released,
}
struct Output {
    fb: Display,
    touch: Touch,
}
struct Projection {
    client: UnixStream,
    ready: bool,
    ticket: Option<[u8; 16]>,
    frames: Option<Frames>,
    gesture: avh_state::projection_input::Gesture,
}
impl Projection {
    // The receiver acknowledges actual frame presentation once. Fail closed
    // on any other message and repaint Material when the receiver goes away.
    fn active(&mut self, touch: &mut Touch) -> io::Result<bool> {
        let mut byte = [0];
        match self.client.read(&mut byte) {
            Ok(1)
                if !self.ready
                    && byte == [1]
                    && self.ticket.is_none()
                    && self.frames.as_ref().is_none_or(|f| f.presented) =>
            {
                touch.cancel_contact();
                self.ready = true;
                self.gesture = Default::default();
                Ok(true)
            }
            Ok(_) => Ok(false),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => Ok(false),
            Err(e) => Err(e),
        }
    }
}
impl Output {
    fn open(fb: u8, event: u8) -> Result<Self> {
        let fb = Display::open(&format!("/dev/fb{fb}"))?;
        let touch = Touch::open(&format!("/dev/input/event{event}"))?;
        Ok(Self { fb, touch })
    }
    fn virtual_pair() -> Option<(u8, u8)> {
        let fb = (0..16).find(|i| {
            fs::read_to_string(format!("/sys/class/graphics/fb{i}/name"))
                .is_ok_and(|n| n.trim() == "Virtual FB")
        })?;
        let event = (0..64).find(|i| {
            fs::read_to_string(format!("/sys/class/input/event{i}/device/name"))
                .is_ok_and(|n| n.trim() == "AVH virtual panel")
        })?;
        Some((fb, event))
    }
}
fn vexpress() -> bool {
    fs::read("/proc/device-tree/compatible").is_ok_and(|list| {
        list.split(|b| *b == 0)
            .any(|id| id == b"arm,vexpress,v2p-ca9")
    })
}
enum Reply<'a> {
    Rgba(UnixStream),
    Uyvy(UnixStream),
    Mapped(&'a mut Channel),
}
struct Desktop {
    ui: Session,
    route: Route,
    display: Option<Output>,
    paused: bool,
    paints: u64,
    changed: bool,
    yuv: Vec<u8>,
    mapped: Option<Channel>,
    projection: Option<Projection>,
    profile: Option<[u64; 5]>,
    trace_touch: bool,
    paint_times: Option<[u64; 3]>,
}
impl Desktop {
    fn new(ui: Session, virtual_board: bool) -> Self {
        let mut ui = ui;
        ui.active = true;
        let args = virtual_board.then(|| fs::read_to_string("/proc/cmdline").unwrap_or_default());
        let enabled = |name: &str| {
            args.as_ref()
                .is_some_and(|s| s.split_ascii_whitespace().any(|k| k == name))
        };
        Self {
            ui,
            route: if virtual_board {
                Route::Virtual
            } else {
                Route::Waiting
            },
            display: None,
            paused: false,
            paints: 0,
            changed: true,
            yuv: Vec::new(),
            mapped: None,
            projection: None,
            profile: enabled("avh_panel_profile=1").then_some([0; 5]),
            trace_touch: enabled("avh_panel_pace=1"),
            paint_times: None,
        }
    }
    fn state(&self) -> String {
        let output = if self.paused {
            "suspended"
        } else if self.projection.is_some() {
            "projection"
        } else if self.display.is_some() {
            "framebuffer"
        } else {
            match self.route {
                Route::Surface => "surface",
                Route::Video => "uyvy",
                Route::Released => "released",
                _ => "awaiting-owner",
            }
        };
        let mut status = format!(
            "material pid={} display={} page={:?} paints={} theme={} level={} request={}",
            process::id(),
            output,
            self.ui.panel.page,
            self.paints,
            if self.ui.panel.settings.dark() {
                "dark"
            } else {
                "light"
            },
            self.ui.panel.settings.step(),
            self.ui.panel.settings.request(),
        );
        if let Some([dispatch, drawn, written]) = self.paint_times {
            use std::fmt::Write as _;
            let _ = write!(status, " paint_ns={dispatch},{drawn},{written}");
        }
        status.push('\n');
        status
    }
    fn present(&mut self) -> Result<()> {
        self.present_input(None)
    }
    fn present_input(&mut self, dispatch: Option<u64>) -> Result<()> {
        self.paint_times = None;
        if self.projection.is_some() {
            return Ok(());
        }
        if let Some(screen) = &self.display {
            let drawn = dispatch.map(|_| monotonic_ns()).transpose()?;
            screen.fb.show_regions(self.ui.frame(), self.ui.regions)?;
            if let (Some(start), Some(drawn)) = (dispatch, drawn) {
                self.paint_times = Some([start, drawn, monotonic_ns()?]);
            }
            self.paints += 1;
        }
        Ok(())
    }
    fn new_display(&mut self, output: Output) -> Result<()> {
        // The previous owner may have left a preview or a pressed control
        // in the canvas. The new display needs a complete idle frame.
        self.ui.cancel();
        self.ui.redraw(None);
        self.changed = true;
        self.display = Some(output);
        if let Err(e) = self.present() {
            self.display = None;
            return Err(e);
        }
        Ok(())
    }
    fn attach(&mut self) -> Result<()> {
        if self.paused || self.display.is_some() {
            return Ok(());
        }
        let (fb, event) = match self.route {
            Route::Virtual => match Output::virtual_pair() {
                Some(pair) => pair,
                None => return Ok(()),
            },
            Route::Granted(f, e) => (f, e),
            _ => return Ok(()),
        };
        self.new_display(Output::open(fb, event)?)
    }
    fn owner(&mut self, request: Request) -> Result<bool> {
        let path = Path::new(SETTINGS);
        if matches!(request, Request::Stop | Request::Suspend | Request::Release) {
            self.projection = None;
        }
        if matches!(request, Request::Stop | Request::Suspend | Request::Release)
            && self.mapped.take().is_some()
        {
            self.route = Route::Released;
        }
        match request {
            Request::Status => (),
            Request::LoadVirtualProfile => {
                if self.paused
                    || self.display.is_some()
                    || self.route != Route::Virtual
                    || !vexpress()
                {
                    return Err("Only the unclaimed VExpress display can preload a profile".into());
                }
                self.ui = Session::new(open(SETTINGS)?);
                self.ui.active = true;
                self.changed = true;
            }
            Request::Illumination(night) => {
                self.ui.panel.headlights = Some(night);
                if self.ui.panel.sync_illumination() {
                    self.ui.panel.settings.save(path)?;
                    self.ui.redraw(None);
                    self.changed = true;
                    if !self.paused {
                        self.present()?;
                    }
                }
            }
            Request::Stop => {
                self.display = None;
                self.ui.cancel();
                return Ok(false);
            }
            Request::Suspend => {
                self.display = None;
                self.paused = true;
                self.ui.event(Event::Suspend, path)?;
            }
            Request::Resume => {
                self.ui.event(Event::Resume, path)?;
                self.changed = true;
                self.paused = false;
                self.attach()?;
            }
            Request::Release => {
                self.display = None;
                self.route = Route::Released;
                self.ui.cancel();
            }
            Request::Framebuffer(f, e) => {
                if self.paused {
                    return Err("Panel suspended".into());
                }
                let output = Output::open(f, e)?;
                self.mapped = None;
                self.projection = None;
                self.route = Route::Granted(f, e);
                if let Err(e) = self.new_display(output) {
                    self.route = Route::Released;
                    return Err(e);
                }
            }
            Request::Project
            | Request::ProjectManaged
            | Request::ProjectVideo
            | Request::MapVideo
            | Request::Surface(_)
            | Request::Video(_) => return Err("Expected a control message".into()),
        }
        Ok(true)
    }
    fn request(&mut self, mut client: UnixStream) -> Result<bool> {
        local(&client)?;
        let req = Request::read(&mut client)?;
        if req == Request::ProjectVideo {
            let projection = self.projection.as_mut().ok_or("No projection owner")?;
            let ticket = projection
                .ticket
                .ok_or("Video already bound or unavailable")?;
            let format = self
                .display
                .as_ref()
                .and_then(|d| d.fb.phone_format())
                .ok_or("Unsupported phone display")?;
            // The ticket travels separately from the command header, so a
            // decoder left over from a revoked lease cannot claim its successor.
            client.set_read_timeout(Some(Duration::from_millis(40)))?;
            let mut supplied = [0; 16];
            client.read_exact(&mut supplied)?;
            if supplied != ticket {
                return Err("Stale projection video client".into());
            }
            projection.frames = Some(Frames::offer(client, format)?);
            projection.ticket = None;
            return Ok(true);
        }
        if matches!(req, Request::Project | Request::ProjectManaged) {
            let managed = req == Request::ProjectManaged;
            // A managed decoder gets a staging buffer only. It never opens
            // the screen. Direct framebuffer access remains VExpress-only.
            let available = !self.paused
                && self.projection.is_none()
                && if managed {
                    matches!(self.route, Route::Granted(_, _) | Route::Virtual)
                        && self
                            .display
                            .as_ref()
                            .is_some_and(|d| d.fb.phone_format().is_some())
                } else {
                    self.route == Route::Virtual
                        && vexpress()
                        && matches!(Output::virtual_pair(), Some((0, _)))
                };
            if let Some(display) = self.display.as_mut().filter(|_| available) {
                let mut grant = [1; 17];
                let ticket = if managed {
                    let mut id = [0; 16];
                    File::open("/dev/urandom")?.read_exact(&mut id)?;
                    grant[1..].copy_from_slice(&id);
                    Some(id)
                } else {
                    None
                };
                client.write_all(if managed { &grant } else { &grant[..1] })?;
                client.set_nonblocking(true)?;
                self.ui.cancel();
                display.touch.cancel_contact();
                self.projection = Some(Projection {
                    client,
                    ready: false,
                    ticket,
                    frames: None,
                    gesture: Default::default(),
                });
            } else {
                client.write_all(&[0])?;
            }
            return Ok(true);
        }
        if req == Request::MapVideo {
            if self.paused
                || self.display.is_some()
                || matches!(self.route, Route::Surface | Route::Video)
            {
                client.write_all(&[0])?;
            } else {
                // Negotiation carries no event. An older kernel can reject the
                // descriptor offer and the owner can still use the byte protocol.
                if let Ok(channel) = Channel::offer(client) {
                    self.mapped = Some(channel);
                    self.route = Route::Video;
                    self.ui.cancel();
                }
            }
            return Ok(true);
        }
        if let Request::Surface(event) | Request::Video(event) = req {
            let route = if matches!(req, Request::Video(_)) {
                Route::Video
            } else {
                Route::Surface
            };
            // Ownership belongs to the display manager. Only explicit Resume
            // can acquire a surface, and a priority suspension always wins.
            if self.paused
                || self.display.is_some()
                || self.mapped.is_some()
                || self.route != route
                    && (event != Event::Resume
                        || matches!(self.route, Route::Surface | Route::Video))
            {
                reply(client, None)?;
                return Ok(true);
            }
            self.route = route;
            client.set_write_timeout(Some(Duration::from_millis(500)))?;
            self.respond(
                event,
                if route == Route::Video {
                    Reply::Uyvy(client)
                } else {
                    Reply::Rgba(client)
                },
            )?;
            return Ok(true);
        }
        let keep = self.owner(req)?;
        // The caller closing early must not turn a stop into a restart.
        let _ = client.write_all(self.state().as_bytes());
        Ok(keep)
    }
    fn respond(&mut self, event: Event, mut dest: Reply<'_>) -> Result<()> {
        if matches!(event, Event::Close | Event::Suspend) {
            if let (Event::Close, Some([events, frames, render, convert, transfer])) =
                (event, self.profile)
            {
                let _ = fs::write("/tmp/panel-timing",format!(
                    "events={events} frames={frames} render_us={render} convert_us={convert} socket_us={transfer}"
                ));
            }
            self.ui.cancel();
            self.route = Route::Released;
            self.yuv = Vec::new();
            match dest {
                Reply::Mapped(c) => c.reply(false)?,
                Reply::Uyvy(s) | Reply::Rgba(s) => reply(s, None)?,
            }
            return Ok(());
        }
        let start = self.profile.as_ref().map(|_| Instant::now());
        let pending = self.changed;
        self.changed |= self.ui.event(event, Path::new(SETTINGS))?;
        // A poll or control command may have changed the base before the
        // display requested its next frame. In that case refresh it all.
        let regions = if pending { None } else { self.ui.regions };
        if let (Some(p), Some(t)) = (&mut self.profile, start) {
            p[0] += 1;
            p[2] += t.elapsed().as_micros() as u64;
        }
        let rgba = self.ui.frame().p.pixels.data();
        if self.changed && !matches!(dest, Reply::Rgba(_)) {
            let start = self.profile.as_ref().map(|_| Instant::now());
            if let Reply::Mapped(c) = &mut dest {
                c.convert(rgba, regions)?;
            } else {
                let regions = if self.yuv.len() == uyvy::SIZE {
                    regions
                } else {
                    None
                };
                self.yuv.resize(uyvy::SIZE, 0);
                super::convert(rgba, &mut self.yuv, regions)?;
            }
            if let (Some(p), Some(t)) = (&mut self.profile, start) {
                p[1] += 1;
                p[3] += t.elapsed().as_micros() as u64;
            }
        }
        let start = self.profile.as_ref().map(|_| Instant::now());
        match dest {
            Reply::Mapped(c) => c.reply(self.changed)?,
            Reply::Uyvy(mut s) if self.changed => {
                s.write_all(&(uyvy::SIZE as u32).to_le_bytes())?;
                s.write_all(&self.yuv)?;
            }
            Reply::Uyvy(s) => reply(s, None)?,
            Reply::Rgba(s) => reply(s, self.changed.then_some(rgba))?,
        }
        if let (Some(p), Some(t)) = (&mut self.profile, start) {
            p[4] += t.elapsed().as_micros() as u64;
        }
        self.changed = false;
        Ok(())
    }
    fn tick(&mut self) -> Result<()> {
        if self.ui.event(Event::Poll, Path::new(SETTINGS))? {
            self.changed = true;
            self.present()?;
        }
        if self.route == Route::Virtual {
            self.attach()?
        }
        Ok(())
    }
    fn input(&mut self, listener: &UnixListener, timeout: Duration) -> Result<()> {
        if let Some(projection) = &mut self.projection {
            let display = self.display.as_mut().ok_or("Missing projection input")?;
            let touch = &mut display.touch;
            let live = projection.active(touch)?
                && projection.frames.as_mut().is_none_or(|frames| {
                    if let Err(e) = frames.step(|pixels| display.fb.phone_frame(pixels)) {
                        eprintln!("Phone video stopped: {e}");
                        return false;
                    }
                    true
                });
            if live {
                touch.input.configure(&self.ui.panel.settings, false);
                let event = touch.project(
                    listener,
                    &mut projection.gesture,
                    projection.frames.as_ref().and_then(Frames::wake),
                    display.fb.size().0,
                    timeout.min(Duration::from_millis(20)),
                )?;
                if let Some(input) = event.filter(|_| projection.ready) {
                    // A slow or dead receiver cannot hold the screen. End the
                    // lease on a short write, never split or replay a gesture.
                    if projection.client.write(&input.packet()).ok() == Some(5) {
                        return Ok(());
                    }
                } else {
                    return Ok(());
                }
            }
            touch.cancel_contact();
            self.projection = None;
            self.ui.redraw(None);
            return self.present();
        }
        if let Some(mut channel) = self.mapped.take() {
            if let Some(event) = channel.wait(listener, timeout)? {
                if event == Event::Resume {
                    channel.resumed = true;
                } else if !channel.resumed && !matches!(event, Event::Close | Event::Suspend) {
                    return Err("Mapped surface must resume first".into());
                }
                self.respond(event, Reply::Mapped(&mut channel))?;
            }
            if self.route == Route::Video {
                self.mapped = Some(channel);
            }
            return Ok(());
        }
        let Some(screen) = &mut self.display else {
            Touch::wait_with_control(None, listener, self.ui.frame(), timeout)?;
            return Ok(());
        };
        let m = &self.ui.panel;
        screen.touch.input.configure(
            &m.settings,
            m.page == Page::Settings && m.menu.calibrating(),
        );
        let previous = screen.touch.input.preview();
        let action =
            Touch::wait_with_control(Some(&mut screen.touch), listener, self.ui.frame(), timeout)?;
        let dispatch = self.trace_touch.then(monotonic_ns).transpose()?;
        if let Some((a, x)) = action {
            let m = &mut self.ui.panel;
            let old = m.settings.clone();
            if let Some(policy) = m.apply_position(a, x, screen.touch.input.last_y()) {
                let _ = refresh(m, Some(policy));
            }
            if old != m.settings {
                m.settings.save(SETTINGS)?
            }
        }
        let preview = screen.touch.input.preview();
        let press = screen.touch.input.pressed_control(self.ui.frame());
        if self.ui.update(previous, preview, press, action.is_some()) {
            self.changed = true;
            self.present_input(dispatch)?;
        }
        Ok(())
    }
}
fn serve() -> Result<()> {
    let Some(_lease) = Lease::acquire()? else {
        return Ok(());
    };
    let mut desktop = Desktop::new(Session::new(open(SETTINGS)?), vexpress());
    let listener = UnixListener::bind(SOCKET)?;
    listener.set_nonblocking(true)?;
    let mut tick = Instant::now();
    loop {
        match listener.accept() {
            Ok((client, _)) => match desktop.request(client) {
                Ok(false) => return Ok(()),
                Ok(true) => (),
                Err(e) => eprintln!("Panel control: {e}"),
            },
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e.into()),
        }
        if tick.elapsed() >= Duration::from_millis(500) {
            if let Err(e) = desktop.tick() {
                eprintln!("Panel output: {e}");
                desktop.display = None;
            }
            tick = Instant::now();
        }
        let until_tick = Duration::from_millis(500).saturating_sub(tick.elapsed());
        if let Err(e) = desktop.input(&listener, until_tick) {
            eprintln!("Panel released: {e}");
            desktop.projection = None;
            desktop.display = None;
            desktop.ui.cancel();
            if desktop.route != Route::Virtual {
                desktop.route = Route::Released;
            }
        }
    }
}
pub fn command(args: &[&str]) -> Result<()> {
    if std::env::current_exe()? != Path::new(APP) {
        return Err("Service mode requires the installed ARM image".into());
    }
    match args {
        ["start"] => {
            if private().is_ok() && Request::Status.request().is_ok() {
                return Ok(());
            }
            // Only one attempt at boot. An unavailable video device must never
            // hold rcS, trigger a boot loop or stop the other services.
            let _child = Command::new(APP)
                .args(["service", "run"])
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
        }
        ["run"] => serve()?,
        ["stop"] if !Path::new(SOCKET).exists() => (),
        _ => {
            private()?;
            print!("{}", Request::parse(args)?.request()?);
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Panel;
    #[cfg(target_os = "linux")]
    #[test]
    fn mapped_video_does_not_keep_or_steal_focus() {
        use std::io::Read;
        fn offer(desk: &mut Desktop, expected: u8) -> UnixStream {
            let (server, mut client) = UnixStream::pair().unwrap();
            Request::MapVideo.write(&mut client).unwrap();
            assert!(desk.request(server).unwrap());
            let mut tag = [0];
            client.read_exact(&mut tag).unwrap();
            assert_eq!(tag, [expected]);
            client
        }
        let mut desk = Desktop::new(Session::new(Panel::default()), false);
        let mut stream = offer(&mut desk, 1);
        assert!(!desk.mapped.as_ref().unwrap().resumed);
        drop(offer(&mut desk, 0));
        desk.owner(Request::Suspend).unwrap();
        assert!(desk.mapped.is_none());
        assert_eq!(stream.read(&mut [0]).unwrap(), 0);
        drop(offer(&mut desk, 0));
        desk.owner(Request::Resume).unwrap();
        drop(offer(&mut desk, 1));
        desk.owner(Request::Release).unwrap();
        assert!(desk.mapped.is_none());
    }
    #[test]
    fn no_implicit_hardware_takeover() {
        let mut desk = Desktop::new(Session::new(Panel::default()), false);
        assert!(desk
            .state()
            .contains("display=awaiting-owner page=Home paints=0"));
        assert!(desk.owner(Request::LoadVirtualProfile).is_err());
        desk.attach().unwrap();
        assert!(desk.display.is_none());
        desk.owner(Request::Suspend).unwrap();
        assert!(desk.paused);
        assert!(desk.owner(Request::Framebuffer(0, 0)).is_err());
        desk.owner(Request::Release).unwrap();
        assert!(desk.route == Route::Released);
        assert!(!desk.owner(Request::Stop).unwrap())
    }
}
