//! Local control plane for an independently started, provisioned receiver.
//! A fixed packet can only toggle admission of new sessions and read status.
//! It never carries device identifiers, keys, metadata, or OS commands.
use super::Result;
#[cfg(not(target_os = "none"))]
use std::{
    env, fs,
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
#[cfg(not(target_os = "none"))]
const TIMEOUT: Duration = Duration::from_millis(150);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Android,
    Apple,
}
impl Mode {
    pub fn mask(self) -> u8 {
        match self {
            Self::Apple => 1,
            Self::Android => 2,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Idle,
    Bluetooth,
    AccessPoint,
    Transport,
    Failed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    configured: u8,
    allowed: u8,
    pub active: Option<Mode>,
    pub step: Step,
}
impl Status {
    pub fn configured(self, mode: Mode) -> bool {
        self.configured & mode.mask() != 0
    }
    pub fn allowed(self, mode: Mode) -> bool {
        self.allowed & mode.mask() != 0
    }
    #[cfg(not(target_os = "none"))]
    fn packet(self) -> [u8; 5] {
        [
            1,
            self.configured,
            self.allowed,
            self.active.map_or(0, Mode::mask),
            match self.step {
                Step::Idle => 0,
                Step::Bluetooth => 1,
                Step::AccessPoint => 2,
                Step::Transport => 3,
                Step::Failed => 4,
            },
        ]
    }
    pub fn decode(bytes: [u8; 5]) -> Result<Self> {
        let [v, configured, allowed, active, step] = bytes;
        if v != 1
            || configured > 3
            || allowed & !configured != 0
            || active & !configured != 0
            || (active == 0) != (step == 0)
        {
            return Err("Invalid receiver state".into());
        }
        Ok(Self {
            configured,
            allowed,
            active: match active {
                0 => None,
                1 => Some(Mode::Apple),
                2 => Some(Mode::Android),
                _ => return Err("Invalid system".into()),
            },
            step: match step {
                0 => Step::Idle,
                1 => Step::Bluetooth,
                2 => Step::AccessPoint,
                3 => Step::Transport,
                4 => Step::Failed,
                _ => return Err("Invalid phase".into()),
            },
        })
    }
}

#[cfg(target_os = "macos")]
fn peer_uid(s: &UnixStream) -> io::Result<libc::uid_t> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: s owns a live socket and both output pointers are writable.
    if unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(uid)
}

#[cfg(not(any(target_os = "none", target_os = "macos")))]
fn peer_uid(s: &UnixStream) -> io::Result<libc::uid_t> {
    let mut owner = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of_val(&owner) as libc::socklen_t;
    // SAFETY: owner and length are writable throughout getsockopt.
    let code = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::addr_of_mut!(owner).cast(),
            &mut len,
        )
    };
    if code != 0 {
        return Err(io::Error::last_os_error());
    }
    if len as usize != std::mem::size_of_val(&owner) {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    Ok(owner.uid)
}

/// Require the local process owner and bound all requests to its private socket.
#[cfg(not(target_os = "none"))]
pub fn local(s: &UnixStream) -> io::Result<()> {
    if peer_uid(s)? != unsafe { libc::geteuid() } {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    s.set_read_timeout(Some(TIMEOUT))?;
    s.set_write_timeout(Some(TIMEOUT))
}
#[cfg(not(target_os = "none"))]
pub fn request(path: &Path, change: Option<(Mode, bool)>) -> Result<Status> {
    let mut s = UnixStream::connect(path)?;
    local(&s)?;
    let cmd = change.map_or([1, 0, 0], |(m, on)| [1, m.mask(), u8::from(on)]);
    s.write_all(&cmd)?;
    let mut response = [0; 5];
    s.read_exact(&mut response)?;
    Status::decode(response)
}
#[cfg(not(target_os = "none"))]
fn serve(mut s: UnixStream, state: &Mutex<Status>) -> Result<()> {
    local(&s)?;
    let mut cmd = [0; 3];
    s.read_exact(&mut cmd)?;
    let mut info = state.lock().unwrap();
    match cmd {
        [1, 0, 0] => (),
        [1, mask @ (1 | 2), on @ (0 | 1)] if mask & info.configured != 0 => {
            info.allowed = (info.allowed & !mask) | (mask * on);
        }
        _ => return Err("Unknown admission request".into()),
    }
    let response = info.packet();
    drop(info);
    Ok(s.write_all(&response)?)
}

#[derive(Clone)]
#[cfg(not(target_os = "none"))]
pub struct Gateway(Arc<Mutex<Status>>);
#[cfg(not(target_os = "none"))]
impl Gateway {
    pub fn new(apple: bool, android: bool) -> Self {
        let mask = u8::from(apple) | u8::from(android) << 1;
        Self(Arc::new(Mutex::new(Status {
            configured: mask,
            allowed: mask,
            active: None,
            step: Step::Idle,
        })))
    }
    pub fn listen_if_configured(&self) -> Result<Option<Socket>> {
        env::var_os("AVH_CONTROL")
            .map(|p| self.listen(p.into()))
            .transpose()
    }
    pub fn listen(&self, path: PathBuf) -> Result<Socket> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or("Missing private socket directory")?;
        let meta = fs::metadata(parent)?;
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err("Control directory must be private to the receiver user".into());
        }
        if !path.is_absolute() {
            return Err("Use an absolute control socket path".into());
        }
        let listener = UnixListener::bind(&path)?;
        let socket = Socket {
            inode: fs::symlink_metadata(&path)?.ino(),
            path,
        };
        fs::set_permissions(&socket.path, fs::Permissions::from_mode(0o600))?;
        let shared = Arc::downgrade(&self.0);
        listener.set_nonblocking(true)?;
        std::thread::Builder::new()
            .name("avh-control".into())
            .spawn(move || {
                while let Some(state) = shared.upgrade() {
                    match listener.accept() {
                        Ok((s, _)) => {
                            let _ = serve(s, &state);
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(15))
                        }
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            })?;
        Ok(socket)
    }
    pub fn begin(&self, mode: Mode) -> Result<()> {
        let mut s = self.0.lock().unwrap();
        if !s.allowed(mode) {
            return Err("This source does not accept new sessions".into());
        }
        if !matches!(s.step, Step::Idle | Step::Failed) {
            return Err("Another session is active".into());
        }
        s.active = Some(mode);
        s.step = Step::Bluetooth;
        Ok(())
    }
    pub fn set(&self, step: Step) {
        let mut s = self.0.lock().unwrap();
        if step == Step::Idle {
            s.active = None;
        }
        if s.active.is_some() || step == Step::Idle {
            s.step = step;
        }
    }
}

#[cfg(not(target_os = "none"))]
pub struct Socket {
    path: PathBuf,
    inode: u64,
}
#[cfg(not(target_os = "none"))]
impl Drop for Socket {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path).is_ok_and(|m| m.ino() == self.inode) {
            let _ = fs::remove_file(&self.path);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_control_socket_and_admission() {
        use std::os::unix::fs::DirBuilderExt;
        let dir = env::temp_dir().join(format!("avh-control-test-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("panel");
        let g = Gateway::new(false, true);
        let socket = g.listen(path.clone()).unwrap();
        assert!(request(&path, Some((Mode::Apple, true))).is_err());
        let info = request(&path, Some((Mode::Android, false))).unwrap();
        assert!(info.configured(Mode::Android) && !info.allowed(Mode::Android));
        assert!(g.begin(Mode::Android).is_err());
        request(&path, Some((Mode::Android, true))).unwrap();
        g.begin(Mode::Android).unwrap();
        assert!(g.begin(Mode::Android).is_err());
        g.set(Step::Transport);
        let status = request(&path, Some((Mode::Android, false))).unwrap();
        assert_eq!(status.step, Step::Transport);
        g.set(Step::Idle);
        assert!(g.begin(Mode::Android).is_err());
        drop(socket);
        assert!(!path.exists());
        fs::remove_dir(dir).unwrap();
    }
}
