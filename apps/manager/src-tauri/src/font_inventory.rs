//! Local host enumeration only. Never open font files or expose file paths.
use bms_sdk::form_settings::FontInventory;
use serde_json::Value;

pub(super) fn for_schema(schema: &Value) -> Vec<String> {
    let has_font = schema["groups"].as_array().is_some_and(|groups| {
        groups.iter().any(|group| {
            group["fields"]
                .as_array()
                .is_some_and(|fields| fields.iter().any(|field| field["source"] == "fonts"))
        })
    });
    if has_font {
        installed().names().map(str::to_owned).collect()
    } else {
        Vec::new()
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn installed() -> FontInventory {
    FontInventory::default()
}

/// Families known to fontconfig, which Brave also uses. `fc-list` belongs to
/// fontconfig itself, so it is present wherever GTK is.
#[cfg(target_os = "linux")]
pub(super) fn installed() -> FontInventory {
    use std::{io::Read, process::Stdio};
    const MAX_LIST: u64 = 4 * 1024 * 1024;
    let Ok(mut child) = crate::linux::system_command("fc-list")
        .args(["--format", "%{family[0]}\n"])
        .stdout(Stdio::piped())
        .spawn()
    else {
        return FontInventory::default();
    };
    let mut list = Vec::new();
    if let Some(output) = child.stdout.take() {
        let _ = output.take(MAX_LIST).read_to_end(&mut list);
    }
    // A list cut off at the limit leaves the program writing; end it.
    let _ = child.kill();
    let _ = child.wait();
    families(&String::from_utf8_lossy(&list))
}

#[cfg(target_os = "linux")]
fn families(list: &str) -> FontInventory {
    use bms_sdk::form_settings::MAX_FONT_FAMILIES;
    let names: std::collections::BTreeSet<_> = list.lines().map(str::to_owned).collect();
    FontInventory::from_host(names.into_iter().take(MAX_FONT_FAMILIES))
}

#[cfg(windows)]
pub(super) fn installed() -> FontInventory {
    windows::enumerate()
}

#[cfg(windows)]
mod windows {
    use bms_sdk::form_settings::{FontInventory, MAX_FONT_FAMILIES};
    use std::{collections::BTreeSet, ptr::null_mut};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, LOGFONTW, TEXTMETRICW,
    };

    const MAX_CALLBACKS: usize = 65_536;

    #[derive(Default)]
    struct Enumeration {
        names: BTreeSet<String>,
        callbacks: usize,
    }

    fn record_family(state: &mut Enumeration, name: Option<String>) -> bool {
        state.callbacks += 1;
        if state.callbacks > MAX_CALLBACKS {
            return false;
        }
        if let Some(name) = name {
            if !name.starts_with('@') {
                if state.names.len() >= MAX_FONT_FAMILIES && !state.names.contains(&name) {
                    return false;
                }
                state.names.insert(name);
            }
        }
        state.names.len() < MAX_FONT_FAMILIES
    }

    unsafe extern "system" fn collect(
        font: *const LOGFONTW,
        _metric: *const TEXTMETRICW,
        _kind: u32,
        context: isize,
    ) -> i32 {
        // SAFETY: EnumFontFamiliesExW invokes this callback synchronously with
        // a live LOGFONTW and the context pointer passed by enumerate().
        let (Some(font), Some(state)) = (unsafe { font.as_ref() }, unsafe {
            (context as *mut Enumeration).as_mut()
        }) else {
            return 0;
        };
        let end = font
            .lfFaceName
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(font.lfFaceName.len());
        let name = String::from_utf16(&font.lfFaceName[..end]).ok();
        i32::from(record_family(state, name))
    }

    pub(super) fn enumerate() -> FontInventory {
        let mut state = Enumeration::default();
        let request = LOGFONTW {
            lfCharSet: DEFAULT_CHARSET,
            ..Default::default()
        };
        // SAFETY: the DC is acquired and released on this thread. The callback
        // receives a pointer to state only during this synchronous call.
        unsafe {
            let dc = GetDC(null_mut());
            if dc.is_null() {
                return FontInventory::default();
            }
            EnumFontFamiliesExW(
                dc,
                &request,
                Some(collect),
                &mut state as *mut _ as isize,
                0,
            );
            ReleaseDC(null_mut(), dc);
        }
        FontInventory::from_host(state.names.into_iter().take(MAX_FONT_FAMILIES))
    }

    #[cfg(test)]
    pub(super) fn test_bounded_enumeration() {
        let mut state = Enumeration::default();
        for i in 0..=(MAX_FONT_FAMILIES + 25) {
            if !record_family(&mut state, Some(format!("Font {i:04}"))) {
                break;
            }
        }
        assert_eq!(state.names.len(), MAX_FONT_FAMILIES);
        let inventory = FontInventory::from_host(state.names.into_iter().take(MAX_FONT_FAMILIES));
        assert_eq!(inventory.names().count(), MAX_FONT_FAMILIES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_inventory_for_a_form_without_font_fields() {
        assert!(for_schema(&json!({"groups":[{"fields":[{"type":"text"}]}]})).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn lists_each_family_once_and_caps_large_libraries() {
        let inventory = families("Noto Sans\nDejaVu Sans\nNoto Sans\n\n/not/a family\n");
        assert_eq!(
            inventory.names().collect::<Vec<_>>(),
            ["DejaVu Sans", "Noto Sans"]
        );
        let many: String = (0..5000).map(|i| format!("Font {i:04}\n")).collect();
        assert_eq!(
            families(&many).names().count(),
            bms_sdk::form_settings::MAX_FONT_FAMILIES
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires fontconfig with installed fonts"]
    fn linux_inventory_has_names() {
        assert!(installed().names().next().is_some());
    }

    #[cfg(windows)]
    #[test]
    fn large_font_libraries_cap_instead_of_returning_empty() {
        windows::test_bounded_enumeration();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires a Windows desktop with installed fonts"]
    fn interactive_windows_inventory_has_names() {
        assert!(installed().names().next().is_some());
    }
}
