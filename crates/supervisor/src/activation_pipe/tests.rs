use super::*;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

fn token() -> [u8; 32] {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let process_and_test =
        (u128::from(std::process::id()) << 64) | u128::from(NEXT.fetch_add(1, Ordering::Relaxed));
    format!("{process_and_test:032x}")
        .into_bytes()
        .try_into()
        .unwrap()
}

#[test]
fn observes_both_peer_pids_and_exchanges_bytes() -> io::Result<()> {
    let token = token();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut server = ActivationPipe::create(&token, deadline)?;
    assert!(ActivationPipe::create(&token, deadline).is_err());
    let mut client = ActivationPipe::connect(&token, deadline)?;
    server.accept()?;
    assert_eq!(server.peer_pid()?, std::process::id());
    assert_eq!(client.peer_pid()?, std::process::id());
    client.write_all(b"ready")?;
    let mut buffer = [0; 5];
    server.read_exact(&mut buffer)?;
    assert_eq!(&buffer, b"ready");
    server.write_all(b"grant")?;
    client.read_exact(&mut buffer)?;
    assert_eq!(&buffer, b"grant");
    Ok(())
}

#[test]
fn cancels_an_unpaired_accept_at_deadline() -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_millis(150);
    let server = ActivationPipe::create(&token(), deadline)?;
    assert_eq!(server.accept().unwrap_err().kind(), io::ErrorKind::TimedOut);
    Ok(())
}

#[test]
fn cancels_a_pending_read_at_deadline() -> io::Result<()> {
    let token = token();
    let deadline = Instant::now() + Duration::from_millis(250);
    let mut server = ActivationPipe::create(&token, deadline)?;
    let _client = ActivationPipe::connect(&token, deadline)?;
    server.accept()?;
    assert_eq!(
        server.read(&mut [0]).unwrap_err().kind(),
        io::ErrorKind::TimedOut
    );
    Ok(())
}

#[test]
fn shortening_transport_deadline_cannot_extend_it() -> io::Result<()> {
    let start = Instant::now();
    let initial = start + Duration::from_secs(5);
    let shorter = start + Duration::from_secs(1);
    let mut pipe = ActivationPipe::create(&token(), initial)?;
    pipe.shorten_deadline(start + Duration::from_secs(60));
    assert_eq!(pipe.deadline, initial);
    pipe.shorten_deadline(shorter);
    assert_eq!(pipe.deadline, shorter);
    pipe.shorten_deadline(initial);
    assert_eq!(pipe.deadline, shorter);
    Ok(())
}

#[test]
fn rejects_noncanonical_pipe_tokens() {
    let deadline = Instant::now() + Duration::from_secs(5);
    for token in [[b'A'; 32], [b'\\'; 32], [0; 32]] {
        assert!(ActivationPipe::create(&token, deadline).is_err());
        assert!(ActivationPipe::connect(&token, deadline).is_err());
    }
}

#[test]
fn cancels_a_pending_write_at_deadline() -> io::Result<()> {
    let token = token();
    let deadline = Instant::now() + Duration::from_millis(250);
    let mut server = ActivationPipe::create(&token, deadline)?;
    let _client = ActivationPipe::connect(&token, deadline)?;
    server.accept()?;
    // The peer never drains the pipe; exceed its configured output buffer.
    let data = vec![0; 2 * 1024 * 1024];
    assert_eq!(
        server.write_all(&data).unwrap_err().kind(),
        io::ErrorKind::TimedOut
    );
    Ok(())
}

#[test]
fn clock_checks_do_not_abort_a_valid_pending_accept() -> io::Result<()> {
    let token = token();
    let deadline = Instant::now() + Duration::from_secs(5);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let server = ActivationPipe::create(&token, deadline)?
        .with_lease_clock(Rc::new(LeaseClock::new(now, now + 30)?))?;
    let (release, keep_open) = std::sync::mpsc::channel();
    let client = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        let pipe = ActivationPipe::connect(&token, deadline)?;
        let pid = pipe.peer_pid()?;
        let _ = keep_open.recv_timeout(Duration::from_secs(5));
        Ok::<u32, io::Error>(pid)
    });
    server.accept()?;
    release.send(()).expect("release client");
    assert_eq!(client.join().expect("client thread")?, std::process::id());
    Ok(())
}

#[test]
fn expired_lease_refuses_transport_before_accept() -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let pipe = ActivationPipe::create(&token(), deadline)?;
    assert!(LeaseClock::new(0, 1)
        .and_then(|clock| pipe.with_lease_clock(Rc::new(clock)))
        .is_err());
    Ok(())
}

#[test]
fn pending_io_checks_package_guard_and_refuses_after_revocation() -> io::Result<()> {
    let start = Instant::now();
    let deadline = start + Duration::from_secs(8);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let calls = std::cell::Cell::new(0);
    let guard = || {
        calls.set(calls.get() + 1);
        if calls.get() > 1 {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "test lease revoked",
            ))
        } else {
            Ok(())
        }
    };
    let server = ActivationPipe::create(&token(), deadline)?
        .with_lease_clock(Rc::new(LeaseClock::new(now, now + 30)?))?
        .with_guard(&guard)?;
    assert_eq!(
        server.accept().unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(server.accept().is_err());
    Ok(())
}

#[test]
fn panicking_guard_cancels_pending_io_without_unwinding() -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let calls = std::cell::Cell::new(0);
    let guard = || {
        calls.set(calls.get() + 1);
        assert_eq!(calls.get(), 1, "synthetic callback panic");
        Ok(())
    };
    let server = ActivationPipe::create(&token(), deadline)?
        .with_lease_clock(Rc::new(LeaseClock::new(now, now + 30)?))?
        .with_guard(&guard)?;
    assert_eq!(
        server.accept().unwrap_err().to_string(),
        "activation package guard panicked"
    );
    assert!(server.accept().is_err());
    Ok(())
}
