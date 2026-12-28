// Opening a split index can freshen a shared base even with optional locks
// disabled. Check gitformat-index framing before asking Git about the index.
// Object IDs and checksums are opaque here. The caller pins the object format.
pub(super) fn standalone(data: &[u8], hash_len: usize) -> bool {
    matches!(hash_len, 20 | 32) && framing(data, hash_len).is_some()
}

fn framing(data: &[u8], hash_len: usize) -> Option<()> {
    let body = data.get(..data.len().checked_sub(hash_len)?)?;
    let mut input = body.strip_prefix(b"DIRC")?;
    let version = word(&mut input)?;
    let count = word(&mut input)?;
    if !(2..=4).contains(&version) {
        return None;
    }

    let entries = input;
    block(&mut input, version, hash_len, count, 0)?;
    let extension_start = body.len() - input.len();
    let mut table = None;
    let mut footer = None;
    while !input.is_empty() {
        let signature = input.split_off(..4)?;
        let size = word(&mut input)?;
        let mut value = input.split_off(..size)?;
        // Unknown mandatory extensions (including sparse directories) need
        // semantics we cannot prove. Never search inside a path or payload.
        if !signature[0].is_ascii_uppercase() || signature.eq_ignore_ascii_case(b"link") {
            return None;
        }
        match signature {
            b"EOIE" => {
                if !input.is_empty() || size != 4 + hash_len || word(&mut value)? != extension_start
                {
                    return None;
                }
                footer = Some(size);
            }
            b"IEOT" => {
                if table.is_some() {
                    return None;
                }
                table = Some(value);
            }
            _ => {}
        }
    }

    // Threaded readers can locate EOIE backwards, even inside an otherwise
    // opaque extension. Account for readers probing the fixed SHA-1 footer
    // size in SHA-256 repositories as well as the repository's actual width.
    for size in [24, 4 + hash_len] {
        if let Some(offset) = body.len().checked_sub(8 + size) {
            if let Some(mut tail) = body[offset..].strip_prefix(b"EOIE") {
                if word(&mut tail)? == size && footer != Some(size) {
                    return None;
                }
            }
        }
    }

    if let Some(mut offsets) = table {
        if word(&mut offsets)? != 1 || offsets.is_empty() {
            return None;
        }
        // A second linear pass proves every parallel block boundary without
        // allocating an offset array from the untrusted entry count.
        let mut cursor = entries;
        let mut remaining = count;
        let mut previous = 0;
        while !offsets.is_empty() {
            let offset = word(&mut offsets)?;
            let length = word(&mut offsets)?;
            if offset != body.len() - cursor.len() || length == 0 {
                return None;
            }
            remaining = remaining.checked_sub(length)?;
            previous = block(&mut cursor, version, hash_len, length, previous)?;
        }
        if remaining != 0 || body.len() - cursor.len() != extension_start {
            return None;
        }
    }
    Some(())
}

fn block(
    input: &mut &[u8],
    version: usize,
    hash_len: usize,
    count: usize,
    mut previous: usize,
) -> Option<usize> {
    for i in 0..count {
        let start = input.len();
        input.split_off(..40 + hash_len)?;
        let flags = short(input)?;
        if flags & 0x4000 != 0 && (version == 2 || short(input)? & !0x6000 != 0) {
            return None;
        }

        let prefix = if version == 4 {
            previous.checked_sub(strip_length(input)?)?
        } else {
            0
        };
        // A v4 block must also be decodable in a thread without its predecessor.
        if i == 0 && prefix != 0 {
            return None;
        }
        let suffix = input.iter().position(|&byte| byte == 0)?;
        input.split_off(..suffix)?;
        let length = prefix.checked_add(suffix)?;
        if length == 0 || length.min(0xfff) != usize::from(flags & 0xfff) {
            return None;
        }
        let padding = if version == 4 {
            1
        } else {
            8 - (start - input.len()) % 8
        };
        if input.split_off(..padding)?.iter().any(|&byte| byte != 0) {
            return None;
        }
        previous = length;
    }
    Some(previous)
}

// v4 uses the biased OFS_DELTA offset encoding, not a little-endian varint.
fn strip_length(input: &mut &[u8]) -> Option<usize> {
    let mut value = 0usize;
    loop {
        let byte = *input.split_off_first()?;
        value = value
            .checked_mul(128)?
            .checked_add(usize::from(byte & 127))?;
        if byte & 128 == 0 {
            return Some(value);
        }
        value = value.checked_add(1)?;
    }
}

fn word(input: &mut &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(input.split_off(..4)?.try_into().ok()?) as usize)
}

fn short(input: &mut &[u8]) -> Option<u16> {
    Some(u16::from_be_bytes(input.split_off(..2)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(version: u32, count: u32) -> Vec<u8> {
        let mut data = b"DIRC".to_vec();
        data.extend(version.to_be_bytes());
        data.extend(count.to_be_bytes());
        data
    }

    fn entry(data: &mut Vec<u8>, width: usize, flags: u16, name: &[u8]) {
        let start = data.len();
        data.extend([0; 40]);
        data.extend(b"link");
        data.extend(vec![0; width - 4]);
        data.extend(flags.to_be_bytes());
        data.extend(name);
        data.push(0);
        if data[7] != 4 {
            data.resize(start + (data.len() - start).next_multiple_of(8), 0);
        }
    }

    fn extension(data: &mut Vec<u8>, name: &[u8; 4], value: &[u8]) {
        data.extend(name);
        data.extend((value.len() as u32).to_be_bytes());
        data.extend(value);
    }

    fn accepted(mut data: Vec<u8>, width: usize) -> bool {
        data.extend(vec![0; width]);
        standalone(&data, width)
    }

    #[test]
    fn standalone_index_framing_checks_header_counts_and_trailer() {
        for width in [20, 32] {
            for version in 2..=4 {
                assert!(accepted(header(version, 0), width));
            }
            assert!(!accepted(header(1, 0), width));
            assert!(!accepted(header(5, 0), width));
            assert!(!accepted(header(2, u32::MAX), width));
            let mut data = header(2, 1);
            entry(&mut data, width, 1, b"a");
            data.extend(vec![0; width]);
            for len in 0..data.len() {
                assert!(!standalone(&data[..len], width));
            }
            assert!(!standalone(&data, 16));
            assert!(!standalone(&data, 52 - width));
            data[0] = b'X';
            assert!(!standalone(&data, width));
        }
    }

    #[test]
    fn only_extension_boundaries_have_link_semantics() {
        for width in [20, 32] {
            let mut data = header(2, 2);
            entry(&mut data, width, 7, b"\xff/link\n");
            entry(&mut data, width, 0xfff, &[b'x'; 4100]);
            extension(&mut data, b"TEST", b"link\0\0\0\0");
            assert!(accepted(data.clone(), width));
            for signature in [b"link", b"LINK", b"Link", b"sdir", b"reqd"] {
                let mut split = data.clone();
                extension(&mut split, signature, &vec![0; width]);
                assert!(!accepted(split, width));
            }
            data.extend(b"TREE");
            data.extend(u32::MAX.to_be_bytes());
            assert!(!accepted(data, width));
        }
    }

    #[test]
    fn extended_flags_name_lengths_and_padding_must_agree() {
        for (version, flags, name, expected) in [
            (2, 0x4001, &b"\x20\0a"[..], false),
            (3, 0x4001, b"\x20\0a", true),
            (3, 0x4001, b"\x40\0a", true),
            (3, 0x4001, b"\x80\0a", false),
            (3, 0x4001, b"\0\x01a", false),
            (2, 0, b"", false),
            (2, 2, b"a", false),
            (2, 0xfff, b"a", false),
            (2, 2, b"ab", true),
            (2, 2, b"ab\0x", false),
        ] {
            let mut data = header(version, 1);
            entry(&mut data, 20, flags, name);
            assert_eq!(accepted(data, 20), expected);
        }
    }

    #[test]
    fn compressed_paths_use_raw_lengths_and_biased_strip_counts() {
        let mut data = header(4, 2);
        let mut first = vec![0];
        first.extend([b'a'; 129]);
        entry(&mut data, 20, 129, &first);
        for (name, expected) in [
            (&b"\x80\0b"[..], true),
            (b"\x80\x01b", false),
            (b"\x80\x02b", false),
            (&[0xff; 20], false),
        ] {
            let mut test = data.clone();
            entry(&mut test, 20, 2, name);
            assert_eq!(accepted(test, 20), expected);
        }
        let mut first = header(4, 1);
        entry(&mut first, 20, 1, b"\x01a");
        assert!(!accepted(first, 20));
    }

    #[test]
    fn threaded_entry_and_extension_offsets_must_agree_with_sequential_read() {
        for width in [20, 32] {
            let mut data = header(4, 2);
            entry(&mut data, width, 1, b"\0a");
            let second = data.len() as u32;
            entry(&mut data, width, 1, b"\x01b");
            let end = data.len() as u32;
            let table: Vec<u8> = [1, 12, 1, second, 1]
                .into_iter()
                .flat_map(u32::to_be_bytes)
                .collect();
            extension(&mut data, b"IEOT", &table);
            let mut footer = end.to_be_bytes().to_vec();
            footer.extend(vec![0; width]);
            extension(&mut data, b"EOIE", &footer);
            assert!(accepted(data.clone(), width));
            for field in [0, 4, 8, 12, 16, table.len() + 8] {
                let mut bad = data.clone();
                bad[end as usize + 8 + field + 3] ^= 1;
                assert!(!accepted(bad, width));
            }
            extension(&mut data, b"TEST", &[]);
            assert!(!accepted(data, width));
        }
    }

    #[test]
    fn backwards_footer_probe_cannot_redirect_into_an_opaque_payload() {
        for (width, footer_width) in [(20, 20), (32, 32), (32, 20)] {
            let mut data = header(2, 0);
            let mut payload = Vec::new();
            extension(&mut payload, b"link", &[0; 20]);
            let mut footer = 20u32.to_be_bytes().to_vec();
            footer.extend(vec![0; footer_width]);
            extension(&mut payload, b"EOIE", &footer);
            extension(&mut data, b"TEST", &payload);
            assert!(!accepted(data, width));
        }
    }
}
