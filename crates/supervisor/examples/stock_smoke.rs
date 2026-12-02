//! Explicit opt-in smoke test using a trusted copied Brave installation.
//! Never points at a daily profile or loads a native adapter.
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use bms_supervisor::StockSession;
    use std::{path::PathBuf, thread, time::Duration};

    let mut args = std::env::args_os().skip(1);
    let exe = PathBuf::from(args.next().ok_or("expected trusted copied brave.exe")?);
    let root = PathBuf::from(
        args.next()
            .ok_or("expected existing disposable workspace")?,
    );
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let session = StockSession::launch_headless(&exe, &root)?;
    println!("disposable profile: {}", session.profile().display());
    thread::sleep(Duration::from_secs(3));
    let active = session.active_processes()?;
    println!("owned processes before stop: {active}");
    if active == 0 || session.exit_code()?.is_some() {
        return Err("browser exited before smoke observation".into());
    }
    session.stop(Duration::from_secs(10))?;
    println!(
        "owned processes after stop: {}",
        session.active_processes()?
    );
    println!("root process exit: {:?}", session.exit_code()?);
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("stock smoke requires Windows");
    std::process::exit(1);
}
