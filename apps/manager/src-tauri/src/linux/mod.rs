//! Linux desktop integration: where Brave lives, sign-in, a single window, and
//! which program may replace this copy of the manager.
pub(crate) mod autostart;
pub(crate) mod brave;
pub(crate) mod instance;

use crate::Res;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};
use tauri::{AppHandle, Manager};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Install {
    /// Owned by apt, dnf, pacman or a similar package manager.
    Package(PathBuf),
    /// One file the person downloaded; the manager may replace it.
    AppImage(PathBuf),
    /// A build folder. Nothing is registered or replaced.
    Development,
}

pub(crate) fn install() -> Install {
    let path = |name| env::var_os(name).map(PathBuf::from);
    env::current_exe().map_or(Install::Development, |exe| {
        classify(exe, path("APPIMAGE"), path("APPDIR"))
    })
}

/// `APPIMAGE` is inherited by every program an AppImage starts, so it counts
/// only when this executable runs from that image's own mount.
fn classify(exe: PathBuf, image: Option<PathBuf>, mount: Option<PathBuf>) -> Install {
    if let (Some(image), Some(mount)) = (image, mount) {
        let mounted = mount.parent().is_some() && exe.starts_with(&mount);
        if mounted && image.is_absolute() && image.is_file() {
            return Install::AppImage(image);
        }
    }
    if ["/usr/bin", "/usr/lib", "/opt"]
        .iter()
        .any(|root| exe.starts_with(root))
    {
        Install::Package(exe)
    } else {
        Install::Development
    }
}

/// Set by the AppImage runtime and its GTK start script for this process alone.
const IMAGE_ONLY: [&str; 5] = ["APPDIR", "APPIMAGE", "ARGV0", "GTK_THEME", "OWD"];

/// Another program, started without what an AppImage sets for itself.
pub(crate) fn system_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    if let Install::AppImage(_) = install() {
        let mount = env::var_os("APPDIR").map(PathBuf::from).unwrap_or_default();
        for (name, value) in env::vars_os() {
            match outside_value(&name, &value, &mount) {
                Some(rest) if rest == value => &mut command,
                Some(rest) => command.env(name, rest),
                None => command.env_remove(name),
            };
        }
        // The start script moves into the image, which is gone once it exits.
        command.current_dir("/");
    }
    command.stdin(Stdio::null()).stderr(Stdio::null());
    command
}

/// What a variable holds outside the image, or nothing if only the image set it.
fn outside_value(name: &OsStr, value: &OsStr, mount: &Path) -> Option<OsString> {
    if IMAGE_ONLY.iter().any(|own| name == *own) {
        return None;
    }
    if !env::split_paths(value).any(|part| part.starts_with(mount)) {
        return Some(value.into());
    }
    let rest = env::split_paths(value)
        .filter(|part| !part.as_os_str().is_empty() && !part.starts_with(mount));
    env::join_paths(rest).ok().filter(|rest| !rest.is_empty())
}

/// Opens a folder of the manager, or a page of its release, with the desktop's
/// own handler. Callers pass only values the manager built itself.
pub(crate) fn open(target: &OsStr) -> Res<()> {
    let mut child = system_command("xdg-open")
        .arg(target)
        .stdout(Stdio::null())
        .spawn()
        .map_err(|_| "Couldn’t start xdg-open. Install xdg-utils to open folders and pages.")?;
    thread::spawn(move || child.wait());
    Ok(())
}

/// The app's data folder with links resolved. A home folder on another disk is
/// often a link, and the stores refuse paths that pass through one.
pub(crate) fn data_dir(app: &AppHandle) -> Res<PathBuf> {
    resolved(&app.path().app_data_dir().map_err(|e| e.to_string())?)
}

fn resolved(dir: &Path) -> Res<PathBuf> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    fs::canonicalize(dir).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_copy_inside_its_own_mount_is_an_appimage() {
        let root = crate::tests::scratch("appimage");
        let image = root.join("BraveModworks.AppImage");
        fs::write(&image, b"image").unwrap();
        let mount = PathBuf::from("/tmp/.mount_example");
        let inside = mount.join("usr/bin/BraveModworks");
        let package = PathBuf::from("/usr/bin/BraveModworks");
        let kind = |exe: &Path, image: &Path, mount: &Path| {
            classify(exe.into(), Some(image.into()), Some(mount.into()))
        };
        assert_eq!(
            kind(&inside, &image, &mount),
            Install::AppImage(image.clone())
        );
        // A package started from another AppImage's terminal.
        assert_eq!(
            kind(&package, &image, &mount),
            Install::Package(package.clone())
        );
        assert_eq!(
            kind(&package, &image, Path::new("/")),
            Install::Package(package)
        );
        assert_eq!(
            kind(&inside, &root.join("gone"), &mount),
            Install::Development
        );
        let built = root.join("target/debug/bms-manager-app");
        assert_eq!(classify(built, None, None), Install::Development);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn other_programs_do_not_inherit_the_image() {
        let mount = Path::new("/tmp/.mount_example");
        let outside = |name: &str, value: &str| {
            outside_value(name.as_ref(), value.as_ref(), mount)
                .map(|value| value.into_string().unwrap())
        };
        assert_eq!(outside("GTK_THEME", "Adwaita:light"), None);
        assert_eq!(outside("APPIMAGE", "/home/a/BraveModworks.AppImage"), None);
        assert_eq!(outside("GTK_PATH", "/tmp/.mount_example//usr/lib"), None);
        assert_eq!(
            outside("LD_LIBRARY_PATH", "/tmp/.mount_example/usr/lib:"),
            None
        );
        assert_eq!(
            outside("PATH", "/tmp/.mount_example/usr/bin:/usr/bin:/bin").unwrap(),
            "/usr/bin:/bin"
        );
        assert_eq!(outside("LANG", "pt_PT.UTF-8").unwrap(), "pt_PT.UTF-8");
    }

    #[test]
    fn a_linked_home_folder_still_opens_the_store() {
        let root = fs::canonicalize(crate::tests::scratch("linked-home")).unwrap();
        fs::create_dir(root.join("disk")).unwrap();
        std::os::unix::fs::symlink(root.join("disk"), root.join("home")).unwrap();
        let linked = root.join("home/share/app");
        assert!(crate::open_store(&linked.join("preview-store")).is_err());
        let data = resolved(&linked).unwrap();
        assert_eq!(data, root.join("disk/share/app"));
        assert!(crate::open_store(&data.join("fresh-store")).is_ok());
        fs::remove_dir_all(root).unwrap();
    }
}
