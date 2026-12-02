//! Test-only restricted worker. Never a community executable loader.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "isolation_windows/worker.rs"]
mod worker;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    worker::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
