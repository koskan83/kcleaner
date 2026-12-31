//! What starts with Windows: programs, scheduled tasks and services of other companies.
//!
//! Nothing is ever deleted here. Everything stays in the list and can be turned on again.

use crate::clean;
use crate::win::{self, Folder};
use std::io;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TASK_ENUM_HIDDEN, TaskScheduler};
use windows::Win32::System::Variant::VARIANT;
use windows::core::BSTR;
use winreg::enums::*;
use winreg::{HKCU, HKLM, RegKey, RegValue};

pub(crate) const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
pub(crate) const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
/// The services that KCleaner turned off, so that they stay in the list. Only an administrator can write here.
const OUR_SERVICES: &str = r"SOFTWARE\KCleaner\Services";

const AUTOMATIC: u32 = 2;
const MANUAL: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// In a Run key or a Startup folder; holds the key below `StartupApproved`.
    Program(&'static str),
    Task,
    Service,
}

#[derive(Clone, Debug)]
pub struct StartupEntry {
    pub kind: Kind,
    pub name: String,
    pub command: String,
    /// The company, as the program file itself says.
    pub publisher: String,
    /// The program file is not there any more.
    pub missing: bool,
    pub enabled: bool,
    /// Only an administrator can change it.
    pub needs_admin: bool,
    /// How Windows calls it: a value name, the path of a task or a service name.
    id: String,
}

fn hive(all_users: bool) -> &'static RegKey {
    if all_users { HKLM } else { HKCU }
}

/// Everything, in groups: programs, tasks, services.
pub fn startup_entries() -> Vec<StartupEntry> {
    win::start_com();
    let mut entries = programs();
    entries.extend(tasks().unwrap_or_default());
    entries.extend(services());
    entries
}

fn entry(kind: Kind, id: String, name: String, command: String, enabled: bool, needs_admin: bool) -> StartupEntry {
    let file = program_of(&win::expand(&command), &|p| p.is_file());
    // Not when the whole drive is away, or when Windows does not let us look.
    let missing = file.as_ref().is_some_and(|f| f.ancestors().last().is_some_and(Path::exists) && matches!(f.try_exists(), Ok(false)));
    let publisher = file.and_then(|f| win::company(&f)).unwrap_or_default();
    StartupEntry { kind, name, command, publisher, missing, enabled, needs_admin, id }
}

fn programs() -> Vec<StartupEntry> {
    let mut found = Vec::new();
    for (all_users, key, list) in [(false, RUN, "Run"), (true, RUN, "Run"), (true, RUN_32, "Run32")] {
        let Ok(key) = hive(all_users).open_subkey_with_flags(key, KEY_READ | KEY_WOW64_64KEY) else { continue };
        for (name, _) in key.enum_values().flatten() {
            let command: String = key.get_value(&name).unwrap_or_default();
            if !name.is_empty() && !command.is_empty() {
                found.push((all_users, list, name, command));
            }
        }
    }
    for (all_users, folder) in [(false, Folder::Startup), (true, Folder::CommonStartup)] {
        let files = win::known_folder(folder).and_then(|f| f.read_dir().ok()).into_iter().flatten().flatten();
        for file in files.filter(|f| !f.file_name().eq_ignore_ascii_case("desktop.ini")) {
            let target = win::shortcut_target(&file.path()).unwrap_or(file.path());
            // Quoted, because the path may have spaces.
            found.push((all_users, "StartupFolder", file.file_name().to_string_lossy().into_owned(), format!("\"{}\"", target.display())));
        }
    }
    let mut entries: Vec<_> = found
        .into_iter()
        .map(|(all_users, list, id, command)| {
            let approved = hive(all_users).open_subkey_with_flags(format!(r"{APPROVED}\{list}"), KEY_READ | KEY_WOW64_64KEY);
            let enabled = approved.and_then(|k| k.get_raw_value(&id)).map_or(true, |v| is_enabled(&v.bytes));
            let name = id.strip_suffix(".lnk").unwrap_or(&id).to_string();
            entry(Kind::Program(list), id, name, command, enabled, all_users)
        })
        .collect();
    entries.sort_by_key(|e| e.name.to_lowercase());
    entries
}

/// Task Manager writes an odd first byte for a disabled program.
pub(crate) fn is_enabled(state: &[u8]) -> bool {
    state.first().is_none_or(|b| b % 2 == 0)
}

fn state_bytes(enabled: bool, now: u64) -> Vec<u8> {
    let (flag, time) = if enabled { (2u32, 0) } else { (3, now) };
    [&flag.to_le_bytes()[..], &time.to_le_bytes()].concat()
}

fn task_service() -> windows::core::Result<ITaskService> {
    let none = VARIANT::default();
    // SAFETY: COM was started in this thread, and empty values mean this computer and this user.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(&none, &none, &none, &none)?;
        Ok(service)
    }
}

/// Tasks that run when the computer starts or the user signs in, except those of Windows.
fn tasks() -> windows::core::Result<Vec<StartupEntry>> {
    let mut entries = Vec::new();
    // SAFETY: plain calls on a live interface.
    let mut folders: Vec<ITaskFolder> = vec![unsafe { task_service()?.GetFolder(&BSTR::from("\\"))? }];
    while let Some(folder) = folders.pop() {
        // SAFETY: as above. The lists count from 1.
        unsafe {
            if let Ok(below) = folder.GetFolders(0) {
                let below = (1..=below.Count().unwrap_or(0)).filter_map(|i| below.get_Item(&VARIANT::from(i)).ok());
                folders.extend(below.filter(|f| f.Path().is_ok_and(|p| p != "\\Microsoft")));
            }
            let Ok(tasks) = folder.GetTasks(TASK_ENUM_HIDDEN.0) else { continue };
            for task in (1..=tasks.Count().unwrap_or(0)).filter_map(|i| tasks.get_Item(&VARIANT::from(i)).ok()) {
                let (Ok(xml), Ok(path), Ok(name)) = (task.Xml(), task.Path(), task.Name()) else { continue };
                let Some(command) = startup_command(&xml.to_string()) else { continue };
                let enabled = task.Enabled().is_ok_and(|e| e.as_bool());
                // Windows says who may change each task only when it is tried.
                entries.push(entry(Kind::Task, path.to_string(), name.to_string(), command, enabled, false));
            }
        }
    }
    entries.sort_by_key(|e| e.name.to_lowercase());
    Ok(entries)
}

/// The command of a task, if the task runs at start or sign-in.
fn startup_command(xml: &str) -> Option<String> {
    let inside = |tag: &str| {
        let (_, rest) = xml.split_once(&format!("<{tag}>"))?;
        let text = rest.split_once(&format!("</{tag}>"))?.0.trim();
        Some(text.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&apos;", "'").replace("&amp;", "&"))
    };
    let starts = ["<LogonTrigger", "<BootTrigger"].iter().any(|t| xml.contains(t));
    let command = inside("Command").filter(|_| starts)?;
    let command = if command.contains(' ') && !command.starts_with('"') { format!("\"{command}\"") } else { command };
    Some(format!("{command} {}", inside("Arguments").unwrap_or_default()).trim().to_string())
}

/// Services of other companies that start by themselves, and those that KCleaner turned off.
fn services() -> Vec<StartupEntry> {
    const PROGRAM_SERVICE: u32 = 0x30; // Not a driver.
    let Ok(list) = HKLM.open_subkey_with_flags(SERVICES, KEY_READ) else { return Vec::new() };
    let ours = HKLM.open_subkey_with_flags(OUR_SERVICES, KEY_READ | KEY_WOW64_64KEY).ok();
    let windows = win::known_folder(Folder::Windows).unwrap_or_default();
    let mut entries = Vec::new();
    for id in list.enum_keys().flatten() {
        let Ok(key) = list.open_subkey_with_flags(&id, KEY_READ) else { continue };
        let number = |name: &str| key.get_value::<u32, _>(name).unwrap_or(0);
        let enabled = number("Start") == AUTOMATIC;
        let turned_off = ours.as_ref().is_some_and(|k| k.get_raw_value(&id).is_ok());
        let command: String = key.get_value("ImagePath").unwrap_or_default();
        if number("Type") & PROGRAM_SERVICE == 0 || command.is_empty() || !(enabled || turned_off) {
            continue;
        }
        let name = win::service_title(&id).unwrap_or_else(|| id.clone());
        let entry = entry(Kind::Service, id, name, command, enabled, true);
        // When in doubt it belongs to Windows and is not shown.
        let file = program_of(&win::expand(&entry.command), &|p| p.is_file());
        let unknown = entry.publisher.is_empty() && file.is_none_or(|f| f.starts_with(&windows));
        if !entry.publisher.contains("Microsoft") && !unknown {
            entries.push(entry);
        }
    }
    entries.sort_by_key(|e| e.name.to_lowercase());
    entries
}

/// Turns something on or off, the way Windows itself does it.
pub fn set_startup(entry: &StartupEntry, enabled: bool) -> io::Result<()> {
    match entry.kind {
        // The same as the switch in Task Manager.
        Kind::Program(list) => {
            let path = format!(r"{APPROVED}\{list}");
            let (key, _) = hive(entry.needs_admin).create_subkey_with_flags(path, KEY_SET_VALUE | KEY_WOW64_64KEY)?;
            key.set_raw_value(&entry.id, &RegValue { bytes: state_bytes(enabled, clean::now()).into(), vtype: REG_BINARY })
        }
        Kind::Task => {
            win::start_com();
            // SAFETY: plain calls on live interfaces.
            let change = || unsafe {
                let task = task_service()?.GetFolder(&BSTR::from("\\"))?.GetTask(&BSTR::from(&entry.id))?;
                task.SetEnabled(enabled.into())
            };
            change().map_err(|e| io::Error::from_raw_os_error(e.code().0))
        }
        // "Manual" and not "disabled": a program that needs its service can still start it.
        Kind::Service => {
            let (ours, _) = HKLM.create_subkey_with_flags(OUR_SERVICES, KEY_SET_VALUE | KEY_WOW64_64KEY)?;
            if enabled {
                win::set_service_start(&entry.id, AUTOMATIC)?;
                let _ = ours.delete_value(&entry.id);
                return Ok(());
            }
            // Noted first: otherwise a failure here would make the service vanish from the list.
            ours.set_value(&entry.id, &AUTOMATIC)?;
            win::set_service_start(&entry.id, MANUAL)
        }
    }
}

/// The program file of a command. `None` if it cannot be told, as for a name that Windows has to look for.
fn program_of(command: &str, is_file: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let command = command.trim().trim_start_matches(r"\??\");
    let file = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?.to_string(),
        None => {
            // Written without the needed quotes: the shortest beginning that is a real file.
            let ends = command.match_indices(' ').map(|(i, _)| i).chain([command.len()]);
            let real = ends.map(|i| &command[..i]).find(|f| is_file(Path::new(f)) || is_file(Path::new(&format!("{f}.exe"))));
            let up_to_exe = || command.to_ascii_lowercase().find(".exe").map(|i| &command[..i + 4]);
            real.or_else(up_to_exe).or_else(|| command.split(' ').next())?.to_string()
        }
    };
    let windows = win::known_folder(Folder::Windows)?;
    let mut path = match file.to_ascii_lowercase() {
        f if f.starts_with(r"\systemroot\") => windows.join(&file[r"\systemroot\".len()..]),
        f if f.starts_with(r"system32\") => windows.join(&file),
        _ => PathBuf::from(&file),
    };
    if path.is_relative() {
        path = [windows.join("System32"), windows].iter().map(|w| w.join(&path)).find(|p| is_file(p))?;
    }
    if path.extension().is_none() {
        path.set_extension("exe");
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_state_is_what_task_manager_reads() {
        assert!(is_enabled(&[]) && is_enabled(&[2, 0, 0]) && is_enabled(&[6, 0]) && !is_enabled(&[3, 0]));
        assert_eq!(state_bytes(true, 9), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(state_bytes(false, 9), [3, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn the_program_in_a_command() {
        let program = |c: &str| program_of(c, &|p| p == Path::new(r"C:\A b\x.exe"));
        let expected = Some(PathBuf::from(r"C:\A b\x.exe"));
        assert_eq!(program(r#""C:\A b\x.exe" --quiet"#), expected);
        assert_eq!(program(r"C:\A b\x.exe --quiet"), expected);
        assert_eq!(program(r"\??\C:\A b\x --quiet"), expected);
        assert_eq!(program(r"C:\gone away\y.exe -a b"), Some(PathBuf::from(r"C:\gone away\y.exe")), "to say that it is missing");
        assert_eq!(program("something --quiet"), None);
        assert!(program(r"\SystemRoot\System32\a.exe").unwrap().ends_with(r"System32\a.exe"));
    }

    #[test]
    fn only_tasks_that_run_at_start() {
        let xml = |trigger: &str| format!("<Triggers><{trigger}><Enabled>true</Enabled></{trigger}></Triggers><Exec><Command>C:\\A b\\x.exe</Command><Arguments>--a &amp; \"b\"</Arguments></Exec>");
        assert_eq!(startup_command(&xml("LogonTrigger")).unwrap(), r#""C:\A b\x.exe" --a & "b""#);
        assert!(startup_command(&xml("BootTrigger")).is_some());
        assert_eq!(startup_command(&xml("CalendarTrigger")), None);
    }

    /// Only reads, on the computer that runs the tests.
    #[test]
    fn reads_this_computer() {
        let entries = startup_entries();
        assert!(entries.iter().all(|e| !e.name.is_empty() && !e.id.is_empty()));
        assert!(entries.iter().all(|e| e.kind != Kind::Service || !e.publisher.contains("Microsoft")));
        tasks().expect("the task scheduler answers");
    }
}
