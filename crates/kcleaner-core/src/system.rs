//! Installed programs: the list, uninstalling several in a row, and what they leave behind.

use crate::rules::Bases;
use crate::win::{self, Folder};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::PackageManager;
use windows::core::HSTRING;
use winreg::enums::*;
use winreg::{HKCU, HKLM, RegKey};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
/// Apps from the Store that other apps need, or that install the others.
const KEEP_APPS: [&str; 5] =
    ["Microsoft.WindowsStore", "Microsoft.StorePurchaseApp", "Microsoft.DesktopAppInstaller", "Microsoft.SecHealthUI", "Microsoft.Winget.Source"];

/// Apps that come with Windows and that few people open. Only those that keep no files of the user and that nothing else
/// needs: for example Get Help runs the troubleshooters, and Family is the parental control.
const EXTRA_APPS: [&str; 15] = [
    "Microsoft.BingNews",
    "Microsoft.BingWeather",
    "Microsoft.Copilot",
    "Microsoft.Getstarted",
    "Microsoft.Messaging",
    "Microsoft.Microsoft3DViewer",
    "Microsoft.MicrosoftOfficeHub",
    "Microsoft.MicrosoftSolitaireCollection",
    "Microsoft.MixedReality.Portal",
    "Microsoft.OneConnect",
    "Microsoft.People",
    "Microsoft.SkypeApp",
    "Microsoft.WindowsFeedbackHub",
    "Microsoft.WindowsMaps",
    "7EE7776C.LinkedInforWindows",
];
/// The Xbox app, the Game Bar (Win+G) and their parts. Game Pass and games that sign in with Xbox, such as Minecraft, need them.
const XBOX_APPS: [&str; 7] = [
    "Microsoft.GamingApp",
    "Microsoft.Xbox.TCUI",
    "Microsoft.XboxApp",
    "Microsoft.XboxGameOverlay",
    "Microsoft.XboxGamingOverlay",
    "Microsoft.XboxIdentityProvider",
    "Microsoft.XboxSpeechToTextOverlay",
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Origin {
    /// The key it is registered in: all users or not, and the path.
    Registry(bool, String),
    /// The full name of a Store package.
    Store(String),
}

#[derive(Clone, Debug)]
pub struct Program {
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// As the installer reported it; 0 if it did not.
    pub bytes: u64,
    /// `20261231`, or empty.
    pub installed: String,
    /// The uninstaller is gone, so it can only be removed by hand.
    pub broken: bool,
    /// Can be removed without questions.
    pub quiet: bool,
    location: Option<PathBuf>,
    uninstall: String,
    uninstall_quietly: String,
    origin: Origin,
}

impl Program {
    pub fn is_store(&self) -> bool {
        matches!(self.origin, Origin::Store(_))
    }
}

/// Installed programs that have an uninstaller, and the apps of the Microsoft Store.
pub fn programs() -> Vec<Program> {
    let mut programs = Vec::new();
    for (all_users, path) in [(true, UNINSTALL), (true, UNINSTALL_32), (false, UNINSTALL)] {
        let Ok(list) = hive(all_users).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY) else { continue };
        let keys = list.enum_keys().flatten();
        programs.extend(keys.filter_map(|k| registered(&list.open_subkey(&k).ok()?, Origin::Registry(all_users, format!(r"{path}\{k}")))));
    }
    let mut seen = HashSet::new();
    programs.retain(|p| seen.insert((p.name.clone(), p.version.clone(), p.uninstall.clone())));
    programs.extend(store_apps().unwrap_or_default());
    programs.sort_by_key(|p| p.name.to_lowercase());
    programs
}

fn hive(all_users: bool) -> &'static RegKey {
    if all_users { HKLM } else { HKCU }
}

fn registered(key: &RegKey, origin: Origin) -> Option<Program> {
    let text = |name: &str| key.get_value::<String, _>(name).unwrap_or_default().trim().to_string();
    let number = |name: &str| key.get_value::<u32, _>(name).unwrap_or(0);
    let (name, uninstall, quietly) = (text("DisplayName"), text("UninstallString"), text("QuietUninstallString"));
    // The same ones that Windows leaves out: parts and updates of other programs.
    let hidden = number("SystemComponent") == 1 || number("NoRemove") == 1 || !text("ParentKeyName").is_empty();
    if hidden || name.is_empty() || uninstall.is_empty() {
        return None;
    }
    let uninstall_quietly = if quietly.is_empty() && is_msi(&uninstall) { format!("{uninstall} /passive /norestart") } else { quietly };
    let location = text("InstallLocation");
    let location = location.trim_matches('"');
    Some(Program {
        name,
        publisher: text("Publisher"),
        version: text("DisplayVersion"),
        bytes: number("EstimatedSize") as u64 * 1024,
        installed: text("InstallDate"),
        broken: split_command(&win::expand(&uninstall), |p| Path::new(p).is_file()).is_none(),
        quiet: !uninstall_quietly.is_empty(),
        location: (!location.is_empty()).then(|| PathBuf::from(location)),
        uninstall,
        uninstall_quietly,
        origin,
    })
}

/// The apps of Windows that this user has and probably does not need: the general ones, those of Xbox, or both.
pub fn extra_apps(general: bool, xbox: bool) -> Vec<Program> {
    let mut apps = store_apps().unwrap_or_default();
    apps.retain(|p| matches!(&p.origin, Origin::Store(package) if general && is_extra(package) || xbox && is_xbox(package)));
    apps.sort_by_key(|p| p.name.to_lowercase());
    apps
}

/// `package` is a full name, such as `Microsoft.People_10.1909.0.0_x64__8wekyb3d8bbwe`. The last part is the publisher.
fn package_name(package: &str) -> &str {
    package.split('_').next().unwrap_or_default()
}

fn is_xbox(package: &str) -> bool {
    XBOX_APPS.contains(&package_name(package))
}

fn is_extra(package: &str) -> bool {
    let name = package_name(package);
    EXTRA_APPS.contains(&name) || name.starts_with("king.com.")
}

/// Apps of this user from the Store. The parts of Windows are left out.
fn store_apps() -> windows::core::Result<Vec<Program>> {
    win::start_com();
    let mut apps = Vec::new();
    for package in PackageManager::new()?.FindPackagesByUserSecurityId(&HSTRING::new())? {
        let id = package.Id()?;
        let (name, kind) = (id.Name()?.to_string(), package.SignatureKind()?);
        let part = package.IsFramework()? || package.IsResourcePackage().unwrap_or(false) || package.IsBundle().unwrap_or(false);
        if part || kind == PackageSignatureKind::System || KEEP_APPS.contains(&name.as_str()) {
            continue;
        }
        let version = id.Version()?;
        apps.push(Program {
            name: package.DisplayName().map(|n| n.to_string()).ok().filter(|n| !n.is_empty()).unwrap_or(name),
            publisher: package.PublisherDisplayName().map(|n| n.to_string()).unwrap_or_default(),
            version: format!("{}.{}.{}", version.Major, version.Minor, version.Build),
            bytes: 0,
            installed: String::new(),
            broken: false,
            quiet: true,
            location: None,
            uninstall: String::new(),
            uninstall_quietly: String::new(),
            origin: Origin::Store(id.FullName()?.to_string()),
        });
    }
    Ok(apps)
}

/// Removes a program and waits until its uninstaller ends. `Ok(false)`: it is still installed, for example because
/// the user pressed Cancel in it.
pub fn uninstall(program: &Program, quietly: bool, cancel: &AtomicBool) -> Result<bool, String> {
    let (all_users, key) = match &program.origin {
        Origin::Store(package) => {
            win::start_com();
            let remove = || PackageManager::new()?.RemovePackageAsync(&HSTRING::from(package))?.join();
            let result = remove().map_err(|e| e.message())?;
            let problem = result.ErrorText().map(|t| t.to_string()).unwrap_or_default();
            return if problem.is_empty() { Ok(true) } else { Err(problem) };
        }
        Origin::Registry(all_users, key) => (*all_users, key),
    };
    let command = if quietly && program.quiet { &program.uninstall_quietly } else { &program.uninstall };
    let (file, args) = split_command(&win::expand(command), |p| Path::new(p).is_file()).ok_or("Λείπει το πρόγραμμα απεγκατάστασης")?;
    win::run_and_wait(OsStr::new(&file), &args, cancel)?;
    // Many uninstallers continue from a copy of themselves in Temp, so that they can delete the original.
    let copies = || win::running_processes().is_ok_and(|names| names.iter().any(|n| is_uninstaller_copy(n)));
    let installed = || hive(all_users).open_subkey_with_flags(key, KEY_READ | KEY_WOW64_64KEY).is_ok();
    std::thread::sleep(Duration::from_millis(500));
    while installed() && copies() && !cancel.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(!installed())
}

/// NSIS (`Au_.exe`, `Un_A.exe`) and Inno Setup (`_iu14D2N.tmp`, `_unins.tmp`).
fn is_uninstaller_copy(name: &str) -> bool {
    name == "au_.exe" || name.starts_with("un_") && name.ends_with(".exe") || (name.starts_with("_iu") || name == "_unins.tmp") && name.ends_with(".tmp")
}

fn is_msi(command: &str) -> bool {
    command.to_ascii_lowercase().starts_with("msiexec")
}

/// Splits an uninstall command into program and arguments. Many are written without the needed quotes,
/// so for those it takes the shortest beginning that is a real file.
fn split_command(command: &str, is_file: impl Fn(&str) -> bool) -> Option<(String, String)> {
    let command = command.trim();
    if is_msi(command) {
        let lower = command.to_ascii_lowercase();
        let rest = lower.strip_prefix("msiexec.exe").or_else(|| lower.strip_prefix("msiexec"))?;
        // Many programs register /I, which opens "change or repair" instead.
        let args = command[command.len() - rest.len()..].trim().replacen("/I{", "/X{", 1).replacen("/i{", "/X{", 1);
        let msiexec = win::known_folder(Folder::Windows)?.join(r"System32\msiexec.exe");
        return Some((msiexec.display().to_string(), args));
    }
    if let Some(rest) = command.strip_prefix('"') {
        let (file, args) = rest.split_once('"')?;
        return is_file(file).then(|| (file.into(), args.trim().into()));
    }
    let ends = command.match_indices(' ').map(|(i, _)| i).chain([command.len()]);
    ends.map(|i| command.split_at(i)).find(|(file, _)| is_file(file)).map(|(file, args)| (file.into(), args.trim().into()))
}

/// Folders that a removed program left. `installed` are the programs that are still there: nothing that could
/// belong to one of them is returned. The names must be the same, not only similar.
pub fn leftovers(gone: &Program, installed: &[Program], bases: &Bases, program_files: &[PathBuf]) -> Vec<PathBuf> {
    let name = plain_name(&gone.name);
    let same_name = installed.iter().any(|p| plain_name(&p.name) == name);
    let mut found = Vec::new();
    if let Some(location) = gone.location.as_ref().filter(|l| own_folder(l, bases, program_files)) {
        found.push(location.clone());
    }
    if name.chars().count() >= 4 && !same_name {
        let places = [&bases.local, &bases.roaming, &bases.program_data].into_iter().chain(program_files);
        for place in places {
            for folder in folders(place) {
                let folder_name = plain_name(&folder.file_name().unwrap_or_default().to_string_lossy());
                if folder_name == name {
                    found.push(folder);
                } else if !gone.publisher.is_empty() && folder_name == plain_name(&gone.publisher) {
                    found.extend(folders(&folder).into_iter().filter(|f| plain_name(&f.file_name().unwrap_or_default().to_string_lossy()) == name));
                }
            }
        }
    }
    let used = |f: &Path| installed.iter().filter_map(|p| p.location.as_ref()).any(|l| l.starts_with(f) || f.starts_with(l));
    found.retain(|f| f.is_dir() && !f.is_symlink() && !used(f));
    found.sort();
    found.dedup();
    found
}

fn folders(place: &Path) -> Vec<PathBuf> {
    let entries = place.read_dir().into_iter().flatten().flatten();
    entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
}

/// Some installers write a folder that is not only theirs, such as `D:\Games` or the folder of the user.
fn own_folder(folder: &Path, bases: &Bases, program_files: &[PathBuf]) -> bool {
    let shared = [&bases.local, &bases.roaming, &bases.home, &bases.program_data, &bases.windows].into_iter().chain(program_files);
    let parts = folder.components().count();
    // `C:\` counts as two.
    folder.is_absolute()
        && parts >= 4
        && folder.parent() != Some(&bases.home)
        && !folder.starts_with(&bases.windows)
        && !folder.components().any(|c| c.as_os_str() == "..")
        && !shared.into_iter().any(|s| s.starts_with(folder))
}

/// `Foo Player 2.1 (x64)` and `foo player` are the same program.
fn plain_name(name: &str) -> String {
    let name = name.to_lowercase();
    let name = name.split(" (").next().unwrap_or_default();
    let is_version = |w: &str| w.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()) && w.contains('.');
    let words = name.split_whitespace().filter(|w| !is_version(w) && !["x64", "x86", "64-bit", "32-bit", "version"].contains(w));
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn uninstall_commands() {
        let split = |c: &str| split_command(c, |p| p == r"C:\Program Files\A b\un.exe");
        let expected = |args: &str| Some((r"C:\Program Files\A b\un.exe".to_string(), args.to_string()));
        assert_eq!(split(r#""C:\Program Files\A b\un.exe" /S"#), expected("/S"));
        assert_eq!(split(r"C:\Program Files\A b\un.exe /S /x"), expected("/S /x"));
        assert_eq!(split(r"C:\Program Files\A b\un.exe"), expected(""));
        assert_eq!(split(r"C:\gone\un.exe /S"), None);
        let (file, args) = split("MsiExec.exe /I{AB-1} /passive").unwrap();
        assert!(file.ends_with(r"System32\msiexec.exe"));
        assert_eq!(args, "/X{AB-1} /passive");
    }

    #[test]
    fn extra_apps_by_their_exact_name() {
        assert!(is_extra("Microsoft.People_10.1909.0.0_x64__8wekyb3d8bbwe"));
        assert!(is_extra("king.com.CandyCrushSaga_1.2.0.0_x86__kgqvnymyfvs32"));
        for keep in ["Microsoft.PeopleExperienceHost_1_x64__a", "Microsoft.WindowsStore_1_x64__a", "Microsoft.GetHelp_1_x64__a", "Microsoft.Windows.DevHome_1_x64__a", ""] {
            assert!(!is_extra(keep) && !is_xbox(keep), "{keep}");
        }
        // Two steps: the user may keep Xbox and remove the rest.
        let game_bar = "Microsoft.XboxGamingOverlay_7.1_x64__8wekyb3d8bbwe";
        assert!(is_xbox(game_bar) && !is_extra(game_bar));
        assert!(EXTRA_APPS.iter().chain(&XBOX_APPS).all(|a| !KEEP_APPS.contains(a)));
    }

    #[test]
    fn names_without_versions() {
        assert_eq!(plain_name("Foo Player 2.1 (x64)"), "foo player");
        assert_eq!(plain_name("7-Zip 25.01 (x64)"), "7-zip");
        assert_eq!(plain_name("Office 2024"), "office 2024");
    }

    fn program(name: &str, publisher: &str, location: Option<PathBuf>) -> Program {
        Program {
            name: name.into(),
            publisher: publisher.into(),
            version: String::new(),
            bytes: 0,
            installed: String::new(),
            broken: false,
            quiet: false,
            location,
            uninstall: String::new(),
            uninstall_quietly: String::new(),
            origin: Origin::Store(String::new()),
        }
    }

    #[test]
    fn leftovers_are_only_of_the_removed_program() {
        let dir = tempfile::TempDir::new().unwrap();
        let at = |n: &str| dir.path().join(n);
        let bases = Bases { local: at("l"), roaming: at("r"), home: at("h"), program_data: at("p"), windows: at("w") };
        for folder in ["l/Foo Player", "r/Acme/Foo Player", "r/Acme/Other", "l/Foo Player Pro", "pf/Foo", "pf/Bar/plugins", "h/Downloads"] {
            fs::create_dir_all(at(folder)).unwrap();
        }
        let files = [at("pf")];
        let gone = program("Foo Player 2.1", "Acme", Some(at("pf/Foo")));
        let mut expected = vec![at("l/Foo Player"), at("r/Acme").join("Foo Player"), at("pf/Foo")];
        expected.sort();
        assert_eq!(leftovers(&gone, &[], &bases, &files), expected);
        // Another version is still installed: its data has the same name.
        assert_eq!(leftovers(&gone, &[program("Foo Player 3.0", "Acme", None)], &bases, &files), [at("pf/Foo")]);
        // Folders that others use, or that are not of one program.
        let inside = program("Bar Tool", "", Some(at("pf/Bar")));
        assert!(leftovers(&inside, &[program("Plugin", "", Some(at("pf/Bar/plugins")))], &bases, &files).is_empty());
        for shared in [at("pf"), at("h"), at("h/Downloads"), at("l"), dir.path().to_path_buf(), PathBuf::from(r"D:\Games"), PathBuf::from("C:\\")] {
            assert!(leftovers(&program("Zed", "", Some(shared.clone())), &[], &bases, &files).is_empty(), "{shared:?}");
        }
    }

    #[test]
    fn uninstall_waits_and_says_what_happened() {
        // A pretend program with a key of its own, outside the list of Windows.
        let key = format!(r"Software\KCleaner\Test-uninstall-{}", std::process::id());
        HKCU.create_subkey(&key).unwrap();
        let cmd = win::known_folder(Folder::Windows).unwrap().join(r"System32\cmd.exe");
        let mut pretend = program("Pretend", "", None);
        pretend.origin = Origin::Registry(false, key.clone());
        let go = AtomicBool::new(false);

        pretend.uninstall = format!("\"{}\" /c exit", cmd.display());
        assert_eq!(uninstall(&pretend, true, &go), Ok(false), "the user pressed Cancel");
        pretend.uninstall = r"C:\gone away\un.exe".into();
        assert!(uninstall(&pretend, true, &go).is_err());
        pretend.uninstall = format!("\"{}\" /c reg delete \"HKCU\\{key}\" /f", cmd.display());
        assert_eq!(uninstall(&pretend, true, &go), Ok(true));
        assert!(HKCU.open_subkey(&key).is_err());
    }

    /// Only reads, on the computer that runs the tests.
    #[test]
    fn reads_this_computer() {
        store_apps().expect("Windows gives the list of Store apps");
        assert!(programs().iter().all(|p| !p.name.is_empty()));
    }
}
