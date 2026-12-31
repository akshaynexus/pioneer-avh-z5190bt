// SPDX-License-Identifier: GPL-3.0-or-later
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection};
use std::sync::OnceLock;

pub static CLIENT: OnceLock<Arc<ClientConfig>> = OnceLock::new();

fn client_config() -> Result<Arc<ClientConfig>, Error> {
    CLIENT
        .get()
        .cloned()
        .ok_or(Error::Cert("missing Android Auto identity"))
}
