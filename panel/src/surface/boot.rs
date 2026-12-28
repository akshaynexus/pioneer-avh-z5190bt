//! Material is a first-class BusyBox service. It renders its own Home screen
//! before any display client connects. No direct accesses to panel registers.
use super::{open, refresh, reply, Event, Page, Result, Session};
use crate::screen::{Display, Touch};
use avh_state::{
    boot::{Command as Request, DIR, SETTINGS, SOCKET},
    connection::local,
    uyvy,
};
use std::{
    fs::{self, File},
    io::{self, Write},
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
    thread,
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
struct Desktop {
    ui: Session,
    route: Route,
    display: Option<Output>,
    paused: bool,
    paints: u64,
    changed: bool,
    yuv: Vec<u8>,
}
impl Desktop {
    fn new(ui: Session, virtual_board: bool) -> Self {
        let mut ui = ui;
        ui.active = true;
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
        }
    }
    fn state(&self) -> String {
        let output = if self.paused {
            "suspended"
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
        format!(
            "material pid={} display={} page={:?} paints={} theme={} level={} request={}\n",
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
        )
    }
    fn present(&mut self) -> Result<()> {
        if let Some(screen) = &self.display {
            screen.fb.show(&self.ui.frame)?;
            self.paints += 1;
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
        let screen = Output::open(fb, event)?;
        self.ui.cancel();
        self.display = Some(screen);
        if let Err(e) = self.present() {
            self.display = None;
            return Err(e);
        }
        Ok(())
    }
    fn owner(&mut self, request: Request) -> Result<bool> {
        let path = Path::new(SETTINGS);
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
                    self.ui.frame = self.ui.panel.render();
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
                self.ui.cancel();
                self.display = Some(output);
                self.route = Route::Granted(f, e);
                if let Err(e) = self.present() {
                    self.display = None;
                    self.route = Route::Released;
                    return Err(e);
                }
            }
            Request::Surface(_) | Request::Video(_) => {
                return Err("Expected a control message".into())
            }
        }
        Ok(true)
    }
    fn request(&mut self, mut client: UnixStream) -> Result<bool> {
        local(&client)?;
        let req = Request::read(&mut client)?;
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
                || self.route != route
                    && (event != Event::Resume
                        || matches!(self.route, Route::Surface | Route::Video))
            {
                reply(client, None)?;
                return Ok(true);
            }
            if matches!(event, Event::Close | Event::Suspend) {
                self.ui.cancel();
                self.route = Route::Released;
                self.yuv = Vec::new();
                reply(client, None)?;
                return Ok(true);
            }
            self.route = route;
            self.changed |= self.ui.event(event, Path::new(SETTINGS))?;
            client.set_write_timeout(Some(Duration::from_millis(500)))?;
            if self.changed && route == Route::Video {
                self.yuv.resize(uyvy::SIZE, 0);
                uyvy::convert(self.ui.frame.p.pixels.data(), &mut self.yuv)?;
                client.write_all(&(uyvy::SIZE as u32).to_le_bytes())?;
                client.write_all(&self.yuv)?;
            } else {
                reply(client, self.changed.then(|| self.ui.frame.p.pixels.data()))?;
            }
            self.changed = false;
            return Ok(true);
        }
        let keep = self.owner(req)?;
        // The caller closing early must not turn a stop into a restart.
        let _ = client.write_all(self.state().as_bytes());
        Ok(keep)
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
    fn input(&mut self) -> Result<()> {
        let timeout = Duration::from_millis(20);
        let Some(screen) = &mut self.display else {
            thread::sleep(timeout);
            return Ok(());
        };
        let m = &mut self.ui.panel;
        screen.touch.input.configure(
            &m.settings,
            m.page == Page::Settings && m.menu.calibrating(),
        );
        let previous = screen.touch.input.preview();
        let action = screen.touch.wait(&self.ui.frame, timeout)?;
        if let Some((a, x)) = action {
            let old = m.settings.clone();
            if let Some(policy) = m.apply_position(a, x, screen.touch.input.last_y()) {
                let _ = refresh(m, Some(policy));
            }
            if old != m.settings {
                m.settings.save(SETTINGS)?
            }
        }
        let preview = screen.touch.input.preview();
        if action.is_some() || preview != previous {
            self.ui.frame = m.preview(preview);
            self.changed = true;
            self.present()?;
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
        if let Err(e) = desktop.input() {
            eprintln!("Panel released: {e}");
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
