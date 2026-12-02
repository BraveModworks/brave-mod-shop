//! Opt-in cross-language test of the first-party native fixture.
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::PathBuf;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("expected fixture executable and independently verified SHA-256".into());
    }
    let exe = PathBuf::from(&args[0]);
    let hash = args[1].to_str().ok_or("invalid hash")?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid hash".into());
    }
    let mut expected = [0; 32];
    for (i, b) in expected.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16)?;
    }
    let mut wrong = expected;
    wrong[0] ^= 1;
    let rejected = bms_supervisor::verify_native_peer_fixture(&exe, wrong)
        .expect_err("wrong fixture hash accepted");
    if rejected.kind() != std::io::ErrorKind::InvalidData {
        return Err("unexpected wrong-hash failure".into());
    }
    bms_supervisor::verify_native_peer_fixture(&exe, expected)?;
    println!("verified Rust/C++ private-pipe exchange; wrong image hash, tampered frame and replay refused");
    Ok(())
}
#[cfg(not(windows))]
fn main() {
    eprintln!("native fixture requires Windows");
    std::process::exit(1);
}
