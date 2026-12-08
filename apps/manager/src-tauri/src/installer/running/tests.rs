use super::*;
use std::cell::Cell;

#[test]
fn closed_app_needs_no_prompt_or_close_request() {
    assert!(prepare(
        false,
        || Ok(Occupancy::Ready),
        || panic!("unexpected close"),
        || panic!("unexpected wait"),
        3
    )
    .is_ok());
}

#[test]
fn running_app_requires_explicit_consent() {
    let error = prepare(
        false,
        || Ok(Occupancy::Window),
        || panic!("unexpected close"),
        || panic!("unexpected wait"),
        3,
    )
    .unwrap_err();
    assert_eq!(error.key, "installer.running");
}

#[test]
fn consent_requests_close_once_and_waits_until_exit() {
    let closed = Cell::new(false);
    let requests = Cell::new(0);
    let result = prepare(
        true,
        || {
            Ok(if closed.get() {
                Occupancy::Ready
            } else {
                Occupancy::Window
            })
        },
        || {
            requests.set(requests.get() + 1);
            Ok(())
        },
        || closed.set(true),
        3,
    );
    assert!(result.is_ok());
    assert_eq!(requests.get(), 1);
}

#[test]
fn active_native_preview_blocks_close_and_allows_retry_after_restoration() {
    let state = Cell::new(Occupancy::NativeBusy);
    let error = prepare(
        true,
        || Ok(state.get()),
        || panic!("the manager must stay open for native restoration"),
        || panic!("show the native session prompt immediately"),
        3,
    )
    .unwrap_err();
    assert_eq!(error.key, "installer.nativeBusy");

    state.set(Occupancy::Ready);
    assert!(prepare(
        false,
        || Ok(state.get()),
        || panic!("the manager is already closed"),
        || panic!("the executable is free"),
        3,
    )
    .is_ok());
}

#[test]
fn refusal_or_unresponsive_app_stops_after_bounded_wait() {
    let waits = Cell::new(0);
    let error = prepare(
        true,
        || Ok(Occupancy::Window),
        || Ok(()),
        || waits.set(waits.get() + 1),
        3,
    )
    .unwrap_err();
    assert_eq!(error.key, "installer.forceCloseRequired");
    assert_eq!(waits.get(), 3);
}

#[test]
fn inability_to_check_is_not_permission_to_update() {
    let error = prepare(
        true,
        || Err(io::Error::other("cannot check")),
        || panic!("unexpected close"),
        || panic!("unexpected wait"),
        3,
    )
    .unwrap_err();
    assert_eq!(error.key, "installer.closeCheckFailed");
}

#[test]
fn windows_sharing_violation_blocks_install_even_without_a_window() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = std::env::temp_dir().join(format!("bms-installer-lock-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("test-manager.exe");
    let file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .open(&exe)
        .unwrap();
    let blocked = occupancy(&exe);
    let mut locked_file = Some(file);
    let after_close = prepare(
        false,
        || occupancy(&exe),
        || panic!("no manager window"),
        || drop(locked_file.take()),
        3,
    );
    fs::remove_file(exe).unwrap();
    fs::remove_dir(dir).unwrap();
    assert_eq!(blocked.unwrap(), Occupancy::Locked);
    assert!(after_close.is_ok());
}

#[test]
fn disappearing_window_does_not_mean_the_executable_is_released() {
    let state = Cell::new(Occupancy::Window);
    let waits = Cell::new(0);
    let result = prepare(
        true,
        || Ok(state.get()),
        || {
            state.set(Occupancy::Locked);
            Ok(())
        },
        || {
            waits.set(waits.get() + 1);
            if waits.get() == 2 {
                state.set(Occupancy::Ready);
            }
        },
        3,
    );
    assert!(result.is_ok());
    assert_eq!(waits.get(), 2);
}

#[test]
fn lock_without_a_window_waits_without_requesting_close() {
    let waits = Cell::new(0);
    let error = prepare(
        false,
        || Ok(Occupancy::Locked),
        || panic!("a lock is not a window"),
        || waits.set(waits.get() + 1),
        3,
    )
    .unwrap_err();
    assert_eq!(error.key, "installer.fileBusy");
    assert_eq!(waits.get(), 3);
}

#[test]
fn new_window_while_waiting_for_a_lock_requires_consent() {
    let state = Cell::new(Occupancy::Locked);
    let error = prepare(
        true,
        || Ok(state.get()),
        || panic!("no initial window to close"),
        || state.set(Occupancy::Window),
        3,
    )
    .unwrap_err();
    assert_eq!(error.key, "installer.running");
}

#[test]
fn headless_manager_requires_explicit_end_confirmation() {
    let error = prepare(
        false,
        || Ok(Occupancy::Background),
        || panic!("no consent"),
        || panic!("unexpected wait"),
        3,
    )
    .unwrap_err();
    assert_eq!(error.key, "installer.forceCloseRequired");
}

#[test]
fn automatic_close_offers_end_if_process_remains_without_window() {
    let state = Cell::new(Occupancy::Window);
    let error = prepare(
        true,
        || Ok(state.get()),
        || {
            state.set(Occupancy::Background);
            Ok(())
        },
        || {},
        3,
    )
    .unwrap_err();
    assert_eq!(error.key, "installer.forceCloseRequired");
}

#[test]
fn force_end_waits_for_release_and_never_prompts_again() {
    let state = Cell::new(Occupancy::Background);
    let result = wait_after_end(|| Ok(state.get()), || state.set(Occupancy::Ready), 3);
    assert!(result.is_ok());
    let error = wait_after_end(|| Ok(Occupancy::Locked), || {}, 3).unwrap_err();
    assert_eq!(error.key, "installer.fileBusy");
}

#[test]
fn end_authority_is_bound_to_registration_and_consent() {
    let dir = crate::tests::scratch("installer-end-target");
    let registered = dir.join("installed");
    let other = dir.join("other");
    fs::create_dir(&registered).unwrap();
    fs::create_dir(&other).unwrap();
    let name = "fixture-manager.exe";
    let target = registered.join(name);
    let source = dir.join("setup.exe");
    for path in [&target, &other.join(name), &source] {
        fs::write(path, b"fixture").unwrap();
    }
    assert!(verify_end_target(&target, &source, name, Some(&registered), true).is_ok());
    assert!(verify_end_target(&target, &source, name, Some(&registered), false).is_err());
    assert!(verify_end_target(&target, &source, name, None, true).is_err());
    assert!(verify_end_target(&other.join(name), &source, name, Some(&registered), true).is_err());
    assert!(verify_end_target(&target, &target, name, Some(&registered), true).is_err());
    fs::remove_dir_all(dir).unwrap();
}
