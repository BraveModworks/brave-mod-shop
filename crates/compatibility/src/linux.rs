//! Identity of a Linux Brave executable, read from file bytes only.
//!
//! Linux packages keep no version folder next to the program, and asking the
//! program itself would launch it. The build string is a constant in the
//! read-only data, beside the Chromium version it was built from.
use crate::{hex_upper, read_range, u16_at, u32_at, ProbeError, MAX_IMAGE};
use std::{
    collections::BTreeSet,
    fs::OpenOptions,
    io::{Read, Seek},
    path::Path,
};

const X86_64: u16 = 62;
const AARCH64: u16 = 183;
const SECTION_SIZE: usize = 64;
const MAX_SECTIONS: usize = 256;
const MAX_NAMES: usize = 64 * 1024;
const MAX_NOTE: usize = 4096;
const MAX_RODATA: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxImage {
    /// `x64` or `arm64`, as in the platform ID `linux-x64`.
    pub arch: &'static str,
    /// GNU build ID, the identity Brave's published symbols are filed under.
    pub build_id: String,
    /// Full build as Windows reports it, e.g. `159.1.101.68`.
    pub brave: String,
    pub chromium: String,
}

struct Section {
    name: usize,
    kind: u32,
    offset: u64,
    size: usize,
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("bounded field"))
}

fn sections(
    reader: &mut (impl Read + Seek),
    size: u64,
) -> Result<(u16, Vec<Section>, Vec<u8>), ProbeError> {
    if size > MAX_IMAGE {
        return Err(ProbeError::Invalid("image exceeds inspection size limit"));
    }
    let header = read_range(reader, size, 0, 64)?;
    // 64-bit, little-endian ELF.
    if header[..6] != *b"\x7fELF\x02\x01" {
        return Err(ProbeError::Invalid("not a 64-bit ELF image"));
    }
    let machine = u16_at(&header, 18);
    let count = u16_at(&header, 60) as usize;
    let names = u16_at(&header, 62) as usize;
    if u16_at(&header, 58) as usize != SECTION_SIZE
        || !(1..=MAX_SECTIONS).contains(&count)
        || names >= count
    {
        return Err(ProbeError::Invalid("invalid ELF section table"));
    }
    let table = read_range(reader, size, u64_at(&header, 40), count * SECTION_SIZE)?;
    let sections: Vec<_> = table
        .as_chunks::<SECTION_SIZE>()
        .0
        .iter()
        .map(|entry| Section {
            name: u32_at(entry, 0) as usize,
            kind: u32_at(entry, 4),
            offset: u64_at(entry, 24),
            size: usize::try_from(u64_at(entry, 32)).unwrap_or(usize::MAX),
        })
        .collect();
    let strings = &sections[names];
    if strings.size > MAX_NAMES {
        return Err(ProbeError::Invalid("invalid ELF section names"));
    }
    let strings = read_range(reader, size, strings.offset, strings.size)?;
    Ok((machine, sections, strings))
}

fn is_named(section: &Section, strings: &[u8], name: &[u8]) -> bool {
    strings.get(section.name..).is_some_and(|rest| {
        rest.strip_prefix(name)
            .is_some_and(|end| end.first() == Some(&0))
    })
}

fn build_id(note: &[u8]) -> Result<String, ProbeError> {
    // One note: name size 4, digest size, type NT_GNU_BUILD_ID, "GNU\0", digest.
    let length = if note.len() >= 16 {
        u32_at(note, 4) as usize
    } else {
        0
    };
    if !(16..=64).contains(&length)
        || note.len() != 16 + length
        || u32_at(note, 0) != 4
        || u32_at(note, 8) != 3
        || note[12..16] != *b"GNU\0"
    {
        return Err(ProbeError::Invalid("invalid GNU build ID"));
    }
    Ok(hex_upper(&note[16..]).to_ascii_lowercase())
}

fn four_parts(text: &[u8]) -> Option<[u32; 4]> {
    if !(7..=24).contains(&text.len()) {
        return None;
    }
    let text = std::str::from_utf8(text).ok()?;
    let mut parts = text.split('.').map(|part| {
        let plain = !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'));
        plain.then(|| part.parse::<u32>().ok()).flatten()
    });
    let version = [
        parts.next()??,
        parts.next()??,
        parts.next()??,
        parts.next()??,
    ];
    parts.next().is_none().then_some(version)
}

/// The Brave build shares its first number with Chromium's `major.0.build.patch`.
/// A Chromium build number is above 255, so an IPv4 constant can't pass for one.
fn versions(rodata: &[u8]) -> Result<(String, String), ProbeError> {
    let found: BTreeSet<_> = rodata.split(|&b| b == 0).filter_map(four_parts).collect();
    let mut pairs = found
        .iter()
        .filter(|v| v[1] == 0 && v[2] > 255)
        .flat_map(|chromium| {
            found
                .iter()
                .filter(|v| v[0] == chromium[0] && v[1] == 1)
                .map(move |brave| (*brave, *chromium))
        });
    let (brave, chromium) = pairs
        .next()
        .ok_or(ProbeError::Invalid("missing Brave build string"))?;
    if pairs.next().is_some() {
        return Err(ProbeError::Invalid("ambiguous Brave build string"));
    }
    let text = |v: [u32; 4]| format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3]);
    Ok((text(brave), text(chromium)))
}

/// Parse only bounded ELF headers, the build ID note and read-only data.
/// Never maps or executes an image.
pub fn read_linux_image(
    reader: &mut (impl Read + Seek),
    size: u64,
) -> Result<LinuxImage, ProbeError> {
    let (machine, sections, strings) = sections(reader, size)?;
    let arch = match machine {
        X86_64 => "x64",
        AARCH64 => "arm64",
        other => return Err(ProbeError::UnsupportedMachine(other)),
    };
    let mut read = |name: &[u8], kind: u32, limit: usize| {
        let mut matching = sections
            .iter()
            .filter(|s| s.kind == kind && is_named(s, &strings, name));
        let (Some(section), None) = (matching.next(), matching.next()) else {
            return Err(ProbeError::Invalid("missing or repeated ELF section"));
        };
        if section.size > limit {
            return Err(ProbeError::Invalid("ELF section exceeds size limit"));
        }
        read_range(reader, size, section.offset, section.size)
    };
    let build_id = build_id(&read(b".note.gnu.build-id", 7, MAX_NOTE)?)?;
    let (brave, chromium) = versions(&read(b".rodata", 1, MAX_RODATA)?)?;
    Ok(LinuxImage {
        arch,
        build_id,
        brave,
        chromium,
    })
}

/// Open an explicitly supplied regular file for reading only.
pub fn inspect_linux_file(path: &Path) -> Result<LinuxImage, ProbeError> {
    let mut file = OpenOptions::new().read(true).open(path)?;
    let info = file.metadata()?;
    if !info.is_file() {
        return Err(ProbeError::Invalid("expected a regular file"));
    }
    read_linux_image(&mut file, info.len())
}
