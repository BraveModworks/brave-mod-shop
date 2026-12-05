//! Read-only measurements of image mappings in the retained owned process.
use bms_compatibility::{read_executable_layout, ExecutableSection};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    mem::size_of,
    os::windows::{ffi::OsStringExt, io::AsRawHandle},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{GetFinalPathNameByHandleW, VOLUME_NAME_NT},
    System::{
        Diagnostics::Debug::ReadProcessMemory,
        Memory::{
            VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_IMAGE, PAGE_EXECUTE_READ,
        },
        ProcessStatus::K32GetMappedFileNameW,
    },
};

const CHUNK_BYTES: usize = 256 * 1024;
const MAX_PATH_WORDS: usize = 32_768;

pub(crate) fn verify_backing(file: &File, process: HANDLE, base: usize) -> io::Result<()> {
    let region = image_region(process, base, base)?;
    if region.BaseAddress as usize != base {
        return Err(invalid("image header does not begin at the observed base"));
    }

    let mut mapped = vec![0u16; MAX_PATH_WORDS];
    let mut expected = vec![0u16; MAX_PATH_WORDS];
    // SAFETY: retained process and file handles, an address for a query only,
    // and writable buffers that remain allocated through both calls.
    let mapped_len = unsafe {
        K32GetMappedFileNameW(process, base as _, mapped.as_mut_ptr(), mapped.len() as u32)
    } as usize;
    let expected_len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            expected.as_mut_ptr(),
            expected.len() as u32,
            VOLUME_NAME_NT,
        )
    } as usize;
    if mapped_len == 0
        || mapped_len >= mapped.len()
        || expected_len == 0
        || expected_len >= expected.len()
    {
        return Err(invalid("image mapping path could not be established"));
    }
    let mapped = OsString::from_wide(&mapped[..mapped_len]);
    let expected = OsString::from_wide(&expected[..expected_len]);
    if !mapped.eq_ignore_ascii_case(&expected) {
        return Err(invalid(
            "mapped image backing path differs from pinned file",
        ));
    }
    Ok(())
}

pub(crate) fn verify_executable(
    mut file: File,
    process: HANDLE,
    base: usize,
    deadline: Instant,
) -> io::Result<()> {
    check_deadline(deadline)?;
    verify_backing(&file, process, base)?;
    let size = file.metadata()?.len();
    let sections = read_executable_layout(&mut file, size).map_err(io::Error::other)?;
    let mut disk = vec![0; CHUNK_BYTES];
    let mut mapped = vec![0; CHUNK_BYTES];
    for section in sections {
        verify_section(
            &mut file,
            process,
            base,
            section,
            deadline,
            &mut disk,
            &mut mapped,
        )?;
    }
    verify_backing(&file, process, base)?;
    check_deadline(deadline)
}

fn check_deadline(deadline: Instant) -> io::Result<()> {
    if Instant::now() >= deadline {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "mapped image measure timed out",
        ));
    }
    Ok(())
}

fn verify_section(
    file: &mut File,
    process: HANDLE,
    base: usize,
    section: ExecutableSection,
    deadline: Instant,
    disk: &mut [u8],
    mapped: &mut [u8],
) -> io::Result<()> {
    file.seek(SeekFrom::Start(u64::from(section.file_offset)))?;
    let address = base
        .checked_add(section.rva as usize)
        .ok_or_else(|| invalid("invalid mapped section address"))?;
    let mut offset = 0usize;
    let mut region_end = 0usize;
    while offset < section.mapped_size as usize {
        check_deadline(deadline)?;
        let current = address
            .checked_add(offset)
            .ok_or_else(|| invalid("mapped address overflow"))?;
        if current >= region_end {
            let region = image_region(process, base, current)?;
            if region.Protect != PAGE_EXECUTE_READ {
                return Err(invalid("executable mapping is not read-only executable"));
            }
            region_end = (region.BaseAddress as usize)
                .checked_add(region.RegionSize)
                .filter(|&end| end > current)
                .ok_or_else(|| invalid("invalid mapped memory extent"))?;
        }
        let count = (section.mapped_size as usize - offset)
            .min(disk.len())
            .min(region_end - current);
        let raw = (section.file_size as usize)
            .saturating_sub(offset)
            .min(count);
        file.read_exact(&mut disk[..raw])?;
        disk[raw..count].fill(0);
        let mut read = 0;
        // SAFETY: current is in the image region just checked. The OS copies
        // at most count bytes into the initialized, bounded local buffer.
        if unsafe {
            ReadProcessMemory(
                process,
                current as _,
                mapped.as_mut_ptr().cast(),
                count,
                &mut read,
            )
        } == 0
            || read != count
        {
            return Err(invalid("could not read complete mapped executable region"));
        }
        if disk[..count] != mapped[..count] {
            return Err(invalid("mapped executable bytes differ from pinned file"));
        }
        offset += count;
    }
    Ok(())
}

fn image_region(
    process: HANDLE,
    base: usize,
    address: usize,
) -> io::Result<MEMORY_BASIC_INFORMATION> {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: the OS writes only the supplied initialized structure.
    let returned = unsafe {
        VirtualQueryEx(
            process,
            address as _,
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if returned != size_of::<MEMORY_BASIC_INFORMATION>()
        || info.State != MEM_COMMIT
        || info.Type != MEM_IMAGE
        || info.AllocationBase as usize != base
        || info.BaseAddress as usize > address
    {
        return Err(invalid(
            "address is not in the expected committed image allocation",
        ));
    }
    Ok(info)
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    #[test]
    fn refuses_private_memory_as_an_image_mapping() {
        let value = 0u8;
        let address = std::ptr::addr_of!(value) as usize;
        // SAFETY: the current process pseudo-handle is valid for this query.
        let process = unsafe { GetCurrentProcess() };
        assert!(image_region(process, address, address).is_err());
    }
}
