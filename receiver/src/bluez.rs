//! Profile1 adapter for systems that already run BlueZ with a pairing agent.
//! A stock Pioneer Bluetooth server is a different integration.
use super::{Config, Gateway, Mode, Result, Session};
use avh_receiver::bluetooth;
use std::{
    collections::HashMap,
    fs::File,
    os::fd::AsRawFd,
    sync::{
        mpsc::{sync_channel, SyncSender},
        Arc, Mutex,
    },
};
use zbus::{
    blocking::{fdo::DBusProxy, Connection},
    fdo,
    message::Header,
    zvariant::{ObjectPath, OwnedFd, OwnedValue, Value},
};

struct ProfileDef {
    mode: Mode,
    path: &'static str,
    uuid: &'static str,
    channel: u8,
    xml: &'static str,
}
const LIST: &[ProfileDef] = &[
    ProfileDef {
        mode: Mode::Android,
        path: "/avh/auto",
        uuid: "4de17a00-52cb-11e6-bdf4-0800200c9a66",
        channel: bluetooth::ANDROID,
        xml: include_str!("../../third_party/livi/sdp/AA.xml"),
    },
    ProfileDef {
        mode: Mode::Apple,
        path: "/avh/iat",
        uuid: "00000000-deca-fade-deca-deafdecacaff",
        channel: bluetooth::IAP2,
        xml: include_str!("../../third_party/livi/sdp/IAP.xml"),
    },
    ProfileDef {
        mode: Mode::Apple,
        path: "/avh/carplay",
        uuid: "ec884348-cd41-40a2-9727-575d50bf1fd3",
        channel: bluetooth::CARPLAY,
        xml: include_str!("../../third_party/livi/sdp/CARPLAY.xml"),
    },
    ProfileDef {
        mode: Mode::Apple,
        path: "/avh/reconnect",
        uuid: "00000000-deca-fade-deca-deafdecacafe",
        channel: 0,
        xml: "",
    },
];

struct Active {
    device: String,
    profile: &'static str,
    control: File,
}
type Lease = Arc<Mutex<Option<Active>>>;
enum Work {
    Start(Mode, Session),
    Stop,
}
struct Profile {
    def: &'static ProfileDef,
    owner: String,
    tx: SyncSender<Work>,
    lease: Lease,
}
impl Profile {
    fn authorize(&self, h: &Header<'_>) -> fdo::Result<()> {
        if h.sender().is_none_or(|s| s.as_str() != self.owner) {
            return Err(fdo::Error::AccessDenied(
                "Only the registered BlueZ service may supply profiles".into(),
            ));
        }
        Ok(())
    }
    fn disconnect(&self, device: Option<&str>) {
        let guard = self.lease.lock().unwrap();
        if let Some(lease) = guard.as_ref() {
            if lease.profile == self.def.path && device.is_none_or(|id| id == lease.device) {
                // SAFETY: this descriptor remains live behind the locked lease.
                unsafe {
                    libc::shutdown(lease.control.as_raw_fd(), libc::SHUT_RDWR);
                }
            }
        }
    }
}

#[zbus::interface(name = "org.bluez.Profile1")]
impl Profile {
    fn new_connection(
        &self,
        device: ObjectPath<'_>,
        fd: OwnedFd,
        _options: HashMap<String, OwnedValue>,
        #[zbus(header)] h: Header<'_>,
    ) -> fdo::Result<()> {
        self.authorize(&h)?;
        let session = Session::from_authorized_socket(fd.into()).map_err(|_| {
            fdo::Error::AccessDenied("A paired encrypted RFCOMM connection is required".into())
        })?;
        let expected = session
            .remote
            .iter()
            .map(|v| format!("{v:02X}"))
            .collect::<Vec<_>>()
            .join("_");
        if !device.as_str().ends_with(&format!("/dev_{expected}")) {
            return Err(fdo::Error::AccessDenied(
                "Bluetooth address mismatch".into(),
            ));
        }
        let mut lease = self.lease.lock().unwrap();
        if lease.is_some() {
            return Err(fdo::Error::Failed("Another phone owns the display".into()));
        }
        let control = session
            .stream
            .try_clone()
            .map_err(|e| fdo::Error::Failed(e.to_string()))?;
        self.tx
            .try_send(Work::Start(self.def.mode, session))
            .map_err(|_| fdo::Error::Failed("Receiver busy".into()))?;
        *lease = Some(Active {
            device: device.as_str().to_string(),
            profile: self.def.path,
            control,
        });
        Ok(())
    }
    fn request_disconnection(
        &self,
        device: ObjectPath<'_>,
        #[zbus(header)] h: Header<'_>,
    ) -> fdo::Result<()> {
        self.authorize(&h)?;
        self.disconnect(Some(device.as_str()));
        Ok(())
    }
    fn release(&self, #[zbus(header)] h: Header<'_>) -> fdo::Result<()> {
        self.authorize(&h)?;
        self.disconnect(None);
        let _ = self.tx.try_send(Work::Stop);
        Ok(())
    }
}

fn register(
    bus: &Connection,
    owner: &str,
    def: &'static ProfileDef,
    lease: Lease,
    tx: SyncSender<Work>,
) -> Result<()> {
    let mut props = HashMap::<&str, Value<'_>>::new();
    if def.channel == 0 {
        props.insert("Role", "client".into());
        props.insert("AutoConnect", true.into());
    } else {
        props.insert("Role", "server".into());
        props.insert("Channel", u16::from(def.channel).into());
        props.insert("ServiceRecord", def.xml.into());
    }
    props.insert("RequireAuthentication", true.into());
    props.insert("RequireAuthorization", true.into());
    let profile = Profile {
        def,
        owner: owner.into(),
        tx,
        lease,
    };
    let path = ObjectPath::try_from(def.path)?;
    bus.object_server().at(path.clone(), profile)?;
    bus.call_method(
        Some(owner),
        "/org/bluez",
        Some("org.bluez.ProfileManager1"),
        "RegisterProfile",
        &(path, def.uuid, props),
    )?;
    Ok(())
}
pub(super) fn serve(config: Config, gateway: Gateway) -> Result<()> {
    let bus = Connection::system()?;
    let owner = DBusProxy::new(&bus)?
        .get_name_owner("org.bluez".try_into()?)?
        .to_string();
    let (tx, rx) = sync_channel(2);
    let lease: Lease = Arc::new(Mutex::new(None));
    for p in LIST {
        if p.mode == Mode::Apple && config.carplay.is_none()
            || p.mode == Mode::Android && config.android_virtual_port.is_none()
        {
            continue;
        }
        let result = register(&bus, &owner, p, lease.clone(), tx.clone());
        if p.channel == 0 {
            if let Err(e) = result {
                eprintln!("Bluetooth client reconnect unavailable. {e}")
            }
        } else {
            result?;
            println!(
                "Bluetooth profile {:?} registered on channel {}",
                p.mode, p.channel
            );
        }
    }
    drop(tx);
    let _socket = gateway.listen_if_configured()?;
    let mut idle = None;
    loop {
        config.refresh_idle(&mut idle);
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Work::Start(mode, session)) => {
                if let Err(e) = config.handle(mode, session, &gateway) {
                    eprintln!("{mode:?} connection ended. {e}")
                }
                *lease.lock().unwrap() = None;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if DBusProxy::new(&bus)?
                    .get_name_owner("org.bluez".try_into()?)?
                    .as_str()
                    != owner
                {
                    return Err("Bluetooth service restarted. Profiles were released.".into());
                }
            }
            _ => break,
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn records_match_channels_and_services() {
        for p in LIST {
            if p.channel == 0 {
                assert!(p.xml.is_empty() && p.mode == Mode::Apple);
                continue;
            }
            assert!(p.xml.contains(p.uuid));
            assert!(p.xml.contains(&format!("value=\"0x{:02x}\"", p.channel)));
        }
    }
}
