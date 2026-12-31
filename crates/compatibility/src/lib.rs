//! Read-only identity inspection. Reference recognition is never an activation grant.
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

mod executable;
mod linux;
pub use executable::{read_executable_layout, ExecutableSection};
pub use linux::{inspect_linux_file, read_linux_image, LinuxImage};

const AMD64: u16 = 0x8664;
const MAX_IMAGE: u64 = 2 * 1024 * 1024 * 1024;
const DEBUG_ENTRY_SIZE: usize = 28;
const MAX_DEBUG_ENTRIES: usize = 256;
const MAX_CODEVIEW_SIZE: usize = 65_536;

#[derive(Debug)]
pub enum ProbeError {
    Io(io::Error),
    Invalid(&'static str),
    UnsupportedMachine(u16),
    ChangedDuringRead,
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Invalid(reason) => write!(f, "Invalid image: {reason}"),
            Self::UnsupportedMachine(m) => write!(f, "Unsupported image machine: {m:#06x}"),
            Self::ChangedDuringRead => write!(f, "Image changed during inspection"),
        }
    }
}
impl std::error::Error for ProbeError {}
impl From<io::Error> for ProbeError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeView {
    pub machine: u16,
    pub pdb: String,
    pub guid: String,
    pub age: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageIdentity {
    pub codeview: CodeView,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceStatus {
    ExactReference,
    ChangedReference,
    Unknown,
}

impl ReferenceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExactReference => "exact-reference",
            Self::ChangedReference => "changed-reference",
            Self::Unknown => "unknown",
        }
    }
}

/// Immutable diagnostic reference for the isolated Windows x64 preview.
/// This is not an approved adapter, a signature check, or a launch permission.
pub const REFERENCE_VERSION: &str = "158.1.100.59";
pub const REFERENCE_GUID: &str = "6949C5EB8447DE9A4C4C44205044422E";
pub const REFERENCE_SHA256: &str =
    "137847B292FF14F2223C20E75FBE82C4C01489F0EBF2E99A9EBD2E8590941E0B";
pub const REFERENCE_SIZE: u64 = 338_611_792;

pub fn recognize_reference(image: &ImageIdentity) -> ReferenceStatus {
    let cv = &image.codeview;
    if cv.machine != AMD64 || cv.pdb != "chrome.dll.pdb" || cv.guid != REFERENCE_GUID || cv.age != 1
    {
        ReferenceStatus::Unknown
    } else if image.size != REFERENCE_SIZE || image.sha256 != REFERENCE_SHA256 {
        ReferenceStatus::ChangedReference
    } else {
        ReferenceStatus::ExactReference
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("bounded field"))
}

fn read_range(
    reader: &mut (impl Read + Seek),
    size: u64,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>, ProbeError> {
    if offset > size || length as u64 > size - offset {
        return Err(ProbeError::Invalid("field extends outside file"));
    }
    // All callers bound length using fixed format limits before allocating.
    let mut bytes = vec![0; length];
    reader.seek(SeekFrom::Start(offset))?;
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn map_rva(sections: &[u8], rva: u32, length: usize) -> Result<u64, ProbeError> {
    let mut found = None;
    for s in sections.as_chunks::<40>().0 {
        let virtual_size = u32_at(s, 8) as u64;
        let va = u32_at(s, 12) as u64;
        let raw_size = u32_at(s, 16) as u64;
        let raw_start = u32_at(s, 20) as u64;
        if raw_start == 0 || raw_size == 0 {
            continue;
        }
        let mapped_size = if virtual_size > 0 {
            raw_size.min(virtual_size)
        } else {
            raw_size
        };
        let Some(delta) = (rva as u64).checked_sub(va) else {
            continue;
        };
        if mapped_size < length as u64 || delta > mapped_size - length as u64 {
            continue;
        }
        let offset = raw_start
            .checked_add(delta)
            .ok_or(ProbeError::Invalid("image RVA offset overflow"))?;
        if found.replace(offset).is_some() {
            return Err(ProbeError::Invalid("ambiguous image RVA"));
        }
    }
    found.ok_or(ProbeError::Invalid("image RVA not backed by file data"))
}

struct PeHeaders {
    characteristics: u16,
    optional: Vec<u8>,
    sections: Vec<u8>,
}

fn read_pe_headers(reader: &mut (impl Read + Seek), size: u64) -> Result<PeHeaders, ProbeError> {
    if size > MAX_IMAGE {
        return Err(ProbeError::Invalid("image exceeds inspection size limit"));
    }
    let dos = read_range(reader, size, 0, 64)?;
    if &dos[0..2] != b"MZ" {
        return Err(ProbeError::Invalid("not a PE image"));
    }
    let pe = u32_at(&dos, 60) as u64;
    if pe < 64 {
        return Err(ProbeError::Invalid("invalid PE header offset"));
    }
    let coff = read_range(reader, size, pe, 24)?;
    if &coff[..4] != b"PE\0\0" {
        return Err(ProbeError::Invalid("bad PE signature"));
    }
    let machine = u16_at(&coff, 4);
    if machine != AMD64 {
        return Err(ProbeError::UnsupportedMachine(machine));
    }
    let count = u16_at(&coff, 6) as usize;
    let opt_len = u16_at(&coff, 20) as usize;
    if !(1..=96).contains(&count) || !(168..=4096).contains(&opt_len) {
        return Err(ProbeError::Invalid("invalid PE header sizes"));
    }
    let optional = read_range(reader, size, pe + 24, opt_len)?;
    if u16_at(&optional, 0) != 0x20b {
        return Err(ProbeError::Invalid("expected PE32+ optional header"));
    }
    let sections = read_range(reader, size, pe + 24 + opt_len as u64, count * 40)?;
    Ok(PeHeaders {
        characteristics: u16_at(&coff, 22),
        optional,
        sections,
    })
}

/// Parse only the bounded PE and RSDS debug metadata. Never maps or executes an image.
pub fn read_codeview(reader: &mut (impl Read + Seek), size: u64) -> Result<CodeView, ProbeError> {
    let PeHeaders {
        characteristics,
        optional: opt,
        sections,
    } = read_pe_headers(reader, size)?;
    if characteristics & 0x2000 == 0 {
        return Err(ProbeError::Invalid("expected DLL image"));
    }
    if u32_at(&opt, 108) <= 6 {
        return Err(ProbeError::Invalid("expected PE32+ debug directory"));
    }
    let debug_rva = u32_at(&opt, 160);
    let debug_size = u32_at(&opt, 164) as usize;
    if debug_rva == 0
        || debug_size < DEBUG_ENTRY_SIZE
        || !debug_size.is_multiple_of(DEBUG_ENTRY_SIZE)
        || debug_size / DEBUG_ENTRY_SIZE > MAX_DEBUG_ENTRIES
    {
        return Err(ProbeError::Invalid("invalid debug directory"));
    }
    let debug_offset = map_rva(&sections, debug_rva, debug_size)?;
    let entries = read_range(reader, size, debug_offset, debug_size)?;
    let mut result = None;
    for entry in entries.as_chunks::<DEBUG_ENTRY_SIZE>().0 {
        if u32_at(entry, 12) != 2 {
            continue;
        }
        let len = u32_at(entry, 16) as usize;
        if !(4..=MAX_CODEVIEW_SIZE).contains(&len) {
            return Err(ProbeError::Invalid("invalid CodeView size"));
        }
        let rva = u32_at(entry, 20);
        let raw = u32_at(entry, 24) as u64;
        let offset = match (rva, raw) {
            (0, 0) => return Err(ProbeError::Invalid("missing CodeView location")),
            (0, raw) => raw,
            (rva, 0) => map_rva(&sections, rva, len)?,
            (rva, raw) => {
                if map_rva(&sections, rva, len)? != raw {
                    return Err(ProbeError::Invalid("CodeView locations disagree"));
                }
                raw
            }
        };
        let record = read_range(reader, size, offset, len)?;
        if &record[..4] != b"RSDS" {
            continue;
        }
        if len < 25 {
            return Err(ProbeError::Invalid("truncated RSDS record"));
        }
        let filename = &record[24..];
        let nul = filename
            .iter()
            .position(|&b| b == 0)
            .ok_or(ProbeError::Invalid("unterminated PDB name"))?;
        let basename = filename[..nul]
            .rsplit(|&b| b == b'\\' || b == b'/')
            .next()
            .unwrap_or_default();
        if basename.len() <= 4
            || basename.len() > 255
            || !basename
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(b))
            || !basename[basename.len() - 4..].eq_ignore_ascii_case(b".pdb")
        {
            return Err(ProbeError::Invalid("unexpected PDB basename"));
        }
        let age = u32_at(&record, 20);
        if age == 0 {
            return Err(ProbeError::Invalid("zero CodeView age"));
        }
        let guid = format!(
            "{:08X}{:04X}{:04X}{}",
            u32_at(&record, 4),
            u16_at(&record, 8),
            u16_at(&record, 10),
            hex_upper(&record[12..20])
        );
        let identity = CodeView {
            machine: AMD64,
            pdb: String::from_utf8(basename.to_vec())
                .map_err(|_| ProbeError::Invalid("non-ASCII PDB basename"))?,
            guid,
            age,
        };
        if result.replace(identity).is_some() {
            return Err(ProbeError::Invalid("multiple RSDS records"));
        }
    }
    result.ok_or(ProbeError::Invalid("missing RSDS record"))
}

fn hex_upper(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}

fn hash_image(reader: &mut (impl Read + Seek), size: u64) -> Result<String, ProbeError> {
    reader.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    let mut remaining = size;
    while remaining != 0 {
        let count = remaining.min(buffer.len() as u64) as usize;
        reader.read_exact(&mut buffer[..count])?;
        hash.update(&buffer[..count]);
        remaining -= count as u64;
    }
    if reader.read(&mut buffer[..1])? != 0 {
        return Err(ProbeError::ChangedDuringRead);
    }
    Ok(hex_upper(&hash.finalize()))
}

pub fn inspect_reader(
    reader: &mut (impl Read + Seek),
    size: u64,
) -> Result<ImageIdentity, ProbeError> {
    let codeview = read_codeview(reader, size)?;
    let sha256 = hash_image(reader, size)?;
    Ok(ImageIdentity {
        codeview,
        size,
        sha256,
    })
}

/// Open an explicitly supplied regular file for reading only.
/// On Windows deny concurrent write/delete sharing for the inspection handle.
/// A later activation must independently verify the actual mapped image.
pub fn inspect_file(path: &Path) -> Result<ImageIdentity, ProbeError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0x0000_0001); // FILE_SHARE_READ
    }
    let mut file = options.open(path)?;
    let before = file.metadata()?;
    if !before.is_file() {
        return Err(ProbeError::Invalid("expected a regular file"));
    }
    let result = inspect_reader(&mut file, before.len())?;
    let after = file.metadata()?;
    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Err(ProbeError::ChangedDuringRead);
    }
    Ok(result)
}
