//! Reconstruct complete, immutable output bytes from a bounded change list.
use super::{assets, VerifiedAsset};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

pub(super) const NAME: &str = "runtime-delta.bin";
pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAGIC: &[u8] = b"BMWDELTA1";
const MAX_RANGES: usize = 65_536;

fn take<'a>(input: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    let (value, rest) = input.split_at_checked(len)?;
    *input = rest;
    Some(value)
}

fn number(input: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(take(input, 4)?.try_into().ok()?) as usize)
}

pub(super) fn reconstruct(
    input: &[u8],
    expected: &[VerifiedAsset; 3],
    mut load: impl FnMut(&[u8; 32]) -> Option<Cow<'static, [u8]>>,
) -> Option<[Cow<'static, [u8]>; 3]> {
    if input.len() > MAX_BYTES {
        return None;
    }
    let mut input = input.strip_prefix(MAGIC)?;
    let [mut controller, mut launcher, mut adapter] = [Vec::new(), Vec::new(), Vec::new()];
    for (asset, output) in expected
        .iter()
        .zip([&mut controller, &mut launcher, &mut adapter])
    {
        let digest: &[u8; 32] = take(&mut input, 32)?.try_into().ok()?;
        let length = number(&mut input)?;
        let count = number(&mut input)?;
        if length != asset.size
            || !(2..=assets::MAX_RUNTIME_FILE).contains(&length)
            || count > MAX_RANGES
        {
            return None;
        }
        let base = load(digest)?;
        if base.len() > assets::MAX_RUNTIME_FILE || Sha256::digest(&base)[..] != digest[..] {
            return None;
        }
        output.extend_from_slice(&base[..base.len().min(length)]);
        output.resize(length, 0);
        let mut previous_end = 0;
        for _ in 0..count {
            let offset = number(&mut input)?;
            let length = number(&mut input)?;
            let end = offset.checked_add(length)?;
            if length == 0 || offset < previous_end {
                return None;
            }
            output
                .get_mut(offset..end)?
                .copy_from_slice(take(&mut input, length)?);
            previous_end = end;
        }
        if !output.starts_with(b"MZ") || !asset.matches(output) {
            return None;
        }
    }
    input
        .is_empty()
        .then(|| [controller, launcher, adapter].map(Cow::Owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &[u8] = b"MZ base content";
    const TARGET: &[u8] = b"MZ test content!";

    fn fixture() -> (Vec<u8>, [VerifiedAsset; 3]) {
        let mut bytes = MAGIC.to_vec();
        for _ in 0..3 {
            bytes.extend_from_slice(&Sha256::digest(BASE));
            bytes.extend_from_slice(&(TARGET.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&2_u32.to_le_bytes());
            for (offset, literal) in [(3_u32, &b"test"[..]), (15, &b"!"[..])] {
                bytes.extend_from_slice(&offset.to_le_bytes());
                bytes.extend_from_slice(&(literal.len() as u32).to_le_bytes());
                bytes.extend_from_slice(literal);
            }
        }
        let expected = [(); 3].map(|()| VerifiedAsset {
            url: String::new(),
            size: TARGET.len(),
            sha256: assets::sha256(TARGET),
        });
        (bytes, expected)
    }

    #[test]
    fn applies_literal_ranges_and_zero_extension_without_changing_the_base() {
        let (bytes, expected) = fixture();
        let files = reconstruct(&bytes, &expected, |_| Some(Cow::Borrowed(BASE))).unwrap();
        assert_eq!(
            files.map(|file| file.into_owned()),
            [(); 3].map(|()| TARGET.to_vec())
        );
    }

    #[test]
    fn rejects_bad_base_output_overlap_truncation_and_trailing_bytes() {
        let (bytes, expected) = fixture();
        let load = |_: &[u8; 32]| Some(Cow::Borrowed(BASE));
        assert!(reconstruct(&bytes, &expected, |_| None).is_none());
        assert!(reconstruct(&bytes, &expected, |_| Some(Cow::Borrowed(b"MZ wrong"))).is_none());
        assert!(reconstruct(&bytes[..bytes.len() - 1], &expected, load).is_none());
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(reconstruct(&trailing, &expected, load).is_none());
        let mut overlap = bytes.clone();
        let second_range = MAGIC.len() + 40 + 12;
        overlap[second_range..second_range + 4].copy_from_slice(&6_u32.to_le_bytes());
        assert!(reconstruct(&overlap, &expected, load).is_none());
        let mut tampered = bytes;
        tampered[MAGIC.len() + 48] = b'X';
        assert!(reconstruct(&tampered, &expected, load).is_none());
    }
}
