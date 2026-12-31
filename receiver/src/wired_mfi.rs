//! Private per-phone connection to the glibc adapter for Pioneer 8.11.
use crate::adapter::helper;
use iap2_mfi::{AuthCoprocessor, MfiError};
use std::{
    io::{Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
    time::Duration,
};

fn unavailable(_: impl std::fmt::Display) -> MfiError {
    MfiError::Io("Pioneer authentication helper unavailable".into())
}

fn reply(stream: &mut UnixStream, max: usize) -> Result<Vec<u8>, MfiError> {
    let mut size = [0; 2];
    stream.read_exact(&mut size).map_err(unavailable)?;
    let len = u16::from_be_bytes(size) as usize;
    if len == 0 {
        let mut reason = [0];
        stream.read_exact(&mut reason).map_err(unavailable)?;
        let error = match reason[0] {
            1 => "Pioneer wired interface busy or bypassed",
            2 => "Pioneer authentication bus unavailable",
            _ => "Pioneer authentication chip did not respond",
        };
        return Err(MfiError::Io(error.into()));
    }
    if len > max {
        return Err(MfiError::Io(
            "Invalid Pioneer authentication response".into(),
        ));
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).map_err(unavailable)?;
    Ok(bytes)
}

struct Exchange {
    socket: UnixStream,
    child: Child,
}
impl Drop for Exchange {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub(crate) struct Wired {
    exchange: Option<Exchange>,
    certificate: Option<Vec<u8>>,
    consumed: bool,
}

impl AuthCoprocessor for Wired {
    fn protocol_major(&mut self) -> Result<u8, MfiError> {
        Err(MfiError::Io("Pioneer owns protocol selection".into()))
    }
    fn read_certificate(&mut self) -> Result<Vec<u8>, MfiError> {
        if self.consumed {
            return Err(MfiError::AuthFailed { error_code: None });
        }
        if let Some(cert) = &self.certificate {
            return Ok(cert.clone());
        }
        let (socket, remote) = UnixStream::pair().map_err(unavailable)?;
        let timeout = Some(Duration::from_secs(6));
        socket.set_read_timeout(timeout).map_err(unavailable)?;
        socket.set_write_timeout(timeout).map_err(unavailable)?;
        let child = Command::new(helper("avh-wired-mfi").map_err(unavailable)?)
            .env_clear()
            .stdin(OwnedFd::from(remote))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(unavailable)?;
        let mut exchange = Exchange { socket, child };
        let certificate = reply(&mut exchange.socket, 8192)?;
        self.certificate = Some(certificate.clone());
        self.exchange = Some(exchange);
        Ok(certificate)
    }
    fn generate_challenge_response(&mut self, challenge: &[u8]) -> Result<Vec<u8>, MfiError> {
        let mut exchange = self
            .exchange
            .take()
            .ok_or(MfiError::AuthFailed { error_code: None })?;
        self.consumed = true;
        self.certificate = None;
        if challenge.len() != 20 {
            return Err(MfiError::ChallengeSize(challenge.len()));
        }
        exchange.socket.write_all(challenge).map_err(unavailable)?;
        let response = reply(&mut exchange.socket, 2048)?;
        if !exchange.child.wait().map_err(unavailable)?.success() {
            return Err(MfiError::AuthFailed { error_code: None });
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_missing_truncated_and_oversize_responses() {
        for data in [
            &[][..],
            &[0],
            &[0, 0, 1],
            &[0, 0, 2],
            &[0, 0, 3],
            &[0, 3, 1],
            &[8, 1],
        ] {
            let (mut reader, mut writer) = UnixStream::pair().unwrap();
            writer.write_all(data).unwrap();
            drop(writer);
            assert!(reply(&mut reader, 2048).is_err());
        }
    }
    #[test]
    fn cannot_sign_without_certificate_from_same_exchange() {
        assert!(Wired::default()
            .generate_challenge_response(&[0; 20])
            .is_err());
    }
}
