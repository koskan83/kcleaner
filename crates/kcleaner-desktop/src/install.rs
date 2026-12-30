//! The page that installs free programs, many in a row.

use crate::{AppWindow, FileRow, InstallPage, Question, State, ask, job, load, optimize, restart_elevated, say, show_files};
use kcleaner_core::install::{self, APPS, Source};
use kcleaner_core::system::{self, Program};
use kcleaner_core::history;
use slint::{ComponentHandle, SharedString};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub const PAGE: i32 = 7;
/// The argument for the copy that runs as administrator: the numbers of the programs, with commas.
pub const GO_ON: &str = "--install=";

pub struct Install {
    chosen: HashSet<usize>,
    installed: HashSet<usize>,
}

impl Default for Install {
    fn default() -> Install {
        Install { chosen: (0..APPS.len()).filter(|i| APPS[*i].default).collect(), installed: HashSet::new() }
    }
}

impl Install {
    /// What is checked and is not there yet, in the order of the list.
    fn wanted(&self) -> Vec<usize> {
        (0..APPS.len()).filter(|i| self.chosen.contains(i) && !self.installed.contains(i)).collect()
    }
}

pub fn connect(ui: &AppWindow) {
    on!(ui, InstallPage, on_toggle, |ui, s, i| {
        if !s.install.chosen.remove(&(i as usize)) {
            s.install.chosen.insert(i as usize);
        }
        show(ui, s);
    });
    on!(ui, InstallPage, on_install, |ui, s| {
        // Once here, instead of once for each installer.
        if !s.elevated && !s.computer.testing_stick() {
            let numbers: Vec<String> = s.install.wanted().iter().map(usize::to_string).collect();
            if restart_elevated(ui, s, &format!("{GO_ON}{} \"{}\"", numbers.join(","), optimize::user())) {
                return;
            }
        }
        question(ui, s);
    });
}

/// The button was pressed in the window that this one replaced. It still asks before it installs anything.
pub fn go_on(ui: &AppWindow, s: &mut State, numbers: &str, who: &str) {
    s.install.chosen = numbers.split(',').filter_map(|n| n.parse().ok()).filter(|i| *i < APPS.len()).collect();
    ui.set_page(PAGE);
    let same = who == optimize::user();
    let status = format!("Τώρα τρέχει ως «{}» και όχι ως «{who}». Μερικά προγράμματα θα μπουν μόνο σε εκείνον τον λογαριασμό.", optimize::user());
    load(ui, system::programs, move |ui, s, programs| {
        set_installed(ui, s, &programs);
        if same { question(ui, s) } else { ui.set_status(status.into()) }
    });
    show(ui, s);
}

pub fn open(ui: &AppWindow, s: &mut State) {
    show(ui, s);
    load(ui, system::programs, |ui, s, programs| set_installed(ui, s, &programs));
}

fn set_installed(ui: &AppWindow, s: &mut State, programs: &[Program]) {
    s.install.installed = (0..APPS.len()).filter(|i| APPS[*i].is_installed(programs)).collect();
    show(ui, s);
}

fn show(ui: &AppWindow, s: &State) {
    let mut rows = Vec::new();
    let mut last = "";
    for (i, app) in APPS.iter().enumerate() {
        if app.group != last {
            last = app.group;
            rows.push(FileRow { header: true, title: last.into(), ..Default::default() });
        }
        let installed = s.install.installed.contains(&i);
        rows.push(FileRow {
            index: i as i32,
            title: app.name.into(),
            detail: if installed { "Είναι ήδη εγκατεστημένο" } else { app.description }.into(),
            checked: s.install.chosen.contains(&i) && !installed,
            locked: installed,
            ..Default::default()
        });
    }
    let page = ui.global::<InstallPage>();
    if let Some(new) = show_files(page.get_rows(), rows) {
        page.set_rows(new);
    }
    page.set_chosen(match s.install.wanted().len() {
        0 => SharedString::new(),
        n => format!("{n} επιλεγμένα").into(),
    });
}

fn question(ui: &AppWindow, s: &mut State) {
    let wanted = s.install.wanted();
    if wanted.is_empty() {
        ui.set_status("Όσα διάλεξες υπάρχουν ήδη.".into());
        return;
    }
    let names: Vec<&str> = wanted.iter().map(|i| APPS[*i].name).collect();
    let detail = format!(
        "{}.\nΚατεβαίνουν από το internet και μπαίνουν χωρίς άλλες ερωτήσεις. Με το «Εγκατάσταση» δέχεσαι τους όρους του winget και του κάθε προγράμματος.",
        names.join(", ")
    );
    let title = if names.len() == 1 { format!("Εγκατάσταση του {};", names[0]) } else { format!("Εγκατάσταση {} προγραμμάτων;", names.len()) };
    ask(ui, s, Question::Install(wanted), &title, &detail, "Εγκατάσταση");
}

pub fn run(ui: &AppWindow, s: &mut State, wanted: Vec<usize>) {
    let bases = s.bases.clone();
    let work = move |ui: &slint::Weak<AppWindow>, cancel: &AtomicBool| {
        let (mut done, mut problems) = (0, Vec::new());
        say(ui, "Έλεγχος του winget…".into());
        let winget = install::prepare_winget();
        if let Err(e) = &winget {
            problems.push(format!("{e}."));
        }
        for (n, app) in wanted.iter().map(|i| &APPS[*i]).enumerate() {
            if cancel.load(Relaxed) {
                break;
            }
            if winget.is_err() && matches!(app.source, Source::Winget(_)) {
                continue;
            }
            say(ui, format!("Εγκατάσταση {} από {}: {}. Μπορεί να πάρει λίγα λεπτά.", n + 1, wanted.len(), app.name));
            match app.install() {
                Ok(()) => {
                    done += 1;
                    history::record(&bases, "Εγκατάσταση", 0, app.name);
                }
                Err(e) => problems.push(format!("{}: {e}.", app.name)),
            }
        }
        (done, problems, system::programs())
    };
    job(ui, s, "Εγκατάσταση…", work, |ui, s, (done, problems, programs)| {
        let text: Vec<String> = [format!("Μπήκαν {done} προγράμματα.")].into_iter().chain(problems).collect();
        ui.set_status(text.join(" ").into());
        set_installed(ui, s, &programs);
    });
}
