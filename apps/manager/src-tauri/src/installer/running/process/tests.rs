use super::super::{occupancy, request_close, wait_after_end, Occupancy, POLL, RETRIES};
use super::*;
use std::{
    os::windows::process::CommandExt,
    process::{Child, Command},
    thread,
    time::Duration,
};

fn entry(name: &str) -> PROCESSENTRY32W {
    let mut entry = PROCESSENTRY32W::default();
    for (slot, unit) in entry.szExeFile.iter_mut().zip(name.encode_utf16()) {
        *slot = unit;
    }
    entry
}

#[test]
fn runtime_workers_block_termination_but_normal_brave_does_not() {
    assert!(runtime_worker_running(&[entry("BMS-REGULAR-HOST.EXE")]));
    assert!(runtime_worker_running(&[entry(
        "Brave Stack Tabs Preview.exe"
    )]));
    assert!(!runtime_worker_running(&[
        entry("brave.exe"),
        entry("manager.exe")
    ]));
}

#[test]
#[ignore = "child process fixture only"]
fn background_child_fixture() {
    thread::sleep(Duration::from_secs(60));
}

#[test]
#[ignore = "child process fixture only"]
fn notification_area_child_fixture() {
    signal::listen(&signal::quit_name(std::process::id()), || {
        std::process::exit(0)
    })
    .unwrap();
    thread::sleep(Duration::from_secs(60));
}

struct Fixture(Child);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(path: &Path, fixture: &str) -> Fixture {
    Fixture(
        Command::new(path)
            .args([
                "--ignored",
                "--exact",
                &format!("installer::running::process::tests::{fixture}"),
            ])
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap(),
    )
}

#[test]
fn closes_only_the_exact_headless_executable() {
    let dir = crate::tests::scratch("headless-installer");
    let other_dir = dir.join("other");
    fs::create_dir(&other_dir).unwrap();
    let installed = dir.join("fixture-manager.exe");
    let other = other_dir.join("fixture-manager.exe");
    for path in [&installed, &other] {
        fs::copy(std::env::current_exe().unwrap(), path).unwrap();
    }
    {
        let mut target = launch(&installed, "background_child_fixture");
        let mut unrelated = launch(&other, "background_child_fixture");
        assert!(has_matching(&installed).unwrap());
        assert_eq!(occupancy(&installed).unwrap(), Occupancy::Background);
        // The production runtime-worker gate is tested separately; this
        // disposable fixture exercises only the exact handle selection.
        let canonical = fs::canonicalize(&installed).unwrap();
        let handles = candidates(&canonical, &snapshot().unwrap(), true);
        assert_eq!(handles.len(), 1);
        terminate_verified(handles).unwrap();
        assert!(wait_after_end(|| occupancy(&installed), || thread::sleep(POLL), RETRIES).is_ok());
        assert!(target.0.try_wait().unwrap().is_some());
        assert!(unrelated.0.try_wait().unwrap().is_none());
    }
    remove_fixtures(&dir);
}

#[test]
fn a_manager_without_a_window_quits_normally_when_asked() {
    let dir = crate::tests::scratch("notification-area-installer");
    let installed = dir.join("fixture-manager.exe");
    fs::copy(std::env::current_exe().unwrap(), &installed).unwrap();
    {
        let mut manager = launch(&installed, "notification_area_child_fixture");
        for _ in 0..RETRIES {
            if can_quit(&installed).unwrap() {
                break;
            }
            thread::sleep(POLL);
        }
        // Setup offers to close it, as it does for one with its window open.
        assert_eq!(occupancy(&installed).unwrap(), Occupancy::Window);
        request_close(&installed).unwrap();
        assert!(wait_after_end(|| occupancy(&installed), || thread::sleep(POLL), RETRIES).is_ok());
        assert_eq!(manager.0.wait().unwrap().code(), Some(0));
        assert!(!request_quit(&installed).unwrap());
    }
    remove_fixtures(&dir);
}

/// The child handles have been reaped. Windows may briefly retain an image or
/// antivirus handle after the process has become signaled.
fn remove_fixtures(dir: &Path) {
    for _ in 0..RETRIES {
        match fs::remove_dir_all(dir) {
            Ok(()) => return,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) if ops::is_sharing_violation(&error) => thread::sleep(POLL),
            Err(error) => panic!("fixture cleanup: {error}"),
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
