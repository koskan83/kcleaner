//! A list of everything that was deleted or changed, in `%AppData%\KCleaner\history.txt`.

use crate::rules::Bases;
use crate::win;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub time: String,
    pub action: String,
    pub bytes: u64,
    /// What it was done to.
    pub what: String,
}

fn file(bases: &Bases) -> PathBuf {
    bases.roaming.join("KCleaner").join("history.txt")
}

/// Adds a line. If it cannot be written, the work itself does not stop for it.
pub fn record(bases: &Bases, action: &str, bytes: u64, what: &str) {
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let file = file(bases);
    let _ = file.parent().map(fs::create_dir_all);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(file) {
        let _ = file.write_all(format!("{}\t{}\t{bytes}\t{}\n", win::local_time(), clean(action), clean(what)).as_bytes());
    }
}

/// The last lines, newest first.
pub fn last(bases: &Bases, count: usize) -> Vec<Line> {
    let text = fs::read(file(bases)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    text.lines().rev().filter_map(parse).take(count).collect()
}

fn parse(line: &str) -> Option<Line> {
    let mut parts = line.splitn(4, '\t');
    let mut next = || parts.next().map(str::to_string);
    Some(Line { time: next()?, action: next()?, bytes: next()?.parse().ok()?, what: next()? })
}

#[test]
fn what_is_written_is_read_back() {
    let dir = tempfile::TempDir::new().unwrap();
    let at = |n: &str| dir.path().join(n);
    let bases = Bases { local: at("l"), roaming: at("r"), home: at("h"), program_data: at("p"), windows: at("w") };
    assert!(last(&bases, 9).is_empty());
    record(&bases, "Κάδος", 5, "C:\\a\tb");
    record(&bases, "Οριστικά", 7, "Temp");
    let lines = last(&bases, 9);
    assert_eq!((lines[0].what.as_str(), lines[0].bytes), ("Temp", 7));
    assert_eq!(lines[1].what, "C:\\a b");
    assert_eq!(last(&bases, 1).len(), 1);
}
