use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

struct Embedded {
    manifest: &'static [u8],
    controller: &'static [u8],
    launcher: &'static [u8],
    adapter: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/regular_assets.rs"));

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pins {
    pub version: String,
    pub brave_sha256: String,
    pub chrome_sha256: String,
    pub controller_sha256: String,
    pub launcher_sha256: String,
    pub adapter_sha256: String,
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn available() -> bool {
    EMBEDDED.is_some()
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Read only the reviewed, manager-embedded image pins.
pub(super) fn pins() -> io::Result<Pins> {
    let embedded = EMBEDDED
        .as_ref()
        .ok_or_else(|| io::Error::other("runtime unavailable"))?;
    let pins: Pins = serde_json::from_slice(embedded.manifest).map_err(io::Error::other)?;
    let valid_pin = |pin: &str| pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit());
    if pins.version.split('.').count() != 4
        || pins.version.len() > 32
        || !pins
            .version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        || !valid_pin(&pins.brave_sha256)
        || !valid_pin(&pins.chrome_sha256)
    {
        return Err(io::Error::other("invalid installed image pins"));
    }
    Ok(pins)
}

/// All executable bytes and image pins originate at manager build time.
/// The UI and SDK package cannot change any of these values.
pub(super) fn stage(session: &Path, host: &Path) -> io::Result<Pins> {
    let pins = pins()?;
    let embedded = EMBEDDED
        .as_ref()
        .ok_or_else(|| io::Error::other("runtime unavailable"))?;
    for (path, bytes, digest) in [
        (
            session.join("bms-regular-host.exe"),
            embedded.controller,
            &pins.controller_sha256,
        ),
        (
            host.join("Brave Stack Tabs Preview.exe"),
            embedded.launcher,
            &pins.launcher_sha256,
        ),
        (
            host.join("native-module.dll"),
            embedded.adapter,
            &pins.adapter_sha256,
        ),
    ] {
        if bytes.is_empty()
            || bytes.len() > 64 * 1024 * 1024
            || !sha256(bytes).eq_ignore_ascii_case(digest)
        {
            return Err(io::Error::other("embedded runtime pin mismatch"));
        }
        write_new(&path, bytes)?;
    }
    Ok(pins)
}
