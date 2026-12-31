//! KCleaner next to the clock: looks at the drives and the log of Windows now and then, and speaks only when something is wrong.
//!
//! It is a second copy of the program, without the window. The window opens and closes as always.

use crate::{AppWindow, ComputerPage, Tray, upgrades};
use kcleaner_core::{resident, upgrade, win};
use kcleaner_specz::describe::{Level, Part, disk_notes, section};
use kcleaner_specz::hw::events::{self, Kind, Trouble};
use kcleaner_specz::hw::{Disk, Pc, disks};
use kcleaner_specz::settings::{Lang::El, folder};
use kcleaner_specz::watch;
use slint::ComponentHandle;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Opens the window on the page about the computer.
pub const COMPUTER: &str = "--computer";

/// Windows has enough to do right after the start.
const FIRST: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// Rounds until the log is read again, and the drives if none of them would have to wake up.
const HOUR: u32 = 12;
/// Rounds until sleeping hard disks are asked too.
const LONG: u32 = 6 * HOUR;
/// Something that was away for so many days is news again.
const FORGET: u64 = 7;
/// Remembered like a problem, and forgotten like one: so the new versions of programs are looked for once a week.
const UPGRADES: &str = "upgrades";

#[derive(Clone, Debug, PartialEq)]
struct Notice {
    /// The same for the same problem, even if its numbers change.
    key: String,
    title: String,
    text: String,
}

/// What the user already knows, in `%AppData%\KCleaner\told.txt`.
#[derive(Debug, Default, PartialEq)]
struct Memory {
    /// The problem, and the last day it was there.
    told: HashMap<String, u64>,
}

impl Memory {
    fn file() -> PathBuf {
        folder().join("told.txt")
    }

    fn parse(text: &str) -> Memory {
        Memory { told: text.lines().filter_map(|l| l.split_once('\t')).filter_map(|(day, key)| Some((key.to_string(), day.parse().ok()?))).collect() }
    }

    fn text(&self) -> String {
        self.told.iter().map(|(key, day)| format!("{day}\t{key}\n")).collect()
    }

    /// If it cannot be saved, the user only hears something twice.
    fn save(&self) {
        let _ = std::fs::write(Memory::file(), self.text());
    }

    /// Those that the user has not heard of yet.
    fn news(&mut self, all: &[Notice], today: u64) -> Vec<Notice> {
        self.told.retain(|_, day| *day + FORGET >= today);
        all.iter().filter(|n| self.told.insert(n.key.clone(), today).is_none()).cloned().collect()
    }
}

fn notices(disks: &[Disk], trouble: &Trouble) -> Vec<Notice> {
    let mut all = Vec::new();
    for note in disks.iter().flat_map(|d| disk_notes(d, El)).filter(|n| n.level >= Level::Look) {
        let key = note.title.chars().filter(|c| !c.is_ascii_digit()).collect();
        all.push(Notice { key, title: note.title, text: note.text });
    }
    // The user knows about a power cut. The rest is easy to miss.
    for fault in trouble.list.iter().filter(|f| f.kind != Kind::PowerLoss) {
        let one = Pc { trouble: Trouble { read: true, list: vec![fault.clone()], ..Default::default() }, ..Default::default() };
        let key = format!("{:?} {} {}", fault.kind, fault.what, fault.last / 86400);
        let notes = section(&one, Part::Trouble, El).notes.into_iter().filter(|n| n.level >= Level::Look);
        all.extend(notes.map(|n| Notice { key: key.clone(), title: n.title, text: n.text }));
    }
    all
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Answers at once, without waking anything up.
fn is_quiet(d: &Disk) -> bool {
    !d.hdd && d.bus != "USB"
}

fn open(argument: &str) {
    if !resident::show_window()
        && let Ok(exe) = std::env::current_exe()
    {
        let _ = win::shell_execute("open", exe.as_os_str(), argument);
    }
}

/// Returns when a new version of KCleaner goes on. A message means that the user wants an answer, even if all is well.
fn keep_watch(orders: Receiver<()>) {
    let mut memory = Memory::parse(&std::fs::read_to_string(Memory::file()).unwrap_or_default());
    let exe = std::env::current_exe().unwrap_or_default();
    let version = || exe.metadata().and_then(|m| m.modified()).ok();
    let first_version = version();
    let (mut drives, mut trouble, mut shown) = (Vec::new(), Trouble::default(), Vec::new());
    let (mut round, mut pause) = (0u32, FIRST);
    loop {
        let asked = match orders.recv_timeout(pause) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        pause = PAUSE;
        // The window brought a new version: that one goes on.
        if version().is_some_and(|v| Some(v) != first_version) {
            let _ = std::process::Command::new(&exe).arg(resident::ARGUMENT).spawn();
            return;
        }
        let all_quiet = drives.iter().all(is_quiet);
        if asked || round.is_multiple_of(if all_quiet { HOUR } else { LONG }) {
            drives = disks::list();
            watch::run(&mut drives, now());
        } else {
            drives.iter_mut().filter(|d| is_quiet(d)).for_each(disks::refresh);
        }
        if asked || round.is_multiple_of(HOUR) {
            trouble = events::read(&drives.iter().map(|d| (d.index, d.name.clone())).collect::<Vec<_>>());
        }
        round = round.wrapping_add(1);

        let all = notices(&drives, &trouble);
        let before = memory.text();
        let mut news = memory.news(&all, now() / 86400);
        // Slow, so not when the user waits for an answer. Without internet it tries again in an hour.
        if !asked && round % HOUR == 1 && !memory.told.contains_key(UPGRADES)
            && let Ok(list) = upgrade::upgrades()
        {
            memory.told.insert(UPGRADES.into(), now() / 86400);
            if !list.is_empty() {
                let title = if list.len() == 1 { "Νέα έκδοση για ένα πρόγραμμα".into() } else { format!("Νέες εκδόσεις για {} προγράμματα", list.len()) };
                shown.extend(resident::notify(&title, &format!("{}.", upgrades::names(&list, 3)), || open(upgrades::SHOW)).ok());
            }
        }
        if memory.text() != before {
            memory.save();
        }
        if asked {
            news = all;
            if news.is_empty() {
                news.push(Notice { key: String::new(), title: "Όλα καλά".into(), text: "Δεν βρέθηκε πρόβλημα στους δίσκους και στο υλικό.".into() });
            }
        }
        for n in news {
            shown.extend(resident::notify(&n.title, &n.text, || open(COMPUTER)).ok());
        }
        // The old ones are long gone from the screen.
        let old = shown.len().saturating_sub(20);
        shown.drain(..old);
    }
}

/// The whole program, when it is only next to the clock.
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let Some(place) = resident::Place::take() else { return Ok(()) };
    let icon = folder().join("kcleaner.png");
    if !icon.exists() {
        let _ = std::fs::write(&icon, include_bytes!("../kcleaner.png"));
    }
    let _ = resident::prepare_notices(&icon);

    let (check, orders) = channel();
    let tray = Tray::new()?;
    tray.on_open(|| open(""));
    tray.on_check(move || check.send(()).unwrap_or_default());
    tray.on_leave(|| slint::quit_event_loop().unwrap_or_default());
    std::thread::spawn(move || {
        place.wait();
        slint::quit_event_loop().unwrap_or_default();
    });
    std::thread::spawn(move || {
        // If something in there breaks, no icon may pretend that someone still looks.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| keep_watch(orders)));
        slint::quit_event_loop().unwrap_or_default();
    });
    slint::run_event_loop_until_quit()?;
    Ok(())
}

/// The switch in the window.
pub fn connect(ui: &AppWindow) {
    ui.global::<ComputerPage>().set_resident(resident::is_on());
    on!(ui, ComputerPage, on_switch_resident, |ui, s| {
        let on = !ui.global::<ComputerPage>().get_resident();
        // Started from here it would be an administrator all the time.
        let result = if on { resident::turn_on(!s.elevated) } else { resident::turn_off() };
        let status = match result {
            Ok(()) if on && s.elevated => "Θα μπει δίπλα στο ρολόι την επόμενη φορά που θα συνδεθείς στα Windows.".into(),
            Ok(()) if on => "Το KCleaner είναι τώρα δίπλα στο ρολόι. Αν δεν το βλέπεις, πάτησε το βελάκι ^ στη γραμμή εργασιών.".into(),
            Ok(()) => {
                // Turned on again, it starts from the beginning.
                let _ = std::fs::remove_file(Memory::file());
                "Το KCleaner δεν μένει πια δίπλα στο ρολόι.".into()
            }
            Err(e) => format!("Δεν άλλαξε: {e}."),
        };
        ui.set_status(status.into());
        ui.global::<ComputerPage>().set_resident(resident::is_on());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kcleaner_specz::hw::Volume;
    use kcleaner_specz::hw::events::Fault;

    fn full(free: u64) -> Disk {
        let volume = Volume { letter: "C".into(), total: 1_000_000_000_000, free, ..Default::default() };
        Disk { name: "X".into(), bus: "NVMe".into(), volumes: vec![volume], ..Default::default() }
    }

    #[test]
    fn says_everything_once() {
        let mut memory = Memory::default();
        let none = Trouble::default();
        let mut tell = |disk: Disk, day| memory.news(&notices(&[disk], &none), day).len();
        assert_eq!(tell(full(900_000_000_000), 1), 0);
        assert_eq!(tell(full(41_000_000_000), 1), 1);
        assert_eq!(tell(full(39_000_000_000), 2), 0, "the same problem with other numbers");
        assert_eq!(tell(full(900_000_000_000), 3), 0);
        assert_eq!(tell(full(41_000_000_000), 8), 0, "it goes and comes");
        assert_eq!(tell(full(41_000_000_000), 20), 1, "after a long time it is news");
    }

    #[test]
    fn only_serious_entries_of_the_log() {
        let fault = |kind, what: &str, last| Fault { kind, what: what.into(), count: 1, last };
        let list = vec![
            fault(Kind::BlueScreen, "0x124", 2000),
            fault(Kind::PowerLoss, "", 2000),
            fault(Kind::Program, "a.exe", 2000),
            fault(Kind::DiskSlow, "", 2000),
            fault(Kind::DiskBad, "Samsung", 2000),
        ];
        let mut trouble = Trouble { read: true, list, updated: 0 };
        let mut memory = Memory::default();
        let titles: Vec<String> = memory.news(&notices(&[], &trouble), 1).into_iter().map(|n| n.title).collect();
        assert_eq!(titles.len(), 2, "{titles:?}");
        assert!(titles[0].contains("0x124") && titles[1].contains("Samsung"));
        trouble.list[0].last += 86400;
        assert_eq!(memory.news(&notices(&[], &trouble), 2).len(), 1, "it happened again");
    }

    #[test]
    fn remembers() {
        let mut memory = Memory::default();
        memory.told.insert("Ο δίσκος C: είναι σχεδόν γεμάτος".into(), 7);
        assert_eq!(Memory::parse(&memory.text()), memory);
        assert_eq!(Memory::parse("broken\nx\ty\nz"), Memory::default());
    }
}
