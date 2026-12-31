//! Linux wireless projection transport for receivers with an existing projection engine.
use std::io;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(crate) fn require(ok: bool, reason: &str) -> io::Result<()> {
    if !ok {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            reason.to_string(),
        ));
    }
    Ok(())
}
mod adapter;
pub mod android;
pub mod aoa;
pub mod bluetooth;
pub mod bonjour;
pub mod carplay;
pub mod onboard;
pub mod panel;
pub mod radio;
pub mod wifi;
mod wired_mfi;
