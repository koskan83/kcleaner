// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! Platform-specific file-system facts: on-disk size, cloud placeholders,
//! drive types and the list of drives.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::tree::{CLOUD, COMPRESSED, FileRec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Remote,
    Other,
}

#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub path: PathBuf,
    pub label: String,
    pub total: u64,
    pub free: u64,
    pub kind: DriveKind,
}

pub fn mtime_secs(md: &Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Windows attribute bits we care about.
#[cfg(windows)]
mod attr {
    pub const SPARSE: u32 = 0x200;
    pub const COMPRESSED: u32 = 0x800;
    pub const OFFLINE: u32 = 0x1000;
    pub const RECALL_ON_OPEN: u32 = 0x40000;
    pub const RECALL_ON_DATA_ACCESS: u32 = 0x400000;
    pub const CLOUD_MASK: u32 = OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS;
}

/// True if the metadata says this is an online-only cloud file that must never be opened.
pub fn is_cloud_only(md: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        md.file_attributes() & attr::CLOUD_MASK != 0
    }
    #[cfg(not(windows))]
    {
        let _ = md;
        false
    }
}

/// Describe one file found during the scan. `cluster` is the volume's
/// allocation unit (Windows); `full_path` is only used for compressed files.
pub fn file_rec(name: String, md: &Metadata, cluster: u64, full_path: &dyn Fn() -> PathBuf) -> FileRec {
    let size = md.len();
    let mtime = mtime_secs(md);
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let a = md.file_attributes();
        if a & attr::CLOUD_MASK != 0 {
            return FileRec { name, size, alloc: 0, mtime, flags: CLOUD };
        }
        if a & (attr::COMPRESSED | attr::SPARSE) != 0 {
            let alloc = compressed_size(&full_path()).unwrap_or(size);
            return FileRec { name, size, alloc, mtime, flags: COMPRESSED };
        }
        let c = cluster.max(1);
        // Very small files can live inside the MFT record and use no cluster;
        // we cannot tell without opening the file, so round up like Explorer.
        FileRec { name, size, alloc: size.div_ceil(c) * c, mtime, flags: 0 }
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = (cluster, full_path, COMPRESSED, CLOUD);
        FileRec { name, size, alloc: md.blocks() * 512, mtime, flags: 0 }
    }
}

#[cfg(windows)]
fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// For files, whose paths can be longer than the 260 characters Windows takes
/// without the `\\?\` prefix.
#[cfg(windows)]
fn wide_file(p: &Path) -> Vec<u16> {
    let w = wide(p);
    let is = |i: usize, c: char| w.get(i) == Some(&(c as u16));
    let prefix = if w.len() < 248 || w.contains(&(b'/' as u16)) {
        return w;
    } else if is(1, ':') && is(2, '\\') {
        (r"\\?\", 0)
    } else if is(0, '\\') && is(1, '\\') && !is(2, '?') && !is(2, '.') {
        (r"\\?\UNC\", 2)
    } else {
        return w;
    };
    prefix.0.encode_utf16().chain(w[prefix.1..].iter().copied()).collect()
}

#[cfg(windows)]
fn compressed_size(p: &Path) -> Option<u64> {
    use windows_sys::Win32::Foundation::SetLastError;
    use windows_sys::Win32::Storage::FileSystem::{GetCompressedFileSizeW, INVALID_FILE_SIZE};
    let w = wide_file(p);
    let mut high: u32 = 0;
    // A size can look like the error value; an older error must not decide.
    unsafe { SetLastError(0) };
    let low = unsafe { GetCompressedFileSizeW(w.as_ptr(), &mut high) };
    if low == INVALID_FILE_SIZE && std::io::Error::last_os_error().raw_os_error().unwrap_or(0) != 0 {
        return None;
    }
    Some(((high as u64) << 32) | low as u64)
}

/// The volume root that contains `p` (e.g. `C:\` or `\\server\share\`).
#[cfg(windows)]
pub fn volume_root(p: &Path) -> PathBuf {
    use windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW;
    let w = wide(p);
    let mut buf = [0u16; 1024];
    let ok = unsafe { GetVolumePathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if ok == 0 {
        return p.ancestors().last().unwrap_or(p).to_path_buf();
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
    PathBuf::from(String::from_utf16_lossy(&buf[..n]))
}

/// Allocation unit size of the volume holding `p` (4096 if unknown).
pub fn cluster_size(p: &Path) -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceW;
        let root = wide(&volume_root(p));
        let (mut spc, mut bps, mut free, mut total) = (0u32, 0u32, 0u32, 0u32);
        let ok = unsafe { GetDiskFreeSpaceW(root.as_ptr(), &mut spc, &mut bps, &mut free, &mut total) };
        if ok != 0 && spc > 0 && bps > 0 {
            return spc as u64 * bps as u64;
        }
        4096
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        4096
    }
}

/// What kind of drive holds `p`. Removable and network drives have no Recycle Bin.
pub fn drive_kind(p: &Path) -> DriveKind {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        let s = p.to_string_lossy();
        if s.starts_with(r"\\") && !s.starts_with(r"\\?\") {
            return DriveKind::Remote;
        }
        let root = wide(&volume_root(p));
        match unsafe { GetDriveTypeW(root.as_ptr()) } {
            2 => DriveKind::Removable, // DRIVE_REMOVABLE
            3 => DriveKind::Fixed,     // DRIVE_FIXED
            4 => DriveKind::Remote,    // DRIVE_REMOTE
            _ => DriveKind::Other,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        DriveKind::Fixed
    }
}

/// Identity of a file for hard-link detection, (volume serial, file index),
/// and how many names it has. Opens the file for metadata only (no data is read).
pub fn file_identity(p: &Path) -> Option<((u64, u64), u64)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle, OPEN_EXISTING,
        };
        let w = wide_file(p);
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(h, &mut info) };
        unsafe { CloseHandle(h) };
        if ok == 0 {
            return None;
        }
        let id = (info.dwVolumeSerialNumber as u64, ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64);
        Some((id, info.nNumberOfLinks as u64))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::MetadataExt;
        let md = std::fs::symlink_metadata(p).ok()?;
        Some(((md.dev(), md.ino()), md.nlink()))
    }
}

/// The system's description of a file type, e.g. "Αρχείο WAV" or "Εφαρμογή".
pub fn type_name(ext: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
        use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW};
        if ext.is_empty() {
            return None;
        }
        let name: Vec<u16> = format!("file.{ext}").encode_utf16().chain(std::iter::once(0)).collect();
        let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            SHGetFileInfoW(
                name.as_ptr(),
                FILE_ATTRIBUTE_NORMAL,
                &mut info,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
            )
        };
        if ok == 0 {
            return None;
        }
        let n = info.szTypeName.iter().position(|&c| c == 0).unwrap_or(0);
        let s = String::from_utf16_lossy(&info.szTypeName[..n]);
        (!s.trim().is_empty()).then_some(s)
    }
    #[cfg(not(windows))]
    {
        let _ = ext;
        None
    }
}

/// Which drive letters exist, one bit each. Asks no disk anything.
pub fn drive_letters() -> u32 {
    #[cfg(windows)]
    {
        unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() }
    }
    #[cfg(not(windows))]
    0
}

/// Drives (Windows) or common mount points (Unix) to offer in the picker.
pub fn list_drives() -> Vec<DriveInfo> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives, GetVolumeInformationW};
        let mask = unsafe { GetLogicalDrives() };
        let mut out = Vec::new();
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let path = PathBuf::from(format!("{letter}:\\"));
            let w = wide(&path);
            let (mut free, mut total, mut _tf) = (0u64, 0u64, 0u64);
            let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut _tf) };
            if ok == 0 {
                continue; // empty card reader, disconnected network drive…
            }
            let mut label = [0u16; 261];
            let got = unsafe {
                GetVolumeInformationW(
                    w.as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            let label = if got != 0 {
                let n = label.iter().position(|&c| c == 0).unwrap_or(0);
                String::from_utf16_lossy(&label[..n])
            } else {
                String::new()
            };
            out.push(DriveInfo { kind: drive_kind(&path), path, label, total, free });
        }
        out
    }
    #[cfg(not(windows))]
    {
        let mut out = vec![DriveInfo { path: "/".into(), label: String::new(), total: 0, free: 0, kind: DriveKind::Fixed }];
        if let Some(home) = std::env::var_os("HOME") {
            out.push(DriveInfo { path: home.into(), label: "~".into(), total: 0, free: 0, kind: DriveKind::Fixed });
        }
        for base in ["/Volumes", "/media", "/mnt"] {
            if let Ok(rd) = std::fs::read_dir(base) {
                for e in rd.flatten() {
                    out.push(DriveInfo {
                        path: e.path(),
                        label: e.file_name().to_string_lossy().into_owned(),
                        total: 0,
                        free: 0,
                        kind: DriveKind::Other,
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_links_are_recognised_in_very_long_paths() {
        let d = tempfile::tempdir().unwrap();
        let mut dir = d.path().to_path_buf();
        for _ in 0..4 {
            dir.push("x".repeat(80));
        }
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.bin"), dir.join("b.bin"));
        std::fs::write(&a, vec![1u8; 9000]).unwrap();
        assert_eq!(file_identity(&a).unwrap().1, 1);
        if std::fs::hard_link(&a, &b).is_ok() {
            assert_eq!(file_identity(&a), file_identity(&b));
            assert_eq!(file_identity(&a).unwrap().1, 2);
        }
        #[cfg(windows)]
        {
            assert!(compressed_size(&a).is_some());
            let text = |p: &str| String::from_utf16(&wide_file(Path::new(p))).unwrap();
            let long = "y".repeat(250);
            assert!(text(&format!(r"\\nas\films\{long}")).starts_with(r"\\?\UNC\nas\films\y"));
            assert!(text(&format!(r"\\?\C:\{long}")).starts_with(r"\\?\C:\y"));
        }
    }
}
