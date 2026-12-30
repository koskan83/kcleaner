//! The page with the one button: safe cleaning, startup leftovers and settings of Windows.

use crate::{AppWindow, OptimizePage, Question, State, StepRow, ask, clean_all, job, locked, model, report_text, say, show_drives, show_rules};
use kcleaner_core::clean::{self, Found};
use kcleaner_core::rules::Rule;
use kcleaner_core::startup::{self, StartupEntry};
use kcleaner_core::tweaks::TWEAKS;
use kcleaner_core::{history, human, win};
use slint::{ComponentHandle, SharedString};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The steps before the settings of Windows: id, name, description.
const STEPS: [(&str, &str, &str); 3] = [
    ("clean", "Σβήσιμο προσωρινών αρχείων", "Μόνο όσα ξαναφτιάχνονται μόνα τους. Ποτέ cookies, ιστορικό ή ο Κάδος"),
    ("startup", "Εκκίνηση χωρίς ό,τι δεν υπάρχει πια", "Απενεργοποιεί όσα προσπαθούν να ανοίξουν ένα αρχείο που λείπει"),
    ("trim", "Συντήρηση των SSD (TRIM)", "Τα Windows το κάνουν και μόνα τους κάθε εβδομάδα. Εδώ γίνεται τώρα"),
];
const NEEDS_ADMIN: &str = "Χρειάζεται διαχειριστή";

/// What was found, for the user to accept.
pub struct Plan {
    cleaning: Vec<(Rule, Found)>,
    startup: Vec<StartupEntry>,
    tweaks: Vec<usize>,
    trim: bool,
}

pub fn default_steps() -> Vec<&'static str> {
    STEPS.iter().map(|s| s.0).chain(TWEAKS.iter().filter(|t| t.default).map(|t| t.id)).collect()
}

fn id(step: usize) -> &'static str {
    STEPS.get(step).map_or_else(|| TWEAKS[step - STEPS.len()].id, |s| s.0)
}

pub fn connect(ui: &AppWindow) {
    on!(ui, OptimizePage, on_run, |ui, s| prepare(ui, s));
    on!(ui, OptimizePage, on_toggle, |ui, s, i| {
        let id = id(i as usize);
        if !s.steps.remove(id) {
            s.steps.insert(id);
        }
        show(ui, s);
    });
    on!(ui, OptimizePage, on_undo, |ui, s, i| {
        let tweak = &TWEAKS[i as usize - STEPS.len()];
        let status = match tweak.undo() {
            Ok(()) => {
                history::record(&s.bases, "Αναίρεση ρύθμισης", 0, tweak.name);
                // Otherwise the next press of the button would do it again.
                s.steps.remove(tweak.id);
                format!("«{}»: γύρισε όπως ήταν.", tweak.name)
            }
            Err(e) => format!("Δεν άλλαξε: {e}"),
        };
        ui.set_status(status.into());
        show(ui, s);
    });
}

pub fn show(ui: &AppWindow, s: &State) {
    let steps = STEPS.iter().map(|(id, name, description)| StepRow {
        title: (*name).into(),
        detail: (*description).into(),
        checked: s.steps.contains(id) && (*id != "trim" || s.elevated),
        locked: if *id == "trim" && !s.elevated { NEEDS_ADMIN.into() } else { SharedString::new() },
        ..Default::default()
    });
    let tweaks = TWEAKS.iter().map(|t| StepRow {
        title: t.name.into(),
        detail: t.description.into(),
        state: if t.is_applied() { "Ισχύει ήδη".into() } else { SharedString::new() },
        checked: s.steps.contains(t.id),
        can_undo: t.can_undo(),
        ..Default::default()
    });
    ui.global::<OptimizePage>().set_steps(model(steps.chain(tweaks).collect()));
}

/// Looks for what can be done, changes nothing, and asks.
fn prepare(ui: &AppWindow, s: &mut State) {
    let wants = |id: &str| s.steps.contains(id);
    let rules: Vec<Rule> = s.rules.iter().filter(|r| wants("clean") && r.default && !locked(s, r)).cloned().collect();
    let tweaks: Vec<usize> = (0..TWEAKS.len()).filter(|i| wants(TWEAKS[*i].id) && !TWEAKS[*i].is_applied()).collect();
    let (find_startup, trim, elevated, bases) = (wants("startup"), wants("trim") && s.elevated, s.elevated, s.bases.clone());
    let work = move |ui: &slint::Weak<AppWindow>, cancel: &AtomicBool| {
        let running = win::running_processes().unwrap_or_default();
        let mut plan = Plan { cleaning: Vec::new(), startup: Vec::new(), tweaks, trim };
        let mut open = Vec::new();
        for rule in rules {
            if cancel.load(Relaxed) {
                return None;
            }
            say(ui, format!("Έλεγχος: {}", rule.name));
            let found = clean::analyze(&rule, &bases, clean::now(), cancel);
            match clean::blocked_by(&rule, &running) {
                Some(program) if found.count > 0 => open.push(program),
                None if found.count > 0 => plan.cleaning.push((rule, found)),
                _ => {}
            }
        }
        if find_startup {
            say(ui, "Έλεγχος: εκκίνηση".into());
            plan.startup = startup::startup_entries().into_iter().filter(|e| e.enabled && e.missing && (elevated || !e.needs_admin)).collect();
        }
        open.dedup();
        (!cancel.load(Relaxed)).then_some((plan, open))
    };
    job(ui, s, "Έλεγχος…", work, |ui, s, result| {
        let Some((plan, open)) = result else {
            ui.set_status("Ο έλεγχος σταμάτησε. Δεν άλλαξε τίποτα.".into());
            return;
        };
        ui.set_status("Ο έλεγχος τελείωσε. Δεν άλλαξε τίποτα ακόμα.".into());
        let mut lines = Vec::new();
        if !plan.cleaning.is_empty() {
            let (bytes, count) = plan.cleaning.iter().fold((0, 0), |(b, c), (_, f)| (b + f.bytes, c + f.count));
            let names: Vec<&str> = plan.cleaning.iter().map(|(r, _)| r.name.as_str()).collect();
            lines.push(format!("Θα σβηστούν οριστικά {} σε {count} αρχεία: {}.", human(bytes), names.join(", ")));
        }
        if !plan.startup.is_empty() {
            let names: Vec<&str> = plan.startup.iter().map(|e| e.name.as_str()).collect();
            lines.push(format!("Δεν θα ανοίγουν πια με τα Windows: {}.", names.join(", ")));
        }
        lines.extend(plan.tweaks.iter().map(|i| format!("{}.", TWEAKS[*i].name)));
        if plan.trim {
            lines.push("Συντήρηση των SSD (TRIM).".into());
        }
        if lines.is_empty() {
            ui.set_status("Δεν χρειάζεται κάτι, όλα είναι ήδη εντάξει.".into());
            return;
        }
        if !open.is_empty() {
            lines.push(format!("Παραλείπονται επειδή είναι ανοιχτά: {}.", open.join(", ")));
        }
        ask(ui, s, Question::Optimize(plan), "Να γίνουν αυτά;", &lines.join("\n"), "Να γίνουν");
    });
}

pub fn run(ui: &AppWindow, s: &mut State, plan: Plan) {
    let bases = s.bases.clone();
    let work = move |ui: &slint::Weak<AppWindow>, cancel: &AtomicBool| {
        let cleaned = !plan.cleaning.is_empty();
        let (total, mut problems) = clean_all(ui, &bases, plan.cleaning, cancel);
        let mut done = Vec::new();
        if cleaned {
            done.push(report_text(&total));
        }
        let mut changed = 0;
        for entry in plan.startup {
            if cancel.load(Relaxed) {
                break;
            }
            match startup::set_startup(&entry, false) {
                Ok(()) => {
                    changed += 1;
                    history::record(&bases, "Εκτός εκκίνησης", 0, &entry.name);
                }
                Err(e) => problems.push(format!("{}: {e}.", entry.name)),
            }
        }
        for tweak in plan.tweaks.iter().map(|i| &TWEAKS[*i]) {
            if cancel.load(Relaxed) {
                break;
            }
            match tweak.apply() {
                Ok(()) => {
                    changed += 1;
                    history::record(&bases, "Αλλαγή ρύθμισης", 0, tweak.name);
                }
                Err(e) => problems.push(format!("{}: {e}.", tweak.name)),
            }
        }
        if changed > 0 {
            done.push(format!("Άλλαξαν {changed} ρυθμίσεις."));
        }
        if plan.trim && !cancel.load(Relaxed) {
            say(ui, "Συντήρηση των SSD…".into());
            match win::trim_drives() {
                Ok(()) => {
                    done.push("Έγινε TRIM.".into());
                    history::record(&bases, "TRIM", 0, "Όλοι οι SSD");
                }
                Err(e) => problems.push(format!("TRIM: {e}.")),
            }
        }
        done.extend(problems);
        done.join(" ")
    };
    job(ui, s, "Βελτιστοποίηση…", work, |ui, s, text| {
        ui.set_status(text.into());
        // What the cleaning page found may be gone now.
        s.found.iter_mut().for_each(|f| *f = None);
        show_drives(ui);
        show_rules(ui, s);
        show(ui, s);
    });
}
