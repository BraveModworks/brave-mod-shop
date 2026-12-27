//! Read-only detection of installed Brave channels from the folders its Linux
//! packages use. Never launches Brave, a wrapper script or a package manager.
use crate::BraveInstall;
use bms_compatibility::inspect_linux_file;
use std::path::{Path, PathBuf};

const PROGRAM: &str = "brave";
/// Brave's own deb, rpm and Snap use this folder, and so do the AUR beta and
/// nightly packages.
const VENDOR: &str = "opt/brave.com";
const FLATPAK: &str = "flatpak/app/com.brave.Browser/current/active/files/brave";

fn folders(root: &Path, data: Option<&Path>) -> [(&'static str, Vec<PathBuf>); 3] {
    let mut release = vec![
        root.join(VENDOR).join("brave"),
        root.join("opt/brave-bin"), // AUR brave-bin
        root.join("var/lib").join(FLATPAK),
    ];
    release.extend(data.map(|data| data.join(FLATPAK)));
    release.extend(["snap", "var/lib/snapd/snap"].map(|snaps| {
        root.join(snaps)
            .join("brave/current")
            .join(VENDOR)
            .join("brave")
    }));
    [
        ("Release", release),
        ("Beta", vec![root.join(VENDOR).join("brave-beta")]),
        ("Nightly", vec![root.join(VENDOR).join("brave-nightly")]),
    ]
}

pub(crate) fn detect(data: Option<&Path>) -> Vec<BraveInstall> {
    detect_in(Path::new("/"), data)
}

/// Whether a Flatpak or Snap of the release channel is installed.
#[cfg(native_runtime)]
pub(crate) fn sandboxed() -> bool {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let [(_, release), ..] = folders(Path::new("/"), data.as_deref());
    release
        .iter()
        .skip(2)
        .any(|folder| folder.join(PROGRAM).is_file())
}

fn detect_in(root: &Path, data: Option<&Path>) -> Vec<BraveInstall> {
    folders(root, data)
        .into_iter()
        .map(|(channel, folders)| {
            let folder = folders
                .into_iter()
                .find(|folder| folder.join(PROGRAM).is_file());
            BraveInstall {
                channel,
                build: folder
                    .as_ref()
                    .and_then(|folder| inspect_linux_file(&folder.join(PROGRAM)).ok())
                    .map(|image| image.brave),
                path: folder.map(|folder| folder.display().to_string()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn install(folder: &Path) {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join(PROGRAM), b"not an ELF image").unwrap();
    }

    #[test]
    fn finds_each_package_layout_and_keeps_channels_apart() {
        for layout in [
            "opt/brave.com/brave",
            "opt/brave-bin",
            "var/lib/flatpak/app/com.brave.Browser/current/active/files/brave",
            "home/share/flatpak/app/com.brave.Browser/current/active/files/brave",
            "snap/brave/current/opt/brave.com/brave",
            "var/lib/snapd/snap/brave/current/opt/brave.com/brave",
        ] {
            let root = crate::tests::scratch("brave-layout");
            let data = root.join("home/share");
            // A folder left behind by a removed package has no program in it.
            fs::create_dir_all(root.join("opt/brave.com/brave-beta")).unwrap();
            install(&root.join(layout));
            install(&root.join("opt/brave.com/brave-nightly"));
            let found = detect_in(&root, Some(&data));
            let path = |channel: &str| {
                let install = found.iter().find(|i| i.channel == channel).unwrap();
                // An unreadable program is reported without inventing a build.
                assert!(install.build.is_none());
                install.path.clone()
            };
            assert_eq!(
                path("Release"),
                Some(root.join(layout).display().to_string())
            );
            assert_eq!(path("Beta"), None);
            assert!(path("Nightly").is_some());
            fs::remove_dir_all(root).unwrap();
        }
    }

    /// Run with `BMS_TEST_BRAVE_ROOT` naming a folder an official Brave deb
    /// was extracted to, and `BMS_TEST_BRAVE_BUILD` its full build.
    #[test]
    #[ignore = "requires an extracted Brave package"]
    fn reads_the_build_of_a_real_package() {
        let root = PathBuf::from(std::env::var_os("BMS_TEST_BRAVE_ROOT").unwrap());
        let build = std::env::var("BMS_TEST_BRAVE_BUILD").unwrap();
        let release = detect_in(&root, None).remove(0);
        assert_eq!(release.build, Some(build));
    }
}
