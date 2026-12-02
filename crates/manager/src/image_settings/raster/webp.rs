use super::{bounded_dimensions, fail, Result};

pub(super) fn check_still_container(source: &[u8]) -> Result<()> {
    let invalid = || fail("invalid WebP container");
    let (header, mut remaining) = source.split_first_chunk::<12>().ok_or_else(invalid)?;
    let [b'R', b'I', b'F', b'F', a, b, c, d, b'W', b'E', b'B', b'P'] = *header else {
        return Err(invalid());
    };
    if u64::from(u32::from_le_bytes([a, b, c, d])) != (source.len() - 8) as u64 {
        return Err(invalid());
    }

    while !remaining.is_empty() {
        let (header, rest) = remaining.split_first_chunk::<8>().ok_or_else(invalid)?;
        let [tag @ .., a, b, c, d] = *header;
        let size = usize::try_from(u32::from_le_bytes([a, b, c, d])).map_err(|_| invalid())?;
        let (payload, rest) = rest.split_at_checked(size).ok_or_else(invalid)?;
        remaining = rest.get(size % 2..).ok_or_else(invalid)?;
        match &tag {
            b"ANIM" | b"ANMF" => return Err(fail("animated WebP images are not supported")),
            b"VP8 " => check_lossy_dimensions(payload)?,
            _ => {}
        }
    }

    Ok(())
}

// Check coded dimensions before the decoder allocates frame buffers.
fn check_lossy_dimensions(payload: &[u8]) -> Result<()> {
    let (header, _) = payload
        .split_first_chunk::<10>()
        .ok_or_else(|| fail("invalid lossy WebP frame"))?;
    let [.., width_low, width_high, height_low, height_high] = *header;
    let width = u16::from_le_bytes([width_low, width_high]) & 0x3fff;
    let height = u16::from_le_bytes([height_low, height_high]) & 0x3fff;
    if !bounded_dimensions(u32::from(width), u32::from(height)) {
        return Err(fail("image exceeds pixel limit"));
    }
    Ok(())
}
