use super::compatibility::Features;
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
    files: [&'static [u8]; COUNT],
}

include!(concat!(env!("OUT_DIR"), "/regular_assets.rs"));

/// Windows needs a host process and a launcher beside the adapter. On Linux
/// the manager itself starts Brave with the adapter.
#[cfg(windows)]
mod platform {
    pub(in super::super) const RELEASE: &str = "runtime-v1-brave-";
    pub(in super::super) const MANIFEST: &str = "runtime.json";
    pub(in super::super) const BINARIES: [&str; 3] = [
        "runtime-controller.exe",
        "runtime-launcher.exe",
        "runtime-adapter.dll",
    ];
    pub(in super::super) const IMAGE: &[u8] = b"MZ";
}
#[cfg(target_os = "linux")]
mod platform {
    pub(in super::super) const RELEASE: &str = "runtime-linux-v1-brave-";
    pub(in super::super) const MANIFEST: &str = "runtime-linux.json";
    pub(in super::super) const BINARIES: [&str; 1] = ["runtime-linux-adapter.so"];
    pub(in super::super) const IMAGE: &[u8] = b"\x7fELF";
}
pub(super) use platform::*;
pub(super) const COUNT: usize = BINARIES.len();

/// The exact stock browser one runtime was reviewed for, and its own files.
#[cfg(windows)]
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

#[cfg(target_os = "linux")]
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pins {
    pub version: String,
    /// GNU build ID of Brave's executable. The adapter checks it again, with
    /// the code it is about to change, inside the running browser.
    pub build_id: String,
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
    files: [Cow<'static, [u8]>; COUNT],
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
        || !pins.browser_pins_valid(valid_pin)
        || !pins.artifact_digests().into_iter().all(valid_pin)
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
        features: Features::embedded(),
        files: embedded.files.map(Cow::Borrowed),
    };
    runtime.verify()?;
    runtime
        .features
        .qualify_stack_palette(embedded.revision, &sha256(embedded.manifest));
    Ok(runtime)
}

pub(super) fn find_embedded(mut matches: impl FnMut(&[u8]) -> bool) -> Option<&'static [u8]> {
    EMBEDDED
        .as_ref()?
        .files
        .into_iter()
        .find(|bytes| matches(bytes))
}

#[cfg(windows)]
impl Pins {
    fn browser_pins_valid(&self, valid: impl Fn(&str) -> bool) -> bool {
        valid(&self.brave_sha256) && valid(&self.chrome_sha256)
    }

    pub(super) fn artifact_digests(&self) -> [&str; COUNT] {
        [
            &self.controller_sha256,
            &self.launcher_sha256,
            &self.adapter_sha256,
        ]
    }
}

#[cfg(target_os = "linux")]
impl Pins {
    fn browser_pins_valid(&self, _: impl Fn(&str) -> bool) -> bool {
        // SHA-1, as the linker writes it.
        self.build_id.len() == 40
            && self
                .build_id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    pub(super) fn artifact_digests(&self) -> [&str; COUNT] {
        [&self.adapter_sha256]
    }
}

impl Runtime {
    pub(super) fn downloaded(
        pins: Pins,
        revision: u32,
        features: Features,
        files: [Cow<'static, [u8]>; COUNT],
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
            if !bytes.starts_with(IMAGE)
                || bytes.len() > MAX_RUNTIME_FILE
                || !sha256(bytes).eq_ignore_ascii_case(digest)
            {
                return Err(io::Error::other("runtime pin mismatch"));
            }
        }
        Ok(())
    }

    #[cfg(windows)]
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

    #[cfg(target_os = "linux")]
    pub(super) fn stage(&self, adapter: &Path) -> io::Result<()> {
        self.verify()?;
        write_new(adapter, &self.files[0])
    }
}
