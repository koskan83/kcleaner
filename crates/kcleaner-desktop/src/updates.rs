//! Brings new versions by itself, and says so at the bottom left.

use crate::{AppWindow, load, win};
use kcleaner_core::update;
use slint::ComponentHandle;

const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn connect(ui: &AppWindow) {
    ui.set_version(format!("Έκδοση {VERSION}").into());
    on!(ui, on_restart_updated, |ui, s| {
        if s.computer.testing_stick() {
            ui.set_status("Περίμενε να τελειώσει ο έλεγχος του USB, ή σταμάτησέ τον.".into());
            return;
        }
        // As administrator or not, the same as now.
        let started = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| win::shell_execute("open", exe.as_os_str(), ""));
        match started {
            Ok(()) => slint::quit_event_loop().unwrap_or_default(),
            Err(e) => ui.set_status(e.into()),
        }
    });
}

pub fn start(ui: &AppWindow) {
    // A program under development is not replaced.
    if cfg!(debug_assertions) {
        return;
    }
    let work = || {
        update::remove_old();
        // Without internet there is nothing to say.
        let found = update::check(VERSION).ok()??;
        Some((found.version.clone(), update::install(&found)))
    };
    load(ui, work, |ui, _, result| match result {
        Some((version, Ok(()))) => {
            ui.set_version(format!("Η έκδοση {version} είναι έτοιμη").into());
            ui.set_updated(true);
        }
        Some((version, Err(e))) => {
            ui.set_version(format!("Έκδοση {VERSION}. Υπάρχει η {version}, αλλά δεν μπήκε").into());
            if !ui.get_busy() {
                ui.set_status(format!("Η ενημέρωση δεν έγινε: {e}").into());
            }
        }
        None => {}
    });
}
