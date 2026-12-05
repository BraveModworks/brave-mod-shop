//! Independently retained cache instance binding, created only at bootstrap.
use crate::{fail, read_bounded, stage_file, sync_directory, valid_digest, Result};
use ring::rand::{SecureRandom, SystemRandom};
use std::{fs, path::Path};

const FILE_NAME: &str = "cache-instance";

pub(super) fn valid(id: &str) -> bool {
    valid_digest(id) && id.bytes().any(|byte| byte != b'0')
}

pub(super) fn initialize(root: &Path) -> Result<String> {
    let mut random = [0u8; 32];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| fail("cannot generate trust cache identity"))?;
    let id: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    if !valid(&id) {
        return Err(fail("invalid generated trust cache identity"));
    }
    let staged = stage_file(root, id.as_bytes())?;
    fs::hard_link(&staged.0, root.join(FILE_NAME))
        .map_err(|_| fail("cannot initialize trust cache identity"))?;
    sync_directory(root)?;
    Ok(id)
}

pub(super) fn verify(root: &Path, expected: &str) -> Result<()> {
    let bytes = read_bounded(&root.join(FILE_NAME), 64)?;
    if !valid(expected) || bytes != expected.as_bytes() {
        return Err(fail(
            "trust cache instance identity differs from checkpoint",
        ));
    }
    Ok(())
}
