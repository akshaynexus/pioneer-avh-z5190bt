// SPDX-License-Identifier: GPL-2.0-only
// Recover the symbol table embedded in the stock 3.14.19 ARM image, so
// references can name functions instead of repeating raw offsets.
pub fn read(image: &[u8]) -> Vec<(u32, String)> {
    let u16at = |o: usize| u16::from_le_bytes(image[o..o + 2].try_into().unwrap()) as usize;
    let u32at = |o: usize| u32::from_le_bytes(image[o..o + 4].try_into().unwrap());
    // kallsyms_token_index: 256 strictly rising 16-bit offsets from zero.
    let index = (0..image.len() - 512)
        .step_by(4)
        .find(|&o| {
            u16at(o) == 0
                && (1..256).all(|i| {
                    let (a, b) = (u16at(o + 2 * i - 2), u16at(o + 2 * i));
                    a < b && b <= a + 64
                })
                && u16at(o + 510) > 500
        })
        .expect("no kallsyms token index");
    let offsets: Vec<usize> = (0..256).map(|i| u16at(index + 2 * i)).collect();
    let table = (1..4096)
        .map(|back| index - back)
        .find(|&s| s % 4 == 0 && (1..256).all(|i| image[s + offsets[i] - 1] == 0))
        .expect("no kallsyms token table");
    let tokens: Vec<&[u8]> = offsets
        .iter()
        .map(|&o| {
            let s = &image[table + o..];
            &s[..s.iter().position(|&b| b == 0).unwrap()]
        })
        .collect();
    // kallsyms_markers ends just before the token table.
    let mut markers = table - 4;
    while u32at(markers) == 0 {
        markers -= 4;
    }
    while u32at(markers) != 0 && u32at(markers - 4) < u32at(markers) {
        markers -= 4;
    }
    let mut marks = 1;
    while markers + 4 * marks < table && u32at(markers + 4 * marks) > u32at(markers + 4 * marks - 4) {
        marks += 1;
    }
    // kallsyms_num_syms precedes the names; marker n is the offset of name 256n.
    let mut at = markers - 16;
    loop {
        let count = u32at(at) as usize;
        if count > (marks - 1) * 256 && count <= marks * 256 {
            let mut names = at + 4;
            while image[names] == 0 {
                names += 1;
            }
            let mut q = names;
            let mut out = Vec::with_capacity(count);
            let ok = (0..count).all(|i| {
                if i % 256 == 0 && u32at(markers + 4 * (i / 256)) as usize != q - names {
                    return false;
                }
                let len = image[q] as usize;
                if len == 0 || q + len >= markers {
                    return false;
                }
                let s: Vec<u8> = image[q + 1..q + 1 + len]
                    .iter()
                    .flat_map(|&t| tokens[t as usize].iter().copied())
                    .collect();
                // The first byte is the nm type letter.
                out.push(String::from_utf8_lossy(&s[1..]).into_owned());
                q += len + 1;
                true
            });
            if ok {
                let mut end = at;
                while u32at(end - 4) == 0 {
                    end -= 4;
                }
                let first = end - 4 * count;
                return out
                    .into_iter()
                    .enumerate()
                    .map(|(i, n)| (u32at(first + 4 * i), n))
                    .collect();
            }
        }
        at -= 4;
        assert!(at > 0x1000, "no kallsyms names");
    }
}
