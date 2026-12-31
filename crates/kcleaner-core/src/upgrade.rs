//! New versions of the programs that are installed, as winget knows them.

use crate::install::winget;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

const NO_WINDOW: u32 = 0x0800_0000;
const NOTHING_NEW: u32 = 0x8A15_002B;

#[derive(Clone, Debug, PartialEq)]
pub struct Upgrade {
    /// How winget calls the program.
    pub id: String,
    pub name: String,
    pub from: String,
    pub to: String,
}

impl Upgrade {
    /// `1.7` to `2.0`, and not `1.7` to `1.8`. Such a step may change a lot, or cost money again.
    pub fn is_big(&self) -> bool {
        let first = |v: &str| v.trim_start_matches("< ").split(['.', '-', '+']).next().unwrap_or_default().to_string();
        first(&self.from) != first(&self.to)
    }
}

/// Runs winget without a window: how it ended and what it wrote.
fn run(args: &[&str]) -> Result<(u32, String), String> {
    let mut command = Command::new(winget().ok_or("Λείπει το winget")?);
    command.args(args).args(["--source", "winget", "--disable-interactivity"]);
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    Ok((output.status.code().unwrap_or(-1) as u32, String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// Asks the internet, but changes nothing.
pub fn upgrades() -> Result<Vec<Upgrade>, String> {
    match run(&["upgrade"])? {
        (NOTHING_NEW, _) => Ok(Vec::new()),
        (0, text) => Ok(parse(&text)),
        (code, _) => Err(reason(code)),
    }
}

/// The table of winget: a line with titles, a line of dashes, and a line for each program.
fn parse(text: &str) -> Vec<Upgrade> {
    // Before the titles there may be a progress sign, which only a console hides.
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end().rsplit('\r').next().unwrap_or_default()).collect();
    let is_line = |l: &&str| l.len() > 10 && l.chars().all(|c| c == '-');
    let Some(dashes) = lines.iter().position(is_line).filter(|i| *i > 0) else { return Vec::new() };
    let titles: Vec<char> = lines[dashes - 1].chars().collect();
    let starts: Vec<usize> = (0..titles.len()).filter(|i| titles[*i] != ' ' && (*i == 0 || titles[*i - 1] == ' ')).collect();
    let [_, id, from, to, ..] = starts[..] else { return Vec::new() };
    let end = starts.get(4).copied().unwrap_or(usize::MAX);

    let row = |line: &str| {
        let letters: Vec<char> = line.chars().collect();
        if letters.len() <= to || [id, from, to].iter().any(|i| letters[i - 1] != ' ') {
            return None;
        }
        let part = |a: usize, b: usize| letters[a..b.min(letters.len())].iter().collect::<String>().trim().to_string();
        let found = Upgrade { name: part(0, id), id: part(id, from), from: part(from, to), to: part(to, end) };
        // A name that was cut short ends in "…", and would not be found again.
        let good = !found.id.is_empty() && found.id.chars().all(|c| c.is_ascii_alphanumeric() || ".-_+".contains(c)) && found.to.contains(|c: char| c.is_ascii_digit());
        good.then_some(found)
    };
    let mut all = Vec::new();
    for line in &lines[dashes + 1..] {
        match row(line) {
            Some(found) => all.push(found),
            // The sum below the table. Wide letters, as in Chinese names, move the columns: only that line is lost.
            None if line.is_ascii() => break,
            None => {}
        }
    }
    all
}

/// Downloads and installs the new version, and waits until it ends. `Ok(true)`: after a restart of the computer.
pub fn upgrade(id: &str) -> Result<bool, String> {
    let (code, _) = run(&["upgrade", "--id", id, "--exact", "--silent", "--accept-package-agreements", "--accept-source-agreements"])?;
    match code {
        0 => Ok(false),
        0x8A15_0109 => Ok(true),
        code => Err(reason(code)),
    }
}

fn reason(code: u32) -> String {
    match code {
        0x8A15_0101 | 0x8A15_0103 => "είναι ανοιχτό, κλείσ' το και ξαναδοκίμασε".into(),
        0x8A15_0102 => "τρέχει ήδη άλλη εγκατάσταση".into(),
        0x8A15_010A => "θέλει πρώτα επανεκκίνηση του υπολογιστή".into(),
        0x8A15_010C => "ακυρώθηκε".into(),
        0x8A15_0056 => "δεν ενημερώνεται ως διαχειριστής, ξαναδοκίμασε λέγοντας «Όχι» στην άδεια".into(),
        0x8A15_0114 | NOTHING_NEW => "δεν ενημερώνεται από εδώ, δες μέσα στο ίδιο το πρόγραμμα".into(),
        code => format!("σταμάτησε με κωδικό {code:#x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\r   - \r     \rName                      Id                   Version   Available\r\n\
        -------------------------------------------------------------------\r\n\
        Git                       Git.Git              2.56.0.2  2.56.1.2\r\n\
        LightBurn version 1.7.08  LightBurn.LightBurn  1.7.08    2.2.02\r\n\
        Πρόγραμμα με ελληνικά     A.B+x64              < 3.15.2  3.15.3\r\n\
        微信                    Tencent.WeChat       3.9       4.0\r\n\
        VLC media player          VideoLAN.VL…         3.0.21    3.0.24\r\n\
        3 upgrades available.\r\n\
        Name                      Id                   Version   Available\r\n";

    #[test]
    fn reads_the_table() {
        let text = TABLE.replace("VLC media player          VideoLAN.VL…         3.0.21    3.0.24\r\n", "");
        let found = parse(&text);
        let ids: Vec<_> = found.iter().map(|u| (u.id.as_str(), u.from.as_str(), u.to.as_str(), u.is_big())).collect();
        assert_eq!(ids, [("Git.Git", "2.56.0.2", "2.56.1.2", false), ("LightBurn.LightBurn", "1.7.08", "2.2.02", true), ("A.B+x64", "< 3.15.2", "3.15.3", false)]);
        assert_eq!(found[2].name, "Πρόγραμμα με ελληνικά");
        assert_eq!(parse(TABLE).len(), 3, "a cut name is left out");
        let source = "Name Id    Version Available Source\n-----------------------------------\nGit  G.Git 1.0     1.1       winget\n";
        assert_eq!(parse(source)[0].to, "1.1");
        for nothing in ["", "No installed package found matching input criteria.", "--------------"] {
            assert!(parse(nothing).is_empty());
        }
    }

    /// Only reads, but needs the internet: `cargo test -- --ignored asks_winget --nocapture`
    #[test]
    #[ignore]
    fn asks_winget() {
        let found = upgrades().unwrap();
        found.iter().for_each(|u| println!("{} | {} | {} -> {} {}", u.name, u.id, u.from, u.to, if u.is_big() { "BIG" } else { "" }));
        println!("{} in all", found.len());
    }
}
