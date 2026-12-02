//! Explicitly invoked test executable. Never used for community mod activation.
#[cfg(windows)]
#[path = "isolation_windows/mod.rs"]
mod isolation_windows;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    isolation_windows::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("Windows AppContainer qualification is not supported on this platform.");
    std::process::ExitCode::FAILURE
}
