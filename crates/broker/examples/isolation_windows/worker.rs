//! Restricted first-party fixture. No launcher or profile-management imports.
use bms_broker::{GuestChannel, MAX_PACKET_BYTES};
use serde_json::Value;
use std::{
    cell::Cell,
    fs::File,
    io::{self, Read, Write},
    mem::size_of,
    net::TcpStream,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::{Command, ExitCode},
    ptr::{null, null_mut},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::*,
    System::{JobObjects::IsProcessInJob, Memory::*, Threading::*},
};
type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

fn require(value: bool, message: &'static str) -> TestResult<()> {
    if value {
        Ok(())
    } else {
        Err(message.into())
    }
}
fn win(value: i32, name: &'static str) -> TestResult<()> {
    if value != 0 {
        Ok(())
    } else {
        Err(format!("{name}: {}", io::Error::last_os_error()).into())
    }
}
fn handle(h: HANDLE, name: &'static str) -> TestResult<OwnedHandle> {
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return Err(format!("{name}: {}", io::Error::last_os_error()).into());
    }
    // SAFETY: caller passes a freshly returned, owned kernel handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

fn token(process: HANDLE) -> TestResult<OwnedHandle> {
    let mut t = null_mut();
    win(
        unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut t) },
        "OpenProcessToken",
    )?;
    handle(t, "token")
}
// Aligned storage for token structures containing pointers. Windows writes
// pointers into this buffer; keep storage alive while inspecting them.
fn token_info(token: &OwnedHandle, kind: TOKEN_INFORMATION_CLASS) -> TestResult<Vec<usize>> {
    let mut needed = 0;
    unsafe {
        GetTokenInformation(token.as_raw_handle(), kind, null_mut(), 0, &mut needed);
    }
    require(
        needed > 0 && needed <= 64 * 1024,
        "invalid token information size",
    )?;
    let mut buf = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    win(
        unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                kind,
                buf.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        },
        "GetTokenInformation",
    )?;
    Ok(buf)
}
fn send_packet(w: &mut impl Write, body: &[u8]) -> TestResult<()> {
    require(
        !body.is_empty() && body.len() <= MAX_PACKET_BYTES,
        "invalid packet length",
    )?;
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(body)?;
    w.flush()?;
    Ok(())
}
fn read_packet(r: &mut impl Read) -> TestResult<Vec<u8>> {
    let mut n = [0; 4];
    r.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    require(n > 0 && n <= MAX_PACKET_BYTES, "invalid packet length")?;
    let mut bytes = vec![0; n];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn child(mode: &str, args: &[String], stage: &Cell<u8>) -> TestResult<()> {
    // Never execute a denial or resource probe outside a verified container.
    stage.set(10);
    let t = token(unsafe { GetCurrentProcess() })?;
    stage.set(11);
    let is_container = token_info(&t, TokenIsAppContainer)?;
    stage.set(12);
    let caps = token_info(&t, TokenCapabilities)?;
    stage.set(13);
    require(
        unsafe { *is_container.as_ptr().cast::<u32>() } == 1
            && unsafe { *caps.as_ptr().cast::<u32>() } == 0,
        "fixture must be an AppContainer with zero capabilities",
    )?;
    let mut in_job = 0;
    stage.set(14);
    win(
        unsafe { IsProcessInJob(GetCurrentProcess(), null_mut(), &mut in_job) },
        "fixture job query",
    )?;
    require(in_job != 0, "fixture must be in a job")?;
    match mode {
        "protocol" | "protocol-replay" | "protocol-tamper" => {
            stage.set(20);
            let mut input = io::stdin().lock();
            let mut output = io::stdout().lock();
            let mut material = [0; 32];
            input.read_exact(&mut material)?;
            stage.set(21);
            let mut guest = GuestChannel::from_bootstrap(&material);
            material.fill(0);
            let frame = read_packet(&mut input)?;
            stage.set(22);
            let signed = guest.request(&frame).map_err(|_| "guest request")?;
            stage.set(23);
            send_packet(&mut output, &signed)?;
            stage.set(24);
            let response = read_packet(&mut input)?;
            stage.set(25);
            let body = guest
                .response(&response)
                .map_err(|_| "guest reply authentication")?;
            let reply: Value = serde_json::from_slice(body)?;
            stage.set(26);
            require(
                reply["snapshot"]["tabHeightPx"] == 32,
                "unexpected broker reply",
            )?;
            stage.set(27);
            if mode == "protocol-replay" {
                send_packet(&mut output, &signed)?;
            } else if mode == "protocol-tamper" {
                let mut second = guest.request(&frame).map_err(|_| "guest request")?;
                second[14] ^= 1;
                send_packet(&mut output, &second)?;
            }
            Ok(())
        }
        "denials" => {
            stage.set(30);
            require(args.len() == 2, "invalid fixture arguments")?;
            let mut output = io::stdout().lock();
            let mut passed = |marker: u8| -> TestResult<()> {
                output.write_all(&[marker])?;
                output.flush()?;
                Ok(())
            };
            // Only the specifically created synthetic fixture is ever opened.
            let exe = std::env::current_exe()?;
            let secret = exe
                .parent()
                .ok_or("no fixture directory")?
                .join("synthetic-secret.txt");
            let denied = File::open(secret)
                .err()
                .is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied);
            require(denied, "synthetic secret open was not denied")?;
            passed(b'P')?;
            let addr: std::net::SocketAddr = args[0].parse()?;
            require(
                addr.ip().is_loopback() && addr.is_ipv4(),
                "non-fixture network address",
            )?;
            let marker = match TcpStream::connect_timeout(&addr, Duration::from_millis(700)) {
                Err(e)
                    if e.kind() == io::ErrorKind::PermissionDenied
                        || e.raw_os_error() == Some(10013) =>
                {
                    b'P'
                }
                // Filtering may silently drop the connection. The host independently
                // verifies no accepted connection and a reachable listener.
                Err(e) if e.kind() == io::ErrorKind::TimedOut => b'T',
                _ => return Err("loopback socket was not blocked by denial or timeout".into()),
            };
            passed(marker)?;
            let parent = args[1].parse::<u32>()?;
            let process = unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_DUP_HANDLE, 0, parent) };
            if !process.is_null() {
                unsafe {
                    CloseHandle(process);
                }
                return Err("parent process access unexpectedly granted".into());
            }
            passed(b'P')?;
            let mut command = Command::new(std::env::current_exe()?);
            command.args(["--child", "noop"]);
            if let Ok(mut c) = command.spawn() {
                let _ = c.kill();
                let _ = c.wait();
                return Err("child process creation unexpectedly allowed".into());
            }
            passed(b'P')?;
            let memory = unsafe {
                VirtualAlloc(
                    null(),
                    96 * 1024 * 1024,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if !memory.is_null() {
                unsafe {
                    VirtualFree(memory, 0, MEM_RELEASE);
                }
                return Err("job memory limit did not reject allocation".into());
            }
            passed(b'P')?;
            Ok(())
        }
        "unlisted-handle" => {
            stage.set(31);
            require(args.len() == 1, "invalid fixture arguments")?;
            let event = args[0].parse::<usize>()? as HANDLE;
            // Report readiness immediately before the deliberate invalid-handle
            // probe. Windows may terminate the process for this access.
            io::stdout().write_all(b"R")?;
            io::stdout().flush()?;
            require(
                unsafe { SetEvent(event) } == 0,
                "unlisted event was accessible",
            )?;
            require(
                unsafe { GetLastError() } == ERROR_INVALID_HANDLE,
                "unexpected handle error",
            )?;
            Ok(())
        }
        "hang" => {
            stage.set(40);
            io::stdout().write_all(b"R")?;
            io::stdout().flush()?;
            thread::sleep(Duration::from_secs(30));
            Err("deadline did not terminate worker".into())
        }
        "cpu" => {
            stage.set(41);
            io::stdout().write_all(b"R")?;
            io::stdout().flush()?;
            let mut work = 1u64;
            loop {
                work = std::hint::black_box(work.wrapping_mul(6364136223846793005).wrapping_add(1));
            }
        }
        "noop" => Ok(()),
        _ => Err("unknown synthetic fixture mode".into()),
    }
}

pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stage = Cell::new(2);
    if args.first().is_some_and(|a| a == "--child") {
        return match args.get(1) {
            Some(mode) if child(mode, &args[2..], &stage).is_ok() => ExitCode::SUCCESS,
            _ => ExitCode::from(stage.get()),
        };
    }
    ExitCode::FAILURE
}
