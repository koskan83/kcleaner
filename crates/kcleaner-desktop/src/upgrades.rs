//! New versions of the installed programs, in the page of the programs.

use crate::{AppWindow, FileRow, ProgramsPage, Question, State, ask, job, load, optimize, restart_elevated, say, show_files};
use kcleaner_core::upgrade::{self, Upgrade};
use kcleaner_core::history;
use slint::{ComponentHandle, SharedString};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Opens the window on this list.
pub const SHOW: &str = "--updates";
/// The argument for the copy that runs as administrator: what winget calls the programs, with commas.
pub const GO_ON: &str = "--upgrade=";

const PAGE: i32 = 6;
const VIEW: i32 = 1;

#[derive(Default)]
pub struct Upgrades {
    /// The big steps are at the end.
    list: Vec<Upgrade>,
    chosen: HashSet<String>,
    asked: bool,
}

impl Upgrades {
    fn wanted(&self) -> Vec<Upgrade> {
        self.list.iter().filter(|u| self.chosen.contains(&u.id)).cloned().collect()
    }
}

pub fn connect(ui: &AppWindow) {
    on!(ui, ProgramsPage, on_show_view, |ui, s, view| {
        ui.global::<ProgramsPage>().set_view(view);
        if view == VIEW && !s.upgrades.asked {
            find(ui, s, |_, _| {});
        }
    });
    on!(ui, ProgramsPage, on_find_upgrades, |ui, s| find(ui, s, |_, _| {}));
    on!(ui, ProgramsPage, on_toggle_upgrade, |ui, s, i| {
        let id = s.upgrades.list[i as usize].id.clone();
        if !s.upgrades.chosen.remove(&id) {
            s.upgrades.chosen.insert(id);
        }
        show(ui, s);
    });
    on!(ui, ProgramsPage, on_upgrade, |ui, s| {
        // Once here, instead of once for each installer.
        if !s.elevated && !s.computer.testing_stick() {
            let ids: Vec<String> = s.upgrades.wanted().into_iter().map(|u| u.id).collect();
            if restart_elevated(ui, s, &format!("{GO_ON}{} \"{}\"", ids.join(","), optimize::user())) {
                return;
            }
        }
        question(ui, s);
    });
}

pub fn open(ui: &AppWindow, s: &mut State) {
    ui.set_page(PAGE);
    ui.global::<ProgramsPage>().set_view(VIEW);
    find(ui, s, |_, _| {});
}

/// The button was pressed in the window that this one replaced. It still asks before it installs anything.
pub fn go_on(ui: &AppWindow, s: &mut State, ids: &str, who: &str) {
    ui.set_page(PAGE);
    ui.global::<ProgramsPage>().set_view(VIEW);
    let ids: HashSet<String> = ids.split(',').map(String::from).collect();
    let same = who == optimize::user();
    let status = format!("Τώρα τρέχει ως «{}» και όχι ως «{who}». Μερικά προγράμματα μπορεί να μπουν μόνο σε εκείνον τον λογαριασμό.", optimize::user());
    find(ui, s, move |ui, s| {
        s.upgrades.chosen = ids;
        show(ui, s);
        if same { question(ui, s) } else { ui.set_status(status.into()) }
    });
}

fn find(ui: &AppWindow, s: &mut State, then: impl FnOnce(&AppWindow, &mut State) + Send + 'static) {
    let page = ui.global::<ProgramsPage>();
    if page.get_finding() {
        return;
    }
    page.set_finding(true);
    s.upgrades = Upgrades { asked: true, ..Default::default() };
    show(ui, s);
    page.set_upgrades_hint("Ρωτάω το winget για νέες εκδόσεις…".into());
    load(ui, upgrade::upgrades, |ui, s, result| {
        ui.global::<ProgramsPage>().set_finding(false);
        let found = result.is_ok();
        set(ui, s, result);
        if found {
            then(ui, s);
        }
    });
}

fn set(ui: &AppWindow, s: &mut State, result: Result<Vec<Upgrade>, String>) {
    let hint = match &result {
        Ok(_) => "Όλα τα προγράμματα που ξέρει το winget είναι ενημερωμένα.".to_string(),
        Err(e) => format!("Δεν βρέθηκαν οι νέες εκδόσεις: {e}."),
    };
    ui.global::<ProgramsPage>().set_upgrades_hint(hint.into());
    s.upgrades.list = result.unwrap_or_default();
    s.upgrades.list.sort_by_key(|u| (u.is_big(), u.name.to_lowercase()));
    s.upgrades.chosen = s.upgrades.list.iter().filter(|u| !u.is_big()).map(|u| u.id.clone()).collect();
    show(ui, s);
}

fn show(ui: &AppWindow, s: &State) {
    let mut rows = Vec::new();
    let mut last = None;
    for (i, u) in s.upgrades.list.iter().enumerate() {
        if last != Some(u.is_big()) {
            last = Some(u.is_big());
            let title = if u.is_big() { "Μεγάλη αλλαγή έκδοσης: ίσως αλλάζουν πολλά ή χρειάζεται νέα άδεια χρήσης" } else { "Μικρές ενημερώσεις" };
            rows.push(FileRow { header: true, title: title.into(), ..Default::default() });
        }
        rows.push(FileRow {
            index: i as i32,
            title: u.name.as_str().into(),
            detail: format!("{} → {}", u.from, u.to).into(),
            checked: s.upgrades.chosen.contains(&u.id),
            ..Default::default()
        });
    }
    let page = ui.global::<ProgramsPage>();
    if let Some(new) = show_files(page.get_upgrades(), rows) {
        page.set_upgrades(new);
    }
    page.set_upgrades_chosen(match s.upgrades.wanted().len() {
        0 => SharedString::new(),
        n => format!("{n} επιλεγμένα").into(),
    });
}

fn question(ui: &AppWindow, s: &mut State) {
    let wanted = s.upgrades.wanted();
    if wanted.is_empty() {
        ui.set_status("Όσα διάλεξες είναι ήδη ενημερωμένα.".into());
        return;
    }
    // So many names would not fit in the window.
    let names = names(&wanted, 12);
    let detail = format!(
        "{names}.\nΑποθήκευσε τη δουλειά σου: όσα είναι ανοιχτά μπορεί να κλείσουν. Με το «Ενημέρωση» δέχεσαι τους όρους του winget και του κάθε προγράμματος."
    );
    let title = if wanted.len() == 1 { format!("Ενημέρωση του {};", wanted[0].name) } else { format!("Ενημέρωση {} προγραμμάτων;", wanted.len()) };
    ask(ui, s, Question::Upgrade(wanted), &title, &detail, "Ενημέρωση");
}

/// The first few, and how many more.
pub fn names(list: &[Upgrade], most: usize) -> String {
    let names: Vec<&str> = list.iter().take(most).map(|u| u.name.as_str()).collect();
    match list.len().saturating_sub(most) {
        0 => names.join(", "),
        more => format!("{} και {more} ακόμη", names.join(", ")),
    }
}

pub fn run(ui: &AppWindow, s: &mut State, wanted: Vec<Upgrade>) {
    let bases = s.bases.clone();
    let work = move |ui: &slint::Weak<AppWindow>, cancel: &AtomicBool| {
        let (mut done, mut restart, mut problems) = (0, false, Vec::new());
        for (n, u) in wanted.iter().enumerate() {
            // Never in the middle of an installer.
            if cancel.load(Relaxed) {
                problems.push("Σταμάτησε στη μέση.".to_string());
                break;
            }
            say(ui, format!("Ενημέρωση {} από {}: {}. Μπορεί να πάρει λίγα λεπτά.", n + 1, wanted.len(), u.name));
            match upgrade::upgrade(&u.id) {
                Ok(later) => {
                    done += 1;
                    restart |= later;
                    history::record(&bases, "Ενημέρωση", 0, &format!("{} {} → {}", u.name, u.from, u.to));
                }
                Err(e) => problems.push(format!("{}: {e}.", u.name)),
            }
        }
        say(ui, "Έλεγχος για όσα έμειναν…".into());
        (done, restart, problems, upgrade::upgrades())
    };
    job(ui, s, "Ενημέρωση…", work, |ui, s, (done, restart, problems, left)| {
        let mut text = vec![format!("Ενημερώθηκαν {done} προγράμματα.")];
        if restart {
            text.push("Κάνε επανεκκίνηση για να ολοκληρωθούν.".into());
        }
        text.extend(problems);
        ui.set_status(text.join(" ").into());
        set(ui, s, left);
        // What is left was either not wanted or did not work.
        s.upgrades.chosen.clear();
        show(ui, s);
    });
}
