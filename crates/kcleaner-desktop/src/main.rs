#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Connects a callback of the window, or of one of its pages, to code that gets the window, the state and the arguments.
macro_rules! on {
    ($window:ident, $set:ident, |$ui:ident, $s:ident $(, $arg:ident)*| $body:expr) => {{
        let weak = $window.as_weak();
        $window.$set(move |$($arg),*| {
            let $ui = &weak.unwrap();
            crate::with(|$s| $body);
        });
    }};
    ($window:ident, $page:ident, $set:ident, |$ui:ident, $s:ident $(, $arg:ident)*| $body:expr) => {{
        let weak = $window.as_weak();
        $window.global::<$page>().$set(move |$($arg),*| {
            let $ui = &weak.unwrap();
            crate::with(|$s| $body);
        });
    }};
}

mod computer;
mod install;
mod map;
mod optimize;
mod programs;
mod settings;
mod tray;
mod updates;
mod upgrades;

use kcleaner_core::clean::{self, Found, Report};
use kcleaner_core::files::{self, Entry};
use kcleaner_core::rules::{Bases, Category, Rule, builtin};
use kcleaner_core::system;
use kcleaner_core::startup::StartupEntry;
use kcleaner_core::{history, human, win};
use kcleaner_specz::stick::Stick;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

slint::include_modules!();

/// How many files of a rule the window lists. The rest are only counted.
const SHOWN_FILES: usize = 500;
const LARGEST: usize = 200;
const MIN_DUPLICATE: u64 = 1 << 20;

/// What the user is being asked to confirm.
enum Question {
    Clean,
    RecycleLarge,
    RecycleDuplicates,
    RecycleFromMap(Vec<map::Doomed>),
    RecycleLeftovers(Vec<(PathBuf, u64)>),
    Uninstall(Vec<system::Program>),
    Optimize(optimize::Plan),
    Install(Vec<usize>),
    Upgrade(Vec<kcleaner_core::upgrade::Upgrade>),
    Heat,
    RemoveDriver,
    Cooling,
    TestStick(Stick),
}

struct State {
    bases: Bases,
    elevated: bool,
    rules: Vec<Rule>,
    checked: HashSet<String>,
    /// The last analysis, one for each rule that was in it.
    found: Vec<Option<Found>>,
    current: Option<usize>,
    folder: PathBuf,
    large: Vec<Entry>,
    large_chosen: HashSet<PathBuf>,
    duplicates: Vec<Vec<Entry>>,
    duplicates_chosen: HashSet<PathBuf>,
    startup: Vec<StartupEntry>,
    programs: programs::Programs,
    install: install::Install,
    upgrades: upgrades::Upgrades,
    map: map::Map,
    computer: computer::Computer,
    /// The steps of the optimization that are checked.
    steps: HashSet<&'static str>,
    question: Option<Question>,
    cancel: Arc<AtomicBool>,
}

thread_local! {
    /// Only the thread of the window touches it; the others get copies.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(|s| f(s.as_mut().expect("set before the window opens")))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let argument = std::env::args().nth(1).unwrap_or_default();
    if argument == computer::REMOVE_DRIVER {
        kcleaner_specz::hw::pawn::remove();
        return Ok(());
    }
    if argument == kcleaner_core::resident::ARGUMENT {
        return tray::run();
    }
    let bases = Bases::system().ok_or("Windows did not give the folders of the user")?;
    let rules = builtin();
    let state = State {
        elevated: win::is_elevated(),
        checked: settings::load(&bases, &rules),
        found: vec![None; rules.len()],
        folder: bases.home.clone(),
        bases,
        rules,
        current: None,
        large: Vec::new(),
        large_chosen: HashSet::new(),
        duplicates: Vec::new(),
        duplicates_chosen: HashSet::new(),
        startup: Vec::new(),
        programs: Default::default(),
        install: Default::default(),
        upgrades: Default::default(),
        map: Default::default(),
        computer: Default::default(),
        steps: optimize::default_steps().into_iter().collect(),
        question: None,
        cancel: Arc::default(),
    };
    STATE.set(Some(state));

    let ui = AppWindow::new()?;
    connect(&ui);
    computer::connect(&ui);
    install::connect(&ui);
    map::connect(&ui);
    optimize::connect(&ui);
    programs::connect(&ui);
    tray::connect(&ui);
    updates::connect(&ui);
    upgrades::connect(&ui);
    with(|s| {
        ui.set_elevated(s.elevated);
        ui.set_large_hint("Διάλεξε φάκελο και πάτησε «Αναζήτηση».".into());
        ui.set_duplicates_hint("Διάλεξε φάκελο και πάτησε «Αναζήτηση».".into());
        optimize::show(&ui, s);
        show_drives(&ui);
        show_rules(&ui, s);
        show_files_of_rule(&ui, s);
        show_folder(&ui, s);
        if argument == tray::COMPUTER {
            ui.set_page(computer::PAGE);
            computer::open(&ui, s);
        }
        if argument == upgrades::SHOW {
            upgrades::open(&ui, s);
        }
        if argument == computer::TEMPERATURE {
            computer::open_with_heat(&ui, s);
        }
        let who = std::env::args().nth(2).unwrap_or_default();
        if let Some(numbers) = argument.strip_prefix(install::GO_ON) {
            install::go_on(&ui, s, numbers, &who);
        }
        if let Some(ids) = argument.strip_prefix(upgrades::GO_ON) {
            upgrades::go_on(&ui, s, ids, &who);
        }
        if let Some(steps) = argument.strip_prefix(optimize::GO_ON) {
            optimize::go_on(&ui, s, steps, &who);
        }
    });
    updates::start(&ui);
    ui.run()?;
    // Closing the window stops a job at the next file.
    with(|s| {
        s.cancel.store(true, Relaxed);
        computer::finish(s);
    });
    Ok(())
}

fn connect(ui: &AppWindow) {
    on!(ui, on_open_page, |ui, s, page| open_page(ui, s, page));
    on!(ui, on_restart_elevated, |ui, s| { restart_elevated(ui, s, ""); });
    on!(ui, on_cancel, |ui, s| {
        s.cancel.store(true, Relaxed);
        ui.set_status("Διακοπή…".into());
    });
    on!(ui, on_toggle_rule, |ui, s, i| {
        let id = s.rules[i as usize].id.clone();
        if !s.checked.remove(&id) {
            s.checked.insert(id);
        }
        settings::save(&s.bases, &s.checked);
        show_rules(ui, s);
    });
    on!(ui, on_show_rule, |ui, s, i| {
        s.current = Some(i as usize);
        show_files_of_rule(ui, s);
    });
    on!(ui, on_analyze, |ui, s| start_analysis(ui, s));
    on!(ui, on_clean, |ui, s| ask_clean(ui, s));
    on!(ui, on_find_large, |ui, s| find_large(ui, s));
    on!(ui, on_find_duplicates, |ui, s| find_duplicates(ui, s));
    on!(ui, on_toggle_large, |ui, s, i| {
        toggle(&mut s.large_chosen, &s.large[i as usize].path);
        show_large(ui, s);
    });
    on!(ui, on_toggle_duplicate, |ui, s, i| {
        if let Some(file) = s.duplicates.iter().flatten().nth(i as usize) {
            toggle(&mut s.duplicates_chosen, &file.path);
        }
        show_duplicates(ui, s);
    });
    on!(ui, on_choose_copies, |ui, s| {
        s.duplicates_chosen = s.duplicates.iter().flat_map(|g| &g[1..]).map(|f| f.path.clone()).collect();
        show_duplicates(ui, s);
    });
    on!(ui, on_recycle_large, |ui, s| {
        let detail = format!("{}. Θα μπορείς να τα επαναφέρεις από τον Κάδο.", ui.get_large_selected());
        ask(ui, s, Question::RecycleLarge, "Να πάνε στον Κάδο Ανακύκλωσης;", &detail, "Στον Κάδο");
    });
    on!(ui, on_recycle_duplicates, |ui, s| {
        let detail = format!("{}. Αν έχεις διαλέξει όλα τα αντίγραφα ενός αρχείου, εκείνα θα μείνουν.", ui.get_duplicates_selected());
        ask(ui, s, Question::RecycleDuplicates, "Να πάνε στον Κάδο Ανακύκλωσης;", &detail, "Στον Κάδο");
    });
    on!(ui, on_reveal, |ui, s, i| {
        let i = i as usize;
        let path = match ui.get_page() {
            1 => s.current.and_then(|r| s.found[r].as_ref()).and_then(|f| f.items.get(i)).map(|f| &f.path),
            2 => s.large.get(i).map(|f| &f.path),
            _ => s.duplicates.iter().flatten().nth(i).map(|f| &f.path),
        };
        if let Some(Err(e)) = path.map(|p| win::reveal(p)) {
            ui.set_status(e.into());
        }
    });
    on!(ui, on_answer, |ui, s, yes| {
        ui.set_question("".into());
        match s.question.take() {
            Some(question) if yes => answered(ui, s, question),
            _ => {}
        }
    });

    // Outside `with`: the dialog runs its own event loop, which may call the other callbacks.
    let weak = ui.as_weak();
    ui.on_choose_folder(move || {
        let ui = weak.unwrap();
        let start = with(|s| s.folder.clone());
        if let Some(folder) = rfd::FileDialog::new().set_parent(&ui.window().window_handle()).set_directory(start).pick_folder() {
            with(|s| {
                s.folder = folder;
                show_folder(&ui, s);
            });
        }
    });
}

fn open_page(ui: &AppWindow, s: &mut State, page: i32) {
    if !ui.get_busy() {
        ui.set_status("".into());
    }
    computer::close(s);
    match page {
        0 => optimize::show(ui, s),
        5 => programs::open_startup(ui),
        6 => programs::open_programs(ui, s),
        install::PAGE => install::open(ui, s),
        8 => computer::open(ui, s),
        9 => programs::show_history(ui, s),
        _ => {}
    }
}

/// `false` if the program goes on as it is, for example because the user said no.
fn restart_elevated(ui: &AppWindow, s: &State, args: &str) -> bool {
    if s.computer.testing_stick() {
        ui.set_status("Περίμενε να τελειώσει ο έλεγχος του USB, ή σταμάτησέ τον.".into());
        return false;
    }
    let started = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| win::shell_execute("runas", exe.as_os_str(), args));
    match started {
        Ok(()) => slint::quit_event_loop().is_ok(),
        Err(_) => {
            ui.set_status("Δεν δόθηκε άδεια διαχειριστή.".into());
            false
        }
    }
}

// ---------------------------------------------------------------- Work in the background

/// Runs `work` in another thread and then `done` in the thread of the window. One job at a time.
fn job<T: Send + 'static>(
    ui: &AppWindow,
    s: &mut State,
    status: &str,
    work: impl FnOnce(&Weak<AppWindow>, &AtomicBool) -> T + Send + 'static,
    done: impl FnOnce(&AppWindow, &mut State, T) + Send + 'static,
) {
    if ui.get_busy() {
        return;
    }
    ui.set_busy(true);
    ui.set_status(status.into());
    // A new flag for each job, so a late "stop" cannot reach the next one.
    s.cancel = Arc::default();
    let (weak, cancel) = (ui.as_weak(), s.cancel.clone());
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&weak, &cancel)));
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_busy(false);
            match result {
                Ok(result) => with(|s| done(&ui, s, result)),
                Err(_) => ui.set_status("Κάτι πήγε στραβά και η εργασία σταμάτησε.".into()),
            }
        });
    });
}

/// Reads something in another thread, without counting as a job: it changes nothing and cannot be stopped.
fn load<T: Send + 'static>(ui: &AppWindow, read: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&AppWindow, &mut State, T) + Send + 'static) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = read();
        let _ = weak.upgrade_in_event_loop(move |ui| with(|s| done(&ui, s, result)));
    });
}

fn say(ui: &Weak<AppWindow>, text: String) {
    let _ = ui.upgrade_in_event_loop(move |ui| ui.set_status(text.into()));
}

/// Shows how many files a search has seen, until it ends.
fn counting<T>(ui: &Weak<AppWindow>, search: impl FnOnce(&AtomicU64) -> T) -> T {
    let (seen, ended) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let ticker = {
        let (ui, seen, ended) = (ui.clone(), seen.clone(), ended.clone());
        std::thread::spawn(move || {
            while !ended.load(Relaxed) {
                say(&ui, format!("Αναζήτηση… {} αρχεία", seen.load(Relaxed)));
                std::thread::park_timeout(Duration::from_millis(250));
            }
        })
    };
    let result = search(&seen);
    ended.store(true, Relaxed);
    ticker.thread().unpark();
    let _ = ticker.join();
    result
}

// ---------------------------------------------------------------- Cleaning

fn locked(s: &State, rule: &Rule) -> bool {
    rule.admin && !s.elevated
}

/// The rules that are checked and allowed now.
fn chosen(s: &State) -> Vec<usize> {
    let wanted = |r: &Rule| s.checked.contains(&r.id) && !locked(s, r);
    (0..s.rules.len()).filter(|i| wanted(&s.rules[*i])).collect()
}

fn start_analysis(ui: &AppWindow, s: &mut State) {
    let (rules, bases, wanted) = (s.rules.clone(), s.bases.clone(), chosen(s));
    if wanted.is_empty() {
        ui.set_status("Διάλεξε πρώτα τι θέλεις να ελεγχθεί.".into());
        return;
    }
    let work = move |ui: &Weak<AppWindow>, cancel: &AtomicBool| {
        let mut found = vec![None; rules.len()];
        for i in wanted {
            say(ui, format!("Ανάλυση: {}", rules[i].name));
            let result = clean::analyze(&rules[i], &bases, clean::now(), cancel);
            if cancel.load(Relaxed) {
                break; // Half a result would look like a whole one.
            }
            found[i] = Some(result);
        }
        for found in found.iter_mut().flatten() {
            found.items.sort_by_key(|f| std::cmp::Reverse(f.size));
        }
        (found, cancel.load(Relaxed))
    };
    job(ui, s, "Ανάλυση…", work, |ui, s, (found, stopped)| {
        s.found = found;
        ui.set_status(if stopped { "Η ανάλυση σταμάτησε στη μέση." } else { "Η ανάλυση τελείωσε. Δεν σβήστηκε τίποτα." }.into());
        show_rules(ui, s);
        show_files_of_rule(ui, s);
    });
}

fn ready_to_clean(s: &State) -> Vec<usize> {
    let has_files = |i: &usize| s.found[*i].as_ref().is_some_and(|f| f.count > 0);
    chosen(s).into_iter().filter(has_files).collect()
}

fn ask_clean(ui: &AppWindow, s: &mut State) {
    let ready = ready_to_clean(s);
    let mut lines = vec!["Η διαγραφή είναι οριστική, δεν περνά από τον Κάδο.".to_string()];
    let running = win::running_processes().unwrap_or_default();
    let (blocked, ready): (Vec<usize>, Vec<usize>) = ready.into_iter().partition(|i| clean::blocked_by(&s.rules[*i], &running).is_some());
    let bytes: u64 = ready.iter().filter_map(|i| s.found[*i].as_ref()).map(|f| f.bytes).sum();
    let mut open: Vec<_> = blocked.iter().filter_map(|i| clean::blocked_by(&s.rules[*i], &running)).collect();
    open.dedup();
    if !open.is_empty() {
        lines.push(format!("Θα παραλειφθούν όσα είναι ανοιχτά: {}. Κλείσ' τα πρώτα αν θέλεις να καθαριστούν κι αυτά.", open.join(", ")));
    }
    let warnings = ready.iter().map(|i| &s.rules[*i]).filter(|r| !r.warning.is_empty());
    lines.extend(warnings.map(|r| format!("{}: {}", r.name, r.warning)));
    ask(ui, s, Question::Clean, &format!("Να σβηστούν {};", human(bytes)), &lines.join("\n"), "Διαγραφή");
}

/// Deletes what the analysis found, one rule after the other, and returns the sum and what went wrong.
fn clean_all(ui: &Weak<AppWindow>, bases: &Bases, work: Vec<(Rule, Found)>, cancel: &AtomicBool) -> (Report, Vec<String>) {
    let mut total = Report::default();
    let mut problems = Vec::new();
    for (rule, found) in work {
        if cancel.load(Relaxed) {
            problems.push("Σταμάτησε στη μέση.".to_string());
            break;
        }
        say(ui, format!("Καθαρισμός: {}", rule.name));
        let report = clean::clean(&rule, &found, cancel);
        if report.deleted > 0 {
            history::record(bases, "Καθαρισμός", report.freed, &format!("{} ({} αρχεία)", rule.name, report.deleted));
        }
        total.deleted += report.deleted;
        total.freed += report.freed;
        total.in_use += report.in_use;
        total.denied += report.denied;
        total.skipped += report.skipped;
        if let Some(program) = report.blocked_by {
            problems.push(format!("{}: παραλείφθηκε, τρέχει το {program}.", rule.name));
        }
        if let Some(error) = report.error {
            problems.push(format!("{}: {error}.", rule.name));
        }
    }
    (total, problems)
}

fn report_text(total: &Report) -> String {
    let mut text = format!("Ελευθερώθηκαν {} ({} αρχεία).", human(total.freed), total.deleted);
    let left = total.in_use + total.denied + total.skipped;
    if left > 0 {
        text += &format!(" Έμειναν {left}: {} σε χρήση, {} χωρίς άδεια, {} άλλαξαν.", total.in_use, total.denied, total.skipped);
    }
    text
}

fn start_cleaning(ui: &AppWindow, s: &mut State) {
    let ready = ready_to_clean(s);
    // What is deleted is what was on screen. The analysis is used up, whatever happens.
    let work: Vec<(Rule, Found)> = ready.iter().filter_map(|i| Some((s.rules[*i].clone(), s.found[*i].take()?))).collect();
    let bases = s.bases.clone();
    let work = move |ui: &Weak<AppWindow>, cancel: &AtomicBool| clean_all(ui, &bases, work, cancel);
    job(ui, s, "Καθαρισμός…", work, |ui, s, (total, problems)| {
        let mut text = vec![report_text(&total)];
        text.extend(problems);
        ui.set_status(text.join(" ").into());
        show_drives(ui);
        show_rules(ui, s);
        show_files_of_rule(ui, s);
    });
    show_rules(ui, s);
    show_files_of_rule(ui, s);
}

// ---------------------------------------------------------------- Big files and duplicates

fn toggle(chosen: &mut HashSet<PathBuf>, path: &Path) {
    if !chosen.remove(path) {
        chosen.insert(path.to_path_buf());
    }
}

fn find_large(ui: &AppWindow, s: &mut State) {
    let folder = s.folder.clone();
    let work = move |ui: &Weak<AppWindow>, cancel: &AtomicBool| {
        (counting(ui, |seen| files::largest(&folder, LARGEST, cancel, seen)), cancel.load(Relaxed))
    };
    job(ui, s, "Αναζήτηση…", work, |ui, s, (large, stopped)| {
        ui.set_status(if stopped { "Η αναζήτηση σταμάτησε στη μέση." } else { "Η αναζήτηση τελείωσε." }.into());
        ui.set_large_hint("Δεν βρέθηκαν αρχεία πάνω από 1 MB.".into());
        s.large = large;
        s.large_chosen.clear();
        show_large(ui, s);
    });
}

fn find_duplicates(ui: &AppWindow, s: &mut State) {
    let folder = s.folder.clone();
    let work = move |ui: &Weak<AppWindow>, cancel: &AtomicBool| {
        (counting(ui, |seen| files::duplicates(&folder, MIN_DUPLICATE, cancel, seen)), cancel.load(Relaxed))
    };
    job(ui, s, "Αναζήτηση…", work, |ui, s, (groups, stopped)| {
        let wasted: u64 = groups.iter().map(|g| g[0].size * (g.len() as u64 - 1)).sum();
        let status = match stopped {
            true => "Η αναζήτηση σταμάτησε.".to_string(),
            false => format!("Τα αντίγραφα πιάνουν {} παραπάνω.", human(wasted)),
        };
        ui.set_status(status.into());
        ui.set_duplicates_hint(if stopped { "Η αναζήτηση σταμάτησε." } else { "Δεν βρέθηκαν διπλότυπα." }.into());
        s.duplicates = groups;
        s.duplicates_chosen.clear();
        show_duplicates(ui, s);
    });
}

/// Moves files to the Recycle Bin and says which ones went.
fn recycle_all(ui: &Weak<AppWindow>, bases: &Bases, files: &[Entry], cancel: &AtomicBool) -> (HashSet<PathBuf>, Vec<String>) {
    let (mut gone, mut problems) = (HashSet::new(), Vec::new());
    for file in files {
        if cancel.load(Relaxed) {
            break;
        }
        say(ui, format!("Στον Κάδο: {}", file.path.display()));
        match files::recycle(file) {
            Ok(()) => {
                history::record(bases, "Στον Κάδο", file.size, &file.path.display().to_string());
                gone.insert(file.path.clone());
            }
            Err(e) => problems.push(format!("{}: {e}", name_of(&file.path))),
        }
    }
    (gone, problems)
}

fn recycled(ui: &AppWindow, gone: usize, problems: &[String]) {
    let mut text = format!("Πήγαν στον Κάδο {gone}. Ο χώρος ελευθερώνεται όταν τον αδειάσεις.");
    if let Some(first) = problems.first() {
        text += &format!(" Έμειναν {}: {first}", problems.len());
    }
    ui.set_status(text.into());
}

fn recycle_large(ui: &AppWindow, s: &mut State) {
    let files: Vec<Entry> = s.large.iter().filter(|f| s.large_chosen.contains(&f.path)).cloned().collect();
    let bases = s.bases.clone();
    job(ui, s, "Στον Κάδο…", move |ui, cancel| recycle_all(ui, &bases, &files, cancel), |ui, s, result| {
        recycled(ui, result.0.len(), &result.1);
        s.large.retain(|f| !result.0.contains(&f.path));
        s.large_chosen.retain(|p| !result.0.contains(p));
        show_large(ui, s);
    });
}

fn recycle_duplicates(ui: &AppWindow, s: &mut State) {
    let (groups, chosen, bases) = (s.duplicates.clone(), s.duplicates_chosen.clone(), s.bases.clone());
    let work = move |ui: &Weak<AppWindow>, cancel: &AtomicBool| {
        let (mut gone, mut problems) = (HashSet::new(), Vec::new());
        for group in groups {
            let files: Vec<Entry> = group.iter().filter(|f| chosen.contains(&f.path)).cloned().collect();
            if files.is_empty() {
                continue;
            }
            // Checked again right before: the copy that stays must still be there.
            if !files::leaves_a_copy(&group, &chosen) {
                problems.push(format!("{}: δεν θα έμενε κανένα αντίγραφο", name_of(&group[0].path)));
                continue;
            }
            let (g, p) = recycle_all(ui, &bases, &files, cancel);
            gone.extend(g);
            problems.extend(p);
        }
        (gone, problems)
    };
    job(ui, s, "Στον Κάδο…", work, |ui, s, result| {
        recycled(ui, result.0.len(), &result.1);
        for group in &mut s.duplicates {
            group.retain(|f| !result.0.contains(&f.path));
        }
        s.duplicates.retain(|g| g.len() > 1);
        s.duplicates_chosen.retain(|p| !result.0.contains(p));
        show_duplicates(ui, s);
    });
}

// ---------------------------------------------------------------- Questions

fn ask(ui: &AppWindow, s: &mut State, question: Question, title: &str, detail: &str, button: &str) {
    s.question = Some(question);
    ui.set_question_detail(detail.into());
    ui.set_question_button(button.into());
    ui.set_question(title.into());
}

fn answered(ui: &AppWindow, s: &mut State, question: Question) {
    match question {
        Question::Clean => start_cleaning(ui, s),
        Question::RecycleLarge => recycle_large(ui, s),
        Question::RecycleDuplicates => recycle_duplicates(ui, s),
        Question::RecycleFromMap(doomed) => map::recycle(ui, s, doomed),
        Question::RecycleLeftovers(folders) => programs::recycle_leftovers(ui, s, folders),
        Question::Uninstall(chosen) => programs::uninstall(ui, s, chosen),
        Question::Optimize(plan) => optimize::run(ui, s, plan),
        Question::Install(wanted) => install::run(ui, s, wanted),
        Question::Upgrade(wanted) => upgrades::run(ui, s, wanted),
        Question::Heat => computer::heat_on(ui, s),
        Question::RemoveDriver => computer::remove_driver(ui, s),
        Question::Cooling => computer::start_cooling(ui, s),
        Question::TestStick(stick) => computer::test_stick(ui, s, stick),
    }
}

// ---------------------------------------------------------------- From the state to the window

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn file_row(index: usize, path: &Path, size: u64, checked: bool) -> FileRow {
    let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
    FileRow { index: index as i32, title: name_of(path).into(), detail: folder.into(), amount: human(size).into(), checked, ..Default::default() }
}

fn show_drives(ui: &AppWindow) {
    let row = |d: win::Drive| DriveRow {
        name: d.root.display().to_string().trim_end_matches('\\').into(),
        detail: format!("{} ελεύθερα", human(d.free)).into(),
        used: 1.0 - d.free as f32 / d.total.max(1) as f32,
    };
    ui.set_drives(model(win::fixed_drives().into_iter().map(row).collect()));
}

fn show_rules(ui: &AppWindow, s: &State) {
    let chosen = chosen(s);
    let size = |i: usize| s.found[i].as_ref().map_or(0, |f| f.bytes);
    let total: u64 = chosen.iter().map(|i| size(*i)).sum();
    let analyzed = chosen.iter().any(|i| s.found[*i].is_some());
    let (mut rows, mut segments, mut start) = (Vec::new(), Vec::new(), 0.0);
    for category in Category::ALL {
        let mine: Vec<usize> = (0..s.rules.len()).filter(|i| s.rules[*i].category == category).collect();
        let bytes: u64 = mine.iter().filter(|i| chosen.contains(i)).map(|i| size(*i)).sum();
        let (color, share) = (category as i32, bytes as f32 / total.max(1) as f32);
        segments.push(Segment { start, share, category: color });
        start += share;
        rows.push(RuleRow {
            header: true,
            category: color,
            title: category.title().into(),
            amount: if bytes > 0 { human(bytes).into() } else { SharedString::new() },
            ..Default::default()
        });
        rows.extend(mine.into_iter().map(|i| {
            let rule = &s.rules[i];
            RuleRow {
                header: false,
                index: i as i32,
                category: color,
                title: rule.name.as_str().into(),
                detail: rule.description.as_str().into(),
                amount: s.found[i].as_ref().map(|f| human(f.bytes).into()).unwrap_or_default(),
                checked: s.checked.contains(&rule.id) && !locked(s, rule),
                locked: if locked(s, rule) { "Χρειάζεται διαχειριστή".into() } else { SharedString::new() },
            }
        }));
    }
    // A new model would scroll the list to the top at each click.
    use slint::Model;
    let shown = ui.get_rules();
    match shown.as_any().downcast_ref::<VecModel<RuleRow>>() {
        Some(old) if old.row_count() == rows.len() => rows.into_iter().enumerate().for_each(|(i, r)| old.set_row_data(i, r)),
        _ => ui.set_rules(model(rows)),
    }
    ui.set_segments(model(segments));
    ui.set_total(if analyzed { human(total) } else { "Έτοιμο για ανάλυση".into() }.into());
    ui.set_total_detail(
        match analyzed {
            true => "μπορούν να ελευθερωθούν από όσα έχεις διαλέξει",
            false => "Η ανάλυση δείχνει τι θα σβηστεί, πριν σβηστεί οτιδήποτε.",
        }
        .into(),
    );
    ui.set_can_clean(!ready_to_clean(s).is_empty());
}

fn show_files_of_rule(ui: &AppWindow, s: &State) {
    ui.set_current_rule(s.current.map_or(-1, |i| i as i32));
    let Some(i) = s.current else {
        ui.set_rule_hint("Κάνε κλικ σε μια γραμμή για να δεις ακριβώς ποια αρχεία θα σβηστούν.".into());
        return;
    };
    let rule = &s.rules[i];
    ui.set_rule_note(rule.warning.as_str().into());
    let Some(found) = &s.found[i] else {
        ui.set_rule_title(rule.name.as_str().into());
        ui.set_rule_files(ModelRc::default());
        ui.set_rule_hint(if locked(s, rule) { "Άνοιξε το KCleaner ως διαχειριστής για αυτόν τον φάκελο." } else { "Δεν έχει αναλυθεί ακόμα." }.into());
        return;
    };
    let mut title = format!("{} · {} αρχεία", rule.name, found.count);
    if found.items.len() > SHOWN_FILES {
        title += &format!(" (τα {SHOWN_FILES} μεγαλύτερα)");
    }
    if found.unreadable > 0 {
        title += &format!(" · {} φάκελοι δεν διαβάζονται", found.unreadable);
    }
    ui.set_rule_title(title.into());
    ui.set_rule_hint(if found.count > 0 { "Τα Windows δεν δίνουν λίστα για τον Κάδο. Άνοιξέ τον για να δεις τι έχει." } else { "Δεν βρέθηκε τίποτα εδώ." }.into());
    ui.set_rule_files(model(found.items.iter().take(SHOWN_FILES).enumerate().map(|(i, f)| file_row(i, &f.path, f.size, false)).collect()));
}

fn show_folder(ui: &AppWindow, s: &State) {
    ui.set_folder(s.folder.display().to_string().into());
}

fn selected<'a>(files: impl Iterator<Item = &'a Entry>, chosen: &HashSet<PathBuf>) -> SharedString {
    selected_text(files.filter(|f| chosen.contains(&f.path)).map(|f| f.size))
}

fn selected_text(sizes: impl Iterator<Item = u64>) -> SharedString {
    match sizes.fold((0, 0), |(count, sum), size| (count + 1, sum + size)) {
        (0, _) => SharedString::new(),
        (count, sum) => format!("{count} επιλεγμένα, {}", human(sum)).into(),
    }
}

/// Changes the rows in place if it can: a new list would scroll to the top.
fn show_files(old: ModelRc<FileRow>, rows: Vec<FileRow>) -> Option<ModelRc<FileRow>> {
    use slint::Model;
    match old.as_any().downcast_ref::<VecModel<FileRow>>() {
        Some(old) if old.row_count() == rows.len() => {
            rows.into_iter().enumerate().for_each(|(i, r)| old.set_row_data(i, r));
            None
        }
        _ => Some(model(rows)),
    }
}

fn show_large(ui: &AppWindow, s: &State) {
    let rows = s.large.iter().enumerate().map(|(i, f)| file_row(i, &f.path, f.size, s.large_chosen.contains(&f.path)));
    if let Some(new) = show_files(ui.get_large(), rows.collect()) {
        ui.set_large(new);
    }
    ui.set_large_selected(selected(s.large.iter(), &s.large_chosen));
}

fn show_duplicates(ui: &AppWindow, s: &State) {
    let mut rows = Vec::new();
    let mut index = 0;
    for group in &s.duplicates {
        let title = format!("{} ίδια αρχεία", group.len());
        rows.push(FileRow { header: true, title: title.into(), amount: human(group[0].size * group.len() as u64).into(), ..Default::default() });
        for file in group {
            rows.push(file_row(index, &file.path, file.size, s.duplicates_chosen.contains(&file.path)));
            index += 1;
        }
    }
    if let Some(new) = show_files(ui.get_duplicates(), rows) {
        ui.set_duplicates(new);
    }
    ui.set_duplicates_selected(selected(s.duplicates.iter().flatten(), &s.duplicates_chosen));
}
