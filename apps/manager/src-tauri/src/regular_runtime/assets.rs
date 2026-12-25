use super::compatibility::{Features, Trust};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    fs,
    io::{self, Write},
    path::Path,
};

struct Embedded {
    revision: u32,
    manifest: &'static [u8],
    controller: &'static [u8],
    launcher: &'static [u8],
    adapter: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/regular_assets.rs"));

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pins {
    pub version: String,
    pub brave_sha256: String,
    pub chrome_sha256: String,
    pub controller_sha256: String,
    pub launcher_sha256: String,
    pub adapter_sha256: String,
}

pub(super) const MAX_RUNTIME_FILE: usize = 32 * 1024 * 1024;
pub(super) const MAX_MANIFEST: usize = 16 * 1024;

/// A complete verified runtime. Assets are held together through consent and
/// copied only into the manager's fresh session directory.
pub(super) struct Runtime {
    pub pins: Pins,
    pub revision: u32,
    pub features: Features,
    files: [Cow<'static, [u8]>; 3],
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn decode_digest(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64
        || !hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut digest = [0; 32];
    for (byte, pair) in digest.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(digest)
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

pub(super) fn parse_pins(manifest: &[u8]) -> io::Result<Pins> {
    if manifest.len() > MAX_MANIFEST {
        return Err(io::Error::other("runtime manifest exceeds bound"));
    }
    let pins: Pins = serde_json::from_slice(manifest).map_err(io::Error::other)?;
    let valid_pin = |pin: &str| pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit());
    if pins.version.split('.').count() != 4
        || pins.version.len() > 32
        || !pins
            .version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        || !valid_pin(&pins.brave_sha256)
        || !valid_pin(&pins.chrome_sha256)
        || !valid_pin(&pins.controller_sha256)
        || !valid_pin(&pins.launcher_sha256)
        || !valid_pin(&pins.adapter_sha256)
    {
        return Err(io::Error::other("invalid installed image pins"));
    }
    Ok(pins)
}

pub(super) fn embedded() -> io::Result<Runtime> {
    let embedded = EMBEDDED
        .as_ref()
        .ok_or_else(|| io::Error::other("runtime unavailable"))?;
    let mut runtime = Runtime {
        pins: parse_pins(embedded.manifest)?,
        revision: embedded.revision,
        features: Features::legacy(Trust::Embedded),
        files: embedded_files(embedded).map(Cow::Borrowed),
    };
    runtime.verify()?;
    runtime
        .features
        .qualify_stack_palette(embedded.revision, &sha256(embedded.manifest));
    Ok(runtime)
}

fn embedded_files(embedded: &Embedded) -> [&'static [u8]; 3] {
    [embedded.controller, embedded.launcher, embedded.adapter]
}

pub(super) fn find_embedded(mut matches: impl FnMut(&[u8]) -> bool) -> Option<&'static [u8]> {
    embedded_files(EMBEDDED.as_ref()?)
        .into_iter()
        .find(|bytes| matches(bytes))
}

impl Pins {
    pub(super) fn artifact_digests(&self) -> [&str; 3] {
        [
            &self.controller_sha256,
            &self.launcher_sha256,
            &self.adapter_sha256,
        ]
    }
}

impl Runtime {
    pub(super) fn downloaded(
        pins: Pins,
        revision: u32,
        features: Features,
        files: [Cow<'static, [u8]>; 3],
    ) -> io::Result<Self> {
        let runtime = Self {
            pins,
            revision,
            features,
            files,
        };
        runtime.verify()?;
        Ok(runtime)
    }

    pub(super) fn files(&self) -> impl Iterator<Item = &[u8]> {
        self.files.iter().map(AsRef::as_ref)
    }

    fn verify(&self) -> io::Result<()> {
        for (bytes, digest) in self.files.iter().zip(self.pins.artifact_digests()) {
            if !bytes.starts_with(b"MZ")
                || bytes.len() > MAX_RUNTIME_FILE
                || !sha256(bytes).eq_ignore_ascii_case(digest)
            {
                return Err(io::Error::other("runtime pin mismatch"));
            }
        }
        Ok(())
    }

    pub(super) fn stage(&self, session: &Path, host: &Path) -> io::Result<()> {
        self.verify()?;
        let paths = [
            session.join("bms-regular-host.exe"),
            host.join("Brave Stack Tabs Preview.exe"),
            host.join("native-module.dll"),
        ];
        for (path, bytes) in paths.iter().zip(&self.files) {
            write_new(path, bytes)?;
        }
        Ok(())
    }
}
