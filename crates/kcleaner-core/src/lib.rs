//! Everything that KCleaner does, without the window.

pub mod clean;
pub mod files;
pub mod history;
pub mod install;
pub mod resident;
pub mod rules;
pub mod startup;
pub mod system;
pub mod tweaks;
pub mod update;
pub mod upgrade;
pub mod win;

/// A size as people read it: `1,4 GB`.
pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let digits = usize::from(unit > 0 && value < 99.95);
    format!("{value:.digits$} {}", UNITS[unit]).replace('.', ",")
}

#[test]
fn sizes() {
    assert_eq!(human(0), "0 B");
    assert_eq!(human(1536), "1,5 KB");
    assert_eq!(human(1023 << 20), "1,0 GB");
    assert_eq!(human(250 << 20), "250 MB");
}
