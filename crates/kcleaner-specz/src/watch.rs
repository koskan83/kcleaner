//! Remembers how healthy each drive was, to see if it gets worse. Kept beside
//! the settings, one line a day, without names or serial numbers.

use serde::{Deserialize, Serialize};

use crate::hw::{Before, Disk};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Day {
    /// A number made from the serial number; it cannot be turned back.
    drive: u64,
    /// Days since 1970.
    day: u64,
    life: Option<u8>,
    errors: Option<u64>,
    written: Option<u64>,
}

fn mark(d: &Disk) -> Option<u64> {
    // FNV-1a.
    let s = d.serial.trim();
    (!s.is_empty()).then(|| format!("{}\u{1}{s}", d.name).bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)))
}

/// Adds today's values and tells each drive what it was like before.
pub fn compare(log: &mut Vec<Day>, disks: &mut [Disk], today: u64) {
    for d in disks {
        let Some(m) = mark(d) else { continue };
        if d.life.is_none() && d.errors.is_none() {
            continue;
        }
        // The oldest of the last year that is at least a week back.
        d.before = log.iter().filter(|x| x.drive == m && x.day + 7 <= today && x.day + 365 >= today).min_by_key(|x| x.day).map(|x| Before { days: today - x.day, life: x.life, errors: x.errors, written: x.written });
        let now = Day { drive: m, day: today, life: d.life, errors: d.errors, written: d.written };
        match log.iter_mut().find(|x| x.drive == m && x.day == today) {
            Some(x) => *x = now,
            None => log.push(now),
        }
    }
    log.retain(|x| x.day + 730 >= today);
}

pub fn run(disks: &mut [Disk], secs: u64) {
    let f = crate::settings::folder().join("specz-drives.json");
    let mut log: Vec<Day> = std::fs::read_to_string(&f).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    compare(&mut log, disks, secs / 86400);
    if let Ok(s) = serde_json::to_string(&log) {
        let _ = std::fs::write(f, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_that_gets_worse() {
        let d = |life, errors| Disk { name: "X".into(), serial: "S1".into(), life: Some(life), errors: Some(errors), written: Some(0), ..Default::default() };
        let mut log = Vec::new();
        let mut one = [d(100, 0)];
        compare(&mut log, &mut one, 1000);
        assert_eq!(one[0].before, None);
        compare(&mut log, &mut one, 1003);
        assert_eq!(one[0].before, None, "a few days say nothing");
        let mut later = [d(90, 5)];
        compare(&mut log, &mut later, 1100);
        assert_eq!(later[0].before, Some(Before { days: 100, life: Some(100), errors: Some(0), written: Some(0) }));
        compare(&mut log, &mut later, 1100);
        assert_eq!(log.len(), 3, "one line a day");
        let mut other = [Disk { serial: "S2".into(), ..d(50, 0) }, Disk { serial: String::new(), ..d(50, 0) }];
        compare(&mut log, &mut other, 1100);
        assert!(other.iter().all(|o| o.before.is_none()));
        assert!(!serde_json::to_string(&log).unwrap().contains("S1"));
        compare(&mut log, &mut one, 5000);
        assert_eq!(log.len(), 1, "old lines go");
    }
}
