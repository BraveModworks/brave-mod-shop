//! Named events that reach a manager whose window is hidden. Window messages
//! can't: WM_CLOSE only hides the window again, and showing it from another
//! process leaves the window library believing it is still hidden.
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    thread,
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{
        CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
    },
    UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY},
};

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

fn show_name(identifier: &str) -> String {
    format!("Local\\{identifier}.manager.show")
}

/// Setup knows a running manager by its process, not by its identifier.
pub(crate) fn quit_name(pid: u32) -> String {
    format!("Local\\BraveModworks.manager.{pid}.quit")
}

/// Runs `action` each time another process raises `name`.
pub(crate) fn listen(name: &str, action: impl Fn() + Send + 'static) -> io::Result<()> {
    // SAFETY: the name is NUL-terminated, and a returned handle is ours to close.
    let event = unsafe {
        let handle = CreateEventW(std::ptr::null(), 0, 0, wide(name).as_ptr());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(handle)
    };
    thread::Builder::new()
        .name("manager-signal".into())
        // SAFETY: the thread owns the event for as long as it waits on it.
        .spawn(move || {
            while unsafe { WaitForSingleObject(event.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0 {
                action();
            }
        })
        .map(drop)
}

fn open(name: &str) -> Option<OwnedHandle> {
    // SAFETY: as in `listen`.
    unsafe {
        let handle = OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr());
        (!handle.is_null()).then(|| OwnedHandle::from_raw_handle(handle))
    }
}

/// Whether a process is listening for `name`.
pub(crate) fn heard(name: &str) -> bool {
    open(name).is_some()
}

/// Returns `false` when no process is listening for `name`.
pub(crate) fn raise(name: &str) -> bool {
    // SAFETY: the event stays open during the call.
    open(name).is_some_and(|event| unsafe { SetEvent(event.as_raw_handle()) } != 0)
}

pub(crate) fn on_show(identifier: &str, action: impl Fn() + Send + 'static) -> io::Result<()> {
    listen(&show_name(identifier), action)
}

/// Asks the running manager to show its window. This process was just started by
/// the person, so it may hand its right to take the foreground to that window.
pub(crate) fn show_running(identifier: &str) -> bool {
    // SAFETY: no pointers are passed.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    raise(&show_name(identifier))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn a_signal_reaches_its_listener_every_time_and_nobody_else() {
        let identifier = format!("org.example.signal-{}", std::process::id());
        assert!(!show_running(&identifier), "nobody is listening yet");
        let (heard_show, shows) = mpsc::channel();
        on_show(&identifier, move || heard_show.send(()).unwrap()).unwrap();
        for _ in 0..2 {
            assert!(show_running(&identifier));
            shows.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        assert!(!show_running(&format!("{identifier}.preview")));
        assert!(!heard(&quit_name(std::process::id())));
        assert!(shows.try_recv().is_err());
    }
}
