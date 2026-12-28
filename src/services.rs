//! Look for the projection service identifiers across the host application
//! and every regular file in the unmodified Linux filesystem.
use crate::{
    check,
    inspect::{self, ROOTFS},
    Result,
};
use memchr::memmem::Finder;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs};

#[allow(dead_code)]
#[path = "../receiver/platform/profiles.rs"]
mod ids;
fn variants(id: [u8; 16]) -> BTreeMap<&'static str, Vec<u8>> {
    let mut reverse = id;
    reverse.reverse();
    let mut guid = id;
    guid[..4].reverse();
    guid[4..6].reverse();
    guid[6..8].reverse();
    let raw = format!("{:032x}", u128::from_be_bytes(id));
    let ascii = format!(
        "{}-{}-{}-{}-{}",
        &raw[..8],
        &raw[8..12],
        &raw[12..16],
        &raw[16..20],
        &raw[20..]
    );
    let wide = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    BTreeMap::from([
        ("binary", id.to_vec()),
        ("reversed", reverse.to_vec()),
        ("guid", guid.to_vec()),
        ("lowercase", ascii.as_bytes().to_vec()),
        ("uppercase", ascii.to_uppercase().into_bytes()),
        ("hex", raw.as_bytes().to_vec()),
        ("upper_hex", raw.to_uppercase().into_bytes()),
        ("utf16le", wide(&ascii)),
        ("upper_utf16le", wide(&ascii.to_uppercase())),
    ])
}
pub fn report(app: &[u8]) -> Result<Value> {
    let path = format!("analysis/stock-{}.pf", std::process::id());
    inspect::squash(&["-pf", &path, ROOTFS])?;
    let data = fs::read(&path);
    fs::remove_file(path)?;
    let data = data?;
    let sep = b"#\n# START OF DATA - DO NOT MODIFY\n#\n";
    let offset = memchr::memmem::find(&data, sep).ok_or("SquashFS pseudo header missing")?;
    let payload = &data[offset + sep.len()..];
    let mut inputs = vec![("application region of CVJ2791-G.avh", app)];
    for line in std::str::from_utf8(&data[..offset])?.lines() {
        let v: Vec<_> = line.split_whitespace().collect();
        if v.get(1) != Some(&"R") {
            continue;
        }
        check(v.len() >= 9, "Unexpected stock record")?;
        let count: usize = v[6].parse()?;
        let start: usize = v[7].parse()?;
        inputs.push((
            v[0],
            payload
                .get(start..start + count)
                .ok_or("Invalid regular file bounds")?,
        ));
    }
    let mut profiles = BTreeMap::new();
    for (label, id) in [
        ("Android Auto WPP", ids::AA_ID),
        ("Wireless CarPlay", ids::CP_ID),
        ("iAP2 server", ids::IAP_ID),
        ("iAP2 client", ids::CLIENT_ID),
    ] {
        let mut hits = vec![];
        for (kind, pattern) in variants(id) {
            let finder = Finder::new(&pattern);
            for (file, bytes) in &inputs {
                for pos in finder.find_iter(bytes) {
                    hits.push(json!({"file":file,"format":kind,"byte_offset":format!("{pos:#x}")}));
                }
            }
        }
        profiles.insert(
            label,
            json!({"uuid_hex":format!("{:032x}",u128::from_be_bytes(id)),"hits":hits}),
        );
    }
    Ok(
        json!({"profiles":profiles,"regular_files":inputs.len()-1,"application_bytes":app.len(),
        "formats":variants(ids::CLIENT_ID).keys().collect::<Vec<_>>(),
        "limit":"Literal matches only. Services supplied at runtime, encoded in other forms or stored elsewhere may not appear."}),
    )
}
