use bms_broker::{
    Broker, Capability, ChannelError, GuestChannel, Handle, HostChannel, SessionKey, WindowKey,
    MAX_PACKET_BYTES,
};
use bms_sdk::{load_directory, STOCK_LAYOUT};
use serde_json::{json, Value};
use std::path::PathBuf;

fn setup() -> (Broker, WindowKey, SessionKey, Handle) {
    let mut broker = Broker::new(0);
    let window = broker.add_window(false).unwrap();
    let package = load_directory(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples/compact-layout"),
    )
    .unwrap();
    let (session, handle) = broker
        .open_session(package, window, &[Capability::LayoutTabs], 0)
        .unwrap();
    (broker, window, session, handle)
}
fn frame(handle: Handle, id: u64, revision: u64) -> Vec<u8> {
    json!({"version":1,"requestId":id,"action":{"op":"claimLayout","handle":handle.wire(),"revision":revision,"tabHeightPx":32,"tabGapPx":2}}).to_string().into_bytes()
}
fn stock(b: &Broker, w: WindowKey) {
    assert_eq!(
        b.snapshot(w).unwrap().tab_height_px,
        STOCK_LAYOUT.tab_height_px
    );
}

#[test]
fn authenticated_roundtrip_and_explicit_disconnect() {
    let (mut b, w, s, h) = setup();
    let (mut host, mut bootstrap) = HostChannel::new(s).unwrap();
    let mut guest = GuestChannel::from_bootstrap(&bootstrap);
    bootstrap.fill(0);
    let packet = guest.request(&frame(h, 1, 1)).unwrap();
    let reply = host.receive(&mut b, &packet, 0).unwrap();
    let payload: Value = serde_json::from_slice(guest.response(&reply).unwrap()).unwrap();
    assert_eq!(payload["snapshot"]["tabHeightPx"], 32);
    let packet = guest.request(&frame(h, 1, 2)).unwrap();
    let reply = host.receive(&mut b, &packet, 0).unwrap();
    let payload: Value = serde_json::from_slice(guest.response(&reply).unwrap()).unwrap();
    assert_eq!(payload["error"], "STALE_STATE");
    host.close(&mut b).unwrap();
    stock(&b, w);
    assert_eq!(host.receive(&mut b, &packet, 0), Err(ChannelError::Closed));
}

#[test]
fn transport_replay_revokes_and_restores_stock() {
    let (mut b, w, s, h) = setup();
    let (mut host, key) = HostChannel::new(s).unwrap();
    let mut guest = GuestChannel::from_bootstrap(&key);
    let packet = guest.request(&frame(h, 1, 1)).unwrap();
    host.receive(&mut b, &packet, 0).unwrap();
    assert_eq!(
        host.receive(&mut b, &packet, 0),
        Err(ChannelError::Sequence)
    );
    stock(&b, w);
    assert_eq!(host.receive(&mut b, &packet, 0), Err(ChannelError::Closed));
}

#[test]
fn wrong_key_tampering_truncation_and_oversize_fail_closed() {
    for mode in 0..4 {
        let (mut b, w, s, h) = setup();
        let (mut host, key) = HostChannel::new(s).unwrap();
        let mut guest = GuestChannel::from_bootstrap(&key);
        let request = guest.request(&frame(h, 1, 1)).unwrap();
        let reply = host.receive(&mut b, &request, 0).unwrap();
        guest.response(&reply).unwrap();
        let mut packet = guest.request(&frame(h, 2, 2)).unwrap();
        match mode {
            0 => {
                let mut wrong = key;
                wrong[0] ^= 1;
                packet = GuestChannel::from_bootstrap(&wrong)
                    .request(&frame(h, 2, 2))
                    .unwrap();
            }
            1 => packet[15] ^= 1,
            2 => packet.truncate(12),
            _ => packet.resize(MAX_PACKET_BYTES + 1, 0),
        }
        assert!(host.receive(&mut b, &packet, 0).is_err());
        stock(&b, w);
        assert_eq!(host.receive(&mut b, &request, 0), Err(ChannelError::Closed));
    }
}

#[test]
fn cross_connection_and_response_reflection_are_rejected() {
    let (mut b, w, s, h) = setup();
    let (mut host, key) = HostChannel::new(s).unwrap();
    let mut guest = GuestChannel::from_bootstrap(&key);
    let packet = guest.request(&frame(h, 1, 1)).unwrap();
    let reply = host.receive(&mut b, &packet, 0).unwrap();
    assert_eq!(guest.response(&packet), Err(ChannelError::InvalidPacket));
    assert_eq!(guest.response(&reply), Err(ChannelError::Closed));
    assert_eq!(
        host.receive(&mut b, &reply, 0),
        Err(ChannelError::InvalidPacket)
    );
    stock(&b, w);
    let (mut b2, w2, s2, _) = setup();
    let (mut host2, _) = HostChannel::new(s2).unwrap();
    assert_eq!(
        host2.receive(&mut b2, &packet, 0),
        Err(ChannelError::Authentication)
    );
    stock(&b2, w2);
}

#[test]
fn authenticated_guest_still_cannot_request_ambient_access() {
    let (mut b, w, s, _) = setup();
    let (mut host, key) = HostChannel::new(s).unwrap();
    let mut guest = GuestChannel::from_bootstrap(&key);
    let packet = guest
        .request(
            br#"{"version":1,"requestId":1,"action":{"op":"readFile","path":"synthetic-secret"}}"#,
        )
        .unwrap();
    let reply = host.receive(&mut b, &packet, 0).unwrap();
    let payload: Value = serde_json::from_slice(guest.response(&reply).unwrap()).unwrap();
    assert_eq!(payload["error"], "INVALID_ARGUMENT");
    stock(&b, w);
}
