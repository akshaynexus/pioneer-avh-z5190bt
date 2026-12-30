use std::{
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::{fs::OpenOptionsExt, io::AsRawFd},
    thread::sleep,
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn ioctl(fd: i32, request: u32, ...) -> i32;
}

#[track_caller]
fn until(mut predicate: impl FnMut() -> bool) {
    let start = Instant::now();
    while !predicate() {
        assert!(start.elapsed().as_secs() < 6, "accessory timeout");
        sleep(Duration::from_millis(10));
    }
}

fn main() -> io::Result<()> {
    let path = "/sys/class/misc/aoaACS0";
    until(|| {
        fs::canonicalize(path).is_ok_and(|p| p.starts_with("/sys/devices/platform/dummy_hcd.0"))
    });
    let mut acs = OpenOptions::new()
        .write(true)
        .read(true)
        .custom_flags(2048)
        .open("/dev/aoaACS0")?;
    let mut data = [0u8; 512];
    assert_eq!(
        acs.read(&mut data).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    for len in [1, 63, 64, 511, 512, 513, 2048] {
        let bytes: Vec<_> = (0..len).map(|i| (i * 19 + 1) as u8).collect();
        acs.write_all(&bytes)?;
        let mut offset = 0;
        until(|| {
            match acs.read(&mut data[..97]) {
                Ok(n) => {
                    assert_eq!(data[..n], bytes[offset..offset + n]);
                    offset += n;
                }
                Err(e) => assert_eq!(e.kind(), ErrorKind::WouldBlock),
            }
            offset == len
        });
    }
    let mut hid = OpenOptions::new().write(true).open("/dev/aoaHID0")?;
    let payload: Vec<u8> = (0..77).collect();
    let fields = [17u16, 77];
    let hdr = [17u32 | (77 << 16), payload.as_ptr() as u32];
    let id = 17u32;
    assert_eq!(
        unsafe { ioctl(hid.as_raw_fd(), 0x40045000, fields.as_ptr()) },
        0
    );
    assert_eq!(
        unsafe { ioctl(hid.as_raw_fd(), 0x40085001, hdr.as_ptr()) },
        0
    );
    assert_eq!(hid.write(&[17, 0]).unwrap_err().raw_os_error(), Some(5));
    assert_eq!(hid.write(&[17, 0, 0, 1, 2, 3, 4, 5, 6])?, 7);
    assert_eq!(unsafe { ioctl(hid.as_raw_fd(), 0x40045002, &id) }, 0);
    until(|| {
        fs::read_to_string("/sys/module/g_avh_lab/parameters/passed")
            .unwrap()
            .trim()
            == "Y"
    });
    assert_eq!(
        acs.read(&mut data).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    assert!(std::process::Command::new("/bin/busybox")
        .args(["rmmod", "g_avh_lab"])
        .status()?
        .success());
    until(|| !std::path::Path::new(path).exists());
    until(|| acs.read(&mut data).unwrap_err().raw_os_error() == Some(19));
    assert_eq!(hid.write(&[17, 0, 0]).unwrap_err().raw_os_error(), Some(19));
    println!("AVH-AOA-PASS");
    Ok(())
}
