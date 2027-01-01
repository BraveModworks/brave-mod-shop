//! Local byte-stream transport for the isolated Brave activation exchange.
use std::{
    io::{self, Read, Write},
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    rc::Rc,
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{
        GetLastError, ERROR_BROKEN_PIPE, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING,
        ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_TIMEOUT,
    },
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
        OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    },
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId,
            GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_TYPE_BYTE, PIPE_WAIT,
        },
        Threading::CreateEventW,
        IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED},
    },
};

mod clock;
mod security;
pub(crate) use clock::{check_guard, LeaseClock};
use clock::{GuardCheck, CHECK_INTERVAL_MS};
use security::user_descriptor;

const PIPE_BUFFER: u32 = 4096;

/// The caller's buffers and event must outlive this guard. On any early
/// return or panic, drain the specific operation before they go out of scope.
struct PendingOperation<'a> {
    pipe: HANDLE,
    op: &'a OVERLAPPED,
    armed: bool,
}

impl Drop for PendingOperation<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut count = 0;
            // SAFETY: this guard is dropped before the operation, event and
            // caller's buffers; the blocking result drains cancellation.
            unsafe {
                CancelIoEx(self.pipe, self.op);
                GetOverlappedResult(self.pipe, self.op, &mut count, 1);
            }
        }
    }
}

pub(crate) struct ActivationPipe<'g> {
    handle: OwnedHandle,
    deadline: Instant,
    server: bool,
    clock: Option<Rc<LeaseClock>>,
    guard: Option<GuardCheck<'g>>,
}

impl<'g> ActivationPipe<'g> {
    pub(crate) fn create(token: &[u8; 32], deadline: Instant) -> io::Result<Self> {
        remaining(deadline)?;
        let name = pipe_name(token)?;
        let descriptor = user_descriptor()?;
        let attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        // SAFETY: NUL-terminated local name, initialized attributes and live descriptor.
        let raw = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                PIPE_BUFFER,
                PIPE_BUFFER,
                0,
                &attrs,
            )
        };
        Ok(Self {
            handle: handle(raw)?,
            deadline,
            server: true,
            clock: None,
            guard: None,
        })
    }

    pub(crate) fn connect(token: &[u8; 32], deadline: Instant) -> io::Result<Self> {
        remaining(deadline)?;
        let name = pipe_name(token)?;
        // SAFETY: NUL-terminated local name. The supervisor creates the pipe before launch.
        let raw = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        Ok(Self {
            handle: handle(raw)?,
            deadline,
            server: false,
            clock: None,
            guard: None,
        })
    }

    /// Keep a signed lease's expiry and observed clock floor enforceable even
    /// if the peer stalls after activation. Never extend the monotonic limit.
    pub(crate) fn with_lease_clock(mut self, clock: Rc<LeaseClock>) -> io::Result<Self> {
        if !self.server {
            return Err(io::Error::other("expected lease-owning pipe server"));
        }
        clock.check()?;
        self.clock = Some(clock);
        Ok(self)
    }

    pub(crate) fn with_guard(mut self, guard: &'g dyn Fn() -> io::Result<()>) -> io::Result<Self> {
        if !self.server || self.clock.is_none() {
            return Err(io::Error::other("expected lease-owning pipe server"));
        }
        self.guard = Some(GuardCheck::new(guard)?);
        Ok(self)
    }

    /// Limit subsequent operations without replacing the lease clock or guard.
    /// A later phase must never extend the original transport deadline.
    pub(crate) fn shorten_deadline(&mut self, deadline: Instant) {
        self.deadline = self.deadline.min(deadline);
    }

    fn wait_budget(&self) -> io::Result<u32> {
        let budget = remaining(self.deadline)?;
        if let Some(clock) = &self.clock {
            clock.check()?;
            if let Some(guard) = &self.guard {
                guard.check()?;
                clock.check()?;
            }
            Ok(remaining(self.deadline)?.min(CHECK_INTERVAL_MS))
        } else {
            Ok(budget)
        }
    }

    pub(crate) fn accept(&self) -> io::Result<()> {
        if !self.server {
            return Err(io::Error::other("expected activation pipe server"));
        }
        self.overlapped(|pipe, op, _| {
            // SAFETY: live server handle and operation storage held until completion.
            unsafe {
                let result = ConnectNamedPipe(pipe, op);
                if result == 0 && GetLastError() == ERROR_PIPE_CONNECTED {
                    1
                } else {
                    result
                }
            }
        })?;
        Ok(())
    }

    pub(crate) fn peer_pid(&self) -> io::Result<u32> {
        let mut pid = 0;
        // SAFETY: live connected pipe handle and writable PID output.
        let success = unsafe {
            let pipe = self.handle.as_raw_handle();
            if self.server {
                GetNamedPipeClientProcessId(pipe, &mut pid)
            } else {
                GetNamedPipeServerProcessId(pipe, &mut pid)
            }
        };
        if success == 0 {
            return Err(io::Error::last_os_error());
        }
        if pid == 0 {
            return Err(io::Error::other("activation pipe peer PID missing"));
        }
        Ok(pid)
    }

    fn overlapped(
        &self,
        start: impl FnOnce(HANDLE, &mut OVERLAPPED, &mut u32) -> i32,
    ) -> io::Result<usize> {
        self.wait_budget()?;
        // SAFETY: unnamed, noninheritable, manual-reset event used by this operation alone.
        let event = handle(unsafe { CreateEventW(null(), 1, 0, null()) })?;
        let pipe = self.handle.as_raw_handle();
        let mut op = OVERLAPPED {
            hEvent: event.as_raw_handle(),
            ..Default::default()
        };
        let mut count = 0;
        if start(pipe, &mut op, &mut count) == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
            let mut pending = PendingOperation {
                pipe,
                op: &op,
                armed: true,
            };
            self.wait_pending(pipe, &op, &mut count)?;
            pending.armed = false;
        }
        self.wait_budget()?;
        Ok(count as usize)
    }

    fn wait_pending(&self, pipe: HANDLE, op: &OVERLAPPED, count: &mut u32) -> io::Result<()> {
        loop {
            let millis = self.wait_budget()?;
            // SAFETY: the caller owns the pending operation and all buffers,
            // and drains it on every error from this method.
            if unsafe { GetOverlappedResultEx(pipe, op, count, millis, 0) } != 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error().map(|value| value as u32) {
                Some(WAIT_TIMEOUT | ERROR_IO_INCOMPLETE) if self.clock.is_some() => {
                    // This is a bounded clock-check interval, not a new
                    // operation or deadline. Refuse on expiry or rollback.
                    continue;
                }
                Some(WAIT_TIMEOUT | ERROR_IO_INCOMPLETE) => return Err(timed_out()),
                _ => return Err(error),
            }
        }
    }
}

impl Read for ActivationPipe<'_> {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let len = data.len().min(u32::MAX as usize) as u32;
        match self.overlapped(|pipe, op, count| {
            // SAFETY: data remains live through completion or cancellation.
            unsafe { ReadFile(pipe, data.as_mut_ptr(), len, count, op) }
        }) {
            Err(error) if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => Ok(0),
            result => result,
        }
    }
}

impl Write for ActivationPipe<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let len = data.len().min(u32::MAX as usize) as u32;
        self.overlapped(|pipe, op, count| {
            // SAFETY: data remains live through completion or cancellation.
            unsafe { WriteFile(pipe, data.as_ptr(), len, count, op) }
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        // Each write already waits for kernel completion. Avoid FlushFileBuffers,
        // which can wait indefinitely for the peer to consume the write.
        Ok(())
    }
}

fn pipe_name(token: &[u8; 32]) -> io::Result<Vec<u16>> {
    if !token.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(io::Error::other("invalid activation pipe token"));
    }
    Ok(r"\\.\pipe\bms-runtime-preview-"
        .encode_utf16()
        .chain(token.iter().copied().map(u16::from))
        .chain([0])
        .collect())
}

fn handle(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful Win32 call transfers this handle to its caller.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "activation pipe deadline reached")
}

fn remaining(deadline: Instant) -> io::Result<u32> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(timed_out());
    }
    // Round up to milliseconds without ever passing the INFINITE sentinel.
    Ok(remaining
        .as_nanos()
        .div_ceil(1_000_000)
        .min(u128::from(u32::MAX - 1)) as u32)
}

#[cfg(test)]
mod tests;
