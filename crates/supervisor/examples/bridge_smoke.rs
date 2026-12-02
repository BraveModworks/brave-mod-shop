//! Synthetic two-process smoke: authenticated control frames over private
//! inherited stdio pipes. Not a native browser bridge or production transport.
use bms_supervisor::{generate_material, BridgeEndpoint, Control, Role, FRAME_LEN};
use std::{
    io::{self, Read, Write},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn send(
    writer: &mut impl Write,
    endpoint: &mut BridgeEndpoint,
    control: Control,
) -> io::Result<()> {
    let frame = endpoint
        .encode(control)
        .map_err(|e| io::Error::other(format!("encode: {e:?}")))?;
    writer.write_all(&frame)?;
    writer.flush()
}

fn expect(
    reader: &mut impl Read,
    endpoint: &mut BridgeEndpoint,
    control: Control,
) -> io::Result<()> {
    let mut frame = [0u8; FRAME_LEN];
    reader.read_exact(&mut frame)?;
    let actual = endpoint
        .decode(&frame)
        .map_err(|e| io::Error::other(format!("decode: {e:?}")))?;
    if actual != control {
        endpoint.close();
        return Err(io::Error::other("unexpected control"));
    }
    Ok(())
}

fn child() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut session = [0u8; 16];
    let mut key = [0u8; 32];
    input.read_exact(&mut session)?;
    input.read_exact(&mut key)?;
    let mut endpoint = BridgeEndpoint::new(Role::Adapter, session, &key);
    send(&mut output, &mut endpoint, Control::Ready)?;
    expect(&mut input, &mut endpoint, Control::Ping)?;
    send(&mut output, &mut endpoint, Control::Pong)?;
    expect(&mut input, &mut endpoint, Control::Stop)?;
    send(&mut output, &mut endpoint, Control::Stopped)
}

fn host() -> io::Result<()> {
    let (session, key) = generate_material().map_err(|_| io::Error::other("session RNG failed"))?;
    let mut process = Command::new(std::env::current_exe()?)
        .arg("--child")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut output = process.stdin.take().expect("piped stdin");
    let mut input = process.stdout.take().expect("piped stdout");
    let (tx, rx) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        let result = (|| {
            // The synthetic child was created by this process. Fresh material
            // travels only over its inherited private input pipe.
            output.write_all(&session)?;
            output.write_all(&key)?;
            output.flush()?;
            let mut endpoint = BridgeEndpoint::new(Role::Host, session, &key);
            expect(&mut input, &mut endpoint, Control::Ready)?;
            send(&mut output, &mut endpoint, Control::Ping)?;
            expect(&mut input, &mut endpoint, Control::Pong)?;
            send(&mut output, &mut endpoint, Control::Stop)?;
            expect(&mut input, &mut endpoint, Control::Stopped)
        })();
        let _ = tx.send(result);
    });
    let result = rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "synthetic bridge timed out"))
        .and_then(|result| result);
    if result.is_err() {
        let _ = process.kill();
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = process.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = process.kill();
            let _ = process.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "synthetic child did not exit",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    };
    worker
        .join()
        .map_err(|_| io::Error::other("bridge worker panicked"))?;
    result?;
    if !status.success() {
        return Err(io::Error::other("synthetic child failed"));
    }
    println!("private-pipe control exchange: ready, ping/pong, stop/stopped; child exited");
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => host(),
        [arg] if arg == "--child" => child(),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unexpected argument",
        )),
    }
}
