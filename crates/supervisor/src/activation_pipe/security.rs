use super::handle;
use std::{
    ffi::c_void,
    io,
    mem::{size_of, size_of_val},
    os::windows::io::AsRawHandle,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        },
        GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

pub(super) struct LocalAllocation(pub(super) *mut c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: both security conversion APIs allocate with LocalAlloc.
        unsafe { LocalFree(self.0) };
    }
}

pub(super) fn user_descriptor() -> io::Result<LocalAllocation> {
    let mut raw = null_mut();
    // SAFETY: the process pseudo-handle is valid and raw is writable.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = handle(raw)?;
    // TOKEN_USER and the maximum Windows account SID comfortably fit in 256
    // bytes. usize storage supplies the alignment for TOKEN_USER's pointer.
    let mut info = [0usize; 256 / size_of::<usize>()];
    let mut length = 0;
    // SAFETY: aligned, writable buffer remains live through SID conversion.
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            info.as_mut_ptr().cast(),
            size_of_val(&info) as u32,
            &mut length,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut wide_sid = null_mut();
    // SAFETY: Windows populated an aligned TOKEN_USER containing its live SID.
    let user = unsafe { &*info.as_ptr().cast::<TOKEN_USER>() };
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut wide_sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let _sid = LocalAllocation(wide_sid.cast());
    let mut sddl: Vec<u16> = "D:P(A;;GA;;;SY)(A;;GA;;;".encode_utf16().collect();
    // SAFETY: ConvertSidToStringSidW returned a NUL-terminated SID string.
    sddl.extend(
        (0..)
            .map(|i| unsafe { *wide_sid.add(i) })
            .take_while(|&ch| ch != 0),
    );
    sddl.extend([u16::from(b')'), 0]);
    let mut descriptor = null_mut();
    // SAFETY: the SDDL string is NUL-terminated and descriptor is writable.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(LocalAllocation(descriptor))
}
