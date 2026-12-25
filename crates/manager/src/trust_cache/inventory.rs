//! Bound and inventory the trusted verifier's local datastore, not its trust decisions.

use crate::{
    digest, fail, read_bounded, regular_directory, regular_file, sync_directory, valid_digest,
    Result,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub(super) const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
const MAX_FILES: usize = 128;

const CORE_FILES: [&str; 5] = [
    "root.json",
    "timestamp.json",
    "snapshot.json",
    "targets.json",
    "latest_known_time.json",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileRecord {
    name: String,
    size: u64,
    sha256: String,
}

fn valid_name(name: &str) -> bool {
    if CORE_FILES.contains(&name) {
        return true;
    }
    // The planned native transport requires consistent snapshots. Delegated
    // role files must be flat, canonical, version-prefixed ASCII names.
    let Some(stem) = name.strip_suffix(".json") else {
        return false;
    };
    let Some((version, role)) = stem.split_once('.') else {
        return false;
    };
    let Ok(number) = version.parse::<u64>() else {
        return false;
    };
    name.len() <= 128
        && number > 0
        && number.to_string() == version
        && !matches!(role, "root" | "timestamp" | "snapshot" | "targets")
        && role.split('.').all(|part| {
            !part.is_empty()
                && part.as_bytes()[0].is_ascii_lowercase()
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

pub(super) fn validate(records: &[FileRecord], complete: bool) -> Result<()> {
    if records.len() > MAX_FILES || records.windows(2).any(|pair| pair[0].name >= pair[1].name) {
        return Err(fail("invalid trust metadata inventory"));
    }
    let mut total = 0;
    for record in records {
        if !valid_name(&record.name)
            || record.size == 0
            || record.size > MAX_FILE_BYTES as u64
            || !valid_digest(&record.sha256)
        {
            return Err(fail("invalid trust metadata record"));
        }
        total += record.size;
    }
    if total > MAX_TOTAL_BYTES {
        return Err(fail("trust metadata exceeds aggregate size bound"));
    }
    if complete
        && CORE_FILES
            .iter()
            .any(|name| !records.iter().any(|record| record.name == *name))
    {
        return Err(fail("verified refresh is missing required metadata"));
    }
    Ok(())
}

// These are corruption/shape checks only; the TUF client must verify the
// exact signed roles, version floors, expiry and clock before committing.
#[derive(Deserialize)]
struct RoleEnvelope {
    signed: RoleHeader,
    signatures: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct RoleHeader {
    #[serde(rename = "_type")]
    kind: String,
    version: u64,
}

fn check_shape(name: &str, bytes: &[u8]) -> Result<()> {
    if name == "latest_known_time.json" {
        let clock: String =
            serde_json::from_slice(bytes).map_err(|_| fail("invalid cached verifier clock"))?;
        if clock.is_empty() || clock.len() > 64 || clock.chars().any(char::is_control) {
            return Err(fail("invalid cached verifier clock"));
        }
        return Ok(());
    }
    let role: RoleEnvelope =
        serde_json::from_slice(bytes).map_err(|_| fail("invalid cached role envelope"))?;
    let expected = match name {
        "root.json" => "root",
        "timestamp.json" => "timestamp",
        "snapshot.json" => "snapshot",
        _ => "targets",
    };
    if role.signed.kind != expected || role.signed.version == 0 || role.signatures.is_empty() {
        return Err(fail("invalid cached role header"));
    }
    if name
        .split_once('.')
        .and_then(|(version, _)| version.parse::<u64>().ok())
        .is_some_and(|version| version != role.signed.version)
    {
        return Err(fail("cached role filename version does not match metadata"));
    }
    Ok(())
}

pub(super) fn collect(directory: &Path, complete: bool) -> Result<Vec<FileRecord>> {
    regular_directory(directory)?;
    let mut records = Vec::new();
    let mut total = 0;
    for entry in fs::read_dir(directory).map_err(|_| fail("cannot inspect trust metadata"))? {
        if records.len() == MAX_FILES {
            return Err(fail("too many cached trust metadata files"));
        }
        let entry = entry.map_err(|_| fail("cannot inspect trust metadata entry"))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| fail("invalid cached metadata filename"))?;
        if !valid_name(&name) {
            return Err(fail("unexpected file in trust metadata directory"));
        }
        let bytes = read_bounded(&entry.path(), MAX_FILE_BYTES)?;
        total += bytes.len() as u64;
        if total > MAX_TOTAL_BYTES {
            return Err(fail("trust metadata exceeds aggregate size bound"));
        }
        check_shape(&name, &bytes)?;
        records.push(FileRecord {
            name,
            size: bytes.len() as u64,
            sha256: digest(&bytes),
        });
    }
    records.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    validate(&records, complete)?;
    Ok(records)
}

/// Flush every inventoried file before atomically committing its checkpoint.
/// The trusted verifier must have finished writing and released the datastore.
pub(super) fn seal(directory: &Path) -> Result<Vec<FileRecord>> {
    let records = collect(directory, true)?;
    for record in &records {
        let path = directory.join(&record.name);
        regular_file(&path)?;
        #[cfg(windows)]
        let file = crate::windows_snapshot::open_for_sync(&path);
        #[cfg(not(windows))]
        let file = fs::OpenOptions::new().read(true).write(true).open(&path);
        file.and_then(|file| file.sync_all())
            .map_err(|_| fail("cannot flush cached trust metadata"))?;
    }
    sync_directory(directory)?;
    Ok(records)
}
