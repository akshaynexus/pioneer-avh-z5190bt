//! Selected functional disassembly from the exact stock update. Does not
//! mount, patch or execute the files. Requires LLVM with ARM support.
use crate::{
    check,
    inspect::{self, ROOTFS},
    run, Result,
};
use std::{fmt::Write, fs, process::Command};

fn part(
    log: &mut String,
    dir: &str,
    file: &str,
    caption: &str,
    start: usize,
    end: usize,
) -> Result<()> {
    let raw = file == "application.elf";
    let (triple, bias) = if raw {
        ("armv7a-none-eabi", 0x1a00)
    } else {
        ("thumbv7-linux-gnueabihf", 0)
    };
    let mut cmd = Command::new("llvm-objdump");
    cmd.current_dir(dir).args([
        "-d",
        &format!("--triple={triple}"),
        &format!("--start-address={:#x}", start - bias),
        &format!("--stop-address={:#x}", end - bias),
        &format!("--adjust-vma={bias:#x}"),
        file,
    ]);
    let out = String::from_utf8(run(&mut cmd)?)?;
    writeln!(log, "\n# {file} | {caption}")?;
    let mut count = 0usize;
    for line in out.lines() {
        let Some((address, _)) = line.split_once(':') else {
            continue;
        };
        let Ok(n) = usize::from_str_radix(address.trim(), 16) else {
            continue;
        };
        check((start..end).contains(&n), "LLVM address adjustment differs")?;
        let mut row = line.trim_end().to_owned();
        for marker in [" <_binary_", " <.text+", " <_ZN7android13PipeTransport"] {
            if let Some(i) = row.find(marker) {
                if let Some(j) = row[i..].find('>') {
                    if !row[i..i + j].contains("@plt") {
                        row.replace_range(i..i + j + 1, "")
                    }
                }
            }
        }
        // LLVM's ARM literal pool comments refer to pre-adjustment file offsets.
        if raw {
            if let Some(i) = row.find("@ 0x") {
                row.truncate(i)
            }
        }
        writeln!(log, "{}", row.trim_end())?;
        count += 1;
    }
    check(count > 0, "LLVM reported no instructions")
}
fn generate(dir: &str, d: &[u8]) -> Result<()> {
    fs::write(format!("{dir}/application.bin"), &d[0x1a00..0x56c000])?;
    run(Command::new("llvm-objcopy").current_dir(dir).args([
        "-I",
        "binary",
        "-B",
        "arm",
        "-O",
        "elf32-littlearm",
        "--rename-section",
        ".data=.text,alloc,load,readonly,code,contents",
        "application.bin",
        "application.elf",
    ]))?;
    let mut log=String::from("ARM application addresses are AVH file offsets. Linux Thumb addresses are ELF virtual addresses.\n");
    for (caption, start, end) in [
        ("Read model class and regional code", 0x5526cc, 0x5526ec),
        ("Select model name from 46 records", 0x552ea8, 0x552f2c),
        ("Read class for display defaults", 0x1e4948, 0x1e4954),
        ("Select panel defaults by model class", 0x1e6dc8, 0x1e6e30),
        ("Store defaults pointer", 0x1e5e4c, 0x1e5eb0),
        ("Lookup of packed adjustment field", 0x1e5f5c, 0x1e5f94),
        (
            "Validate duty and limit by current profile",
            0x21993c,
            0x2199a4,
        ),
        ("Apply selected duty", 0x219e54, 0x219ed8),
        ("Watch profile input", 0x21a178, 0x21a1cc),
        ("Load eight profile limits", 0x21a278, 0x21a304),
        ("Dimmer index to request", 0x21a3b0, 0x21a3e0),
        ("Read four-bit state from input byte", 0x2b5f98, 0x2b5fac),
        ("Build CarPlay display configuration", 0x27234c, 0x2723a0),
    ] {
        part(&mut log, dir, "application.elf", caption, start, end)?
    }
    for (file, path) in [
        ("airplayclient", "usr/bin/airplayclient"),
        ("libaapsink.so", "usr/lib/libaapsink.so"),
        ("libAirPlay.so", "usr/lib/libAirPlay.so"),
        ("bluetooth", "usr/bin/bluetooth"),
        ("libbt_stack.so", "usr/lib/libbt_stack.so"),
    ] {
        fs::write(
            format!("{dir}/{file}"),
            inspect::squash(&["-cat", ROOTFS, path])?,
        )?;
    }
    for (file, caption, start, end) in [
        (
            "airplayclient",
            "Copy from application configuration",
            0xd508,
            0xd552,
        ),
        ("airplayclient", "Set screen properties", 0x9ddc, 0x9e1e),
        (
            "airplayclient",
            "Read transportType on an established session",
            0xba04,
            0xba2a,
        ),
        (
            "airplayclient",
            "Session callback registration",
            0xcb6c,
            0xcb96,
        ),
        (
            "airplayclient",
            "Receiver server and control client creation",
            0xc0ac,
            0xc0ec,
        ),
        (
            "airplayclient",
            "Start receiver server and run loop",
            0xc112,
            0xc136,
        ),
        ("airplayclient", "Connect control client", 0xc460, 0xc47c),
        (
            "libAirPlay.so",
            "Receiver property dispatch and interface selection",
            0xf028,
            0xf108,
        ),
        (
            "bluetooth",
            "Queue a serial profile server with a port name",
            0x18a70,
            0x18a9a,
        ),
        (
            "libbt_stack.so",
            "Serial profile activation request",
            0x47958,
            0x47a10,
        ),
        (
            "libbt_stack.so",
            "Serial profile outgoing data",
            0x47890,
            0x478d8,
        ),
        (
            "libaapsink.so",
            "Validate channel count",
            0x35bf28,
            0x35bf60,
        ),
        (
            "libaapsink.so",
            "48 kHz stereo media configuration",
            0x35c59e,
            0x35c5ae,
        ),
        (
            "libaapsink.so",
            "ControllerWrapper physical transport call",
            0x36a646,
            0x36a682,
        ),
        (
            "libaapsink.so",
            "PipeTransport device bus number",
            0x36e5ca,
            0x36e5e6,
        ),
        (
            "libaapsink.so",
            "PipeTransport device open",
            0x36e60c,
            0x36e624,
        ),
        (
            "libaapsink.so",
            "PipeTransport initialize connection state",
            0x36e73c,
            0x36e756,
        ),
        (
            "libaapsink.so",
            "PipeTransport interface and active bus",
            0x36e83a,
            0x36e8a4,
        ),
        (
            "libaapsink.so",
            "PipeTransport port number to type",
            0x36ebd8,
            0x36ec0c,
        ),
        (
            "libaapsink.so",
            "PipeTransport read and write",
            0x36ed58,
            0x36ee28,
        ),
        (
            "libaapsink.so",
            "PipeTransport USB port selector bounds",
            0x36ee28,
            0x36ee42,
        ),
        (
            "libaapsink.so",
            "PipeTransport selector branches",
            0x36ee54,
            0x36eeb2,
        ),
    ] {
        part(&mut log, dir, file, caption, start, end)?
    }
    check(
        log.contains("CFObjectSetPropertyInt64")
            && log.contains("enableUsbPort")
            && log.matches("libusb_bulk_transfer@plt").count() == 2,
        "Projection call sites missing",
    )?;
    check(
        log.lines()
            .any(|l| l.contains("219968:") && l.contains("cmp")),
        "Check ARM address adjustment",
    )?;
    fs::write("analysis/control-trace.txt", log)?;
    println!(
        "Selected ARM and Thumb instructions checked and saved to analysis/control-trace.txt."
    );
    Ok(())
}
pub fn disassemble(d: &[u8]) -> Result<()> {
    let dir = format!("out/trace-{}", std::process::id());
    fs::create_dir_all("out")?;
    fs::create_dir(&dir)?;
    let result = generate(&dir, d);
    fs::remove_dir_all(&dir)?;
    result
}
