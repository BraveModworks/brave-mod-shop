use bms_compatibility::{CodeView, ImageIdentity};
use bms_supervisor::{
    Checkpoint, Fallback, LaunchMode, Phase, PreviewInput, RegistryError, Supervisor,
    VerifiedRegistry, SIGNING_DOMAIN,
};
use ring::{
    digest,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::{json, Value};

const NOW: u64 = 1_800_000_000;
const ISSUED: u64 = NOW - 10;
const EXPIRES: u64 = NOW + 100;
const ADAPTER: &[u8] = b"synthetic test adapter; never executable";

// Deterministic synthetic signing fixtures. Never use these keys for releases.
fn key(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}
fn public(k: &Ed25519KeyPair) -> [u8; 32] {
    k.public_key().as_ref().try_into().unwrap()
}
fn sign(k: &Ed25519KeyPair, bytes: &[u8]) -> Vec<u8> {
    let mut message = SIGNING_DOMAIN.to_vec();
    message.extend_from_slice(bytes);
    k.sign(&message).as_ref().to_vec()
}
fn hash_hex(bytes: &[u8]) -> String {
    digest::digest(&digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}
fn image() -> ImageIdentity {
    ImageIdentity {
        codeview: CodeView {
            machine: 0x8664,
            pdb: "chrome.dll.pdb".into(),
            guid: "AB".repeat(16),
            age: 1,
        },
        size: 42_000,
        sha256: "CD".repeat(32),
    }
}
fn entry() -> Value {
    let image = image();
    json!({
        "id": "test-adapter",
        "abi": 1,
        "browser": {
            "machine": image.codeview.machine, "pdb": image.codeview.pdb,
            "guid": image.codeview.guid, "age": image.codeview.age,
            "size": image.size, "sha256": image.sha256,
        },
        "adapter_size": ADAPTER.len(),
        "adapter_sha256": hash_hex(ADAPTER),
    })
}
fn manifest(sequence: u64) -> Value {
    json!({
        "schema_version": 1, "sequence": sequence,
        "issued_at_unix": ISSUED, "expires_at_unix": EXPIRES,
        "adapters": [entry()],
    })
}
fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}
fn verify(
    value: &Value,
    now: u64,
    previous: Option<Checkpoint>,
) -> Result<VerifiedRegistry, RegistryError> {
    let k = key(17);
    let payload = bytes(value);
    VerifiedRegistry::verify(&payload, &sign(&k, &payload), &public(&k), now, previous)
}
fn accept(s: &mut Supervisor, value: &Value, now: u64) -> Result<Checkpoint, RegistryError> {
    let k = key(17);
    let payload = bytes(value);
    s.accept_registry(&payload, &sign(&k, &payload), now)
}
fn supervisor() -> Supervisor {
    Supervisor::new(public(&key(17)), None, false)
}
fn input(image: &ImageIdentity) -> PreviewInput<'_> {
    PreviewInput {
        image,
        adapter_bytes: ADAPTER,
    }
}
fn running() -> Supervisor {
    let mut s = supervisor();
    accept(&mut s, &manifest(1), NOW).unwrap();
    let image = image();
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image)), NOW),
        Ok(Phase::Prepared)
    );
    assert_eq!(
        s.begin_simulated_start(input(&image), NOW),
        Ok(Phase::Starting)
    );
    assert_eq!(s.confirm_simulated_start(NOW), Ok(Phase::Running));
    s
}

#[test]
fn verifies_valid_signed_registry_and_identical_retry() {
    let v = verify(&manifest(1), NOW, None).unwrap();
    assert_eq!(v.adapter_count(), 1);
    assert_eq!(v.checkpoint().sequence, 1);
    assert_eq!(
        verify(&manifest(1), NOW, Some(v.checkpoint()))
            .unwrap()
            .checkpoint(),
        v.checkpoint()
    );
}

#[test]
fn rejects_payload_tamper_signature_tamper_and_wrong_key() {
    let k = key(17);
    let payload = bytes(&manifest(1));
    let sig = sign(&k, &payload);
    let changed = bytes(&manifest(2));
    assert_eq!(
        VerifiedRegistry::verify(&changed, &sig, &public(&k), NOW, None).err(),
        Some(RegistryError::InvalidSignature)
    );
    let mut tampered = sig.clone();
    tampered[0] ^= 1;
    assert_eq!(
        VerifiedRegistry::verify(&payload, &tampered, &public(&k), NOW, None).err(),
        Some(RegistryError::InvalidSignature)
    );
    assert_eq!(
        VerifiedRegistry::verify(&payload, &sig, &public(&key(18)), NOW, None).err(),
        Some(RegistryError::InvalidSignature)
    );
}

#[test]
fn rejects_raw_signatures_without_protocol_domain_and_wrong_length() {
    let k = key(17);
    let payload = bytes(&manifest(1));
    let raw = k.sign(&payload);
    assert_eq!(
        VerifiedRegistry::verify(&payload, raw.as_ref(), &public(&k), NOW, None).err(),
        Some(RegistryError::InvalidSignature)
    );
    assert_eq!(
        VerifiedRegistry::verify(&payload, &[0; 63], &public(&k), NOW, None).err(),
        Some(RegistryError::InvalidSignature)
    );
}

#[test]
fn rejects_oversized_payload_before_signature_processing() {
    let k = key(17);
    let payload = vec![b'x'; 256 * 1024 + 1];
    assert_eq!(
        VerifiedRegistry::verify(&payload, &[], &public(&k), NOW, None).err(),
        Some(RegistryError::PayloadTooLarge)
    );
}

#[test]
fn rejects_invalid_validity_window() {
    let mut m = manifest(1);
    m["expires_at_unix"] = json!(ISSUED);
    assert_eq!(
        verify(&m, NOW, None).err(),
        Some(RegistryError::InvalidValidity)
    );
    m["expires_at_unix"] = json!(ISSUED + 32 * 24 * 60 * 60);
    assert_eq!(
        verify(&m, NOW, None).err(),
        Some(RegistryError::InvalidValidity)
    );
}

#[test]
fn enforces_inclusive_issue_and_exclusive_expiry() {
    assert_eq!(
        verify(&manifest(1), ISSUED - 1, None).err(),
        Some(RegistryError::NotYetValid)
    );
    assert!(verify(&manifest(1), ISSUED, None).is_ok());
    assert!(verify(&manifest(1), EXPIRES - 1, None).is_ok());
    assert_eq!(
        verify(&manifest(1), EXPIRES, None).err(),
        Some(RegistryError::Expired)
    );
}

#[test]
fn rejects_rollback_and_equivocation() {
    let floor = verify(&manifest(3), NOW, None).unwrap().checkpoint();
    assert_eq!(
        verify(&manifest(2), NOW, Some(floor)).err(),
        Some(RegistryError::Rollback)
    );
    let mut conflicting = manifest(3);
    conflicting["adapters"] = json!([]);
    assert_eq!(
        verify(&conflicting, NOW, Some(floor)).err(),
        Some(RegistryError::Equivocation)
    );
    assert!(verify(&manifest(4), NOW, Some(floor)).is_ok());
}

#[test]
fn rejects_schema_versions_extra_fields_duplicates_and_invalid_json() {
    let mut m = manifest(1);
    m["schema_version"] = json!(2);
    assert_eq!(
        verify(&m, NOW, None).err(),
        Some(RegistryError::InvalidSchema)
    );
    assert_eq!(
        verify(&manifest(0), NOW, None).err(),
        Some(RegistryError::InvalidSchema)
    );
    let mut m = manifest(1);
    m["adapters"][0]["module_path"] = json!("not-an-allowed-field");
    assert_eq!(
        verify(&m, NOW, None).err(),
        Some(RegistryError::InvalidSchema)
    );
    let k = key(17);
    let raw = br#"{"schema_version":1,"schema_version":1,"sequence":1,"issued_at_unix":1799999990,"expires_at_unix":1800000100,"adapters":[]}"#;
    assert_eq!(
        VerifiedRegistry::verify(raw, &sign(&k, raw), &public(&k), NOW, None).err(),
        Some(RegistryError::InvalidSchema)
    );
    let raw = &[0xff, 0xfe];
    assert_eq!(
        VerifiedRegistry::verify(raw, &sign(&k, raw), &public(&k), NOW, None).err(),
        Some(RegistryError::InvalidSchema)
    );
}

#[test]
fn rejects_duplicate_entries_and_browser_hashes() {
    let mut m = manifest(1);
    m["adapters"] = json!([entry(), entry()]);
    assert_eq!(
        verify(&m, NOW, None).err(),
        Some(RegistryError::DuplicateEntry)
    );
    let mut second = entry();
    second["id"] = json!("another");
    m["adapters"] = json!([entry(), second]);
    assert_eq!(
        verify(&m, NOW, None).err(),
        Some(RegistryError::DuplicateEntry)
    );
    let mut second = entry();
    second["browser"]["sha256"] = json!("AB".repeat(32));
    m["adapters"] = json!([entry(), second]);
    assert_eq!(
        verify(&m, NOW, None).err(),
        Some(RegistryError::DuplicateEntry)
    );
}

#[test]
fn reuses_one_adapter_only_for_approved_browser_images() {
    let old = image();
    let mut updated = image();
    updated.sha256 = "AB".repeat(32);
    let mut unknown = image();
    unknown.sha256 = "EF".repeat(32);
    let mut supervisor = supervisor();
    let checkpoint = accept(&mut supervisor, &manifest(1), NOW).unwrap();
    assert_eq!(
        supervisor.prepare(LaunchMode::IsolatedPreview, Some(input(&updated)), NOW),
        Ok(Phase::StockOnly(Fallback::RegistryRejected(
            RegistryError::UnsupportedBuild
        )))
    );

    let mut updated_entry = entry();
    updated_entry["id"] = json!("test-adapter-updated-build");
    updated_entry["browser"]["sha256"] = json!(updated.sha256);
    let mut m = manifest(2);
    m["adapters"] = json!([entry(), updated_entry]);
    let registry = verify(&m, NOW, Some(checkpoint)).unwrap();
    let old_artifact = registry.approved_adapter(&old, NOW).unwrap();
    let artifact = registry.approved_adapter(&updated, NOW).unwrap();
    assert_eq!(old_artifact.id, "test-adapter");
    assert_eq!(artifact.id, "test-adapter-updated-build");
    assert_eq!(old_artifact.sha256, artifact.sha256);
    assert_eq!(artifact.sha256, hash_hex(ADAPTER));
    assert_eq!(old_artifact.size, artifact.size);
    assert_eq!(artifact.size, ADAPTER.len() as u64);
    assert_eq!(
        registry.approved_adapter(&unknown, NOW),
        Err(RegistryError::UnsupportedBuild)
    );
    accept(&mut supervisor, &m, NOW).unwrap();
    assert_eq!(
        supervisor.prepare(LaunchMode::IsolatedPreview, Some(input(&old)), NOW),
        Ok(Phase::Prepared)
    );
    assert_eq!(
        supervisor.begin_simulated_start(input(&updated), NOW),
        Ok(Phase::StockOnly(Fallback::RegistryChanged))
    );
    assert_eq!(
        supervisor.prepare(LaunchMode::IsolatedPreview, Some(input(&updated)), NOW),
        Ok(Phase::Prepared)
    );
    assert_eq!(supervisor.planned_adapter(), Some(artifact.id));
}

#[test]
fn rejects_too_many_entries() {
    let mut m = manifest(1);
    m["adapters"] = json!(vec![entry(); 129]);
    assert_eq!(
        verify(&m, NOW, None).err(),
        Some(RegistryError::InvalidSchema)
    );
}

#[test]
fn rejects_malformed_entries() {
    for (field, value) in [
        ("id", json!("../adapter")),
        ("id", json!("UPPER")),
        ("id", json!("")),
        ("abi", json!(0)),
        ("adapter_size", json!(0)),
        ("adapter_size", json!(64_u64 * 1024 * 1024 + 1)),
        ("adapter_sha256", json!("ff".repeat(32))),
    ] {
        let mut m = manifest(1);
        m["adapters"][0][field] = value;
        assert_eq!(
            verify(&m, NOW, None).err(),
            Some(RegistryError::InvalidEntry),
            "{field}"
        );
    }
    for (field, value) in [
        ("machine", json!(0x14c)),
        ("pdb", json!("other.pdb")),
        ("guid", json!("a".repeat(32))),
        ("age", json!(0)),
        ("size", json!(0)),
        ("size", json!(2_u64 * 1024 * 1024 * 1024 + 1)),
        ("sha256", json!("AB")),
    ] {
        let mut m = manifest(1);
        m["adapters"][0]["browser"][field] = value;
        assert_eq!(
            verify(&m, NOW, None).err(),
            Some(RegistryError::InvalidEntry),
            "{field}"
        );
    }
}

#[test]
fn empty_signed_registry_is_a_valid_revocation() {
    let mut m = manifest(2);
    m["adapters"] = json!([]);
    assert_eq!(verify(&m, NOW, None).unwrap().adapter_count(), 0);
}

#[test]
fn stock_and_daily_mode_do_not_need_a_registry() {
    let mut s = supervisor();
    assert_eq!(
        s.prepare(LaunchMode::Stock, None, NOW),
        Ok(Phase::StockOnly(Fallback::StockRequested))
    );
    assert_eq!(
        s.prepare(LaunchMode::DailyProfile, None, NOW),
        Ok(Phase::StockOnly(Fallback::DailyProfileUnsupported))
    );
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW),
        Ok(Phase::StockOnly(Fallback::MissingRegistry))
    );
    assert_eq!(s.planned_adapter(), None);
}

#[test]
fn exact_signed_match_and_missing_input() {
    let mut s = supervisor();
    accept(&mut s, &manifest(1), NOW).unwrap();
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, None, NOW),
        Ok(Phase::StockOnly(Fallback::MissingPreviewInput))
    );
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW),
        Ok(Phase::Prepared)
    );
    assert_eq!(s.planned_adapter(), Some("test-adapter"));
}

#[test]
fn rejects_all_changed_browser_identity_fields() {
    let mut s = supervisor();
    accept(&mut s, &manifest(1), NOW).unwrap();
    let mut images = vec![image(); 6];
    images[0].codeview.machine = 0x14c;
    images[1].codeview.pdb = "other.pdb".into();
    images[2].codeview.guid = "AA".repeat(16);
    images[3].codeview.age += 1;
    images[4].size += 1;
    images[5].sha256 = "AA".repeat(32);
    for changed in &images {
        assert_eq!(
            s.prepare(LaunchMode::IsolatedPreview, Some(input(changed)), NOW),
            Ok(Phase::StockOnly(Fallback::RegistryRejected(
                RegistryError::UnsupportedBuild
            )))
        );
    }
}

#[test]
fn rejects_unsupported_abi_and_tampered_adapter() {
    let mut s = supervisor();
    let mut m = manifest(1);
    m["adapters"][0]["abi"] = json!(2);
    accept(&mut s, &m, NOW).unwrap();
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW),
        Ok(Phase::StockOnly(Fallback::RegistryRejected(
            RegistryError::UnsupportedAbi
        )))
    );
    accept(&mut s, &manifest(2), NOW).unwrap();
    let image = image();
    let mut changed = ADAPTER.to_vec();
    changed[0] ^= 1;
    for data in [&changed[..], &ADAPTER[..ADAPTER.len() - 1]] {
        assert_eq!(
            s.prepare(
                LaunchMode::IsolatedPreview,
                Some(PreviewInput {
                    image: &image,
                    adapter_bytes: data
                }),
                NOW
            ),
            Ok(Phase::StockOnly(Fallback::RegistryRejected(
                RegistryError::AdapterMismatch
            )))
        );
    }
}

#[test]
fn rechecks_fresh_measurement_before_simulated_start() {
    let mut s = supervisor();
    accept(&mut s, &manifest(1), NOW).unwrap();
    let mut image = image();
    s.prepare(LaunchMode::IsolatedPreview, Some(input(&image)), NOW)
        .unwrap();
    image.sha256 = "AA".repeat(32);
    assert_eq!(
        s.begin_simulated_start(input(&image), NOW),
        Ok(Phase::StockOnly(Fallback::RegistryRejected(
            RegistryError::UnsupportedBuild
        )))
    );
    assert_eq!(s.planned_adapter(), None);
    assert!(s.confirm_simulated_start(NOW).is_err());
}

#[test]
fn rechecks_adapter_bytes_before_simulated_start() {
    let mut s = supervisor();
    accept(&mut s, &manifest(1), NOW).unwrap();
    let image = image();
    s.prepare(LaunchMode::IsolatedPreview, Some(input(&image)), NOW)
        .unwrap();
    let mut changed = ADAPTER.to_vec();
    changed[0] ^= 1;
    assert_eq!(
        s.begin_simulated_start(
            PreviewInput {
                image: &image,
                adapter_bytes: &changed
            },
            NOW
        ),
        Ok(Phase::StockOnly(Fallback::RegistryRejected(
            RegistryError::AdapterMismatch
        )))
    );
}

#[test]
fn expiry_blocks_prepare_and_start() {
    let mut s = supervisor();
    accept(&mut s, &manifest(1), NOW).unwrap();
    let image = image();
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image)), EXPIRES),
        Ok(Phase::StockOnly(Fallback::RegistryRejected(
            RegistryError::Expired
        )))
    );
    s.prepare(LaunchMode::IsolatedPreview, Some(input(&image)), NOW)
        .unwrap();
    assert_eq!(
        s.begin_simulated_start(input(&image), EXPIRES),
        Ok(Phase::StockOnly(Fallback::RegistryRejected(
            RegistryError::Expired
        )))
    );
}

#[test]
fn expiry_between_start_and_confirmation_requires_stop() {
    let mut s = supervisor();
    accept(&mut s, &manifest(1), NOW).unwrap();
    let image = image();
    s.prepare(LaunchMode::IsolatedPreview, Some(input(&image)), NOW)
        .unwrap();
    s.begin_simulated_start(input(&image), NOW).unwrap();
    assert_eq!(
        s.confirm_simulated_start(EXPIRES),
        Ok(Phase::StopRequired(Fallback::RegistryRejected(
            RegistryError::Expired
        )))
    );
    assert!(s.safe_mode());
}

#[test]
fn expiry_during_running_requires_stop_and_recovery() {
    let mut s = running();
    assert_eq!(s.check_deadline(EXPIRES - 1), Phase::Running);
    assert_eq!(
        s.check_deadline(EXPIRES),
        Phase::StopRequired(Fallback::RegistryRejected(RegistryError::Expired))
    );
    assert!(s.safe_mode());
    assert!(s.acknowledge_recovery().is_err());
    assert_eq!(s.confirm_simulated_stop(), Ok(Phase::RecoveryRequired));
}

#[test]
fn invalid_transitions_never_enter_running() {
    let mut s = supervisor();
    let image = image();
    assert!(s.begin_simulated_start(input(&image), NOW).is_err());
    assert!(s.confirm_simulated_start(NOW).is_err());
    assert!(s.confirm_simulated_stop().is_err());
    assert!(s.runtime_fault().is_err());
    assert!(s.request_stop().is_err());
    assert_eq!(s.phase(), Phase::Idle);
    accept(&mut s, &manifest(1), NOW).unwrap();
    s.prepare(LaunchMode::IsolatedPreview, Some(input(&image)), NOW)
        .unwrap();
    assert!(s.prepare(LaunchMode::Stock, None, NOW).is_err());
    assert!(s.confirm_simulated_start(NOW).is_err());
    assert_eq!(s.request_stop(), Ok(Phase::Idle));
}

#[test]
fn normal_stop_never_automatically_restarts() {
    let mut s = running();
    assert_eq!(
        s.request_stop(),
        Ok(Phase::StopRequired(Fallback::UserStop))
    );
    assert_eq!(
        s.request_stop(),
        Ok(Phase::StopRequired(Fallback::UserStop))
    );
    assert!(s.prepare(LaunchMode::Stock, None, NOW).is_err());
    assert_eq!(s.confirm_simulated_stop(), Ok(Phase::Idle));
    assert_eq!(s.planned_adapter(), None);
    assert!(!s.safe_mode());
}

#[test]
fn runtime_fault_latches_recovery_until_explicit_acknowledgment() {
    let mut s = running();
    assert_eq!(
        s.runtime_fault(),
        Ok(Phase::StopRequired(Fallback::RuntimeFault))
    );
    assert!(s.safe_mode());
    assert!(s.acknowledge_recovery().is_err());
    assert_eq!(s.confirm_simulated_stop(), Ok(Phase::RecoveryRequired));
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW),
        Ok(Phase::StockOnly(Fallback::SafeMode))
    );
    assert_eq!(
        s.prepare(LaunchMode::Stock, None, NOW),
        Ok(Phase::StockOnly(Fallback::StockRequested))
    );
    assert!(s.safe_mode());
    s.acknowledge_recovery().unwrap();
    assert_eq!(s.phase(), Phase::Idle);
    assert!(!s.safe_mode());
}

#[test]
fn changed_registry_invalidates_prepared_plan() {
    let mut s = supervisor();
    accept(&mut s, &manifest(1), NOW).unwrap();
    let image = image();
    s.prepare(LaunchMode::IsolatedPreview, Some(input(&image)), NOW)
        .unwrap();
    accept(&mut s, &manifest(2), NOW).unwrap();
    assert_eq!(s.phase(), Phase::StockOnly(Fallback::RegistryChanged));
    assert!(s.begin_simulated_start(input(&image), NOW).is_err());
    assert_eq!(s.planned_adapter(), None);
}

#[test]
fn same_registry_retry_does_not_interrupt_running() {
    let mut s = running();
    let old = s.checkpoint();
    accept(&mut s, &manifest(1), NOW).unwrap();
    assert_eq!(s.checkpoint(), old);
    assert_eq!(s.phase(), Phase::Running);
    assert!(!s.safe_mode());
}

#[test]
fn revocation_during_running_requires_stop_and_blocks_new_plans() {
    let mut s = running();
    let mut revoked = manifest(2);
    revoked["adapters"] = json!([]);
    accept(&mut s, &revoked, NOW).unwrap();
    assert_eq!(s.phase(), Phase::StopRequired(Fallback::RegistryChanged));
    assert_eq!(s.confirm_simulated_stop(), Ok(Phase::RecoveryRequired));
    s.acknowledge_recovery().unwrap();
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW),
        Ok(Phase::StockOnly(Fallback::RegistryRejected(
            RegistryError::UnsupportedBuild
        )))
    );
}

#[test]
fn rejected_replacement_revokes_plan_without_lowering_floor() {
    let mut s = running();
    let floor = s.checkpoint().unwrap();
    let payload = bytes(&manifest(2));
    assert_eq!(
        s.accept_registry(&payload, &[0; 64], NOW),
        Err(RegistryError::InvalidSignature)
    );
    assert_eq!(
        s.phase(),
        Phase::StopRequired(Fallback::RegistryRejected(RegistryError::InvalidSignature))
    );
    assert_eq!(s.checkpoint(), Some(floor));
    s.confirm_simulated_stop().unwrap();
    s.acknowledge_recovery().unwrap();
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW),
        Ok(Phase::StockOnly(Fallback::MissingRegistry))
    );
}

#[test]
fn restoring_trusted_checkpoint_and_latch_prevents_rollback_and_auto_start() {
    let floor = verify(&manifest(3), NOW, None).unwrap().checkpoint();
    let mut s = Supervisor::new(public(&key(17)), Some(floor), true);
    assert_eq!(s.phase(), Phase::RecoveryRequired);
    assert_eq!(
        accept(&mut s, &manifest(2), NOW),
        Err(RegistryError::Rollback)
    );
    assert_eq!(s.checkpoint(), Some(floor));
    accept(&mut s, &manifest(3), NOW).unwrap();
    assert_eq!(
        s.prepare(LaunchMode::IsolatedPreview, Some(input(&image())), NOW),
        Ok(Phase::StockOnly(Fallback::SafeMode))
    );
    assert!(s.safe_mode());
}

#[test]
fn malformed_signed_payloads_never_panic() {
    let k = key(17);
    let original = bytes(&manifest(1));
    for n in (0..original.len()).step_by(7) {
        let truncated = &original[..n];
        let _ = VerifiedRegistry::verify(truncated, &sign(&k, truncated), &public(&k), NOW, None);
        let mut changed = original.clone();
        changed[n] ^= 0xff;
        let _ = VerifiedRegistry::verify(&changed, &sign(&k, &changed), &public(&k), NOW, None);
    }
}
