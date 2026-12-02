use bms_broker::{
    chooser_runtime::{ChooserRuntime, RuntimeError as ChooserError},
    native_command_runtime::{CommandRuntime, RuntimeError, Scope},
};
use bms_sdk::pack_directory;
use ring::digest::{digest, SHA256};
use std::path::Path;

fn approved(name: &str) -> (Vec<u8>, [u8; 32]) {
    let bytes = pack_directory(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../sdk/examples")
            .join(name),
    )
    .unwrap();
    let sha = digest(&SHA256, &bytes).as_ref().try_into().unwrap();
    (bytes, sha)
}

#[test]
fn fixed_native_coordinators_refuse_settings_bound_policies() {
    let scope = Scope {
        profile: 1,
        window: 2,
        target_generation: 3,
        private: false,
    };
    let (bytes, sha) = approved("chooser-presets");
    assert!(matches!(
        ChooserRuntime::from_approved_bytes(&bytes, Some(sha), 1, 2),
        Err(ChooserError::InvalidBundle)
    ));
    let (bytes, sha) = approved("command-presets");
    assert!(matches!(
        CommandRuntime::from_approved_bytes(&bytes, Some(sha), scope),
        Err(RuntimeError::InvalidBundle)
    ));
    let (bytes, sha) = approved("sidebar-presets");
    assert!(matches!(
        CommandRuntime::open_sidebar(&bytes, Some(sha), scope, true, true),
        Err(RuntimeError::InvalidBundle)
    ));
}
