//! Opt-in verification of a trusted standalone first-party C++ fixture.
//! Not a general peer launcher, injection mechanism, or production transport.
use crate::stock_identity::{process_image_path, PinnedFile};
use crate::{generate_material, BridgeEndpoint, Control, Role, FRAME_LEN};
use std::{
    io::{self, Read, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_secs(5);
#[derive(Clone, Copy)]
enum Trial {
    Normal,
    Tampered,
    Replay,
}

struct ChildGuard(Child);
impl ChildGuard {
    fn terminate_and_wait(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(2) {
                if matches!(self.0.try_wait(), Ok(Some(_))) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.terminate_and_wait();
    }
}

fn wire_send(writer: &mut impl Write, frame: &[u8; FRAME_LEN]) -> io::Result<()> {
    writer.write_all(frame)?;
    writer.flush()
}
fn expect(
    reader: &mut impl Read,
    endpoint: &mut BridgeEndpoint,
    expected: Control,
) -> io::Result<()> {
    let mut frame = [0u8; FRAME_LEN];
    reader.read_exact(&mut frame)?;
    if endpoint.decode(&frame) != Ok(expected) {
        return Err(io::Error::other(
            "native fixture returned unexpected authenticated control",
        ));
    }
    Ok(())
}

fn exchange(mut input: impl Read, mut output: impl Write, trial: Trial) -> io::Result<()> {
    let (session, key) = generate_material().map_err(|_| io::Error::other("OS RNG failed"))?;
    let mut endpoint = BridgeEndpoint::new(Role::Host, session, &key);
    output.write_all(&session)?;
    output.write_all(&key)?;
    output.flush()?;
    expect(&mut input, &mut endpoint, Control::Ready)?;
    let mut ping = endpoint
        .encode(Control::Ping)
        .map_err(|_| io::Error::other("encode ping failed"))?;
    if matches!(trial, Trial::Tampered) {
        ping[32] ^= 1;
    }
    wire_send(&mut output, &ping)?;
    if !matches!(trial, Trial::Tampered) {
        expect(&mut input, &mut endpoint, Control::Pong)?;
        if matches!(trial, Trial::Replay) {
            wire_send(&mut output, &ping)?;
        } else {
            let stop = endpoint
                .encode(Control::Stop)
                .map_err(|_| io::Error::other("encode stop failed"))?;
            wire_send(&mut output, &stop)?;
            expect(&mut input, &mut endpoint, Control::Stopped)?;
        }
    }
    drop(output);
    let mut extra = [0];
    if input.read(&mut extra)? != 0 {
        return Err(io::Error::other(
            "unexpected native peer output after final control",
        ));
    }
    Ok(())
}

fn run_trial(exe: &Path, pinned: &PinnedFile, trial: Trial) -> io::Result<()> {
    pinned.verify_observed(exe)?;
    let mut command = Command::new(exe);
    command
        .current_dir(
            exe.parent()
                .ok_or_else(|| io::Error::other("missing fixture parent"))?,
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_clear()
        .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    let mut child = ChildGuard(command.spawn()?);
    // Only the actual launched child's process handle is queried.
    // No key material is sent until its reported image matches the pinned file.
    pinned.verify_observed(&process_image_path(child.0.as_raw_handle())?)?;
    if child.0.try_wait()?.is_some() {
        return Err(io::Error::other("native fixture exited before bootstrap"));
    }
    let output = child
        .0
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("missing private input pipe"))?;
    let input = child
        .0
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing private output pipe"))?;
    let (tx, rx) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        let _ = tx.send(exchange(input, output, trial));
    });
    let exchange_result = match rx.recv_timeout(DEADLINE) {
        Ok(result) => result,
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "native fixture exchange timed out",
        )),
    };
    if let Err(error) = exchange_result {
        child.terminate_and_wait();
        let _ = worker.join();
        return Err(error);
    }
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.0.try_wait()? {
            break status;
        }
        if start.elapsed() >= DEADLINE {
            child.terminate_and_wait();
            let _ = worker.join();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "native fixture exit timed out",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    };
    worker
        .join()
        .map_err(|_| io::Error::other("native fixture worker panicked"))?;
    let expected = if matches!(trial, Trial::Normal) {
        0
    } else {
        12
    };
    if status.code() != Some(expected) {
        return Err(io::Error::other("native fixture unexpected exit code"));
    }
    Ok(())
}

/// Run the known, independently hashed development fixture and verify successful
/// native interoperability plus authenticated tamper/replay refusal. Caller must
/// trust the build directory and expected digest. Not callable by community mods.
pub fn verify_native_peer_fixture(exe: &Path, expected: [u8; 32]) -> io::Result<()> {
    if !exe
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("bms-native-peer-smoke.exe"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected first-party native fixture",
        ));
    }
    let pinned = PinnedFile::verify_sha256(exe, expected)?;
    for trial in [Trial::Normal, Trial::Tampered, Trial::Replay] {
        run_trial(exe, &pinned, trial)?;
    }
    Ok(())
}
