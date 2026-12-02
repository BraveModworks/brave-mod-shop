//! Build-time selection for the opt-in isolated row-policy fixture only.
//! Ordinary builds do not embed any mod and never inspect the environment.
use std::{env, fs, io::Read, path::PathBuf};

const MAX_BYTES: u64 = 327_740;

fn main() {
    println!("cargo:rerun-if-env-changed=BMS_ROW_PREVIEW_BUNDLE");
    if env::var_os("CARGO_FEATURE_SYNTHETIC_ROW_PREVIEW").is_none() {
        return;
    }
    let bytes = match env::var_os("BMS_ROW_PREVIEW_BUNDLE") {
        None => Vec::new(),
        Some(value) => {
            let path = PathBuf::from(value);
            let meta = fs::symlink_metadata(&path).expect("inspect selected fixture");
            assert!(
                meta.is_file() && !meta.file_type().is_symlink(),
                "expected regular fixture"
            );
            assert!(meta.len() <= MAX_BYTES, "fixture exceeds size limit");
            println!("cargo:rerun-if-changed={}", path.display());
            let mut bytes = Vec::new();
            fs::File::open(&path)
                .expect("open selected fixture")
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)
                .expect("read selected fixture");
            assert!(
                bytes.len() as u64 <= MAX_BYTES,
                "fixture exceeds size limit"
            );
            bytes
        }
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(out.join("row-preview.bmsdev"), bytes).expect("write selected fixture");
}
