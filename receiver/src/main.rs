//! Session supervisor. No boot-time changes. A board service can supply an
//! already authorized Bluetooth connection as fd 0. A BlueZ build can also
//! register its own Profile1 objects with a running system Bluetooth service.
use avh_receiver::{
    android, aoa,
    bluetooth::Session,
    bonjour::PublicService,
    carplay::{self, Authentication, Endpoint, Handoff},
    radio::{RadioTransport, Selection, WirelessState::*, WirelessStatus},
    wifi::{AccessPoint, CHANNELS},
    Result,
};
use avh_state::connection::{Gateway, Mode, Step};
use avh_state::wireless;
mod accessory;
mod pioneer;
#[cfg(feature = "projection")]
mod projection;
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
    transport: Option<RadioTransport>,
    interface: Option<String>,
    android_virtual_port: Option<u8>,
    carplay: Option<AppleProfile>,
    #[cfg(feature = "projection")]
    projection: Option<projection::Settings>,
}
#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum AppleProfile {
    FromReceiver(AppleAuth),
    Manual(Apple),
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Apple {
    #[serde(default)]
    handoff: AppleMode,
    mfi_bus: Option<u32>,
    authentication: Option<AppleAuth>,
    name: String,
    model: String,
    manufacturer: String,
    serial: String,
    hardware: String,
    firmware: String,
    instance: Option<String>,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum AppleAuth {
    PioneerWired,
}
#[derive(Deserialize, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
enum AppleMode {
    #[default]
    Invitation,
    PioneerBonjour,
}
impl Apple {
    fn authentication(&self) -> Result<Authentication> {
        match (self.authentication, self.mfi_bus) {
            (Some(AppleAuth::PioneerWired), None) => Ok(Authentication::PioneerWired),
            (None, Some(3)) => {
                Err("Bus 3 belongs to Pioneer. Use pioneer_wired authentication".into())
            }
            (None, Some(bus @ 0..=255)) => Ok(Authentication::Dedicated(bus)),
            _ => Err("Select either Pioneer wired authentication or a dedicated I2C bus".into()),
        }
    }
    fn validate(&self) -> Result<()> {
        self.validate_service(false)
    }
    fn validate_service(&self, owned: bool) -> Result<()> {
        self.authentication()?;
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
        if owned {
            return if self.instance.is_none() && matches!(self.handoff, AppleMode::Invitation) {
                Ok(())
            } else {
                Err("Choose one CarPlay media service".into())
            };
        }
        match (&self.instance, self.handoff) {
            (Some(instance), _) => PublicService::valid_name(instance),
            (None, AppleMode::PioneerBonjour) => Ok(()),
            _ => Err("Invitation requires a DNS-SD instance".into()),
        }
    }
    fn endpoint(
        &self,
        bt_mac: [u8; 6],
        peer: [u8; 6],
        owned: Option<PublicService>,
    ) -> Result<Endpoint> {
        let handoff = if let Some(service) = owned {
            Handoff::Invitation(service)
        } else {
            match self.handoff {
                AppleMode::Invitation => {
                    let service = PublicService::resolve(
                        self.instance.as_deref().ok_or("Missing DNS-SD instance")?,
                    )?;
                    if !service.complete() {
                        return Err("Local receiver has incomplete public service details".into());
                    }
                    Handoff::Invitation(service)
                }
                AppleMode::PioneerBonjour => Handoff::PioneerBonjour { peer },
            }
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
    fn integrated(&self, mode: Mode) -> bool {
        #[cfg(feature = "projection")]
        if let Some(settings) = &self.projection {
            return settings.enabled(mode);
        }
        let _ = mode;
        false
    }
    fn android_enabled(&self) -> bool {
        self.android_virtual_port.is_some() || self.integrated(Mode::Android)
    }
    fn load(path: &str) -> Result<Self> {
        if fs::metadata(path)?.len() > 16384 {
            return Err("Oversized receiver settings".into());
        }
        let settings: Self = serde_json::from_slice(&fs::read(path)?)?;
        settings.validate()?;
        Ok(settings)
    }
    fn validate(&self) -> Result<()> {
        self.selection().validate()?;
        #[cfg(feature = "projection")]
        if let Some(settings) = &self.projection {
            settings.validate(self.android_virtual_port.is_some(), self.carplay.is_some())?;
        }
        if !self.android_enabled() && self.carplay.is_none() {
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
        if let Some(AppleProfile::Manual(info)) = &self.carplay {
            info.validate_service(self.integrated(Mode::Apple))?;
            #[cfg(feature = "projection")]
            if let Some(settings) = &self.projection {
                settings.check_accessory(info.authentication()?)?;
            }
        }
        Ok(())
    }
    fn selection(&self) -> Selection<'_> {
        Selection {
            transport: self.transport,
            interface: self.interface.as_deref(),
            board_nvram: self.board_nvram_sha256.as_deref(),
        }
    }
    fn report(&self, platform: Option<Mode>) -> WirelessStatus {
        let mut status = WirelessStatus::new(&self.ssid, self.channel);
        status.configured = (u8::from(self.carplay.is_some()) * Mode::Apple.mask())
            | (u8::from(self.android_enabled()) * Mode::Android.mask());
        status.platform = platform.map_or(0, Mode::mask);
        status
    }
    // Called only while no session owns the radio. Keep a disconnect reason
    // visible until hardware changes or a new authorized session arrives.
    fn refresh_idle(&self, previous: &mut Option<WirelessStatus>) {
        let mut status = self.report(None);
        match self.selection().select(&mut status, false) {
            Ok(_) => {
                status.state = BtAuthRequired;
                if matches!(self.carplay, Some(AppleProfile::FromReceiver(_)))
                    && accessory::current().is_err()
                {
                    status.platform = Mode::Apple.mask();
                    status.error = wireless::ERR_IDENTITY;
                    status.last_error = Some("Waiting for Pioneer accessory identity".into());
                }
            }
            Err(error) => {
                status.error = wireless::ERR_RADIO;
                status.last_error = Some(error.to_string());
            }
        }
        if previous.as_ref() != Some(&status) {
            let error = status.last_error.take();
            status.publish(status.state, error);
            *previous = Some(status);
        }
    }
    fn handle(&self, mode: Mode, connection: Session, gateway: &Gateway) -> Result<()> {
        gateway.begin(mode)?;
        let mut status = self.report(Some(mode));
        let result = self.session(mode, connection, gateway, &mut status);
        let final_state = match status.state {
            HardwareUnknown | NoWifiDetected | DriverUnavailable | CalibrationRequired => {
                status.state
            }
            _ => Disconnected,
        };
        status.publish(final_state, result.as_ref().err().map(ToString::to_string));
        gateway.set(if result.is_ok() {
            Step::Idle
        } else {
            Step::Failed
        });
        result
    }
    fn session(
        &self,
        mode: Mode,
        mut connection: Session,
        gateway: &Gateway,
        status: &mut WirelessStatus,
    ) -> Result<()> {
        if !self.android_enabled() && mode == Mode::Android
            || self.carplay.is_none() && mode == Mode::Apple
        {
            return Err("Platform integration disabled".into());
        }
        status.error = wireless::ERR_RADIO;
        let radio = self.selection().select(status, true)?;
        status.publish(RadioDetected, None);
        let wired_info;
        let apple = match (mode, &self.carplay) {
            (Mode::Apple, Some(AppleProfile::FromReceiver(AppleAuth::PioneerWired))) => {
                status.error = wireless::ERR_IDENTITY;
                wired_info = accessory::current()?;
                Some(&wired_info)
            }
            (Mode::Apple, Some(AppleProfile::Manual(info))) => Some(info),
            _ => None,
        };
        #[cfg(feature = "projection")]
        let local = self.projection.as_ref().filter(|s| s.enabled(mode));
        #[cfg(feature = "projection")]
        if let Some(settings) = local.filter(|_| mode == Mode::Android) {
            status.error = wireless::ERR_ANDROID_IDENTITY;
            settings.check_android()?;
        }
        if let Some(port) = self.android_virtual_port.filter(|_| mode == Mode::Android) {
            status.error = wireless::ERR_BRIDGE;
            avh_receiver::onboard::local_bridge()?;
            println!(
                "Android transport on local virtual bus {}",
                aoa::Port::available_bus(port)?
            );
        }
        status.error = wireless::ERR_AP;
        let mut ap = AccessPoint::start_on(radio, &self.ssid, self.channel)?;
        status.publish(ApReady, None);
        gateway.set(Step::AccessPoint);
        println!(
            "Dedicated receiver network ready at {} MHz",
            ap.network.frequency()
        );
        status.publish(Connecting, None);
        status.error = wireless::ERR_PHONE;
        match mode {
            Mode::Android => {
                let phone = android::accept(&mut ap, &mut connection.stream)?;
                status.error = wireless::ERR_BRIDGE;
                #[cfg(feature = "projection")]
                if let Some(settings) = local {
                    return settings.android(
                        phone,
                        || ap.healthy(),
                        || {
                            gateway.set(Step::Transport);
                            status.publish(TransportConnected, None);
                            status.error = wireless::ERR_LINK;
                        },
                    );
                }
                let usb =
                    aoa::Port::attach(self.android_virtual_port.ok_or("Missing USB bridge")?)?;
                let stats = usb.project_with_handoff(
                    phone,
                    || ap.healthy(),
                    || {
                        gateway.set(Step::Transport);
                        status.publish(TransportConnected, None);
                        status.error = wireless::ERR_LINK;
                    },
                )?;
                println!(
                    "Android transport closed after {} bytes received and {} sent",
                    stats.from_phone, stats.to_phone
                );
            }
            Mode::Apple => {
                let cfg = apple.ok_or("Missing CarPlay profile")?;
                status.error = wireless::ERR_AP;
                ap.wait_link_local()?;
                status.error = wireless::ERR_PHONE;
                #[cfg(feature = "projection")]
                let (mut invitation, service) = if let Some(settings) = local {
                    status.error = wireless::ERR_MFI_HELPER;
                    settings.check_accessory(cfg.authentication()?)?;
                    Some(settings.invite(&ap, connection.local)?)
                } else {
                    None
                }
                .unzip();
                #[cfg(not(feature = "projection"))]
                let service = None;
                let endpoint = cfg.endpoint(connection.local, connection.remote, service)?;
                status.error = wireless::ERR_PHONE;
                #[cfg(feature = "projection")]
                let mut pump = || invitation.as_mut().ok_or("No local listener")?.poll();
                #[cfg(feature = "projection")]
                let media = local.map(|_| &mut pump as &mut dyn FnMut() -> Result<bool>);
                #[cfg(not(feature = "projection"))]
                let media = None;
                carplay::run_with_media(
                    &mut ap,
                    &mut connection.stream,
                    &endpoint,
                    cfg.authentication()?,
                    || {
                        gateway.set(Step::Transport);
                        status.publish(TransportConnected, None);
                        status.error = wireless::ERR_LINK;
                    },
                    media,
                )
                .inspect_err(|error| {
                    if error.is::<iap2_mfi::MfiError>() {
                        status.error = wireless::ERR_ACCESSORY;
                    }
                })?;
            }
        }
        Ok(())
    }
}
fn main() -> Result<()> {
    let args = env::args().collect::<Vec<_>>();
    if args.len() != 3 {
        println!("Usage: avh-receiver <android|carplay|pioneer|bluez|validate> BOARD.json");
        #[cfg(feature = "projection")]
        println!("       avh-receiver android-usb STATE | check-projection BOARD.json");
        println!("android and carplay require an authorized RFCOMM socket as stdin.");
        println!("bluez requires the bluez feature and an existing BlueZ system service.");
        println!("pioneer requires the stock Bluetooth application with the SPP adapter.");
        println!("No device changes were made.");
        if args.len() > 1 && args[1] != "--help" {
            return Err("Missing board configuration".into());
        }
        return Ok(());
    }
    #[cfg(feature = "projection")]
    if args[1] == "android-usb" {
        return projection::usb(std::path::Path::new(&args[2]));
    }
    let config = Config::load(&args[2])?;
    #[cfg(feature = "projection")]
    if args[1] == "check-projection" {
        let mut radio = config.report(None);
        // Discovery only. Do not load a driver, start an AP, open USB, change
        // a Bluetooth pairing or overwrite the running receiver's snapshot.
        let _ = config.selection().select(&mut radio, false);
        let settings = config
            .projection
            .as_ref()
            .ok_or("No local projection configuration")?;
        let report = settings.readiness(radio.state)?;
        println!("{}", serde_json::to_string(&report)?);
        return Ok(());
    }
    let gateway = Gateway::new(config.carplay.is_some(), config.android_enabled());
    match args[1].as_str(){
        "validate"=>{println!("Configuration schema valid. No radio or phone accessed.");Ok(())}
        "pioneer"=>pioneer::serve(config,gateway),
        "android"|"carplay"=>{
            let mode=if args[1]=="android"{Mode::Android}else{Mode::Apple};
            let session=Session::from_authorized_socket(io::stdin().as_fd().try_clone_to_owned()?).inspect_err(|error|{
                let mut status = config.report(Some(mode));
                status.error = wireless::ERR_BT;
                status.publish(HardwareUnknown,Some(error.to_string()));
            })?;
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
    fn automatic_wired_identity_does_not_require_a_manual_profile() {
        let cfg: Config = serde_json::from_str(
            r#"{"ssid":"Test","channel":36,"android_virtual_port":1,"carplay":"pioneer_wired"}"#,
        )
        .unwrap();
        cfg.validate().unwrap();
        assert!(matches!(
            cfg.carplay,
            Some(AppleProfile::FromReceiver(AppleAuth::PioneerWired))
        ));
        assert_eq!(cfg.report(None).configured, 3);
        assert!(
            serde_json::from_str::<Config>(r#"{"ssid":"Test","channel":36,"carplay":"auto"}"#)
                .is_err()
        );
    }

    #[test]
    fn raw_bus_selection_cannot_probe_the_shared_pioneer_bus() {
        let mut profile: Apple = serde_json::from_str(r#"{"handoff":"pioneer_bonjour","mfi_bus":3,
            "name":"Lab","model":"Test","manufacturer":"Test","serial":"VM","hardware":"Test","firmware":"Test"}"#).unwrap();
        assert!(profile.validate().is_err());
        profile.mfi_bus = Some(4);
        assert!(profile.validate().is_ok());
        profile.authentication = Some(AppleAuth::PioneerWired);
        assert!(profile.validate().is_err());
        profile.mfi_bus = None;
        assert!(profile.validate().is_ok());
    }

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
