//! What the board itself says about the PC (SMBIOS): board, BIOS, memory sticks.

use windows::Win32::System::SystemInformation::{FIRMWARE_TABLE_PROVIDER, GetSystemFirmwareTable};

use super::{Board, Stick};

#[derive(Default, Debug)]
pub struct Tables {
    pub board: Board,
    pub sticks: Vec<Stick>,
    /// Largest memory the board says it takes, in MiB.
    pub max_mib: u64,
    pub socket: String,
}

pub fn read() -> Tables {
    let rsmb = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
    unsafe {
        let n = GetSystemFirmwareTable(rsmb, 0, None);
        let mut b = vec![0u8; n as usize];
        let got = GetSystemFirmwareTable(rsmb, 0, Some(&mut b)) as usize;
        // Eight bytes of Windows' own come before the tables.
        parse(b.get(8..got.min(b.len())).unwrap_or(&[]))
    }
}

/// Words that boards write when nobody filled the field in.
fn clean(s: &str) -> String {
    let t = s.trim();
    let low = t.to_lowercase();
    let empty = ["to be filled by o.e.m.", "default string", "not specified", "unknown", "none", "system manufacturer", "system product name", "x.x", "no dimm", "undefined", "n/a"];
    if empty.contains(&low.as_str()) || t.chars().all(|c| c == '0' || c == ' ' || c == 'F') { String::new() } else { t.to_string() }
}

pub fn parse(mut b: &[u8]) -> Tables {
    let mut t = Tables::default();
    while b.len() >= 4 {
        let (kind, len) = (b[0], b[1] as usize);
        if len < 4 || len > b.len() {
            break;
        }
        let d = &b[..len];
        // The words of an entry follow it and end with two zero bytes.
        let mut end = len;
        while end + 1 < b.len() && (b[end] != 0 || b[end + 1] != 0) {
            end += 1;
        }
        let words: Vec<String> = b[len..end.min(b.len())].split(|c| *c == 0).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        let byte = |i: usize| d.get(i).copied().unwrap_or(0);
        let word = |i: usize| u16::from_le_bytes([byte(i), byte(i + 1)]);
        let dword = |i: usize| u32::from_le_bytes([byte(i), byte(i + 1), byte(i + 2), byte(i + 3)]);
        let text = |i: usize| match byte(i) {
            0 => String::new(),
            n => words.get(n as usize - 1).map(|w| clean(w)).unwrap_or_default(),
        };
        match kind {
            0 => {
                t.board.bios_maker = text(4);
                t.board.bios = text(5);
                t.board.bios_date = text(8);
            }
            1 => {
                t.board.system = [text(4), text(5)].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
                t.board.system_serial = text(7);
            }
            2 if t.board.name.is_empty() => {
                t.board.maker = text(4);
                t.board.name = text(5);
                t.board.serial = text(7);
            }
            3 => t.board.laptop |= matches!(byte(5) & 0x7f, 8..=10 | 14 | 30..=32),
            4 if t.socket.is_empty() => t.socket = text(4),
            // Only the array that holds the main memory.
            16 if byte(5) == 3 => {
                let kib = dword(7) as u64;
                let mib = if kib == 0x8000_0000 { u64::from_le_bytes(std::array::from_fn(|i| byte(15 + i))) >> 20 } else { kib >> 10 };
                t.max_mib += mib;
            }
            17 => {
                let mib = match word(12) {
                    0 | 0xffff => 0,
                    0x7fff => dword(28) as u64 & 0x7fff_ffff,
                    n if n & 0x8000 != 0 => (n as u64 & 0x7fff) >> 10,
                    n => n as u64,
                };
                let speed = |short: usize, long: usize| match word(short) {
                    0xffff => dword(long),
                    n => n as u32,
                };
                t.sticks.push(Stick {
                    slot: text(16),
                    bank: text(17),
                    mib,
                    kind: match byte(18) { 24 => "DDR3", 26 => "DDR4", 27 => "LPDDR", 28 => "LPDDR2", 29 => "LPDDR3", 30 => "LPDDR4", 34 => "DDR5", 35 => "LPDDR5", 19 | 20 => "DDR2", _ => "" }.into(),
                    rated: speed(21, 84),
                    maker: text(23),
                    serial: text(24),
                    model: text(26),
                    now: speed(32, 88),
                    mv: word(38) as u32,
                });
            }
            127 => break,
            _ => {}
        }
        b = b.get(end + 2..).unwrap_or(&[]);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: u8, len: usize, set: &[(usize, &[u8])], words: &[&str]) -> Vec<u8> {
        let mut d = vec![0u8; len];
        d[0] = kind;
        d[1] = len as u8;
        for (at, v) in set {
            d[*at..*at + v.len()].copy_from_slice(v);
        }
        for w in words {
            d.extend_from_slice(w.as_bytes());
            d.push(0);
        }
        if words.is_empty() {
            d.push(0);
        }
        d.push(0);
        d
    }

    #[test]
    fn sticks_and_empty_slots() {
        let mut b = entry(16, 23, &[(5, &[3]), (7, &(128u32 << 20).to_le_bytes())], &[]);
        b.extend(entry(17, 92, &[(12, &16384u16.to_le_bytes()), (16, &[1]), (18, &[34]), (21, &6000u16.to_le_bytes()), (23, &[2]), (26, &[3]), (32, &4800u16.to_le_bytes())], &["DIMM 1", "Kingston", "KF560C40-16 "]));
        b.extend(entry(17, 92, &[(16, &[1])], &["DIMM 2"]));
        b.extend(entry(17, 92, &[(12, &0x7fffu16.to_le_bytes()), (28, &65536u32.to_le_bytes()), (21, &0xffffu16.to_le_bytes()), (84, &70000u32.to_le_bytes())], &[]));
        let t = parse(&b);
        assert_eq!(t.max_mib, 128 << 10);
        assert_eq!(t.sticks.len(), 3);
        let s = &t.sticks[0];
        assert_eq!((s.mib, s.kind.as_str(), s.rated, s.now, s.model.as_str()), (16384, "DDR5", 6000, 4800, "KF560C40-16"));
        assert_eq!(t.sticks[1].mib, 0, "an empty slot");
        assert_eq!((t.sticks[2].mib, t.sticks[2].rated), (65536, 70000), "very large and very fast sticks");
    }

    #[test]
    fn empty_words_and_broken_tables() {
        let t = parse(&entry(2, 15, &[(4, &[1]), (5, &[2]), (7, &[3])], &["Gigabyte", "B760", "Default string"]));
        assert_eq!((t.board.maker.as_str(), t.board.name.as_str(), t.board.serial.as_str()), ("Gigabyte", "B760", ""));
        for cut in 0..40 {
            let b = entry(17, 34, &[(12, &[0xff, 0x7f]), (16, &[9])], &["x"]);
            parse(&b[..cut.min(b.len())]);
        }
        parse(&[17, 255, 0, 0, 1]);
        parse(&[17, 0, 0, 0, 0, 0]);
    }
}
