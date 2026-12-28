//! Session supervisor. No boot-time changes. A board service can supply an
//! already authorized Bluetooth connection as fd 0. A BlueZ build can also
//! register its own Profile1 objects with a running system Bluetooth service.
use avh_receiver::{
    android, aoa,
    bluetooth::Session,
    bonjour::PublicService,
    carplay::{self, Endpoint, Handoff},
    wifi::{AccessPoint, CHANNELS},
    Result,
};
use avh_state::connection::{Gateway, Mode, Step};
mod pioneer;
use serde::Deserialize;
use std::{env, fs, io, os::fd::AsFd};
#[cfg(feature = "bluez")]
mod bluez;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Config {
    ssid: String,
    channel: u8,
    board_nvram_sha256: Option<String>,
    android_virtual_port: Option<u8>,
    carplay: Option<Apple>,
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Apple {
    #[serde(default)]
    handoff: AppleMode,
    mfi_bus: u32,
    name: String,
    model: String,
    manufacturer: String,
    serial: String,
    hardware: String,
    firmware: String,
    instance: String,
}
#[derive(Deserialize, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
enum AppleMode {
    #[default]
    Invitation,
    PioneerBonjour,
}
impl Apple {
    fn validate(&self) -> Result<()> {
        if self.mfi_bus > 255 {
            return Err("Invalid dedicated I2C bus".into());
        }
        for field in [
            &self.name,
            &self.model,
            &self.manufacturer,
            &self.serial,
            &self.hardware,
            &self.firmware,
        ] {
            if field.trim().is_empty() || field.len() > 128 || field.chars().any(char::is_control) {
                return Err("Invalid board identity".into());
            }
        }
        PublicService::valid_name(&self.instance)
    }
    fn endpoint(&self, bt_mac: [u8; 6], peer: [u8; 6]) -> Result<Endpoint> {
        let handoff = match self.handoff {
            AppleMode::Invitation => {
                let service = PublicService::resolve(&self.instance)?;
                if !service.complete() {
                    return Err("Local receiver has incomplete public service details".into());
                }
                Handoff::Invitation(service)
            }
            AppleMode::PioneerBonjour => Handoff::PioneerBonjour { peer },
        };
        Ok(Endpoint {
            name: self.name.clone(),
            model: self.model.clone(),
            manufacturer: self.manufacturer.clone(),
            serial: self.serial.clone(),
            hardware: self.hardware.clone(),
            firmware: self.firmware.clone(),
            bt_mac,
            handoff,
        })
    }
}
impl Config {
    fn load(path: &str) -> Result<Self> {
        if fs::metadata(path)?.len() > 16384 {
            return Err("Oversized receiver settings".into());
        }
        let settings: Self = serde_json::from_slice(&fs::read(path)?)?;
        settings.validate()?;
        Ok(settings)
    }
    fn validate(&self) -> Result<()> {
        if let Some(digest) = &self.board_nvram_sha256 {
            avh_receiver::onboard::validate_digest(digest)?;
        }
        if self.android_virtual_port.is_none() && self.carplay.is_none() {
            return Err("No receiver integration configured".into());
        }
        if self
            .android_virtual_port
            .is_some_and(|p| !matches!(p, 1 | 2))
        {
            return Err("Expected virtual port 1 or 2".into());
        }
        if !CHANNELS.contains(&self.channel) {
            return Err("Unsupported access point channel".into());
        }
        if !(3..=32).contains(&self.ssid.len())
            || !self
                .ssid
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" ._-".contains(&b))
        {
            return Err("Invalid SSID".into());
        }
        if let Some(info) = &self.carplay {
            info.validate()?;
        }
        Ok(())
    }
    fn handle(&self, mode: Mode, connection: Session, gateway: &Gateway) -> Result<()> {
        gateway.begin(mode)?;
        let result = self.session(mode, connection, gateway);
        gateway.set(if result.is_ok() {
            Step::Idle
        } else {
            Step::Failed
        });
        result
    }
    fn session(&self, mode: Mode, mut connection: Session, gateway: &Gateway) -> Result<()> {
        if self.android_virtual_port.is_none() && mode == Mode::Android
            || self.carplay.is_none() && mode == Mode::Apple
        {
            return Err("Platform integration disabled".into());
        }
        avh_receiver::onboard::prepare(self.board_nvram_sha256.as_deref())?;
        if mode == Mode::Android {
            avh_receiver::onboard::local_bridge()?;
            println!(
                "Android transport on local virtual bus {}",
                aoa::bus_number()?
            );
        }
        let mut ap = AccessPoint::start(&self.ssid, self.channel)?;
        gateway.set(Step::AccessPoint);
        println!(
            "Dedicated receiver network ready at {} MHz",
            ap.network.frequency()
        );
        match mode {
            Mode::Android => {
                let phone = android::accept(&mut ap, &mut connection.stream)?;
                let usb = aoa::Port::attach(self.android_virtual_port.unwrap())?;
                gateway.set(Step::Transport);
                let stats = usb.project(phone)?;
                println!(
                    "Android transport closed after {} bytes received and {} sent",
                    stats.from_phone, stats.to_phone
                );
            }
            Mode::Apple => {
                let cfg = self.carplay.as_ref().unwrap();
                for _ in 0..40 {
                    if avh_receiver::wifi::link_local("wlan0").is_ok() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let endpoint = cfg.endpoint(connection.local, connection.remote)?;
                carplay::run(
                    &mut ap,
                    &mut connection.stream,
                    &endpoint,
                    cfg.mfi_bus,
                    || gateway.set(Step::Transport),
                )?;
            }
        }
        Ok(())
    }
}
fn main() -> Result<()> {
    let args = env::args().collect::<Vec<_>>();
    if args.len() != 3 {
        println!("Usage: avh-receiver <android|carplay|pioneer|bluez|validate> BOARD.json");
        println!("android and carplay require an authorized RFCOMM socket as stdin.");
        println!("bluez requires the bluez feature and an existing BlueZ system service.");
        println!("pioneer requires Bluetooth application integration of libavh-spp.so.");
        println!("No device changes were made.");
        if args.len() > 1 && args[1] != "--help" {
            return Err("Missing board configuration".into());
        }
        return Ok(());
    }
    let config = Config::load(&args[2])?;
    let gateway = Gateway::new(
        config.carplay.is_some(),
        config.android_virtual_port.is_some(),
    );
    if matches!(args[1].as_str(), "pioneer" | "bluez") {
        avh_receiver::onboard::prepare(config.board_nvram_sha256.as_deref())?;
    }
    match args[1].as_str(){
        "validate"=>{println!("Configuration schema valid. No radio or phone accessed.");Ok(())}
        "pioneer"=>pioneer::serve(config,gateway),
        "android"|"carplay"=>{
            let mode=if args[1]=="android"{Mode::Android}else{Mode::Apple};
            let session=Session::from_authorized_socket(io::stdin().as_fd().try_clone_to_owned()?)?;
            let _socket=gateway.listen_if_configured()?;
            config.handle(mode,session,&gateway)
        }
        #[cfg(feature="bluez")]
        "bluez"=>bluez::serve(config,gateway),
        #[cfg(not(feature="bluez"))]
        "bluez"=>Err("This build accepts inherited profile sockets. Compile with --features bluez for BlueZ.".into()),
        _=>Err("Unknown service mode".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn platform_configuration_is_explicit() {
        let mut c: Config =
            serde_json::from_str(include_str!("../../fixtures/android-board.example.json"))
                .unwrap();
        assert!(c.validate().is_ok());
        c.channel = 6;
        assert!(c.validate().is_err());
        c.channel = 36;
        c.android_virtual_port = Some(3);
        assert!(c.validate().is_err());
        c.android_virtual_port = None;
        assert!(c.validate().is_err());
        assert!(serde_json::from_str::<Config>(
            r#"{"ssid":"Radio","channel":36,"android_virtual_port":1,"psk":"x"}"#
        )
        .is_err());
    }
}
