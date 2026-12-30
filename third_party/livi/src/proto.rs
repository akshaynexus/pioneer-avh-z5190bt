// The few protobuf primitives the bootstrap and the AV channels need.

pub fn varint(value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut v = value;
    while v > 0x7F {
        out.push((v as u8 & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8 & 0x7F);
    out
}

pub fn pb_string(field: u32, s: &str) -> Vec<u8> {
    let mut out = varint(((field << 3) | 2) as u64);
    out.extend(varint(s.len() as u64));
    out.extend_from_slice(s.as_bytes());
    out
}

// Wire type 0 (varint) is zero, so the tag is just the shifted field number.
pub fn pb_varint(field: u32, value: u64) -> Vec<u8> {
    let mut out = varint((field << 3) as u64);
    out.extend(varint(value));
    out
}

pub fn read_varint(buf: &[u8], i: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    loop {
        let b = *buf.get(*i)?;
        *i += 1;
        if shift == 63 && b > 1 {
            return None;
        }
        val |= ((b & 0x7F) as u64) << shift;
        if b & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

/// The last top-level varint field with this number, skipping the others.
pub fn varint_field(buf: &[u8], field: u32) -> Option<u64> {
    optional_varint(buf, field).ok().flatten()
}

/// Distinguish an absent optional field from a truncated or invalid response.
/// Like a proto2 decoder, the final occurrence of a singular field wins.
pub fn optional_varint(buf: &[u8], field: u32) -> Result<Option<u64>, &'static str> {
    let mut i = 0;
    let mut result = None;
    while i < buf.len() {
        let tag = read_varint(buf, &mut i).ok_or("Invalid protobuf tag")?;
        if tag >> 3 == 0 || tag > u32::MAX as u64 {
            return Err("Invalid protobuf field number");
        }
        let selected = tag >> 3 == field as u64;
        if selected && tag & 7 != 0 {
            return Err("Expected a varint field");
        }
        let n = match tag & 7 {
            0 => {
                let v = read_varint(buf, &mut i).ok_or("Truncated varint")?;
                if selected {
                    result = Some(v);
                }
                continue;
            }
            1 => 8,
            2 => usize::try_from(read_varint(buf, &mut i).ok_or("Missing length")?)
                .map_err(|_| "Field too large")?,
            5 => 4,
            _ => return Err("Unsupported wire type"),
        };
        i = i
            .checked_add(n)
            .filter(|&end| end <= buf.len())
            .ok_or("Truncated field")?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_round_trips() {
        for v in [0u64, 1, 127, 128, 300, 1 << 40] {
            let mut i = 0;
            assert_eq!(read_varint(&varint(v), &mut i), Some(v));
        }
    }

    #[test]
    fn field_is_found_behind_other_fields() {
        let mut body = pb_string(3, "abc");
        body.extend(pb_varint(1, 7));
        body.extend(pb_varint(2, 9));
        assert_eq!(varint_field(&body, 2), Some(9));
        assert_eq!(varint_field(&body, 1), Some(7));
        assert_eq!(varint_field(&body, 4), None);
    }

    #[test]
    fn garbage_yields_nothing() {
        assert_eq!(varint_field(&[0xFF, 0xFF], 1), None);
    }
}
