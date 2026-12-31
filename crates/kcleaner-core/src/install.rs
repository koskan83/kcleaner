//! Free programs that a new computer needs, installed one after the other without questions.
//!
//! They come from winget, the package manager of Windows. What winget does not have comes from its own GitHub releases.

use crate::system::Program;
use crate::update;
use crate::win::{self, Folder};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NO_WINDOW: u32 = 0x0800_0000;
const SHARE_READ: u32 = 1;

pub enum Source {
    /// The id in winget.
    Winget(&'static str),
    /// Repository, file of the last release, and what makes its installer ask nothing.
    GitHub(&'static str, &'static str, &'static str),
}

pub struct App {
    pub name: &'static str,
    pub description: &'static str,
    pub group: &'static str,
    /// Selected unless the user says otherwise.
    pub default: bool,
    /// How the list of installed programs calls it, in lower case and without its version.
    installed_as: &'static str,
    pub source: Source,
}

const fn app(group: &'static str, default: bool, name: &'static str, description: &'static str, installed_as: &'static str, id: &'static str) -> App {
    App { name, description, group, default, installed_as, source: Source::Winget(id) }
}

const BASIC: &str = "Βασικά";
const INTERNET: &str = "Internet και κωδικοί";
const FILES: &str = "Αρχεία και εργαλεία";
const MEDIA: &str = "Εικόνα, ήχος και βίντεο";

/// All of them open source.
pub static APPS: &[App] = &[
    app(BASIC, true, "Firefox", "Browser", "mozilla firefox", "Mozilla.Firefox"),
    app(BASIC, true, "7-Zip", "Ανοίγει και φτιάχνει συμπιεσμένα αρχεία", "7-zip", "7zip.7zip"),
    app(BASIC, true, "VLC", "Παίζει σχεδόν κάθε βίντεο και ήχο", "vlc media player", "VideoLAN.VLC"),
    app(BASIC, true, "LibreOffice", "Έγγραφα, λογιστικά φύλλα και παρουσιάσεις, αντί για Office", "libreoffice", "TheDocumentFoundation.LibreOffice"),
    App {
        name: "RustyFiles",
        description: "Γρήγορη διαχείριση αρχείων με καρτέλες και δύο πλευρές. Από το GitHub του",
        group: BASIC,
        default: true,
        installed_as: "rustyfiles",
        source: Source::GitHub("gelenmedya/rustyfiles", "rustyfiles-win-Setup.exe", "--silent"),
    },
    app(BASIC, true, "ArtCraft Launcher", "Από εδώ μπαίνουν οι δημιουργικές εφαρμογές ArtCraft, όπως PhotoCraft και FilmCraft", "artcraft launcher", "ArtCraft.CraftLauncher"),
    app(INTERNET, false, "Brave", "Browser που κόβει διαφημίσεις", "brave", "Brave.Brave"),
    app(INTERNET, false, "Thunderbird", "Email και ημερολόγιο", "mozilla thunderbird", "Mozilla.Thunderbird"),
    app(INTERNET, false, "qBittorrent", "Torrents χωρίς διαφημίσεις", "qbittorrent", "qBittorrent.qBittorrent"),
    app(INTERNET, false, "Bitwarden", "Κωδικοί, συγχρονισμένοι σε όλες τις συσκευές", "bitwarden", "Bitwarden.Bitwarden"),
    app(INTERNET, false, "KeePassXC", "Κωδικοί σε ένα αρχείο, μόνο στον υπολογιστή", "keepassxc", "KeePassXCTeam.KeePassXC"),
    app(FILES, false, "Nextcloud", "Συγχρονίζει φακέλους με τον δικό σου server", "nextcloud", "Nextcloud.NextcloudDesktop"),
    app(FILES, false, "LocalSend", "Στέλνει αρχεία σε κινητό ή υπολογιστή στο ίδιο δίκτυο", "localsend", "LocalSend.LocalSend"),
    app(FILES, false, "SumatraPDF", "Μικρό και γρήγορο πρόγραμμα που ανοίγει PDF και ebooks", "sumatrapdf", "SumatraPDF.SumatraPDF"),
    app(FILES, false, "PowerToys", "Εργαλεία της Microsoft, όπως μαζική μετονομασία και διάταξη παραθύρων", "powertoys", "Microsoft.PowerToys"),
    app(FILES, false, "Notepad++", "Κείμενο και κώδικας", "notepad++", "Notepad++.Notepad++"),
    app(FILES, false, "Git", "Εκδόσεις κώδικα, για προγραμματιστές", "git", "Git.Git"),
    app(MEDIA, false, "ShareX", "Εικόνες και βίντεο από την οθόνη", "sharex", "ShareX.ShareX"),
    app(MEDIA, false, "ImageGlass", "Δείχνει εικόνες κάθε τύπου", "imageglass", "DuongDieuPhap.ImageGlass"),
    app(MEDIA, false, "GIMP", "Επεξεργασία εικόνας", "gimp", "GIMP.GIMP.3"),
    app(MEDIA, false, "Audacity", "Εγγραφή και επεξεργασία ήχου", "audacity", "Audacity.Audacity"),
    app(MEDIA, false, "HandBrake", "Μετατρέπει βίντεο", "handbrake", "HandBrake.HandBrake"),
    app(MEDIA, false, "OBS Studio", "Εγγραφή οθόνης και ζωντανή μετάδοση", "obs studio", "OBSProject.OBSStudio"),
];

impl App {
    pub fn is_installed(&self, programs: &[Program]) -> bool {
        programs.iter().any(|p| self.is_called(&p.name))
    }

    /// `Git` and `Git 2.50`, but not `GitHub Desktop`.
    fn is_called(&self, name: &str) -> bool {
        name.to_lowercase().strip_prefix(self.installed_as).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    }

    /// Downloads and installs it, and waits until it ends. An installer is never stopped in the middle.
    pub fn install(&self) -> Result<(), String> {
        let code = match self.source {
            Source::Winget(id) => {
                let agreed = ["--accept-package-agreements", "--accept-source-agreements"];
                let mut command = Command::new(winget().ok_or("Λείπει το winget")?);
                command.args(["install", "--id", id, "--exact", "--source", "winget", "--silent", "--disable-interactivity"]).args(agreed);
                run(&mut command)?
            }
            Source::GitHub(repository, file, quietly) => from_github(repository, file, quietly)?,
        };
        // Some installers end with another number although they did their work, for example to ask for a restart.
        if code == 0 || self.is_installed(&crate::system::programs()) { Ok(()) } else { Err(format!("σταμάτησε με κωδικό {code:#x}")) }
    }
}

fn run(command: &mut Command) -> Result<i32, String> {
    let status = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(NO_WINDOW).status();
    Ok(status.map_err(|e| e.to_string())?.code().unwrap_or(-1))
}

fn from_github(repository: &str, file: &str, quietly: &str) -> Result<i32, String> {
    let (bytes, sha256) = update::download_latest(repository, file)?;
    let text = |e: std::io::Error| e.to_string();
    let folder = std::env::temp_dir().join(format!("KCleaner-{}", std::process::id()));
    // Fails if someone else made it.
    fs::create_dir(&folder).map_err(text)?;
    let result = run_checked(&folder.join(file), &bytes, &sha256, quietly);
    let _ = fs::remove_dir_all(&folder);
    result
}

/// While it is open like this, nobody can change the file between the check and the start.
fn run_checked(path: &Path, bytes: &[u8], sha256: &str, args: &str) -> Result<i32, String> {
    let text = |e: std::io::Error| e.to_string();
    fs::write(path, bytes).map_err(text)?;
    let mut held = OpenOptions::new().read(true).share_mode(SHARE_READ).open(path).map_err(text)?;
    let mut written = Vec::new();
    held.read_to_end(&mut written).map_err(text)?;
    if update::sha256(&written) != sha256 {
        return Err("Το αρχείο δεν κατέβηκε σωστά".into());
    }
    run(Command::new(path).args(args.split_whitespace()))
}

pub(crate) fn winget() -> Option<PathBuf> {
    // Not a real file but a link of the Store, so `is_file` says no.
    win::known_folder(Folder::Local).map(|l| l.join(r"Microsoft\WindowsApps\winget.exe")).filter(|p| p.symlink_metadata().is_ok())
}

/// Whether winget is there. A new Windows has it, but may not have connected it with the user yet, so this asks for that.
pub fn prepare_winget() -> Result<(), String> {
    if winget().is_some() {
        return Ok(());
    }
    let powershell = win::known_folder(Folder::Windows).ok_or("Δεν βρέθηκε ο φάκελος των Windows")?.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let register = "Add-AppxPackage -RegisterByFamilyName -MainPackage Microsoft.DesktopAppInstaller_8wekyb3d8bbwe";
    run(Command::new(powershell).args(["-NoProfile", "-NonInteractive", "-Command", register]))?;
    winget().map(|_| ()).ok_or("Λείπει το winget. Άνοιξε το Microsoft Store, ενημέρωσε το «App Installer» και ξαναδοκίμασε".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(name: &str) -> &'static App {
        APPS.iter().find(|a| a.name == name).unwrap()
    }

    #[test]
    fn finds_what_is_installed() {
        assert!(find("Git").is_called("Git"));
        assert!(!find("Git").is_called("GitHub Desktop"));
        assert!(find("7-Zip").is_called("7-Zip 25.01 (x64)"));
        assert!(find("PowerToys").is_called("PowerToys (Preview) x64"));
    }

    #[test]
    fn the_list_is_in_groups_and_has_nothing_twice() {
        let mut groups: Vec<_> = APPS.iter().map(|a| a.group).collect();
        groups.dedup();
        assert_eq!(groups, [BASIC, INTERNET, FILES, MEDIA]);
        let names: std::collections::HashSet<_> = APPS.iter().map(|a| a.installed_as).collect();
        assert_eq!(names.len(), APPS.len());
        assert!(APPS.iter().all(|a| a.installed_as == a.installed_as.to_lowercase()));
    }

    #[test]
    fn runs_only_the_right_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let cmd = fs::read(win::known_folder(Folder::Windows).unwrap().join(r"System32\cmd.exe")).unwrap();
        let file = dir.path().join("setup.exe");
        assert_eq!(run_checked(&file, &cmd, &update::sha256(&cmd), "/c exit 7"), Ok(7));
        assert!(run_checked(&file, &cmd, "00", "/c exit 7").is_err());
    }
}
