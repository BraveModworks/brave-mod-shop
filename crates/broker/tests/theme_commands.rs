use bms_broker::{Broker, Capability, ErrorCode};
use bms_sdk::{validate_commands, validate_sidebar, validate_theme};

#[test]
fn host_policies_are_denied_guest_sessions_even_with_empty_grants() {
    let packages = [
        validate_theme(
            include_bytes!("../../../sdk/examples/chrome-theme/manifest.json"),
            include_bytes!("../../../sdk/examples/chrome-theme/theme.json"),
        )
        .unwrap(),
        validate_commands(
            include_bytes!("../../../sdk/examples/chrome-commands/manifest.json"),
            include_bytes!("../../../sdk/examples/chrome-commands/commands.json"),
        )
        .unwrap(),
        validate_sidebar(
            include_bytes!("../../../sdk/examples/reading-sidebar/manifest.json"),
            include_bytes!("../../../sdk/examples/reading-sidebar/sidebar.json"),
        )
        .unwrap(),
    ];
    let mut broker = Broker::new(0);
    let window = broker.add_window(false).unwrap();
    for package in packages {
        for grants in [
            &[][..],
            &[Capability::LayoutTabs][..],
            &[Capability::SettingsLocal][..],
            &[Capability::LayoutTabs, Capability::LayoutRows][..],
        ] {
            assert!(matches!(
                broker.open_session(package.clone(), window, grants, 0),
                Err(ErrorCode::PermissionDenied)
            ));
        }
    }
}
