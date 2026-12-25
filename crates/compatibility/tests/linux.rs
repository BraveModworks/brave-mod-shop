use bms_compatibility::{read_linux_image, LinuxImage, ProbeError};
use std::io::Cursor;

const NOTE: u32 = 7;
const PROGBITS: u32 = 1;

fn note(digest: &[u8]) -> Vec<u8> {
    let mut note = Vec::new();
    for field in [4u32, digest.len() as u32, 3] {
        note.extend(field.to_le_bytes());
    }
    note.extend(b"GNU\0");
    note.extend(digest);
    note
}

/// Smallest ELF64 the reader accepts: header, section bodies, names, table.
fn elf(machine: u16, sections: &[(&str, u32, &[u8])]) -> Vec<u8> {
    let mut file = vec![0; 64];
    let mut names = vec![0];
    let mut table = vec![0; 64];
    let mut entry = |name: usize, kind: u32, offset: usize, size: usize| {
        let at = table.len();
        table.resize(at + 64, 0);
        table[at..at + 4].copy_from_slice(&(name as u32).to_le_bytes());
        table[at + 4..at + 8].copy_from_slice(&kind.to_le_bytes());
        table[at + 24..at + 32].copy_from_slice(&(offset as u64).to_le_bytes());
        table[at + 32..at + 40].copy_from_slice(&(size as u64).to_le_bytes());
    };
    for (name, kind, body) in sections {
        entry(names.len(), *kind, file.len(), body.len());
        names.extend(name.as_bytes());
        names.push(0);
        file.extend(*body);
    }
    entry(0, 3, file.len(), names.len());
    file.extend(&names);
    let offset = file.len() as u64;
    file.extend(&table);
    file[..6].copy_from_slice(b"\x7fELF\x02\x01");
    file[18..20].copy_from_slice(&machine.to_le_bytes());
    file[40..48].copy_from_slice(&offset.to_le_bytes());
    file[58..60].copy_from_slice(&64u16.to_le_bytes());
    file[60..62].copy_from_slice(&(sections.len() as u16 + 2).to_le_bytes());
    file[62..64].copy_from_slice(&(sections.len() as u16 + 1).to_le_bytes());
    file
}

fn read(file: &[u8]) -> Result<LinuxImage, ProbeError> {
    read_linux_image(&mut Cursor::new(file), file.len() as u64)
}

fn with_rodata(rodata: &[u8]) -> Result<LinuxImage, ProbeError> {
    let id = note(&[0xab; 20]);
    read(&elf(
        62,
        &[
            (".note.gnu.build-id", NOTE, &id),
            (".rodata", PROGBITS, rodata),
        ],
    ))
}

#[test]
fn reads_the_build_beside_addresses_and_other_versions() {
    let image = with_rodata(
        b"text\x00127.0.0.1\x00159.1.101.68\x00185.228.168.9\x00159.0.8154.113\x00159.1.101.68\x00159.2.3.4\x001.2.3\0",
    )
    .unwrap();
    assert_eq!(image.arch, "x64");
    assert_eq!(image.build_id, "ab".repeat(20));
    assert_eq!(image.brave, "159.1.101.68");
    assert_eq!(image.chromium, "159.0.8154.113");
}

#[test]
fn refuses_missing_ambiguous_and_foreign_builds() {
    for rodata in [
        &b""[..],
        b"159.1.101.68\0",                                  // no Chromium version
        b"159.0.8154.113\0",                                // plain Chromium
        b"158.1.101.68\x00159.0.8154.113\0",                // another major
        b"159.1.101.68\x00159.0.0.1\0",                     // an address, not Chromium
        b"159.1.101.68\x00159.1.102.1\x00159.0.8154.113\0", // two builds
        b"v159.1.101.68\x00159.1.101.068\x00159.0.8154.113\0", // not plain build strings
    ] {
        assert!(with_rodata(rodata).is_err());
    }
}

#[test]
fn refuses_damaged_images() {
    let id = note(&[1; 20]);
    let rodata = b"159.1.101.68\x00159.0.8154.113\0";
    let good = elf(
        183,
        &[
            (".note.gnu.build-id", NOTE, &id),
            (".rodata", PROGBITS, rodata),
        ],
    );
    assert_eq!(read(&good).unwrap().arch, "arm64");
    for length in 0..good.len() {
        assert!(read(&good[..length]).is_err(), "truncated at {length}");
    }
    let other = elf(
        40,
        &[
            (".note.gnu.build-id", NOTE, &id),
            (".rodata", PROGBITS, rodata),
        ],
    );
    assert!(matches!(
        read(&other),
        Err(ProbeError::UnsupportedMachine(40))
    ));
    for sections in [
        vec![(".rodata", PROGBITS, &rodata[..])],
        vec![(".note.gnu.build-id", NOTE, &id[..])],
        vec![
            (".note.gnu.build-id", NOTE, &id[..12]),
            (".rodata", PROGBITS, rodata),
        ],
        vec![
            (".note.gnu.build-id", NOTE, &id),
            (".rodata", PROGBITS, rodata),
            (".rodata", PROGBITS, rodata),
        ],
    ] {
        assert!(read(&elf(62, &sections)).is_err());
    }
    // A section that claims more bytes than the file holds.
    let mut oversized = good.clone();
    let table = u64::from_le_bytes(good[40..48].try_into().unwrap()) as usize;
    oversized[table + 128 + 32..table + 128 + 40].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(read(&oversized).is_err());
    assert!(read(b"MZ").is_err());
}
