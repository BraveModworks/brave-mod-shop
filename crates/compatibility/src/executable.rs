//! Executable section layout for exact, pre-hook PE32+ measurements.
use crate::{map_rva, read_pe_headers, read_range, u32_at, ProbeError, MAX_IMAGE};
use std::io::{Read, Seek};

const EXECUTABLE: u32 = 0x2000_0000;
const WRITABLE: u32 = 0x8000_0000;
const MAX_RELOC_BYTES: usize = 16 * 1024 * 1024;
const DIR64: u16 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutableSection {
    pub rva: u32,
    pub mapped_size: u32,
    pub file_offset: u32,
    pub file_size: u32,
}

/// Read the nonwritable executable sections and refuse loader relocations
/// that would prevent a direct byte comparison against the protected file.
pub fn read_executable_layout(
    reader: &mut (impl Read + Seek),
    file_size: u64,
) -> Result<Vec<ExecutableSection>, ProbeError> {
    let pe = read_pe_headers(reader, file_size)?;
    let size_of_image = u32_at(&pe.optional, 56);
    if size_of_image == 0 || u64::from(size_of_image) > MAX_IMAGE {
        return Err(ProbeError::Invalid("invalid mapped image size"));
    }

    let mut executable = Vec::new();
    for section in pe.sections.as_chunks::<40>().0 {
        let flags = u32_at(section, 36);
        if flags & EXECUTABLE == 0 {
            continue;
        }
        let file_size = u32_at(section, 16);
        let section = ExecutableSection {
            rva: u32_at(section, 12),
            mapped_size: u32_at(section, 8).max(file_size),
            file_offset: u32_at(section, 20),
            file_size,
        };
        if flags & WRITABLE != 0
            || section.rva == 0
            || section.file_size == 0
            || section.file_offset == 0
            || section.mapped_size > size_of_image.saturating_sub(section.rva)
        {
            return Err(ProbeError::Invalid("unsupported executable section layout"));
        }
        executable.push(section);
    }
    executable.sort_unstable_by_key(|section| section.rva);
    if executable.is_empty()
        || executable
            .windows(2)
            .any(|pair| pair[0].rva + pair[0].mapped_size > pair[1].rva)
    {
        return Err(ProbeError::Invalid(
            "missing or overlapping executable sections",
        ));
    }
    if executable
        .iter()
        .any(|section| u64::from(section.file_offset) + u64::from(section.file_size) > file_size)
    {
        return Err(ProbeError::Invalid(
            "executable section extends beyond image file",
        ));
    }
    if u32_at(&pe.optional, 108) > 5 {
        let reloc_rva = u32_at(&pe.optional, 152);
        let reloc_size = u32_at(&pe.optional, 156) as usize;
        if reloc_rva != 0 || reloc_size != 0 {
            if reloc_rva == 0 || !(8..=MAX_RELOC_BYTES).contains(&reloc_size) {
                return Err(ProbeError::Invalid("invalid base relocation directory"));
            }
            let offset = map_rva(&pe.sections, reloc_rva, reloc_size)?;
            let relocations = read_range(reader, file_size, offset, reloc_size)?;
            require_code_without_relocations(&relocations, &executable, size_of_image)?;
        }
    }
    Ok(executable)
}

fn require_code_without_relocations(
    mut table: &[u8],
    executable: &[ExecutableSection],
    image_size: u32,
) -> Result<(), ProbeError> {
    while !table.is_empty() {
        if table.len() < 8 {
            return Err(ProbeError::Invalid("truncated base relocation block"));
        }
        let page = u32_at(table, 0);
        let size = u32_at(table, 4) as usize;
        if !page.is_multiple_of(4096) || size < 8 || size > table.len() || !size.is_multiple_of(4) {
            return Err(ProbeError::Invalid("malformed base relocation block"));
        }
        for word in table[8..size].as_chunks::<2>().0 {
            let value = u16::from_le_bytes(*word);
            let kind = value >> 12;
            if kind == 0 {
                continue;
            }
            let target = u64::from(page) + u64::from(value & 0x0fff);
            if kind != DIR64 || target + 8 > u64::from(image_size) {
                return Err(ProbeError::Invalid("unsupported x64 relocation"));
            }
            if executable.iter().any(|section| {
                target < u64::from(section.rva + section.mapped_size)
                    && target + 8 > u64::from(section.rva)
            }) {
                return Err(ProbeError::Invalid(
                    "executable section contains a base relocation",
                ));
            }
        }
        table = &table[size..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_executable_relocation_even_when_it_starts_before_the_section() {
        let section = ExecutableSection {
            rva: 0x2000,
            mapped_size: 0x400,
            file_offset: 0x100,
            file_size: 0x400,
        };
        let mut table = [0; 12];
        table[..4].copy_from_slice(&0x1000u32.to_le_bytes());
        table[4..8].copy_from_slice(&12u32.to_le_bytes());
        table[8..10].copy_from_slice(&0xaffcu16.to_le_bytes());
        assert!(require_code_without_relocations(&table, &[section], 0x5000).is_err());
        table[8..10].copy_from_slice(&0xa020u16.to_le_bytes());
        assert!(require_code_without_relocations(&table, &[section], 0x5000).is_ok());
    }
}
