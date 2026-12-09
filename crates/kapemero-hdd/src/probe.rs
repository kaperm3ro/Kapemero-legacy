//! Non-privileged Windows hardware probes: rotational HDD detection via
//! `IOCTL_STORAGE_QUERY_PROPERTY` (`StorageDeviceSeekPenaltyProperty`),
//! free physical RAM via `GlobalMemoryStatusEx`, and free volume space.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

#[cfg(windows)]
use std::os::windows::ffi::{OsStrExt, OsStringExt};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: u32 = 7;
const PROPERTY_STANDARD_QUERY: u32 = 0;

#[repr(C)]
struct StoragePropertyQuery {
    property_id: u32,
    query_type: u32,
    additional_parameters: [u8; 4],
}

#[repr(C)]
struct DeviceSeekPenaltyDescriptor {
    version: u32,
    size: u32,
    incurs_seek_penalty: u8,
    _pad: [u8; 3],
}

static DRIVE_CACHE: OnceLock<Mutex<HashMap<char, Option<bool>>>> = OnceLock::new();

/// Parses raw bytes returned by `IOCTL_STORAGE_QUERY_PROPERTY` for seek penalty.
pub fn parse_seek_penalty(buf: &[u8], returned: u32) -> Option<bool> {
    if (returned as usize) < 9 || buf.len() < 9 {
        return None;
    }
    Some(buf[8] != 0)
}

/// Extracts an ASCII drive letter (`'A'..='Z'`) from Windows paths including
/// `\\?\E:\...`, `\\?\UNC\...` (returns `None`), or `E:\...`.
pub fn extract_drive_letter(path: &str) -> Option<char> {
    let trimmed = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\\.\"))
        .unwrap_or(path);
    let mut chars = trimmed.chars();
    let letter = chars.next()?;
    let colon = chars.next()?;
    if letter.is_ascii_alphabetic() && colon == ':' {
        Some(letter.to_ascii_uppercase())
    } else {
        None
    }
}

/// Queries whether the volume for `letter` (e.g. `'E'`) incurs rotational seek penalty.
/// Uses desired access `0` (metadata query), requiring NO administrator privileges.
#[cfg(windows)]
pub fn drive_letter_is_hdd(letter: char) -> Option<bool> {
    use core::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    let upper = letter.to_ascii_uppercase();
    let map = DRIVE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = map.lock() {
        if let Some(&cached) = guard.get(&upper) {
            return cached;
        }
    }

    let vol = format!(r"\\.\{upper}:");
    let wide: Vec<u16> = vol.encode_utf16().chain(Some(0)).collect();
    // SAFETY: NUL-terminated volume path; desired access 0 only queries device metadata.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    let result = if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        None
    } else {
        let query = StoragePropertyQuery {
            property_id: STORAGE_DEVICE_SEEK_PENALTY_PROPERTY,
            query_type: PROPERTY_STANDARD_QUERY,
            additional_parameters: [0; 4],
        };
        let mut desc = DeviceSeekPenaltyDescriptor {
            version: 0,
            size: 0,
            incurs_seek_penalty: 0,
            _pad: [0; 3],
        };
        let mut returned: u32 = 0;
        // SAFETY: valid open volume handle and properly sized input/output structs.
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                (&query as *const StoragePropertyQuery).cast::<c_void>(),
                std::mem::size_of::<StoragePropertyQuery>() as u32,
                (&mut desc as *mut DeviceSeekPenaltyDescriptor).cast::<c_void>(),
                std::mem::size_of::<DeviceSeekPenaltyDescriptor>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        // SAFETY: closing the handle we opened above.
        let _ = unsafe { CloseHandle(handle) };
        if ok != 0 && returned >= 9 {
            Some(desc.incurs_seek_penalty != 0)
        } else {
            None
        }
    };

    if let Ok(mut guard) = map.lock() {
        guard.insert(upper, result);
    }
    result
}

#[cfg(not(windows))]
pub fn drive_letter_is_hdd(_letter: char) -> Option<bool> {
    None
}

/// Resolves the real final path of an open `File` (follows symlinks cleanly, so
/// files moved into `C:\GTA6_SSD_Cache` report `Some(false)` = SSD!).
#[cfg(windows)]
pub fn file_is_hdd(file: &File) -> Option<bool> {
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;

    let mut buf = [0u16; 512];
    // SAFETY: valid file handle and writable UTF-16 buffer.
    let len = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
    } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let resolved = std::ffi::OsString::from_wide(&buf[..len]);
    let text = resolved.to_string_lossy();
    let letter = extract_drive_letter(&text)?;
    drive_letter_is_hdd(letter)
}

#[cfg(not(windows))]
pub fn file_is_hdd(_file: &File) -> Option<bool> {
    None
}

/// Checks whether a directory resides on a rotational HDD.
pub fn dir_is_hdd(dir: &Path) -> Option<bool> {
    let text = dir.to_string_lossy();
    let letter = extract_drive_letter(&text)?;
    drive_letter_is_hdd(letter)
}

/// Returns current available physical RAM in bytes (`GlobalMemoryStatusEx`).
#[cfg(windows)]
pub fn available_physical_ram_bytes() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut st: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    st.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: valid initialized MEMORYSTATUSEX struct.
    if unsafe { GlobalMemoryStatusEx(&mut st) } != 0 {
        Some(st.ullAvailPhys)
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn available_physical_ram_bytes() -> Option<u64> {
    None
}

/// Returns free bytes available to the caller on `dir`'s volume.
#[cfg(windows)]
pub fn drive_free_bytes(dir: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free_caller: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    // SAFETY: NUL-terminated path and valid out pointers.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_caller,
            &mut total,
            &mut total_free,
        )
    };
    if ok != 0 { Some(free_caller) } else { None }
}

#[cfg(not(windows))]
pub fn drive_free_bytes(_dir: &Path) -> Option<u64> {
    None
}

/// Lowers current background worker thread priority so cache writes never stutter gameplay.
#[cfg(windows)]
pub fn lower_current_thread_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: valid pseudo-handle for the calling thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

#[cfg(not(windows))]
pub fn lower_current_thread_priority() {}

/// Atomically replaces `dst` with `src` using `MoveFileExW`.
#[cfg(windows)]
pub fn replace_file_atomic(src: &Path, dst: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let w_src: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let w_dst: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both paths are NUL-terminated UTF-16 slices.
    let ok = unsafe {
        MoveFileExW(
            w_src.as_ptr(),
            w_dst.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
pub fn replace_file_atomic(src: &Path, dst: &Path) -> io::Result<()> {
    std::fs::rename(src, dst)
}

/// Computes a fast, deterministic 64-bit cache identity for an opened file
/// using its normalized name, byte size, and last modification timestamp.
pub fn file_cache_id(file: &File, logical_name: &str) -> u64 {
    let mut hasher = blake3::Hasher::new();
    let norm = logical_name.to_ascii_lowercase();
    hasher.update(norm.as_bytes());
    if let Ok(meta) = file.metadata() {
        hasher.update(&meta.len().to_le_bytes());
        if let Ok(mtime) = meta.modified() {
            if let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) {
                hasher.update(&dur.as_secs().to_le_bytes());
                hasher.update(&dur.subsec_nanos().to_le_bytes());
            }
        }
    }
    let hash = hasher.finalize();
    let id = u64::from_le_bytes(hash.as_bytes()[..8].try_into().unwrap());
    if id == 0 { 1 } else { id }
}