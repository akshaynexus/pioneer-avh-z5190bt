//! Cross-check every XZ stream identified in the packaged filesystem.
//! Each worker is a separate GNU make target under the shared jobserver.
use crate::{check, inspect, package, sha, Result};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
const SHARDS: usize = 12;
const REPORT: &str = "analysis/stock-xz.json";
const BLOCK: usize = 131072;
const MAGIC: &[u8] = b"\xfd7zXZ\0";

fn path(i: usize) -> String {
    format!("out/stock-xz-{i}.txt")
}
pub fn shard(i: usize) -> Result<()> {
    check(i < SHARDS, "Invalid XZ job")?;
    let kernel = inspect::kernel(&crate::checked_image()?)?;
    let image = fs::read(package::RUNTIME)?;
    let mut worker = Command::new("out/probe")
        .args(["--xz", &i.to_string(), &SHARDS.to_string()])
        .env("LD_LIBRARY_PATH", fs::canonicalize("tools/lib")?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = worker.stdin.take().ok_or("Missing decoder pipe")?;
    let write = input
        .write_all(&kernel)
        .and_then(|_| input.write_all(&image));
    drop(input);
    let out = worker.wait_with_output()?;
    write?;
    check(
        out.status.success() && !out.stdout.is_empty(),
        "8.11 decompression failed",
    )?;
    fs::write(
        path(i),
        format!("{}\n{}", sha(&image), String::from_utf8(out.stdout)?),
    )?;
    Ok(())
}
fn records(
    text: &str,
    i: usize,
    offsets: &[usize],
    digest: &str,
    end: usize,
) -> Result<(usize, usize, usize)> {
    let mut lines = text.lines();
    check(lines.next() == Some(digest), "Stale XZ run")?;
    let (mut checked, mut packed, mut expanded) = (0, 0, 0);
    for index in (i..offsets.len()).step_by(SHARDS) {
        let row: Vec<_> = lines
            .next()
            .ok_or("Missing XZ stream")?
            .split_ascii_whitespace()
            .map(str::parse::<usize>)
            .collect::<std::result::Result<_, _>>()?;
        check(
            row.len() == 4
                && row[0] == index
                && row[1] == offsets[index]
                && (1..=BLOCK).contains(&row[2])
                && (1..=BLOCK).contains(&row[3])
                && row[1] + row[2] <= offsets.get(index + 1).copied().unwrap_or(end),
            "Invalid compressed stream record",
        )?;
        checked += 1;
        packed += row[2];
        expanded += row[3];
    }
    check(lines.next().is_none(), "Extra stream in XZ report")?;
    Ok((checked, packed, expanded))
}
pub fn report() -> Result<()> {
    if Path::new(REPORT).exists() {
        fs::remove_file(REPORT)?
    }
    package::check_saved()?;
    let runtime = fs::read(package::RUNTIME)?;
    let hash = sha(&runtime);
    let end = usize::try_from(u64::from_le_bytes(runtime[40..48].try_into()?))?;
    check(end <= runtime.len(), "Runtime size mismatch")?;
    let offsets = memchr::memmem::find_iter(&runtime[..end], MAGIC).collect::<Vec<_>>();
    let (mut count, mut packed, mut decoded) = (0, 0, 0);
    for i in 0..SHARDS {
        let part = records(&fs::read_to_string(path(i))?, i, &offsets, &hash, end)?;
        count += part.0;
        packed += part.1;
        decoded += part.2;
    }
    check(
        count == offsets.len() && count >= 100 && packed > end * 9 / 10 && decoded > packed,
        "Incomplete XZ coverage",
    )?;
    let kernel = inspect::kernel(&crate::checked_image()?)?;
    let result = json!({
        "runtime_sha256":hash,"kernel_sha256":sha(&kernel),"container_sha256":sha(&fs::read(package::FILE)?),
        "squashfs_xz_supported_flag":true,"kernel_decoder_ran_in_arm_emulation":true,"stock_kernel_booted":false,
        "storage_read_sizes":[1024,4096],"block_size":BLOCK,"streams":count,"decodes":count*2,
        "compressed_bytes":packed,"decoded_bytes":decoded,"squashfs_used_bytes":end,
        "all_streams_match_liblzma":true,"physical_updater_verified":false,
        "scope":"All XZ stream headers found in the verified SquashFS. Guest RAM replaces Linux allocation and disk pages. No physical startup or updater."
    });
    fs::write(REPORT, serde_json::to_string_pretty(&result)? + "\n")?;
    println!("8.11 ARM decompression matched liblzma for {count} XZ streams ({decoded} output bytes) at 1 KiB and 4 KiB.");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_stale_missing_duplicate_and_overlapping_results() {
        let run = |s: &str| records(s, 0, &[96, 180], "demo", 300);
        assert_eq!(run("demo\n0 96 84 419\n").unwrap(), (1, 84, 419));
        for s in [
            "old\n0 96 84 419\n",
            "demo\n",
            "demo\n0 96 85 419\n",
            "demo\n1 96 84 419\n",
            "demo\n0 96 84 419\n0 96 84 419\n",
        ] {
            assert!(run(s).is_err())
        }
    }
}
