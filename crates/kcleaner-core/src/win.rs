//! The calls to Windows that the rest of the program needs.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub(crate) fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn from_wide(s: &[u16]) -> OsString {
    OsString::from_wide(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

pub enum Folder {
    Local,
    Roaming,
    Home,
    ProgramData,
    Windows,
    ProgramFiles,
    ProgramFiles32,
    Startup,
    CommonStartup,
}

pub fn known_folder(folder: Folder) -> Option<PathBuf> {
    let id = match folder {
        Folder::Local => FOLDERID_LocalAppData,
        Folder::Roaming => FOLDERID_RoamingAppData,
        Folder::Home => FOLDERID_Profile,
        Folder::ProgramData => FOLDERID_ProgramData,
        Folder::Windows => FOLDERID_Windows,
        Folder::ProgramFiles => FOLDERID_ProgramFiles,
        Folder::ProgramFiles32 => FOLDERID_ProgramFilesX86,
        Folder::Startup => FOLDERID_Startup,
        Folder::CommonStartup => FOLDERID_CommonStartup,
    };
    let mut text: *mut u16 = null_mut();
    // SAFETY: on success `text` is a string ending in 0; it is freed in every case, as documented.
    unsafe {
        let ok = SHGetKnownFolderPath(&id, 0, null_mut(), &mut text) == S_OK;
        let path = ok.then(|| {
            let len = (0..).take_while(|i| *text.add(*i) != 0).count();
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(text, len)))
        });
        CoTaskMemFree(text as *const c_void);
        path
    }
}

/// Whether the program runs as administrator.
pub fn is_elevated() -> bool {
    // SAFETY: the buffer is a TOKEN_ELEVATION and its real size is given.
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let mut used = 0;
        let ok = GetTokenInformation(token, TokenElevation, &mut elevation as *mut _ as *mut c_void, size, &mut used);
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// The names of all running programs, in lower case. An error means that nobody knows what runs.
pub fn running_processes() -> io::Result<HashSet<String>> {
    // SAFETY: dwSize is set before the first call, and the snapshot is closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut names = HashSet::new();
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            names.insert(from_wide(&entry.szExeFile).to_string_lossy().to_lowercase());
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        Ok(names)
    }
}

pub struct Drive {
    pub root: PathBuf,
    pub total: u64,
    pub free: u64,
}

pub(crate) fn is_fixed(root: &Path) -> bool {
    // SAFETY: the string ends in 0.
    unsafe { GetDriveTypeW(wide(root).as_ptr()) == 3 }
}

/// The disks inside the computer.
pub fn fixed_drives() -> Vec<Drive> {
    let roots = ('A'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).filter(|r| is_fixed(r));
    roots
        .filter_map(|root| {
            let (mut free, mut total) = (0, 0);
            // SAFETY: the string ends in 0 and the numbers outlive the call.
            let ok = unsafe { GetDiskFreeSpaceExW(wide(&root).as_ptr(), &mut free, &mut total, null_mut()) };
            (ok != 0).then_some(Drive { root, total, free })
        })
        .collect()
}

/// Bytes and number of items in the Recycle Bin of all drives.
pub fn recycle_bin() -> io::Result<(u64, u64)> {
    // SAFETY: cbSize is set, and a null path means all drives.
    unsafe {
        let mut info: SHQUERYRBINFO = std::mem::zeroed();
        info.cbSize = size_of::<SHQUERYRBINFO>() as u32;
        match SHQueryRecycleBinW(null(), &mut info) {
            S_OK => Ok((info.i64Size as u64, info.i64NumItems as u64)),
            e => Err(io::Error::from_raw_os_error(e)),
        }
    }
}

pub fn empty_recycle_bin() -> io::Result<()> {
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    // SAFETY: a null window and a null path are allowed.
    match unsafe { SHEmptyRecycleBinW(null_mut(), null(), flags) } {
        S_OK => Ok(()),
        e => Err(io::Error::from_raw_os_error(e)),
    }
}

/// Moves one file to the Recycle Bin. Refuses where there is none, because Windows would delete it for good.
pub fn recycle(path: &Path) -> Result<(), String> {
    let root: PathBuf = path.components().take(2).collect();
    if !path.is_absolute() || !is_fixed(&root) {
        return Err("Ο δίσκος δεν έχει Κάδο Ανακύκλωσης".into());
    }
    let mut from = wide(path);
    if from.len() > 260 {
        return Err("Πολύ μεγάλη διαδρομή για τον Κάδο Ανακύκλωσης".into());
    }
    from.push(0); // The list of files ends in a second 0.
    // SAFETY: the structure is zeroed, as documented for unused fields, and `from` outlives the call.
    let (code, aborted) = unsafe {
        start_com();
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        // WANTNUKEWARNING: Windows asks if a file is too big for the Recycle Bin.
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
        (SHFileOperationW(&mut op), op.fAnyOperationsAborted)
    };
    match (code, aborted) {
        (0, 0) if !path.exists() => Ok(()),
        (0, _) => Err("Ακυρώθηκε".into()),
        (code, _) => Err(format!("Σφάλμα {code:#x} από τα Windows")),
    }
}

/// Opens a file or program the way a double click does. `verb` is "open" or "runas".
pub fn shell_execute(verb: &str, file: &OsStr, args: &str) -> Result<(), String> {
    let (verb, file, args) = (wide(verb), wide(file), wide(args));
    // SAFETY: all strings end in 0 and outlive the call.
    let code = unsafe {
        start_com();
        ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), args.as_ptr(), null(), SW_SHOWNORMAL) as isize
    };
    if code > 32 { Ok(()) } else { Err(format!("Τα Windows δεν το άνοιξαν (σφάλμα {code})")) }
}

/// Shows a file in Explorer.
pub fn reveal(path: &Path) -> Result<(), String> {
    let explorer = known_folder(Folder::Windows).ok_or("Δεν βρέθηκε ο φάκελος των Windows")?.join("explorer.exe");
    shell_execute("open", explorer.as_os_str(), &format!("/select,\"{}\"", path.display()))
}

/// The volume and number of an open file: the same for two names (hard links) of one file.
pub fn file_id(file: &File) -> io::Result<(u32, u64)> {
    // SAFETY: the handle is valid as long as `file`.
    unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(file.as_raw_handle() as HANDLE, &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((info.dwVolumeSerialNumber, (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64))
    }
}

/// Where an open file really is, after every link in its path.
fn final_path(file: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    // SAFETY: the size of the buffer is given in characters.
    let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle() as HANDLE, buffer.as_mut_ptr(), buffer.len() as u32, 0) };
    match len as usize {
        0 => Err(io::Error::last_os_error()),
        n if n >= buffer.len() => Err(io::ErrorKind::InvalidFilename.into()),
        n => Ok(PathBuf::from(OsString::from_wide(&buffer[..n]))),
    }
}

/// Where a folder really is, after every link in its path.
pub fn real_folder(path: &Path) -> io::Result<PathBuf> {
    let folder = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    final_path(&folder)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    InUse,
    Denied,
    /// Not the file that the analysis saw.
    Changed,
    /// The path now leads out of the folder being cleaned.
    Outside,
    Other,
}

impl From<io::Error> for Refusal {
    fn from(e: io::Error) -> Refusal {
        match e.raw_os_error().map(|c| c as u32) {
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_USER_MAPPED_FILE) => Refusal::InUse,
            Some(ERROR_ACCESS_DENIED) => Refusal::Denied,
            Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => Refusal::Changed,
            _ => Refusal::Other,
        }
    }
}

/// Deletes one file for good, only if it is still what the analysis saw.
///
/// The checks and the deletion use the same open handle. So nobody can put a link in the path between
/// the two and make the program, which may run as administrator, delete a file somewhere else.
///
/// `root` comes from [`real_folder`]. `seen` is the size and the last write time.
pub fn delete_file(path: &Path, root: &Path, seen: (u64, u64)) -> Result<(), Refusal> {
    // No sharing: opening fails if any program has the file open.
    let file = open_to_delete(path, 0, 0)?;
    let now = file.metadata()?;
    if now.is_dir() || (now.file_size(), now.last_write_time()) != seen {
        return Err(Refusal::Changed);
    }
    delete_open(&file, root)
}

/// Deletes a folder below `root`. Windows refuses if it is not empty.
pub fn delete_empty_folder(path: &Path, root: &Path) -> Result<(), Refusal> {
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    delete_open(&open_to_delete(path, share, FILE_FLAG_BACKUP_SEMANTICS)?, root)
}

fn open_to_delete(path: &Path, share: u32, flags: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(share)
        .custom_flags(flags | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn delete_open(file: &File, root: &Path) -> Result<(), Refusal> {
    let real = final_path(file)?;
    let link = file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    if link || real == root || !real.starts_with(root) {
        return Err(Refusal::Outside);
    }
    let handle = file.as_raw_handle() as HANDLE;
    let info = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE
            | FILE_DISPOSITION_FLAG_FORCE_IMAGE_SECTION_CHECK,
    };
    let size = size_of::<FILE_DISPOSITION_INFO_EX>() as u32;
    // SAFETY: the buffer is the structure that this class expects.
    let ok = unsafe { SetFileInformationByHandle(handle, FileDispositionInfoEx, &info as *const _ as *const c_void, size) };
    if ok == 0 { Err(io::Error::last_os_error().into()) } else { Ok(()) }
}

/// COM for this thread. Safe to call again.
pub fn start_com() {
    // SAFETY: no pointers. It is never closed, because the thread may still hold objects.
    unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
}

/// Replaces `%ProgramFiles%` and the like.
pub fn expand(text: &str) -> String {
    let text_w = wide(text);
    let mut buffer = vec![0u16; 32768];
    // SAFETY: the size of the buffer is given in characters.
    let len = unsafe { ExpandEnvironmentStringsW(text_w.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len > buffer.len() { text.to_string() } else { from_wide(&buffer).to_string_lossy().into_owned() }
}

/// Now, as `2026-12-31 23:59`.
pub fn local_time() -> String {
    // SAFETY: the structure is plain numbers, which the call fills in.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

/// The company that a program file says it is from. Anyone can write anything there: it is not a signature.
pub fn company(file: &Path) -> Option<String> {
    let name = wide(file);
    // SAFETY: `data` has the size that Windows asked for and outlives the pointers into it.
    unsafe {
        let size = GetFileVersionInfoSizeW(name.as_ptr(), null_mut());
        let mut data = vec![0u8; size as usize];
        if size == 0 || GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let query = |key: &str| {
            let (mut value, mut len) = (null_mut::<c_void>(), 0u32);
            let ok = VerQueryValueW(data.as_ptr().cast(), wide(key).as_ptr(), &mut value, &mut len);
            (ok != 0 && len > 0 && !value.is_null()).then_some((value.cast::<u16>(), len as usize))
        };
        let (language, _) = query(r"\VarFileInfo\Translation").filter(|(_, bytes)| *bytes >= 4)?;
        let (language, page) = (language.read_unaligned(), language.add(1).read_unaligned());
        let (text, len) = query(&format!(r"\StringFileInfo\{language:04x}{page:04x}\CompanyName"))?;
        let text = from_wide(std::slice::from_raw_parts(text, len)).to_string_lossy().trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// What a `.lnk` file points to.
pub fn shortcut_target(link: &Path) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};
    if !link.extension()?.eq_ignore_ascii_case("lnk") {
        return None;
    }
    let mut buffer = [0u16; 1024];
    // SAFETY: COM was started by the caller, and the strings outlive the calls.
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shortcut.cast::<IPersistFile>().ok()?.Load(PCWSTR(wide(link).as_ptr()), STGM_READ).ok()?;
        shortcut.GetPath(&mut buffer, null_mut(), 0).ok()?;
    }
    Some(PathBuf::from(from_wide(&buffer))).filter(|p| !p.as_os_str().is_empty())
}

/// The name of a service that people see, in the language of Windows.
pub fn service_title(service: &str) -> Option<String> {
    let mut buffer = [0u16; 512];
    let mut len = buffer.len() as u32;
    // SAFETY: the size of the buffer is given in characters, and the handle is closed.
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return None;
        }
        let ok = GetServiceDisplayNameW(manager, wide(service).as_ptr(), buffer.as_mut_ptr(), &mut len);
        CloseServiceHandle(manager);
        (ok != 0).then(|| from_wide(&buffer).to_string_lossy().into_owned())
    }
}

/// Changes only when a service starts. Does not stop it now.
pub fn set_service_start(service: &str, start: u32) -> io::Result<()> {
    // SAFETY: null pointers mean "no change", and the handles are closed.
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = OpenServiceW(manager, wide(service).as_ptr(), SERVICE_CHANGE_CONFIG);
        let mut result = Ok(());
        let same = SERVICE_NO_CHANGE;
        if handle.is_null() || ChangeServiceConfigW(handle, same, start, same, null(), null(), null_mut(), null(), null(), null(), null()) == 0 {
            result = Err(io::Error::last_os_error());
        }
        if !handle.is_null() {
            CloseServiceHandle(handle);
        }
        CloseServiceHandle(manager);
        result
    }
}

/// Runs a program, asking for administrator rights if it needs them, and waits until it ends or `cancel` is set.
pub fn run_and_wait(file: &OsStr, args: &str, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    let (verb, file, args) = (wide("open"), wide(file), wide(args));
    start_com();
    // SAFETY: cbSize is set, all strings end in 0 and outlive the call, and the handle is closed.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = args.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut info) == 0 {
            return Err(match io::Error::last_os_error().raw_os_error().map(|c| c as u32) {
                Some(ERROR_CANCELLED) => "Δεν δόθηκε άδεια διαχειριστή".into(),
                code => format!("Τα Windows δεν το άνοιξαν (σφάλμα {})", code.unwrap_or(0)),
            });
        }
        if !info.hProcess.is_null() {
            while WaitForSingleObject(info.hProcess, 300) == WAIT_TIMEOUT && !cancel.load(std::sync::atomic::Ordering::Relaxed) {}
            CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

/// Tells the SSDs which space is free (TRIM). Needs an administrator. Windows also does it by itself, once a week.
pub fn trim_drives() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let defrag = known_folder(Folder::Windows).ok_or("Δεν βρέθηκε ο φάκελος των Windows")?.join(r"System32\defrag.exe");
    let output = std::process::Command::new(defrag).args(["/C", "/L"]).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| e.to_string())?;
    if output.status.success() { Ok(()) } else { Err(format!("Το defrag σταμάτησε με κωδικό {}", output.status.code().unwrap_or(-1))) }
}
