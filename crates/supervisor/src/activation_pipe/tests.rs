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
