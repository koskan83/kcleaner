//! What went wrong lately, from Windows' own log: blue screens, sudden power
//! losses, drive and hardware errors, programs that crashed.

use serde::{Deserialize, Serialize};
use windows::Win32::System::EventLog::{EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtRender};
use windows::core::HSTRING;

use super::wide;

pub const DAYS: u64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    BlueScreen,
    PowerLoss,
    /// Switched off by holding the button.
    Button,
    DiskFailing,
    DiskBad,
    DiskSlow,
    Hardware,
    Program,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fault {
    pub kind: Kind,
    /// The code, the drive or the program.
    pub what: String,
    pub count: u32,
    /// Last time, seconds since 1970.
    pub last: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trouble {
    pub read: bool,
    pub list: Vec<Fault>,
    /// Last update of Windows that was installed.
    pub updated: u64,
}

/// One entry of the log, as much as is needed of it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Event {
    id: u32,
    time: u64,
    data: Vec<(String, String)>,
}

impl Event {
    fn get(&self, name: &str) -> &str {
        self.data.iter().find(|d| d.0 == name).map_or("", |d| d.1.as_str())
    }
    fn first(&self) -> &str {
        self.data.first().map_or("", |d| d.1.as_str())
    }
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = s.find(a)? + a.len();
    Some(&s[i..i + s[i..].find(b)?])
}

fn parse(xml: &str) -> Event {
    let mut e = Event {
        id: xml.find("<EventID").and_then(|i| between(&xml[i..], ">", "<")).and_then(|t| t.parse().ok()).unwrap_or(0),
        time: between(xml, "SystemTime='", "'").or(between(xml, "SystemTime=\"", "\"")).map_or(0, seconds),
        data: Vec::new(),
    };
    let mut rest = xml;
    while let Some(i) = rest.find("<Data") {
        rest = &rest[i + 5..];
        let Some(end) = rest.find('>') else { break };
        let (tag, body) = (&rest[..end], &rest[end + 1..]);
        let name = between(tag, "Name='", "'").or(between(tag, "Name=\"", "\"")).unwrap_or("").to_string();
        if tag.ends_with('/') {
            e.data.push((name, String::new()));
            continue;
        }
        let text = body.split("</Data>").next().unwrap_or("");
        e.data.push((name, text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")));
        rest = body;
    }
    e
}

/// "2026-12-11T17:34:34.1234567Z"
fn seconds(t: &str) -> u64 {
    let n: Vec<i64> = t.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect();
    if n.len() < 6 {
        return 0;
    }
    let (y, m) = if n[1] <= 2 { (n[0] - 1, n[1] + 9) } else { (n[0], n[1] - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + n[2] - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    (days * 86400 + n[3] * 3600 + n[4] * 60 + n[5]).max(0) as u64
}

struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}

/// Newest first. None if the log cannot be read at all.
fn ask(channel: &str, who: &str, more: &str, most: usize) -> Option<Vec<Event>> {
    let q = format!("*[System[Provider[@Name='{who}'] and {more} TimeCreated[timediff(@SystemTime) <= {}]]]", DAYS * 86_400_000);
    let mut out = Vec::new();
    unsafe {
        // 1: a channel of this PC, 0x200: newest first.
        let r = Handle(EvtQuery(None, &HSTRING::from(channel), &HSTRING::from(q), 0x201).ok()?);
        let mut buf = vec![0u16; 16 * 1024];
        while out.len() < most {
            let (mut h, mut n) = ([0isize; 32], 0u32);
            if EvtNext(r.0, &mut h, 2000, 0, &mut n).is_err() || n == 0 {
                break;
            }
            for e in h.iter().take(n as usize) {
                let e = Handle(EVT_HANDLE(*e));
                let (mut used, mut props) = (0u32, 0u32);
                // 1: as XML. Longer ones than the buffer are of no interest.
                if EvtRender(None, e.0, 1, (buf.len() * 2) as u32, Some(buf.as_mut_ptr().cast()), &mut used, &mut props).is_ok() {
                    out.push(parse(&wide(&buf[..(used as usize / 2).min(buf.len())])));
                }
            }
        }
    }
    Some(out)
}

fn add(list: &mut Vec<Fault>, kind: Kind, what: String, time: u64) {
    match list.iter_mut().find(|f| f.kind == kind && f.what == what) {
        Some(f) => {
            f.count += 1;
            f.last = f.last.max(time);
        }
        None => list.push(Fault { kind, what, count: 1, last: time }),
    }
}

/// `drives`: number and name of those connected now.
pub fn read(drives: &[(u32, String)]) -> Trouble {
    let bad = "(Level=1 or Level=2 or Level=3) and";
    let Some(power) = ask("System", "Microsoft-Windows-Kernel-Power", "(EventID=41) and", 50) else { return Trouble::default() };
    let blue = ask("System", "Microsoft-Windows-WER-SystemErrorReporting", "(EventID=1001) and", 50).unwrap_or_default();
    let disk = ask("System", "disk", bad, 2000).unwrap_or_default();
    let whea = ask("System", "Microsoft-Windows-WHEA-Logger", bad, 500).unwrap_or_default();
    let crash = ask("Application", "Application Error", "(EventID=1000) and", 500).unwrap_or_default();
    let hang = ask("Application", "Application Hang", "(EventID=1002) and", 500).unwrap_or_default();
    let update = ask("System", "Microsoft-Windows-WindowsUpdateClient", "(EventID=19) and", 1).unwrap_or_default();
    let seen = ask("Microsoft-Windows-Partition/Diagnostic", "Microsoft-Windows-Partition", "(EventID=1006) and", 2000).unwrap_or_default();
    let mut t = judge(&power, &blue, &disk, &whea, &[crash, hang].concat(), |e| owner(e, &seen, drives));
    t.updated = update.first().map_or(0, |e| e.time);
    t
}

/// The name of the drive that an error is about, if it is connected now.
///
/// The log of errors has only the number of the drive, and Windows gives the numbers anew at each start.
/// `seen`, newest first, tells which drive got which number, and when.
fn owner(e: &Event, seen: &[Event], drives: &[(u32, String)]) -> String {
    let Some(number) = between(e.first(), "Harddisk", "\\").and_then(|n| n.parse::<u32>().ok()) else { return String::new() };
    let who = |number: u32, time: u64| {
        let number = number.to_string();
        seen.iter().find(|s| s.time <= time && s.get("DiskNumber") == number).map(|s| (s.get("Model"), s.get("SerialNumber")))
    };
    // Nobody knows whose number it was: better no name than the wrong one.
    let Some(then) = who(number, e.time) else { return String::new() };
    drives.iter().find(|d| who(d.0, u64::MAX) == Some(then)).map_or(String::new(), |d| d.1.clone())
}

fn judge(power: &[Event], blue: &[Event], disk: &[Event], whea: &[Event], programs: &[Event], owner: impl Fn(&Event) -> String) -> Trouble {
    let mut l = Vec::new();
    for e in blue {
        // "0x0000009f (0x0000000000000003, …)"
        let code = e.data.iter().map(|d| d.1.as_str()).find(|v| v.starts_with("0x")).and_then(|v| u32::from_str_radix(v[2..].split(|c: char| !c.is_ascii_hexdigit()).next()?, 16).ok()).unwrap_or(0);
        add(&mut l, Kind::BlueScreen, format!("0x{code:X}"), e.time);
    }
    for e in power {
        let num = |n: &str| e.get(n).trim_start_matches("0x").parse::<u64>().unwrap_or(0);
        if num("BugcheckCode") != 0 {
            // Usually told above already; the log of the blue screen may be missing.
            if blue.is_empty() {
                add(&mut l, Kind::BlueScreen, format!("0x{:X}", num("BugcheckCode")), e.time);
            }
        } else {
            add(&mut l, if num("PowerButtonTimestamp") != 0 { Kind::Button } else { Kind::PowerLoss }, String::new(), e.time);
        }
    }
    for e in disk {
        let kind = match e.id { 52 => Kind::DiskFailing, 7 => Kind::DiskBad, _ => Kind::DiskSlow };
        add(&mut l, kind, owner(e), e.time);
    }
    for e in whea {
        add(&mut l, Kind::Hardware, String::new(), e.time);
    }
    let mut p = Vec::new();
    for e in programs {
        add(&mut p, Kind::Program, e.first().to_string(), e.time);
    }
    // Windows' own word for "no program".
    p.retain(|f| !f.what.is_empty() && f.what != "bad_module_info");
    p.sort_by_key(|f| std::cmp::Reverse((f.count, f.last)));
    p.truncate(8);
    l.extend(p);
    Trouble { read: true, list: l, updated: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POWER: &str = "<Event xmlns='http://x'><System><Provider Name='Microsoft-Windows-Kernel-Power'/><EventID>41</EventID><TimeCreated SystemTime='2026-12-11T17:34:34.1234567Z'/></System><EventData><Data Name='BugcheckCode'>0</Data><Data Name='PowerButtonTimestamp'>0</Data></EventData></Event>";

    #[test]
    fn entries_are_understood() {
        let e = parse(POWER);
        assert_eq!((e.id, e.time, e.get("BugcheckCode")), (41, 1_797_010_474, "0"));
        let d = parse("<Event><System><EventID Qualifiers='32772'>153</EventID><TimeCreated SystemTime=\"2026-12-03T19:30:41Z\"/></System><EventData><Data>\\Device\\Harddisk7\\DR13</Data><Data>a &amp; b</Data><Data/></EventData></Event>");
        assert_eq!((d.id, d.first(), d.data[1].1.as_str(), d.data.len()), (153, "\\Device\\Harddisk7\\DR13", "a & b", 3));
        for cut in 0..POWER.len() {
            parse(&POWER[..cut]);
        }
    }

    #[test]
    fn faults_are_counted_and_named() {
        let ev = |id, time, d: &[(&str, &str)]| Event { id, time, data: d.iter().map(|x| (x.0.into(), x.1.into())).collect() };
        let t = judge(
            &[ev(41, 9, &[("BugcheckCode", "0"), ("PowerButtonTimestamp", "0")]), ev(41, 5, &[("BugcheckCode", "0"), ("PowerButtonTimestamp", "0")]), ev(41, 6, &[("BugcheckCode", "0"), ("PowerButtonTimestamp", "1336")]), ev(41, 7, &[("BugcheckCode", "159")])],
            &[ev(1001, 7, &[("param1", "0x0000009f (0x03, 0x1)")])],
            &[ev(7, 3, &[("", "D0")]), ev(153, 4, &[("", "D7")]), ev(153, 8, &[("", "D7")])],
            &[],
            &[ev(1000, 1, &[("", "a.exe")]), ev(1002, 2, &[("", "a.exe")]), ev(1000, 2, &[("", "b.exe")])],
            |e| if e.first() == "D0" { "Samsung".into() } else { String::new() },
        );
        let has = |k, w: &str| t.list.iter().find(|f| f.kind == k && f.what == w).map(|f| (f.count, f.last));
        assert_eq!(has(Kind::PowerLoss, ""), Some((2, 9)));
        assert_eq!(has(Kind::Button, ""), Some((1, 6)));
        assert_eq!(has(Kind::BlueScreen, "0x9F"), Some((1, 7)), "one blue screen, not two");
        assert_eq!(has(Kind::DiskBad, "Samsung"), Some((1, 3)));
        assert_eq!(has(Kind::DiskSlow, ""), Some((2, 8)), "a drive that is not here now has no name");
        assert_eq!(has(Kind::Program, "a.exe"), Some((2, 2)));
    }

    #[test]
    fn an_error_stays_with_its_drive_when_the_numbers_change() {
        let seen = |time, number: &str, model: &str| Event { id: 1006, time, data: [("DiskNumber", number), ("Model", model), ("SerialNumber", "1")].map(|d| (d.0.into(), d.1.into())).to_vec() };
        let error = |time, path: &str| Event { id: 7, time, data: vec![(String::new(), path.into())] };
        // At 100 the old drive was number 1. At 200 it was gone and the good one got its number; the backup moved from 2 to 0.
        let log = [seen(200, "1", "Good"), seen(200, "0", "Backup"), seen(100, "2", "Backup"), seen(100, "1", "Old"), seen(100, "0", "Good")];
        let now = [(0, "Backup".to_string()), (1, "Good".to_string())];
        assert_eq!(owner(&error(150, r"\Device\Harddisk1\DR1"), &log, &now), "", "the old drive is not here");
        assert_eq!(owner(&error(150, r"\Device\Harddisk2\DR2"), &log, &now), "Backup");
        assert_eq!(owner(&error(250, r"\Device\Harddisk1\DR1"), &log, &now), "Good");
        assert_eq!(owner(&error(50, r"\Device\Harddisk1\DR1"), &log, &now), "", "older than what is known");
        assert_eq!(owner(&error(250, "what"), &log, &now), "");
    }
}
