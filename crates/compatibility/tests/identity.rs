use bms_compatibility::{
    inspect_reader, read_codeview, recognize_reference, CodeView, ImageIdentity, ProbeError,
    ReferenceStatus, REFERENCE_GUID, REFERENCE_SHA256, REFERENCE_SIZE,
};
use std::io::Cursor;

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn fixture() -> Vec<u8> {
    let mut b = vec![0u8; 2048];
    b[..2].copy_from_slice(b"MZ");
    put32(&mut b, 60, 128);
    b[128..132].copy_from_slice(b"PE\0\0");
    put16(&mut b, 132, 0x8664);
    put16(&mut b, 134, 1);
    put16(&mut b, 148, 240);
    put16(&mut b, 150, 0x2002);
    put16(&mut b, 152, 0x20b);
    put32(&mut b, 260, 16);
    put32(&mut b, 312, 0x1000);
    put32(&mut b, 316, 28);
    put32(&mut b, 404, 0x1000);
    put32(&mut b, 408, 1024);
    put32(&mut b, 412, 512);
    put32(&mut b, 524, 2);
    let filename = b"X:\\synthetic\\chrome.dll.pdb\0";
    put32(&mut b, 528, (24 + filename.len()) as u32);
    put32(&mut b, 532, 0x1040);
    put32(&mut b, 536, 576);
    b[576..580].copy_from_slice(b"RSDS");
    put32(&mut b, 580, 0x12345678);
    put16(&mut b, 584, 0xabcd);
    put16(&mut b, 586, 0xef12);
    b[588..596].copy_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
    put32(&mut b, 596, 16);
    b[600..600 + filename.len()].copy_from_slice(filename);
    b
}

fn parse(b: &[u8]) -> Result<CodeView, ProbeError> {
    read_codeview(&mut Cursor::new(b), b.len() as u64)
}
fn identity(b: &[u8]) -> Result<ImageIdentity, ProbeError> {
    inspect_reader(&mut Cursor::new(b), b.len() as u64)
}
fn reference() -> ImageIdentity {
    ImageIdentity {
        codeview: CodeView {
            machine: 0x8664,
            pdb: "chrome.dll.pdb".into(),
            guid: REFERENCE_GUID.into(),
            age: 1,
        },
        size: REFERENCE_SIZE,
        sha256: REFERENCE_SHA256.into(),
    }
}
#[test]
fn parses_guid_age_and_basename() {
    let r = parse(&fixture()).unwrap();
    assert_eq!(r.machine, 0x8664);
    assert_eq!(r.guid, "12345678ABCDEF120123456789ABCDEF");
    assert_eq!(r.age, 16);
    assert_eq!(r.pdb, "chrome.dll.pdb");
}
#[test]
fn accepts_rva_only() {
    let mut b = fixture();
    put32(&mut b, 536, 0);
    assert!(parse(&b).is_ok());
}
#[test]
fn accepts_raw_only() {
    let mut b = fixture();
    put32(&mut b, 532, 0);
    assert!(parse(&b).is_ok());
}
#[test]
fn rejects_unsupported_machine() {
    let mut b = fixture();
    put16(&mut b, 132, 0x14c);
    assert!(matches!(
        parse(&b),
        Err(ProbeError::UnsupportedMachine(0x14c))
    ));
}
#[test]
fn rejects_non_dll() {
    let mut b = fixture();
    put16(&mut b, 150, 2);
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_bad_magic() {
    let mut b = fixture();
    b[0] = 0;
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_truncated_file() {
    let b = fixture();
    for end in [0, 63, 130, 170, 391, 520, 579, 601] {
        assert!(parse(&b[..end]).is_err(), "length {end}");
    }
}
#[test]
fn rejects_invalid_optional_header() {
    let mut b = fixture();
    put16(&mut b, 148, 2);
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_invalid_debug_directory() {
    let mut b = fixture();
    put32(&mut b, 316, u32::MAX);
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_invalid_debug_rva() {
    let mut b = fixture();
    put32(&mut b, 312, u32::MAX);
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_conflicting_codeview_locations() {
    let mut b = fixture();
    put32(&mut b, 536, 578);
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_out_of_file_raw_pointer() {
    let mut b = fixture();
    put32(&mut b, 532, 0);
    put32(&mut b, 536, 2040);
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_unterminated_filename() {
    let mut b = fixture();
    b[600..].fill(b'A');
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_bad_basename() {
    let mut b = fixture();
    b[600..613].copy_from_slice(b"bad?file.pdb\0");
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_zero_age() {
    let mut b = fixture();
    put32(&mut b, 596, 0);
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_non_rsds_record() {
    let mut b = fixture();
    b[576..580].copy_from_slice(b"NB10");
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_overlapping_rva_mappings() {
    let mut b = fixture();
    put16(&mut b, 134, 2);
    let section = b[392..432].to_vec();
    b[432..472].copy_from_slice(&section);
    assert!(parse(&b).is_err());
}
#[test]
fn rejects_multiple_rsds_records() {
    let mut b = fixture();
    put32(&mut b, 316, 56);
    let entry = b[512..540].to_vec();
    b[540..568].copy_from_slice(&entry);
    assert!(parse(&b).is_err());
}
#[test]
fn exact_file_digest_changes_even_when_codeview_does_not() {
    let mut b = fixture();
    let a = identity(&b).unwrap();
    b[1500] ^= 1;
    let changed = identity(&b).unwrap();
    assert_eq!(a.codeview, changed.codeview);
    assert_ne!(a.sha256, changed.sha256);
    assert_eq!(a.sha256.len(), 64);
    assert_eq!(recognize_reference(&a), ReferenceStatus::Unknown);
}
#[test]
fn rejects_size_mismatch() {
    let b = fixture();
    let size = b.len() as u64;
    assert!(matches!(
        inspect_reader(&mut Cursor::new(&b), size - 1),
        Err(ProbeError::ChangedDuringRead)
    ));
    assert!(inspect_reader(&mut Cursor::new(&b), size + 1).is_err());
}
#[test]
fn reference_identity_matches_only_all_fields() {
    let original = reference();
    assert_eq!(
        recognize_reference(&original),
        ReferenceStatus::ExactReference
    );
    let mut changed = original.clone();
    changed.sha256 = "00".repeat(32);
    assert_eq!(
        recognize_reference(&changed),
        ReferenceStatus::ChangedReference
    );
    changed = original.clone();
    changed.size += 1;
    assert_eq!(
        recognize_reference(&changed),
        ReferenceStatus::ChangedReference
    );
    changed = original.clone();
    changed.codeview.age += 1;
    assert_eq!(recognize_reference(&changed), ReferenceStatus::Unknown);
    changed = original.clone();
    changed.codeview.guid = "00".repeat(16);
    assert_eq!(recognize_reference(&changed), ReferenceStatus::Unknown);
}
#[test]
fn rejects_unbacked_and_virtual_size_exceeding_rvas() {
    let mut zero_raw = fixture();
    put32(&mut zero_raw, 412, 0);
    assert!(parse(&zero_raw).is_err());

    let mut short_virtual = fixture();
    // Debug directory sits at RVA 0x1000..0x101c (28 bytes), RSDS at 0x1040.
    // Limiting VirtualSize to 0x50 leaves the RSDS record outside mapped virtual bytes.
    put32(&mut short_virtual, 400, 0x50);
    assert!(parse(&short_virtual).is_err());
}

#[test]
fn arbitrary_prefixes_and_corrupted_fields_do_not_panic() {
    let b = fixture();
    for n in 0..b.len() {
        let _ = parse(&b[..n]);
    }
    for n in 0..b.len() {
        let mut changed = b.clone();
        changed[n] ^= 0xff;
        let _ = parse(&changed);
    }
}
