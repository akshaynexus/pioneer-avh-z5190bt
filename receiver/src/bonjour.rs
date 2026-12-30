//! Resolve the public CarPlay endpoint from the local Apple receiver. Never
//! substitute the AP address or a default key for an absent advertisement.
use crate::{require, Result};
use std::{
    fs,
    io::Write,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    time::Duration,
};

pub(crate) fn helper(name: &str) -> Result<PathBuf> {
    // Use sibling ARM adapters in the private installation. The 8.11 shared
    // libraries themselves are always resolved by the platform dynamic loader.
    let executable = std::env::current_exe()?;
    let directory =
        if std::process::id() == 1 && executable == std::path::Path::new("/mnt/wireless") {
            std::path::Path::new("/opt/avh-lab")
        } else {
            executable.parent().ok_or("Missing program directory")?
        };
    let path = directory.join(name);
    require(
        fs::symlink_metadata(&path)?.is_file(),
        "Invalid media adapter",
    )?;
    Ok(path)
}

/// One 8.11 media runtime per authorized accessory link.
pub struct PioneerServer(Child);
impl PioneerServer {
    pub fn launch(peer: [u8; 6]) -> Result<Self> {
        Self::launch_on(peer, crate::wifi::IFACE)
    }
    pub fn launch_on(peer: [u8; 6], iface: &str) -> Result<Self> {
        require(
            crate::radio::valid_interface(iface),
            "Invalid AirPlay interface",
        )?;
        require(
            peer != [0; 6] && peer != [255; 6],
            "Invalid controller address",
        )?;
        let mut cmd = Command::new(helper("airplay-server")?);
        cmd.arg("--controller").arg(iface).stdin(Stdio::piped());
        let parent = std::process::id();
        // SAFETY: async-signal-safe kernel operations in the post-fork child.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ECHILD));
                }
                Ok(())
            });
        }
        let mut server = Self(cmd.spawn()?);
        server
            .0
            .stdin
            .take()
            .ok_or("No media authorization pipe")?
            .write_all(&peer)?;
        Ok(server)
    }
    pub fn healthy(&mut self) -> Result<()> {
        if let Some(status) = self.0.try_wait()? {
            // Exit codes are defined in receiver/platform/airplay.rs. Keep
            // these distinct from a failure to find the phone on the AP.
            let reason = match status.code() {
                Some(3) => "Pioneer could not create the media receiver",
                Some(4) => "Pioneer could not start the media receiver",
                Some(6 | 7) => "Pioneer could not start CarPlay controller discovery",
                Some(8) => "Pioneer could not bind CarPlay to the Wi-Fi interface",
                Some(9) => "Pioneer did not receive a valid controller address",
                _ => "Pioneer media service stopped",
            };
            return Err(format!("{reason} ({status})").into());
        }
        Ok(())
    }
    pub fn owns(&self, inode: u64) -> Result<bool> {
        let key = format!("socket:[{inode}]");
        for d in fs::read_dir(format!("/proc/{}/fd", self.0.id()))? {
            if fs::read_link(d?.path()).is_ok_and(|l| l.as_os_str() == key.as_str()) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
impl Drop for PioneerServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct PublicService {
    pub port: u16,
    pub device_id: String,
    pub public_key: String,
    pub source_version: String,
}
impl PublicService {
    pub fn resolve(instance: &str) -> Result<Self> {
        Self::valid_name(instance)?;
        let adapter = helper("airplay-info")?;
        Self::discover(
            || Command::new(&adapter).arg(instance).output(),
            std::thread::sleep,
        )
    }
    fn discover(
        mut resolve: impl FnMut() -> std::io::Result<Output>,
        pause: impl FnOnce(Duration),
    ) -> Result<Self> {
        // Like LIVI's Bonjour browser, re-enter discovery after a quiet
        // window. airplay-info uses local-only DNS-SD and exits 10 after
        // four 500 ms polls. Limit retries while the RFCOMM peer waits.
        let mut reply = resolve()?;
        if reply.status.code() == Some(10) {
            pause(Duration::from_millis(250));
            reply = resolve()?;
        }
        if reply.status.code() == Some(10) {
            return Err("Local CarPlay service was not advertised over Bonjour".into());
        }
        if !reply.status.success() {
            return Err(format!("Local DNS-SD resolution failed ({})", reply.status).into());
        }
        Self::parse(&reply.stdout)
    }
    pub fn valid_name(instance: &str) -> Result<()> {
        require(
            (1..=63).contains(&instance.len()) && !instance.chars().any(char::is_control),
            "Invalid DNS-SD instance",
        )?;
        Ok(())
    }
    fn parse(data: &[u8]) -> Result<Self> {
        require(
            data.len() >= 9 && data.starts_with(b"APSD"),
            "Unexpected local service data",
        )?;
        let port = u16::from_be_bytes([data[4], data[5]]);
        let mut tail = &data[6..];
        let mut next = || -> Result<String> {
            let (&n, bytes) = tail.split_first().ok_or("Truncated service field")?;
            let (value, rest) = bytes
                .split_at_checked(n as usize)
                .ok_or("Incomplete TXT value")?;
            tail = rest;
            require(
                value.iter().all(u8::is_ascii_graphic),
                "Invalid service value",
            )?;
            Ok(std::str::from_utf8(value)?.to_owned())
        };
        let service = Self {
            port,
            device_id: next()?,
            public_key: next()?,
            source_version: next()?,
        };
        require(
            tail.is_empty() && port != 0,
            "Unexpected service response size or port",
        )?;
        Ok(service)
    }
    pub fn complete(&self) -> bool {
        self.device_id.len() == 17
            && self.device_id.split(':').count() == 6
            && self
                .device_id
                .split(':')
                .all(|v| v.len() == 2 && u8::from_str_radix(v, 16).is_ok())
            && !self
                .device_id
                .bytes()
                .filter(|b| *b != b':')
                .all(|b| b == b'0')
            && self.public_key.len() == 64
            && self.public_key.bytes().all(|b| b.is_ascii_hexdigit())
            && self.public_key.bytes().any(|b| b != b'0')
            && !self.source_version.is_empty()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn reply(code: i32) -> Output {
        Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: b"APSD\x1b\x58\x00\x00\x031.2".to_vec(),
            stderr: vec![],
        }
    }

    #[test]
    fn a_late_announcement_gets_one_new_local_resolution_window() {
        let mut replies = [reply(10), reply(0)].into_iter();
        let found = PublicService::discover(
            || Ok(replies.next().unwrap()),
            |delay| assert_eq!(delay, Duration::from_millis(250)),
        )
        .unwrap();
        assert_eq!(found.port, 7000);
        assert!(!found.complete());
        let mut attempts = 0;
        let err = PublicService::discover(
            || {
                attempts += 1;
                Ok(reply(10))
            },
            |_| (),
        )
        .err()
        .unwrap();
        assert_eq!(attempts, 2);
        assert!(err.to_string().contains("Bonjour"));
    }

    #[test]
    fn resolver_errors_and_corrupt_replies_are_final() {
        for code in [0, 4, 5, 6, 7, 11] {
            let mut response = reply(code);
            response.stdout.clear();
            assert!(PublicService::discover(
                || Ok(response.clone()),
                |_| panic!("unexpected discovery retry")
            )
            .is_err());
        }
    }

    #[test]
    fn missing_txt_fields_are_not_a_valid_identity() {
        let msg = b"APSD\x1b\x58\x00\x00\x031.2";
        let s = PublicService::parse(msg).unwrap();
        assert_eq!(s.port, 7000);
        assert_eq!(s.source_version, "1.2");
        assert!(!s.complete());
        for i in 0..msg.len() {
            assert!(PublicService::parse(&msg[..i]).is_err())
        }
        assert!(PublicService::valid_name("one\ntwo").is_err());
    }
}
