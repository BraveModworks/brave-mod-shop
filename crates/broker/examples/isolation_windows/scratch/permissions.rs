//! Read back the kernel-assigned DACL; never modify an existing ACL.
use super::super::{require, sid_string, wide, win, Local, TestResult};
use std::{io, mem::size_of, path::Path, ptr::null_mut};
use windows_sys::Win32::{
    Security::{
        Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT},
        GetAce, GetSecurityDescriptorControl, IsValidAcl, IsValidSid, MapGenericMask,
        ACCESS_ALLOWED_ACE, ACE_HEADER, DACL_SECURITY_INFORMATION, GENERIC_MAPPING,
        SE_DACL_PROTECTED,
    },
    Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    },
};

// Win32 ACCESS_ALLOWED_ACE_TYPE; all other ACE types are refused.
const ALLOW_ACE_TYPE: u8 = 0;
const SYSTEM_SID: &str = "S-1-5-18";

pub(super) fn verify(path: &Path, user: &str, package: Option<&str>) -> TestResult<()> {
    let mut expected = vec![
        (user.to_owned(), FILE_ALL_ACCESS),
        (SYSTEM_SID.to_owned(), FILE_ALL_ACCESS),
    ];
    if let Some(sid) = package {
        expected.push((sid.to_owned(), FILE_GENERIC_READ | FILE_GENERIC_EXECUTE));
    }
    expected.sort_unstable();
    let mut actual = read_acl(path)?;
    actual.sort_unstable();
    require(
        actual == expected,
        "fixture DACL differs from the expected explicit grants",
    )
}

fn read_acl(path: &Path) -> TestResult<Vec<(String, u32)>> {
    let mut dacl = null_mut();
    let mut descriptor = null_mut();
    let status = unsafe {
        GetNamedSecurityInfoW(
            wide(path).as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32).into());
    }
    let _guard = Local(descriptor);
    require(
        !descriptor.is_null() && !dacl.is_null(),
        "fixture has no DACL",
    )?;
    let (mut control, mut revision) = (0, 0);
    win(
        unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) },
        "GetSecurityDescriptorControl",
    )?;
    require(
        control & SE_DACL_PROTECTED != 0,
        "fixture DACL allows inheritance",
    )?;
    require(unsafe { IsValidAcl(dacl) } != 0, "invalid fixture ACL")?;
    let count = unsafe { (*dacl).AceCount };
    require(count <= 3, "unexpected fixture ACE count")?;
    (0..u32::from(count))
        .map(|index| {
            let mut ace = null_mut();
            win(unsafe { GetAce(dacl, index, &mut ace) }, "GetAce")?;
            require(!ace.is_null(), "missing fixture ACE")?;
            read_allow_ace(ace.cast())
        })
        .collect()
}

fn read_allow_ace(raw: *const ACE_HEADER) -> TestResult<(String, u32)> {
    // GetAce returned a pointer into the validated, still-owned ACL.
    let header = unsafe { &*raw };
    require(
        header.AceType == ALLOW_ACE_TYPE
            && header.AceFlags == 0
            && usize::from(header.AceSize) >= size_of::<ACCESS_ALLOWED_ACE>(),
        "unexpected fixture ACE type, flags or size",
    )?;
    let ace = raw.cast::<ACCESS_ALLOWED_ACE>();
    let sid = unsafe { std::ptr::addr_of!((*ace).SidStart) }
        .cast_mut()
        .cast();
    require(unsafe { IsValidSid(sid) } != 0, "invalid fixture SID")?;
    let mut mask = unsafe { (*ace).Mask };
    let mapping = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };
    unsafe { MapGenericMask(&mut mask, &mapping) };
    Ok((sid_string(sid)?, mask))
}
