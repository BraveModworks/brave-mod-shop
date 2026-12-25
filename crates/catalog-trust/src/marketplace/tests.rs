use super::*;
use crate::{digest, selection::review::Preview};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
};

const VERSION_ID: &str = "c8d06474-1908-42eb-a543-ddc50101459b";
const TICKET_ID: &str = "46f07acb-447d-44fd-875f-befe58630292";
const PACKAGE: [u8; 64] = [42; 64];

fn metadata(payload: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"signed": payload, "signatures": [{}]})).unwrap()
}

fn metadata_binding(bytes: &[u8]) -> serde_json::Value {
    json!({"version": 1, "length": bytes.len(), "hashes": {"sha256": digest(bytes)}})
}

#[test]
fn collects_only_canonical_metadata_and_policy_without_the_index() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let source =
        MarketplacePackages::with_origin(Url::parse(&format!("http://{address}/")).unwrap())
            .unwrap();
    let policy = br#"{"schema_version":1,"revoked_sha256":[]}"#.to_vec();
    let index = b"{}";
    let top = metadata(json!({"_type": "targets", "version": 1, "targets": {
        "policy/revocations.json": metadata_binding(&policy),
        "catalog/index.json": metadata_binding(index),
        "unrelated.json": metadata_binding(index),
    }}));
    let snapshot = metadata(json!({"_type": "snapshot", "version": 1,
        "meta": {"targets.json": metadata_binding(&top)}}));
    let timestamp = metadata(json!({"_type": "timestamp", "version": 1,
        "meta": {"snapshot.json": metadata_binding(&snapshot)}}));
    let root = metadata(json!({"_type": "root", "version": 1,
        "consistent_snapshot": true, "keys": {}}));
    let policy_path = format!("targets/policy/{}.revocations.json", digest(&policy));
    let index_path = format!("targets/catalog/{}.index.json", digest(index));
    let response = |path: &str, status, bytes| {
        (
            format!("GET /v1/catalog/{path}"),
            status,
            "application/json",
            bytes,
        )
    };
    let responses = vec![
        response("metadata/2.root.json", "404 Not Found", vec![]),
        response("metadata/timestamp.json", "200 OK", timestamp.clone()),
        response("metadata/1.snapshot.json", "200 OK", snapshot.clone()),
        response("metadata/1.targets.json", "200 OK", top.clone()),
        response(&policy_path, "200 OK", policy.clone()),
        response(&index_path, "404 Not Found", vec![]),
    ];
    let server = thread::spawn(move || serve(listener, responses));
    let files = runtime.block_on(source.catalog_files(&root)).unwrap();
    server.join().unwrap();
    assert_eq!(
        files,
        [
            ("metadata/timestamp.json".to_owned(), timestamp),
            ("metadata/1.snapshot.json".to_owned(), snapshot),
            ("metadata/1.targets.json".to_owned(), top),
            (policy_path, policy),
        ]
        .into()
    );
}

#[test]
fn refuses_missing_required_revocation_policy() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let source =
        MarketplacePackages::with_origin(Url::parse(&format!("http://{address}/")).unwrap())
            .unwrap();
    let policy = br#"{"schema_version":1,"revoked_sha256":[]}"#.to_vec();
    let index = b"{}";
    let top = metadata(json!({"_type": "targets", "version": 1, "targets": {
        "policy/revocations.json": metadata_binding(&policy),
        "catalog/index.json": metadata_binding(index),
    }}));
    let snapshot = metadata(json!({"_type": "snapshot", "version": 1,
        "meta": {"targets.json": metadata_binding(&top)}}));
    let timestamp = metadata(json!({"_type": "timestamp", "version": 1,
        "meta": {"snapshot.json": metadata_binding(&snapshot)}}));
    let root = metadata(json!({"_type": "root", "version": 1,
        "consistent_snapshot": true, "keys": {}}));
    let policy_path = format!("targets/policy/{}.revocations.json", digest(&policy));
    let response = |path: &str, status, bytes| {
        (
            format!("GET /v1/catalog/{path}"),
            status,
            "application/json",
            bytes,
        )
    };
    let responses = vec![
        response("metadata/2.root.json", "404 Not Found", vec![]),
        response("metadata/timestamp.json", "200 OK", timestamp),
        response("metadata/1.snapshot.json", "200 OK", snapshot),
        response("metadata/1.targets.json", "200 OK", top),
        response(&policy_path, "404 Not Found", vec![]),
    ];
    let server = thread::spawn(move || serve(listener, responses));
    assert!(runtime.block_on(source.catalog_files(&root)).is_err());
    server.join().unwrap();
}

fn selection() -> Selected {
    let preview: Preview = serde_json::from_value(json!({
        "schemaVersion": 1,
        "kind": "unsigned-developer-preview",
        "manifest": { "id": "dev.example.tab-groups", "version": "1.0.0" },
        "listing": {},
        "artifact": {
            "name": "fixture.bmsdev", "format": "BMSDEV01",
            "bytes": PACKAGE.len(), "sha256": digest(&PACKAGE),
        },
        "files": [],
    }))
    .unwrap();
    Selected::from_preview("mods/dev.example.tab-groups/1.0.0.bms".into(), preview).unwrap()
}

fn serve(listener: TcpListener, responses: Vec<(String, &'static str, &'static str, Vec<u8>)>) {
    for (expected, status, content_type, body) in responses {
        let (mut client, _) = listener.accept().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&mut client);
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        assert_eq!(request.trim_end(), format!("{expected} HTTP/1.1"));
        let mut content_length = 0;
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                content_length = length.trim().parse().unwrap();
            }
        }
        if expected.starts_with("POST") {
            let mut body = vec![0; content_length];
            reader.read_exact(&mut body).unwrap();
            let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(request["source"], "desktop");
            assert!(Uuid::parse_str(request["request_id"].as_str().unwrap()).is_ok());
        }
        write!(client,
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()).unwrap();
        client.write_all(&body).unwrap();
    }
}

fn fixture(artifact: Vec<u8>) -> (MarketplacePackages, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let source =
        MarketplacePackages::with_origin(Url::parse(&format!("http://{address}/")).unwrap())
            .unwrap();
    let versions = json!([{
        "id": VERSION_ID, "version": "1.0.0", "sha256": digest(&PACKAGE),
        "byte_length": PACKAGE.len(), "signed_target": "ignored-server-metadata",
    }]);
    let responses = vec![
        (
            "GET /v1/mods/dev.example.tab-groups/versions".into(),
            "200 OK",
            "application/json",
            serde_json::to_vec(&versions).unwrap(),
        ),
        (
            format!("POST /v1/versions/{VERSION_ID}/download"),
            "200 OK",
            "application/json",
            serde_json::to_vec(&json!({"id": TICKET_ID})).unwrap(),
        ),
        (
            format!("GET /v1/downloads/{TICKET_ID}"),
            "200 OK",
            "application/octet-stream",
            artifact,
        ),
    ];
    (source, thread::spawn(move || serve(listener, responses)))
}

#[test]
fn fetches_a_ticket_for_the_exact_reviewed_version_and_rejects_oversize() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (source, server) = fixture(PACKAGE.to_vec());
    assert_eq!(
        runtime.block_on(source.fetch(&selection())).unwrap(),
        PACKAGE
    );
    server.join().unwrap();

    let (source, server) = fixture(vec![42; PACKAGE.len() + 1]);
    assert!(runtime.block_on(source.fetch(&selection())).is_err());
    server.join().unwrap();
}

#[test]
fn rejects_duplicate_versions_or_mismatched_reviewed_bindings() {
    let version = |length| Version {
        id: VERSION_ID.parse().unwrap(),
        version: "1.0.0".into(),
        sha256: digest(&PACKAGE),
        byte_length: length,
    };
    assert!(match_version(vec![version(64), version(64)], &selection()).is_err());
    assert!(match_version(vec![version(65)], &selection()).is_err());
    let mut wrong_hash = version(64);
    wrong_hash.sha256 = "a".repeat(64);
    assert!(match_version(vec![wrong_hash], &selection()).is_err());
}
