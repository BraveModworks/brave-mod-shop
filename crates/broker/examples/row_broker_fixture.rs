//! Offline cross-repository authoring fixture. No browser or guest loader.
use bms_broker::{
    Broker, Capability, GuestChannel, Handle, HostChannel, NativeRowModel, MAX_FRAME_BYTES,
};
use bms_sdk::{
    rows::{RowMember, RowModel, ACTIVE, COLLAPSED_HEADER, GROUP_HEADER, PRIMARY_ONLY},
    validate,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, Read, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    revision: u64,
    rows: Vec<u8>,
}

fn exchange(
    b: &mut Broker,
    host: &mut HostChannel,
    guest: &mut GuestChannel,
    id: u64,
    action: Value,
) -> io::Result<Value> {
    let data = json!({"version":1,"requestId":id,"action":action}).to_string();
    let invalid = |e| io::Error::other(format!("fixture channel: {e:?}"));
    let packet = guest.request(data.as_bytes()).map_err(invalid)?;
    let reply = host.receive(b, &packet, 0).map_err(invalid)?;
    serde_json::from_slice(guest.response(&reply).map_err(invalid)?).map_err(io::Error::other)
}

fn action(op: &str, handle: Handle) -> Value {
    json!({"op":op,"handle":handle.wire()})
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let native_projection = match args.as_slice() {
        [] => false,
        [arg] if arg == "--native-projection" => true,
        _ => return Err("unsupported fixture option".into()),
    };
    let package = validate(br#"{"schemaVersion":1,"id":"org.example.row-fixture","name":"Row fixture","version":"0.1.0","sdk":">=0.1.0 <0.2.0","entry":{"kind":"declarative","path":"layout.json"},"capabilities":["ui.layout.tabs","ui.layout.rows"],"slots":[{"id":"tab-strip","mode":"exclusive"}],"license":"LicenseRef-Example-Only"}"#,
        br#"{"tabHeightPx":32,"tabGapPx":2}"#,None)?;
    let mut b = Broker::new(0);
    let w = b
        .add_window(false)
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    let mut model = RowModel {
        width_px: 800,
        height_px: 32,
        gap_px: 2,
        row_gap_px: 4,
        items: vec![
            RowMember(80, 80, PRIMARY_ONLY, 0),
            RowMember(56, 56, PRIMARY_ONLY | GROUP_HEADER, 1),
            RowMember(140, 64, ACTIVE, 1),
            RowMember(140, 64, 0, 1),
            RowMember(56, 56, PRIMARY_ONLY | GROUP_HEADER, 2),
            RowMember(140, 64, 0, 2),
            RowMember(140, 64, 0, 2),
            RowMember(140, 64, 0, 0),
        ],
    };
    let capture = if native_projection {
        model.items[4].2 |= COLLAPSED_HEADER;
        model.items.drain(5..7);
        let c = NativeRowModel {
            window: w,
            item_keys: (1..=model.items.len() as u64).map(|i| i * 101).collect(),
            model,
        };
        b.publish_native_rows(w, 1, Some(c.clone()))
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        Some(c)
    } else {
        b.replace_row_model(w, Some(model))
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        None
    };
    let (s, h) = b
        .open_session(
            package,
            w,
            &[Capability::LayoutTabs, Capability::LayoutRows],
            0,
        )
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    let (mut host, mut key) =
        HostChannel::new(s).map_err(|e| io::Error::other(format!("{e:?}")))?;
    let mut guest = GuestChannel::from_bootstrap(&key);
    key.fill(0);
    let snapshot = exchange(&mut b, &mut host, &mut guest, 1, action("readRows", h))?;
    if snapshot["ok"] != true {
        return Err("readRows rejected".into());
    }
    println!("{}", snapshot["snapshot"]);
    io::stdout().flush()?;
    let mut bytes = Vec::new();
    io::stdin()
        .take((MAX_FRAME_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err("intent too large".into());
    }
    let intent: Intent = serde_json::from_slice(&bytes)?;
    let reply = exchange(
        &mut b,
        &mut host,
        &mut guest,
        2,
        json!({"op":"claimRows","handle":h.wire(),"revision":intent.revision,"rows":intent.rows}),
    )?;
    let plan = b
        .row_plan(w)
        .map_err(|e| io::Error::other(format!("{e:?}")))?
        .cloned();
    let resolved = if let Some(c) = &capture {
        let rev = b
            .snapshot(w)
            .map_err(|e| io::Error::other(format!("{e:?}")))?
            .revision;
        let authorized = b
            .resolve_native_rows(w, 1, rev, c)
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        if authorized.is_some() != plan.is_some() {
            return Err("projection/claim mismatch".into());
        }
        authorized.is_some()
    } else {
        false
    };
    host.close(&mut b)
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    let mut restored = b
        .row_plan(w)
        .map_err(|e| io::Error::other(format!("{e:?}")))?
        .is_none();
    if let Some(c) = &capture {
        let rev = b
            .snapshot(w)
            .map_err(|e| io::Error::other(format!("{e:?}")))?
            .revision;
        restored &= b
            .resolve_native_rows(w, 1, rev, c)
            .map_err(|e| io::Error::other(format!("{e:?}")))?
            .is_none();
    }
    println!(
        "{}",
        json!({"reply":reply,"plan":plan,"restored":restored,"nativeResolved":resolved})
    );
    Ok(())
}
