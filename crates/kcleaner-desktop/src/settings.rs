//! Remembers which rules are checked, one id per line in `%AppData%\KCleaner\rules.txt`.

use kcleaner_core::rules::{Bases, Rule};
use std::collections::HashSet;
use std::path::PathBuf;

fn file(bases: &Bases) -> PathBuf {
    bases.roaming.join("KCleaner").join("rules.txt")
}

pub fn load(bases: &Bases, rules: &[Rule]) -> HashSet<String> {
    match std::fs::read_to_string(file(bases)) {
        Ok(text) => text.lines().filter(|l| rules.iter().any(|r| r.id == *l)).map(String::from).collect(),
        Err(_) => rules.iter().filter(|r| r.default).map(|r| r.id.clone()).collect(),
    }
}

/// If it cannot be saved, the program only forgets the choice.
pub fn save(bases: &Bases, checked: &HashSet<String>) {
    let mut ids: Vec<&str> = checked.iter().map(String::as_str).collect();
    ids.sort();
    let file = file(bases);
    let _ = file.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(file, ids.join("\n"));
}
