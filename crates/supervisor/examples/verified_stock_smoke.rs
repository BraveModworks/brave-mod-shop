//! Opt-in stock-only verification on a copied reference Brave build.
//! Expected launcher hash is supplied independently by the trusted test host.
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use bms_compatibility::{
        CodeView, ImageIdentity, REFERENCE_GUID, REFERENCE_SHA256, REFERENCE_SIZE,
    };
    use bms_supervisor::{
        Coordinator, Fallback, HostStore, Phase, StockExitOutcome, StockImages, StockRunMode,
    };
    use std::{path::PathBuf, time::Duration};

    let mut args = std::env::args_os().skip(1);
    let exe = PathBuf::from(args.next().ok_or("expected copied brave.exe")?);
    let dll = PathBuf::from(args.next().ok_or("expected reference chrome.dll")?);
    let root = PathBuf::from(args.next().ok_or("expected disposable workspace")?);
    let hash = args
        .next()
        .ok_or("expected independently verified launcher SHA-256")?;
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let hash = hash.to_str().ok_or("invalid hash")?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected 64 hexadecimal characters".into());
    }
    let mut exe_sha256 = [0; 32];
    for (i, b) in exe_sha256.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16)?;
    }
    let expected = ImageIdentity {
        codeview: CodeView {
            machine: 0x8664,
            pdb: "chrome.dll.pdb".into(),
            guid: REFERENCE_GUID.into(),
            age: 1,
        },
        size: REFERENCE_SIZE,
        sha256: REFERENCE_SHA256.into(),
    };
    // Synthetic public-key identifier only. No production signing or adapter.
    let mut store = HostStore::initialize_new(&root.join("synthetic-host"), [31; 32])?;
    store.arm_recovery()?;
    let mut coordinator = Coordinator::restore(store)?;
    assert_eq!(coordinator.phase(), Phase::RecoveryRequired);
    {
        let images = StockImages::verify(&exe, exe_sha256, &dll, &expected)?;
        let session =
            coordinator.launch_checked_stock(&exe, images, &root, StockRunMode::Observe)?;
        println!("observation profile: {}", session.profile().display());
        session.verify_browser_module(Duration::from_secs(10))?;
        println!("owned root and pinned chrome.dll path/file identity matched");
        println!("owned processes: {}", session.active_processes()?);
        session.stop(Duration::from_secs(10))?;
        println!(
            "owned processes after explicit forced stop: {}",
            session.active_processes()?
        );
    }
    assert_eq!(
        coordinator.phase(),
        Phase::StockOnly(Fallback::StockRequested)
    );
    assert!(coordinator.recovery_latched());
    {
        let images = StockImages::verify(&exe, exe_sha256, &dll, &expected)?;
        let session =
            coordinator.launch_checked_stock(&exe, images, &root, StockRunMode::Complete)?;
        println!("completion profile: {}", session.profile().display());
        let outcome = session.finish(Duration::from_secs(10), Duration::from_secs(10))?;
        println!(
            "completion outcome: {outcome:?}; owned processes: {}",
            session.active_processes()?
        );
        match outcome {
            StockExitOutcome::Natural(0) => {}
            StockExitOutcome::Natural(_) => return Err("stock completion failed".into()),
            StockExitOutcome::Forced { .. } => {
                println!("graceful completion remains unverified; forced owned-job fallback passed")
            }
        }
        assert_eq!(session.active_processes()?, 0);
    }
    assert!(coordinator.recovery_latched());
    println!("stock-only recovery latch preserved");
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("verified stock smoke requires Windows");
    std::process::exit(1);
}
