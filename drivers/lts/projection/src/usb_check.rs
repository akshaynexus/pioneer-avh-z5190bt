// SPDX-License-Identifier: GPL-3.0-or-later
//! Phone side of the VExpress Android Auto cable test. Only exists in the
//! loopback binary. Use FunctionFS endpoints on dummy_hcd, never a live UDC.
use super::{Peer, Result, Target, frame, generate, server, verify_panel};
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::{OpenOptionsExt, symlink},
    path::Path,
    time::Duration,
};
use tokio::{process::Command, time::sleep};

const BASE: &str = "/tmp/avh-usb/usb_gadget/avh-aa";
const EP: &str = "/tmp/avh-aa-ffs";
const DEVICE: &str = "/dev/aoaACS0";

fn descriptors() -> Vec<u8> {
    // V2 header, FS and HS tables with one interface and two bulk endpoints.
    let mut bytes = [3u32, 66, 3, 3, 3]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    for max in [64u16, 512] {
        bytes.extend([9, 4, 0, 0, 2, 0xff, 0xff, 0, 1]);
        for address in [0x81, 2] {
            bytes.extend([7, 5, address, 2]);
            bytes.extend(max.to_le_bytes());
            bytes.push(0);
        }
    }
    bytes
}

struct Phone {
    _control: File,
}

impl Phone {
    fn attach() -> Result<Self> {
        let g = Path::new(BASE);
        if !fs::read("/proc/device-tree/compatible")?
            .split(|b| *b == 0)
            .any(|s| s == b"arm,vexpress,v2p-ca9")
            || !fs::read_to_string("/proc/cmdline")?
                .split_ascii_whitespace()
                .any(|s| s == "avh_lts_vm=1")
            || !fs::canonicalize("/sys/class/udc/dummy_udc.0")?
                .starts_with("/sys/devices/platform/dummy_udc.0")
            || fs::read_dir("/sys/class/udc")?.count() != 1
            || Path::new(DEVICE).try_exists()?
        {
            return Err("isolated, unused VExpress USB bus required".into());
        }
        fs::create_dir(g)?;
        for (field, value) in [
            ("idVendor", "0x18d1"),
            ("idProduct", "0x2d00"),
            ("bcdUSB", "0x0200"),
            ("max_speed", "high-speed"),
        ] {
            fs::write(g.join(field), value)?;
        }
        let function = g.join("functions/ffs.avh-aa");
        fs::create_dir(&function)?;
        fs::create_dir(g.join("configs/c.1"))?;
        fs::create_dir(EP)?;
        // SAFETY: all names are fixed NUL-terminated strings. The temporary
        // mount belongs to this disposable VExpress guest and takes no data.
        if unsafe {
            libc::mount(
                c"avh-aa".as_ptr(),
                c"/tmp/avh-aa-ffs".as_ptr(),
                c"functionfs".as_ptr(),
                0,
                std::ptr::null(),
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut control = File::options()
            .read(true)
            .write(true)
            .open(Path::new(EP).join("ep0"))?;
        let table = descriptors();
        let mut strings = [2u32, 22, 1, 1]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        strings.extend(b"\x09\x04AOA\0");
        if control.write(&table)? != table.len() || control.write(&strings)? != strings.len() {
            return Err("short FunctionFS descriptor transfer".into());
        }
        symlink(&function, g.join("configs/c.1/ffs.avh-aa"))?;
        fs::write(g.join("UDC"), "dummy_udc.0")?;
        Ok(Self { _control: control })
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = fs::write(Path::new(BASE).join("UDC"), "\n");
    }
}

async fn device(present: bool) -> Result<()> {
    for _ in 0..100 {
        if Path::new(DEVICE).try_exists()? == present {
            return Ok(());
        }
        sleep(Duration::from_millis(25)).await;
    }
    Err(format!("USB accessory did not become present={present}").into())
}

pub async fn exercise(state: &Path, material: bool) -> Result<()> {
    let gadget = Phone::attach()?;
    device(true).await?;
    if !material {
        generate(state)?;
    }
    let owner = state.join("receiver");
    // This is a subjectAltName on the temporary certificate above. All
    // protocol traffic travels over USB. No port is opened for this test.
    File::options()
        .mode(0o600)
        .write(true)
        .create_new(true)
        .open(owner.join("usb-accessory.json"))?
        .write_all(br#"{"index":0,"phone_ip":"192.168.50.2"}"#)?;
    if crate::usb::status(&owner) != "enumerated" {
        return Err("Missing USB accessory in preflight".into());
    }
    let ep = Path::new(EP);
    let mut rx = tokio::fs::File::open(ep.join("ep2")).await?;
    rx.set_max_buf_size(4096);
    let mut tx = tokio::fs::OpenOptions::new()
        .write(true)
        .open(ep.join("ep1"))
        .await?;
    // Deliberately fragment the phone stream into short packets. Each
    // request terminates without relying on an implicit zero-length packet.
    tx.set_max_buf_size(511);
    let mut phone = Peer {
        wire: tokio::io::join(rx, tx),
        parser: frame::FrameParser::default(),
        crypto: server(state)?,
    };
    let video = fs::read(state.join("main.h264"))?;
    let pcm = fs::read(state.join("stereo.raw"))?;
    let program = if material {
        "avh-receiver"
    } else {
        File::options()
            .write(true)
            .open("/dev/fb0")?
            .write_all(&vec![0; 840 * 480 * 2])?;
        "avh-projection"
    };
    let mut child = Command::new(std::env::current_exe()?.with_file_name(program))
        .arg("android-usb")
        .arg(&owner)
        .kill_on_drop(true)
        .spawn()?;
    tokio::select! {
        result = phone.exercise(&owner, &video, &pcm, if material {super::Exit::MaterialHome} else {super::Exit::Unplug}) => result?,
        status = child.wait() => return Err(format!("early USB receiver exit {}", status?).into()),
    }
    drop(gadget);
    device(false).await?;
    if crate::usb::status(&owner) != "device_absent" {
        return Err("Stale USB accessory after disconnect".into());
    }
    if !child.wait().await?.success() || owner.join("aa-control.sock").try_exists()? {
        return Err("USB receiver did not cleanly release its session".into());
    }
    if material {
        // The owner has restored Material by now. The parent compares
        // live pixels while the phone still has focus.
        println!("AVH-AA-USB-MATERIAL-PASS");
    } else {
        verify_panel(state, Target::Panel)?;
        println!("AVH-AA-USB-PASS");
    }
    Ok(())
}

#[test]
fn usb_descriptors_use_the_android_accessory_interface_at_both_speeds() {
    let bytes = descriptors();
    assert_eq!(bytes.len(), 66);
    for (group, size) in bytes[20..].as_chunks::<23>().0.iter().zip([64u16, 512]) {
        assert_eq!(group[..9], [9, 4, 0, 0, 2, 0xff, 0xff, 0, 1]);
        for (ep, addr) in group[9..].as_chunks::<7>().0.iter().zip([0x81, 2]) {
            assert_eq!(ep[2], addr);
            assert_eq!(&ep[4..6], &size.to_le_bytes());
        }
    }
}
