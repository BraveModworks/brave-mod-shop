//! Windows-only synthetic isolation harness. A fresh profile is created only
//! on an explicitly selected disposable hosted runner. No loopback exemptions,
//! persistent ACL changes, real browser files or arbitrary guest.
mod runner_admission;
mod scratch;

use bms_broker::{Broker, Capability, ChannelError, HostChannel, MAX_PACKET_BYTES};
use bms_sdk::{load_directory, STOCK_LAYOUT};
use ring::rand::{SecureRandom, SystemRandom};
use scratch::Scratch;
use serde_json::json;
use std::{
    ffi::{c_void, OsStr},
    fs::File,
    io::{self, Read, Write},
    mem::{size_of, zeroed},
    net::{TcpListener, TcpStream},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    process::ExitCode,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{
        Authorization::*,
        Isolation::{
            CreateAppContainerProfile, DeleteAppContainerProfile,
            DeriveAppContainerSidFromAppContainerName,
        },
        *,
    },
    System::{JobObjects::*, Pipes::*, Threading::*},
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
fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}
fn handle(h: HANDLE, name: &'static str) -> TestResult<OwnedHandle> {
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return Err(format!("{name}: {}", io::Error::last_os_error()).into());
    }
    // SAFETY: caller passes a freshly returned, owned kernel handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

struct Sid(PSID);
impl Drop for Sid {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.0);
        }
    }
}
struct Profile {
    name: Vec<u16>,
    created: bool,
}
impl Profile {
    fn remove(&mut self) -> TestResult<()> {
        if self.created {
            let result = unsafe { DeleteAppContainerProfile(self.name.as_ptr()) };
            require(
                result >= 0,
                "Could not delete the task-owned AppContainer profile",
            )?;
            self.created = false;
        }
        Ok(())
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        if self.remove().is_err() {
            eprintln!("Could not remove the task-owned AppContainer profile.");
        }
    }
}
struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
fn sid_string(sid: PSID) -> TestResult<String> {
    let mut s = null_mut();
    win(
        unsafe { ConvertSidToStringSidW(sid, &mut s) },
        "ConvertSidToStringSidW",
    )?;
    let _guard = Local(s.cast());
    let mut n = 0;
    while unsafe { *s.add(n) } != 0 {
        n += 1;
    }
    Ok(String::from_utf16(unsafe {
        std::slice::from_raw_parts(s, n)
    })?)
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
fn current_user() -> TestResult<String> {
    let t = token(unsafe { GetCurrentProcess() })?;
    let data = token_info(&t, TokenUser)?;
    let info = unsafe { &*data.as_ptr().cast::<TOKEN_USER>() };
    sid_string(info.User.Sid)
}
fn verify_token(process: HANDLE, sid: PSID) -> TestResult<()> {
    let t = token(process)?;
    let container = token_info(&t, TokenIsAppContainer)?;
    require(
        unsafe { *container.as_ptr().cast::<u32>() } == 1,
        "child is not AppContainer",
    )?;
    let data = token_info(&t, TokenAppContainerSid)?;
    let info = unsafe { &*data.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>() };
    require(
        !info.TokenAppContainer.is_null() && unsafe { EqualSid(info.TokenAppContainer, sid) } != 0,
        "wrong AppContainer identity",
    )?;
    let caps = token_info(&t, TokenCapabilities)?;
    require(
        unsafe { *caps.as_ptr().cast::<u32>() } == 0,
        "unexpected capability SID",
    )
}
struct Attributes {
    storage: Vec<usize>,
}
impl Attributes {
    fn new(count: u32) -> TestResult<Self> {
        let mut bytes = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes);
        }
        require(
            bytes > 0 && bytes < 64 * 1024,
            "invalid attribute list size",
        )?;
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        win(
            unsafe {
                InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), count, 0, &mut bytes)
            },
            "Initialize attributes",
        )?;
        Ok(Self { storage })
    }
    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.storage.as_mut_ptr().cast()
    }
    fn set<T>(&mut self, id: u32, value: &T) -> TestResult<()> {
        win(
            unsafe {
                UpdateProcThreadAttribute(
                    self.ptr(),
                    0,
                    id as usize,
                    (value as *const T).cast(),
                    size_of::<T>(),
                    null_mut(),
                    null(),
                )
            },
            "Update attributes",
        )
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.ptr());
        }
    }
}

fn inheritable() -> SECURITY_ATTRIBUTES {
    SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    }
}
fn pipe() -> TestResult<(OwnedHandle, OwnedHandle)> {
    let (mut r, mut w) = (null_mut(), null_mut());
    win(
        unsafe { CreatePipe(&mut r, &mut w, &inheritable(), 4096) },
        "CreatePipe",
    )?;
    Ok((handle(r, "pipe read")?, handle(w, "pipe write")?))
}
fn not_inheritable(h: &OwnedHandle) -> TestResult<()> {
    win(
        unsafe { SetHandleInformation(h.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) },
        "SetHandleInformation",
    )
}
fn job() -> TestResult<OwnedHandle> {
    let job = handle(
        unsafe { CreateJobObjectW(null(), null()) },
        "CreateJobObjectW",
    )?;
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_PROCESS_TIME;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.BasicLimitInformation.PerProcessUserTimeLimit = 10_000_000; // one second of user CPU time
    limits.ProcessMemoryLimit = 64 * 1024 * 1024;
    win(
        unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        },
        "Set job limits",
    )?;
    Ok(job)
}

struct Child {
    process: OwnedHandle,
    job: OwnedHandle,
    input: File,
    output: File,
    exited: bool,
}
impl Drop for Child {
    fn drop(&mut self) {
        if !self.exited {
            // Job may not yet contain the process if setup failed. Terminate
            // the specific suspended/owned process as well. Never target by PID.
            unsafe {
                TerminateJobObject(self.job.as_raw_handle(), 1);
                TerminateProcess(self.process.as_raw_handle(), 1);
                WaitForSingleObject(self.process.as_raw_handle(), 5000);
            }
        }
    }
}
impl Child {
    fn start(scratch: &Scratch, sid: PSID, mode: &str, extra: &str) -> TestResult<Self> {
        // Child inherits exactly the two dedicated pipe ends. No other
        // handles, including deliberately inheritable synthetic event, pass.
        let (child_read, parent_write) = pipe()?;
        let (parent_read, child_write) = pipe()?;
        not_inheritable(&parent_write)?;
        not_inheritable(&parent_read)?;
        let handles = [child_read.as_raw_handle(), child_write.as_raw_handle()];
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: sid,
            Capabilities: null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };
        let policy: u32 = 1; // PROCESS_CREATION_CHILD_PROCESS_RESTRICTED
        let mut attrs = Attributes::new(3)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &policy)?;
        let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles[0];
        startup.StartupInfo.hStdOutput = handles[1];
        startup.StartupInfo.hStdError = null_mut();
        startup.lpAttributeList = attrs.ptr();
        let exe = scratch.exe.to_str().ok_or("non-Unicode fixture path")?;
        let dir = scratch
            .dir
            .to_str()
            .ok_or("non-Unicode fixture directory")?;
        let mut cmd = wide(format!("\"{exe}\" --child {mode} {extra}"));
        // No inherited application environment or secrets. Windows needs
        // LOCALAPPDATA to locate the isolated package profile and rewrites it
        // (and TEMP/TMP) to that profile during AppContainer creation.
        let system = std::env::var("SystemRoot")?;
        let local = std::env::var("LOCALAPPDATA")?;
        let drive = std::env::var("SystemDrive")?;
        let environment = wide(format!("LOCALAPPDATA={local}\0Path={system}\\System32;{system}\0SystemDrive={drive}\0SystemRoot={system}\0TEMP={dir}\0TMP={dir}\0"));
        let job = job()?;
        let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
        win(
            unsafe {
                CreateProcessW(
                    wide(&scratch.exe).as_ptr(),
                    cmd.as_mut_ptr(),
                    null(),
                    null(),
                    1,
                    CREATE_SUSPENDED
                        | CREATE_NO_WINDOW
                        | CREATE_UNICODE_ENVIRONMENT
                        | EXTENDED_STARTUPINFO_PRESENT,
                    environment.as_ptr().cast(),
                    wide(&scratch.dir).as_ptr(),
                    &startup.StartupInfo,
                    &mut info,
                )
            },
            "CreateProcessW AppContainer",
        )?;
        let process = handle(info.hProcess, "child process")?;
        let primary = handle(info.hThread, "child thread")?;
        let child = Self {
            process,
            job,
            input: File::from(parent_write),
            output: File::from(parent_read),
            exited: false,
        };
        drop(child_read);
        drop(child_write);
        win(
            unsafe {
                AssignProcessToJobObject(child.job.as_raw_handle(), child.process.as_raw_handle())
            },
            "Assign suspended child to job",
        )?;
        let mut in_job = 0;
        win(
            unsafe {
                IsProcessInJob(
                    child.process.as_raw_handle(),
                    child.job.as_raw_handle(),
                    &mut in_job,
                )
            },
            "IsProcessInJob",
        )?;
        require(in_job != 0, "child missing job")?;
        verify_token(child.process.as_raw_handle(), sid)?;
        require(
            unsafe { ResumeThread(primary.as_raw_handle()) } == 1,
            "failed to resume verified child",
        )?;
        Ok(child)
    }
    fn wait(&mut self, ms: u32) -> TestResult<Option<u32>> {
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), ms) } {
            WAIT_OBJECT_0 => {
                self.exited = true;
                let mut code = 0;
                win(
                    unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) },
                    "GetExitCodeProcess",
                )?;
                Ok(Some(code))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err("child wait failed".into()),
        }
    }
    fn exact(&mut self, bytes: &mut [u8], deadline: Instant) -> TestResult<()> {
        let mut offset = 0;
        while offset < bytes.len() {
            require(Instant::now() < deadline, "IPC deadline")?;
            let mut available = 0;
            let ok = unsafe {
                PeekNamedPipe(
                    self.output.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                )
            };
            if ok == 0 {
                let error = io::Error::last_os_error();
                let status = self.wait(1000)?.map(|code| format!("0x{code:08x}"));
                return Err(format!("Peek child pipe: {error}; child exit {status:?}").into());
            }
            if available == 0 {
                if let Some(code) = self.wait(0)? {
                    // Re-check once after exit: the child may have written its
                    // final bytes and exited between PeekNamedPipe and wait(0).
                    let mut trailing = 0;
                    let re_ok = unsafe {
                        PeekNamedPipe(
                            self.output.as_raw_handle(),
                            null_mut(),
                            0,
                            null_mut(),
                            &mut trailing,
                            null_mut(),
                        )
                    };
                    if re_ok != 0 && trailing > 0 {
                        let n = (bytes.len() - offset).min(trailing as usize);
                        self.output.read_exact(&mut bytes[offset..offset + n])?;
                        offset += n;
                        continue;
                    }
                    return Err(
                        format!("child exited before sending message (0x{code:08x})").into(),
                    );
                }
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            let n = (bytes.len() - offset).min(available as usize);
            self.output.read_exact(&mut bytes[offset..offset + n])?;
            offset += n;
        }
        Ok(())
    }
    fn packet(&mut self) -> TestResult<Vec<u8>> {
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut length = [0; 4];
        self.exact(&mut length, deadline)?;
        let length = u32::from_le_bytes(length) as usize;
        require(
            length > 0 && length <= MAX_PACKET_BYTES,
            "oversized child frame",
        )?;
        let mut data = vec![0; length];
        self.exact(&mut data, deadline)?;
        Ok(data)
    }
    fn expect_exit(&mut self, expected: u32) -> TestResult<()> {
        let actual = self.wait(4000)?;
        if actual == Some(expected) {
            Ok(())
        } else {
            Err(format!("unexpected fixture exit status: {actual:?}").into())
        }
    }
    fn user_time_ticks(&self) -> TestResult<u64> {
        let mut creation: FILETIME = unsafe { zeroed() };
        let mut exit: FILETIME = unsafe { zeroed() };
        let mut kernel: FILETIME = unsafe { zeroed() };
        let mut user: FILETIME = unsafe { zeroed() };
        win(
            unsafe {
                GetProcessTimes(
                    self.process.as_raw_handle(),
                    &mut creation,
                    &mut exit,
                    &mut kernel,
                    &mut user,
                )
            },
            "GetProcessTimes",
        )?;
        Ok((u64::from(user.dwHighDateTime) << 32) | u64::from(user.dwLowDateTime))
    }
    fn kill(&mut self) -> TestResult<()> {
        win(
            unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) },
            "TerminateJobObject",
        )?;
        require(self.wait(4000)?.is_some(), "worker did not terminate")
    }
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
fn run(hosted: bool) -> TestResult<()> {
    let mut random = [0u8; 16];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| "RNG failure")?;
    let suffix = random
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    let mut raw = null_mut();
    let mut profile = Profile {
        name: wide(format!("bms.probe.{suffix}")),
        created: false,
    };
    // The local mode never creates OS profile files. A hosted, disposable
    // runner may create and delete one uniquely named profile for this test.
    let hr = if hosted {
        let result = unsafe {
            CreateAppContainerProfile(
                profile.name.as_ptr(),
                profile.name.as_ptr(),
                wide("Synthetic capability broker isolation fixture").as_ptr(),
                null(),
                0,
                &mut raw,
            )
        };
        // Do not accept or delete an already existing profile.
        profile.created = result == 0;
        result
    } else {
        unsafe { DeriveAppContainerSidFromAppContainerName(profile.name.as_ptr(), &mut raw) }
    };
    require(
        hr == 0 && !raw.is_null(),
        "AppContainer profile or SID setup failed",
    )?;
    let sid = Sid(raw);
    let package_sid = sid_string(sid.0)?;
    let user = current_user()?;
    let scratch = Scratch::create(&package_sid, &user, &suffix)?;
    scratch.verify_permissions(&package_sid, &user)?;
    if !hosted {
        scratch.finish()?;
        println!("PASS: protected synthetic fixture DACLs and cleanup");
        println!(
            "NOT RUN: AppContainer process isolation; disposable hosted qualification required"
        );
        return Ok(());
    }
    let package = load_directory(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples/compact-layout"),
    )?;
    for (mode, expected) in [
        ("protocol", None),
        ("protocol-replay", Some(ChannelError::Sequence)),
        ("protocol-tamper", Some(ChannelError::Authentication)),
    ] {
        let mut broker = Broker::new(0);
        let window = broker.add_window(false).map_err(|_| "synthetic window")?;
        let (session, scope) = broker
            .open_session(package.clone(), window, &[Capability::LayoutTabs], 0)
            .map_err(|_| "broker session")?;
        let (mut host, mut material) =
            HostChannel::new(session).map_err(|_| "channel initialization")?;
        let result = (|| -> TestResult<()> {
            let mut process = Child::start(&scratch, sid.0, mode, "")?;
            let body=json!({"version":1,"requestId":1,"action":{"op":"claimLayout","handle":scope.wire(),"revision":1,"tabHeightPx":32,"tabGapPx":2}}).to_string();
            process.input.write_all(&material)?;
            material.fill(0);
            send_packet(&mut process.input, body.as_bytes())?;
            let incoming = process.packet()?;
            let reply = host
                .receive(&mut broker, &incoming, 0)
                .map_err(|_| "authenticated broker dispatch")?;
            send_packet(&mut process.input, &reply)?;
            if let Some(error) = expected {
                let incoming = process.packet()?;
                require(
                    host.receive(&mut broker, &incoming, 0) == Err(error),
                    "invalid IPC was not rejected",
                )?;
                require(
                    broker
                        .snapshot(window)
                        .map_err(|_| "snapshot")?
                        .tab_height_px
                        == STOCK_LAYOUT.tab_height_px,
                    "invalid IPC did not revoke layout ownership",
                )?;
            }
            process.expect_exit(0)?;
            Ok(())
        })();
        material.fill(0);
        host.close(&mut broker).map_err(|_| "session revoke")?;
        require(
            broker
                .snapshot(window)
                .map_err(|_| "snapshot")?
                .tab_height_px
                == STOCK_LAYOUT.tab_height_px,
            "stock restoration failed",
        )?;
        result?;
        println!("PASS: {mode} over authenticated AppContainer pipe, scoped session revoked");
    }
    {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        let baseline = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
        let (accepted, _) = listener.accept()?;
        drop(baseline);
        drop(accepted);
        let extra = format!("{addr} {}", std::process::id());
        let mut process = Child::start(&scratch, sid.0, "denials", &extra)?;
        for label in [
            "synthetic file",
            "loopback network",
            "parent process",
            "child process",
            "job memory",
        ] {
            let mut passed = [0];
            process
                .exact(&mut passed, Instant::now() + Duration::from_secs(4))
                .map_err(|error| format!("{label} denial not verified: {error}"))?;
            if label == "loopback network" {
                require(
                    passed == *b"P" || passed == *b"T",
                    "invalid network result marker",
                )?;
                listener.set_nonblocking(true)?;
                require(
                    listener
                        .accept()
                        .err()
                        .is_some_and(|e| e.kind() == io::ErrorKind::WouldBlock),
                    "worker connection reached the synthetic listener",
                )?;
                listener.set_nonblocking(false)?;
                let baseline = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
                let (accepted, _) = listener.accept()?;
                drop(baseline);
                drop(accepted);
                println!("PASS: loopback network blocked ({}; listener reachable before/after, no worker connection)", if passed == *b"T" { "timeout" } else { "access denied" });
            } else {
                require(passed == *b"P", "invalid denial result marker")?;
                println!("PASS: {label} denial");
            }
        }
        process.expect_exit(0)?;
    }
    {
        let event = handle(
            unsafe { CreateEventW(&inheritable(), 1, 0, null()) },
            "Create synthetic event",
        )?;
        let extra = format!("{}", event.as_raw_handle() as usize);
        let mut process = Child::start(&scratch, sid.0, "unlisted-handle", &extra)?;
        let mut ready = [0];
        process.exact(&mut ready, Instant::now() + Duration::from_secs(4))?;
        require(ready == *b"R", "invalid handle fixture readiness")?;
        // A strict handle check can terminate the worker with STATUS_INVALID_HANDLE.
        // Accept only that exact status or a clean exit after ERROR_INVALID_HANDLE.
        require(
            matches!(process.wait(4000)?, Some(0 | 0xc0000008)),
            "unlisted handle denial not verified",
        )?;
        require(
            unsafe { WaitForSingleObject(event.as_raw_handle(), 0) } == WAIT_TIMEOUT,
            "unlisted event was signaled",
        )?;
        println!("PASS: unlisted inheritable handle denied, host event unsignaled");
    }
    println!("PASS: synthetic secret, loopback network, parent process, inherited-handle, child-process and memory-limit denial");
    {
        let mut process = Child::start(&scratch, sid.0, "hang", "")?;
        let mut ready = [0];
        process.exact(&mut ready, Instant::now() + Duration::from_secs(4))?;
        require(
            ready == *b"R" && process.wait(300)?.is_none(),
            "hang fixture did not reach timeout",
        )?;
        process.kill()?;
    }
    println!("PASS: deadline termination of verified worker");
    {
        let mut process = Child::start(&scratch, sid.0, "cpu", "")?;
        let mut ready = [0];
        process.exact(&mut ready, Instant::now() + Duration::from_secs(4))?;
        require(ready == *b"R", "CPU fixture did not start")?;
        // Windows checks CPU-time limits periodically, not after a fixed wall
        // clock duration. Keep a separate bounded wall deadline and verify the
        // process really accumulated the configured user-mode CPU budget.
        let status = process.wait(20_000)?;
        let user_ticks = process.user_time_ticks()?;
        require(
            status.is_some_and(|code| code != 0) && user_ticks >= 10_000_000,
            "CPU job limit did not terminate worker after consuming its budget",
        )
        .map_err(|e| format!("{e}; exit={status:?}, user CPU ticks={user_ticks}"))?;
    }
    println!("PASS: CPU resource limit");
    scratch.finish()?;
    profile.remove()?;
    println!("PASS: task-owned AppContainer profile removed");
    Ok(())
}
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hosted = match args.as_slice() {
        [mode] if mode == "--fixture-only" => false,
        [mode]
            if runner_admission::allows_profile(
                mode,
                std::env::var("GITHUB_ACTIONS").ok().as_deref(),
                std::env::var("RUNNER_ENVIRONMENT").ok().as_deref(),
                std::env::var("RUNNER_NAME").ok().as_deref(),
            ) =>
        {
            true
        }
        _ => {
            eprintln!(
                "Use --fixture-only locally or the provider-specific mode on an approved disposable CI runner."
            );
            return ExitCode::FAILURE;
        }
    };
    match run(hosted) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Isolation probe failed closed: {e}");
            ExitCode::FAILURE
        }
    }
}
