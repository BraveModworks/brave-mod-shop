//! Explicit windowed stock smoke. Only an isolated, verified window is closed.
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use bms_compatibility::{
        CodeView, ImageIdentity, REFERENCE_GUID, REFERENCE_SHA256, REFERENCE_SIZE,
    };
    use bms_supervisor::{Coordinator, HostStore, StockExitOutcome, StockImages, StockRunMode};
    use std::{path::PathBuf, time::Duration};
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 4 {
        return Err("expected copied brave.exe, reference chrome.dll, new scratch root, trusted launcher SHA256".into());
    }
    let (exe, dll, root) = (
        PathBuf::from(&args[0]),
        PathBuf::from(&args[1]),
        PathBuf::from(&args[2]),
    );
    let hash = args[3].to_str().ok_or("invalid hash")?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid launcher hash".into());
    }
    let mut bytes = [0u8; 32];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hash[2 * i..2 * i + 2], 16)?;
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
    let images = StockImages::verify(&exe, bytes, &dll, &expected)?;
    let mut store = HostStore::initialize_new(&root.join("synthetic-host"), [32; 32])?;
    store.arm_recovery()?;
    let mut coordinator = Coordinator::restore(store)?;
    {
        let session =
            coordinator.launch_checked_stock(&exe, images, &root, StockRunMode::Windowed)?;
        println!("disposable profile: {}", session.profile().display());
        session.request_window_close(Duration::from_secs(15))?;
        println!("verified owned stock window received normal close request");
        let outcome = session.finish(Duration::from_secs(15), Duration::from_secs(10))?;
        println!(
            "shutdown: {outcome:?}; owned processes: {}",
            session.active_processes()?
        );
        assert_eq!(session.active_processes()?, 0);
        if outcome != StockExitOutcome::Natural(0) {
            return Err("graceful browser exit unverified; fallback recorded".into());
        }
    }
    assert!(coordinator.recovery_latched());
    println!("graceful exit and recovery latch verified");
    Ok(())
}
#[cfg(not(windows))]
fn main() {
    eprintln!("windowed smoke requires Windows");
    std::process::exit(1);
}
