//! The pages for startup, installed programs and history.

use crate::{AppWindow, FileRow, HistoryPage, ProgramsPage, Question, StartupPage, StartupRow, State, ask, file_row, human, job, load, model, recycled, say, selected_text, show_files};
use kcleaner_core::startup::{self, Kind, StartupEntry};
use kcleaner_core::system::{self, Program};
use kcleaner_core::win::{self, Folder};
use kcleaner_core::history;
use kcleaner_disk::scan::{ScanProgress, scan};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[derive(Default)]
pub struct Programs {
    list: Vec<Program>,
    chosen: HashSet<usize>,
    filter: String,
    noisily: bool,
    /// Folders that uninstalled programs left, and their size.
    leftovers: Vec<(PathBuf, u64)>,
    leftovers_chosen: HashSet<usize>,
}

fn toggle(chosen: &mut HashSet<usize>, i: i32) {
    if !chosen.remove(&(i as usize)) {
        chosen.insert(i as usize);
    }
}

pub fn connect(ui: &AppWindow) {
    on!(ui, StartupPage, on_toggle, |ui, s, i| {
        let entry = &mut s.startup[i as usize];
        let status = match startup::set_startup(entry, !entry.enabled) {
            Ok(()) => {
                entry.enabled = !entry.enabled;
                let (action, text) = if entry.enabled { ("Στην εκκίνηση", "θα ανοίγει με τα Windows") } else { ("Εκτός εκκίνησης", "δεν θα ανοίγει πια με τα Windows") };
                history::record(&s.bases, action, 0, &entry.name);
                format!("«{}»: {text}.", entry.name)
            }
            Err(e) => format!("Δεν άλλαξε: {e}"),
        };
        ui.set_status(status.into());
        show_startup(ui, s);
    });
    on!(ui, ProgramsPage, on_filter, |ui, s, text| {
        s.programs.filter = text.to_lowercase();
        show_programs(ui, s);
    });
    on!(ui, ProgramsPage, on_toggle, |ui, s, i| {
        toggle(&mut s.programs.chosen, i);
        show_programs(ui, s);
    });
    on!(ui, ProgramsPage, on_switch_quietly, |ui, s| {
        s.programs.noisily = !s.programs.noisily;
        ui.global::<ProgramsPage>().set_quietly(!s.programs.noisily);
    });
    on!(ui, ProgramsPage, on_uninstall, |ui, s| {
        let p = &s.programs;
        let chosen: Vec<Program> = p.list.iter().enumerate().filter(|(i, _)| p.chosen.contains(i)).map(|(_, p)| p.clone()).collect();
        let names: Vec<&str> = chosen.iter().map(|p| p.name.as_str()).collect();
        let title = if chosen.len() == 1 { format!("Απεγκατάσταση του {};", names[0]) } else { format!("Απεγκατάσταση {} προγραμμάτων;", chosen.len()) };
        let how = if p.noisily { "Θα ανοίξει ο απεγκαταστάτης του καθενός." } else { "Όσα μπορούν θα φύγουν χωρίς άλλη ερώτηση." };
        let detail = format!("{}\n{how}", names.join(", "));
        ask(ui, s, Question::Uninstall(chosen), &title, &detail, "Απεγκατάσταση");
    });
    on!(ui, ProgramsPage, on_toggle_leftover, |ui, s, i| {
        toggle(&mut s.programs.leftovers_chosen, i);
        show_leftovers(ui, s);
    });
    on!(ui, ProgramsPage, on_open_leftover, |ui, s, i| {
        if let Some(Err(e)) = s.programs.leftovers.get(i as usize).map(|(p, _)| win::reveal(p)) {
            ui.set_status(e.into());
        }
    });
    on!(ui, ProgramsPage, on_close_leftovers, |ui, s| {
        s.programs.leftovers.clear();
        show_leftovers(ui, s);
        show_programs(ui, s);
    });
    on!(ui, ProgramsPage, on_recycle_leftovers, |ui, s| {
        let p = &s.programs;
        let chosen: Vec<_> = p.leftovers.iter().enumerate().filter(|(i, _)| p.leftovers_chosen.contains(i)).map(|(_, l)| l.clone()).collect();
        let names: Vec<String> = chosen.iter().map(|(p, _)| p.display().to_string()).collect();
        ask(ui, s, Question::RecycleLeftovers(chosen), "Να πάνε στον Κάδο Ανακύκλωσης;", &names.join("\n"), "Στον Κάδο");
    });
}

// ---------------------------------------------------------------- Startup

pub fn open_startup(ui: &AppWindow) {
    ui.global::<StartupPage>().set_hint("Φόρτωση…".into());
    load(ui, startup::startup_entries, |ui, s, entries| {
        s.startup = entries;
        ui.global::<StartupPage>().set_hint("Τίποτα δεν ανοίγει μαζί με τα Windows.".into());
        show_startup(ui, s);
    });
}

fn group(kind: Kind) -> &'static str {
    match kind {
        Kind::Program(_) => "Προγράμματα",
        Kind::Task => "Προγραμματισμένες εργασίες",
        Kind::Service => "Υπηρεσίες άλλων εταιρειών",
    }
}

fn show_startup(ui: &AppWindow, s: &State) {
    let mut rows: Vec<StartupRow> = Vec::new();
    let mut last = "";
    for (i, e) in s.startup.iter().enumerate() {
        if group(e.kind) != last {
            last = group(e.kind);
            rows.push(StartupRow { header: true, title: last.into(), ..Default::default() });
        }
        rows.push(startup_row(i, e, s.elevated));
    }
    use slint::Model;
    let page = ui.global::<StartupPage>();
    let shown = page.get_rows();
    match shown.as_any().downcast_ref::<slint::VecModel<StartupRow>>() {
        Some(old) if old.row_count() == rows.len() => rows.into_iter().enumerate().for_each(|(i, r)| old.set_row_data(i, r)),
        _ => page.set_rows(model(rows)),
    }
}

fn startup_row(i: usize, e: &StartupEntry, elevated: bool) -> StartupRow {
    let editable = elevated || !e.needs_admin;
    let detail: Vec<&str> = [e.publisher.as_str(), e.command.as_str()].into_iter().filter(|t| !t.is_empty()).collect();
    StartupRow {
        header: false,
        index: i as i32,
        title: e.name.as_str().into(),
        detail: detail.join(" · ").into(),
        note: if e.missing { "Λείπει το αρχείο" } else if editable { "" } else { "Μόνο ως διαχειριστής" }.into(),
        warning: e.missing,
        enabled: e.enabled,
        editable,
    }
}

// ---------------------------------------------------------------- Programs

pub fn open_programs(ui: &AppWindow, s: &mut State) {
    // The search box is empty each time the page opens.
    s.programs.filter.clear();
    ui.global::<ProgramsPage>().set_hint("Φόρτωση…".into());
    load(ui, system::programs, set_programs);
}

fn set_programs(ui: &AppWindow, s: &mut State, list: Vec<Program>) {
    s.programs.list = list;
    s.programs.chosen.clear();
    ui.global::<ProgramsPage>().set_hint("Δεν βρέθηκε πρόγραμμα.".into());
    show_programs(ui, s);
}

fn show_programs(ui: &AppWindow, s: &State) {
    let programs = &s.programs;
    let wanted = |p: &Program| p.name.to_lowercase().contains(&programs.filter) || p.publisher.to_lowercase().contains(&programs.filter);
    let row = |(i, p): (usize, &Program)| {
        let date = match p.installed.as_bytes() {
            d if d.len() == 8 && d.iter().all(u8::is_ascii_digit) => format!("{}/{}/{}", &p.installed[6..], &p.installed[4..6], &p.installed[..4]),
            _ => String::new(),
        };
        let store = if p.is_store() { "Microsoft Store" } else { "" };
        let detail: Vec<&str> = [p.publisher.as_str(), p.version.as_str(), store, date.as_str()].into_iter().filter(|t| !t.is_empty()).collect();
        FileRow {
            index: i as i32,
            title: p.name.as_str().into(),
            detail: if p.broken { "Λείπει το πρόγραμμα απεγκατάστασης".into() } else { detail.join(" · ").into() },
            amount: if p.bytes > 0 { human(p.bytes).into() } else { SharedString::new() },
            checked: programs.chosen.contains(&i),
            locked: p.broken,
            ..Default::default()
        }
    };
    let page = ui.global::<ProgramsPage>();
    let rows = programs.list.iter().enumerate().filter(|(_, p)| wanted(p)).map(row).collect();
    if let Some(new) = show_files(page.get_rows(), rows) {
        page.set_rows(new);
    }
    page.set_chosen(match programs.chosen.len() {
        0 => SharedString::new(),
        n => format!("{n} επιλεγμένα").into(),
    });
}

pub fn uninstall(ui: &AppWindow, s: &mut State, chosen: Vec<Program>) {
    let (quietly, bases) = (!s.programs.noisily, s.bases.clone());
    let work = move |ui: &slint::Weak<AppWindow>, cancel: &AtomicBool| {
        let (mut gone, mut problems) = (Vec::new(), Vec::new());
        for (i, program) in chosen.iter().enumerate() {
            if cancel.load(Relaxed) {
                break;
            }
            say(ui, format!("Απεγκατάσταση {} από {}: {}", i + 1, chosen.len(), program.name));
            match system::uninstall(program, quietly, cancel) {
                Ok(true) => {
                    history::record(&bases, "Απεγκατάσταση", program.bytes, &program.name);
                    gone.push(program);
                }
                Ok(false) => problems.push(format!("{}: είναι ακόμα εγκατεστημένο", program.name)),
                Err(e) => problems.push(format!("{}: {e}", program.name)),
            }
        }
        say(ui, "Αναζήτηση για φακέλους που έμειναν…".into());
        let installed = system::programs();
        let files: Vec<PathBuf> = [Folder::ProgramFiles, Folder::ProgramFiles32].into_iter().filter_map(win::known_folder).collect();
        let mut left: Vec<PathBuf> = gone.iter().flat_map(|p| system::leftovers(p, &installed, &bases, &files)).collect();
        left.sort();
        left.dedup();
        let size = |p: &PathBuf| scan(p, &ScanProgress::default()).size.first().copied().unwrap_or(0);
        let left: Vec<(PathBuf, u64)> = left.into_iter().map(|p| (p.clone(), size(&p))).collect();
        (gone.len(), problems, installed, left)
    };
    job(ui, s, "Απεγκατάσταση…", work, |ui, s, (gone, problems, installed, left)| {
        let mut text = vec![format!("Απεγκαταστάθηκαν {gone}.")];
        text.extend(problems.first().map(|p| format!("Έμειναν {}: {p}.", problems.len())));
        ui.set_status(text.join(" ").into());
        s.programs.leftovers = left;
        s.programs.leftovers_chosen.clear();
        show_leftovers(ui, s);
        set_programs(ui, s, installed);
    });
}

fn show_leftovers(ui: &AppWindow, s: &State) {
    let p = &s.programs;
    let page = ui.global::<ProgramsPage>();
    let rows = p.leftovers.iter().enumerate().map(|(i, (path, size))| file_row(i, path, *size, p.leftovers_chosen.contains(&i)));
    if let Some(new) = show_files(page.get_leftovers(), rows.collect()) {
        page.set_leftovers(new);
    }
    page.set_leftovers_chosen(selected_text(p.leftovers.iter().enumerate().filter(|(i, _)| p.leftovers_chosen.contains(i)).map(|(_, l)| l.1)));
}

pub fn recycle_leftovers(ui: &AppWindow, s: &mut State, folders: Vec<(PathBuf, u64)>) {
    let bases = s.bases.clone();
    let work = move |ui: &slint::Weak<AppWindow>, cancel: &AtomicBool| {
        let (mut gone, mut problems) = (HashSet::new(), Vec::new());
        for (folder, bytes) in folders {
            if cancel.load(Relaxed) {
                break;
            }
            say(ui, format!("Στον Κάδο: {}", folder.display()));
            match win::recycle(&folder) {
                Ok(()) => {
                    history::record(&bases, "Στον Κάδο", bytes, &folder.display().to_string());
                    gone.insert(folder);
                }
                Err(e) => problems.push(format!("{}: {e}", folder.display())),
            }
        }
        (gone, problems)
    };
    job(ui, s, "Στον Κάδο…", work, |ui, s, (gone, problems)| {
        recycled(ui, gone.len(), &problems);
        s.programs.leftovers.retain(|(p, _)| !gone.contains(p));
        s.programs.leftovers_chosen.clear();
        show_leftovers(ui, s);
    });
}

// ---------------------------------------------------------------- History

pub fn show_history(ui: &AppWindow, s: &State) {
    let row = |l: history::Line| FileRow {
        title: l.what.into(),
        detail: format!("{} · {}", l.time, l.action).into(),
        amount: if l.bytes > 0 { human(l.bytes).into() } else { SharedString::new() },
        ..Default::default()
    };
    let rows: ModelRc<FileRow> = model(history::last(&s.bases, 1000).into_iter().map(row).collect());
    ui.global::<HistoryPage>().set_rows(rows);
}
