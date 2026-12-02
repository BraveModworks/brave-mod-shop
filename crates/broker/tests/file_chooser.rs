use bms_broker::{Broker, Capability, ErrorCode};
use bms_sdk::validate_file_chooser;

#[test]
fn host_only_chooser_package_cannot_open_guest_session() {
    let package = validate_file_chooser(
        include_bytes!("../../../sdk/examples/file-chooser/manifest.json"),
        include_bytes!("../../../sdk/examples/file-chooser/file-chooser.json"),
    )
    .unwrap();
    let mut broker = Broker::new(0);
    let window = broker.add_window(false).unwrap();
    for grants in [
        &[][..],
        &[Capability::LayoutTabs][..],
        &[Capability::SettingsLocal][..],
    ] {
        assert!(matches!(
            broker.open_session(package.clone(), window, grants, 0),
            Err(ErrorCode::PermissionDenied)
        ));
    }
}
