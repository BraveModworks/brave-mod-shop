use bms_broker::{Broker, Capability, ErrorCode};
use bms_sdk::validate_toolbar;

#[test]
fn host_toolbar_policy_cannot_open_a_guest_session() {
    let package = validate_toolbar(
        include_bytes!("../../../sdk/examples/toolbar-spacing/manifest.json"),
        include_bytes!("../../../sdk/examples/toolbar-spacing/toolbar.json"),
    )
    .unwrap();
    let mut broker = Broker::new(0);
    let window = broker.add_window(false).unwrap();
    for grants in [
        &[][..],
        &[Capability::LayoutTabs][..],
        &[Capability::SettingsLocal][..],
        &[Capability::LayoutTabs, Capability::LayoutRows][..],
        &[Capability::LayoutTabs, Capability::LayoutEvents][..],
    ] {
        assert!(matches!(
            broker.open_session(package.clone(), window, grants, 0),
            Err(ErrorCode::PermissionDenied)
        ));
    }
}
