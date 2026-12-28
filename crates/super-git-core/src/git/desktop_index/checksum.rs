//! Git may use cached stat data without checking the index trailer. Verify
//! the exact captured bytes before any status read, not a reopened path.

use sha2::{Digest, Sha256};

pub(super) fn valid(data: &[u8], width: usize) -> bool {
    if !matches!(width, 20 | 32) || data.len() < 12 + width {
        return false;
    }
    let (body, trailer) = data.split_at(data.len() - width);
    // index.skipHash deliberately stores zeros. It cannot prove that the
    // observed metadata still belongs to the file Git originally wrote.
    if trailer.iter().all(|&byte| byte == 0) {
        return false;
    }
    match width {
        20 => sha1_smol::Sha1::from(body).digest().bytes() == trailer,
        32 => Sha256::digest(body)[..] == *trailer,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_corruption_of_either_body_or_trailer_and_missing_integrity() {
        let body = b"DIRC\0\0\0\x02\0\0\0\0";
        for trailer in [
            sha1_smol::Sha1::from(body).digest().bytes().to_vec(),
            Sha256::digest(body).to_vec(),
        ] {
            let width = trailer.len();
            let mut index = body.to_vec();
            index.extend(trailer);
            assert!(valid(&index, width));
            assert!(!valid(&index, 52 - width));
            index[11] ^= 1;
            assert!(!valid(&index, width));
            index[11] ^= 1;
            index[12] ^= 1;
            assert!(!valid(&index, width));
            index[12..].fill(0);
            assert!(!valid(&index, width));
        }
        assert!(!valid(body, usize::MAX));
    }
}
