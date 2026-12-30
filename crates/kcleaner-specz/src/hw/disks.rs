//! Drives: names, sizes, temperature and health. Everything is only read.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetLogicalDrives, GetVolumeInformationW, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::{HSTRING, PCWSTR};

use super::{Disk, Volume, wide};

const QUERY: u32 = 0x2D1400;
const GEOMETRY: u32 = 0x700A0;
const NUMBER: u32 = 0x2D1080;
const SMART_READ: u32 = 0x7C088;

struct Dev(HANDLE);

impl Drop for Dev {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Dev {
    /// `access` 0 needs no rights: enough for names, sizes and NVMe.
    fn open(path: &str, access: u32) -> Option<Dev> {
        unsafe { CreateFileW(&HSTRING::from(path), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok().map(Dev) }
    }
    fn ask(&self, code: u32, input: &[u8], room: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; room];
        let mut n = 0u32;
        let i = (!input.is_empty()).then_some(input.as_ptr() as *const c_void);
        unsafe { DeviceIoControl(self.0, code, i, input.len() as u32, Some(out.as_mut_ptr().cast()), room as u32, Some(&mut n), None).ok()? };
        out.truncate(n as usize);
        Some(out)
    }
    fn property(&self, id: u32, room: usize) -> Option<Vec<u8>> {
        let mut q = [0u8; 12];
        q[..4].copy_from_slice(&id.to_le_bytes());
        self.ask(QUERY, &q, room)
    }
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map_or(0, |v| u32::from_le_bytes(v.try_into().unwrap()))
}

fn i16_at(b: &[u8], i: usize) -> i16 {
    b.get(i..i + 2).map_or(0, |v| i16::from_le_bytes(v.try_into().unwrap()))
}

/// NVMe counts in 128 bits; nothing real needs more than 64.
fn big(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 8).map_or(0, |v| u64::from_le_bytes(v.try_into().unwrap()))
}

fn sane(t: i32) -> Option<i32> {
    (1..=125).contains(&t).then_some(t)
}

pub fn list() -> Vec<Disk> {
    let mut out: Vec<Disk> = (0..32).filter_map(one).collect();
    for v in volumes() {
        if let Some(d) = out.iter_mut().find(|d| Some(d.index) == v.1) {
            d.volumes.push(v.0);
        }
    }
    out
}

fn one(index: u32) -> Option<Disk> {
    let path = format!(r"\\.\PhysicalDrive{index}");
    let dev = Dev::open(&path, 0)?;
    let mut d = Disk { index, ..Default::default() };
    if let Some(b) = dev.property(0, 1024) {
        let text = |at: usize| {
            let o = u32_at(&b, at) as usize;
            if o == 0 || o >= b.len() { return String::new() }
            let end = b[o..].iter().position(|c| *c == 0).map_or(b.len(), |n| o + n);
            String::from_utf8_lossy(&b[o..end]).trim().to_string()
        };
        d.removable = b.get(10).copied().unwrap_or(0) != 0;
        d.name = [text(12), text(16)].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
        d.firmware = text(20);
        d.serial = text(24);
        d.bus = match u32_at(&b, 28) { 3 | 11 => "SATA", 7 => "USB", 8 => "RAID", 10 => "SAS", 12 => "SD", 17 => "NVMe", 15 | 14 => "Virtual", _ => "" }.into();
    }
    d.bytes = dev.ask(GEOMETRY, &[], 256).map_or(0, |b| big(&b, 24));
    if d.bytes == 0 {
        return None; // An empty card reader.
    }
    // Byte 8: does the head have to move? Older drives do not answer; those
    // that do not know TRIM (question 8) either are hard disks.
    let yes = |what| dev.property(what, 16).and_then(|b| b.get(8).copied()).map(|v| v != 0);
    d.hdd = d.bus != "USB" && d.bus != "NVMe" && yes(7).unwrap_or_else(|| !yes(8).unwrap_or(false));
    fill_live(&dev, &path, &mut d);
    Some(d)
}

/// Temperature and health; also called again while the window is open.
fn fill_live(dev: &Dev, path: &str, d: &mut Disk) {
    if let Some(b) = dev.property(52, 512)
        && i16_at(&b, 12) > 0 {
            d.temp = sane(i16_at(&b, 26) as i32);
            d.warn_at = sane(i16_at(&b, 10) as i32);
        }
    if d.bus == "NVMe" {
        if let Some(log) = nvme_log(dev) {
            nvme(&log, d);
        }
    } else if d.bus == "SATA"
        && let Some(admin) = Dev::open(path, 0xC000_0000)
        && let Some(b) = admin.ask(SMART_READ, &smart_question(d.index), 16 + 512) {
            smart(b.get(16..).unwrap_or(&[]), d);
        }
}

pub fn refresh(d: &mut Disk) {
    let path = format!(r"\\.\PhysicalDrive{}", d.index);
    // A sleeping hard disk is left asleep: only drives without moving parts are asked again.
    if !d.hdd && let Some(dev) = Dev::open(&path, 0) {
        fill_live(&dev, &path, d);
    }
}

fn nvme_log(dev: &Dev) -> Option<Vec<u8>> {
    let mut q = vec![0u8; 8 + 40 + 512];
    for (i, v) in [50u32, 0, 3, 2, 2, 0, 40, 512].into_iter().enumerate() {
        q[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    let b = dev.ask(QUERY, &q, q.len())?;
    b.get(48..48 + 512).map(|l| l.to_vec())
}

fn nvme(l: &[u8], d: &mut Disk) {
    if l.len() < 176 || l.iter().all(|b| *b == 0) {
        return;
    }
    d.temp = d.temp.or_else(|| sane(i16_at(l, 1) as i32 - 273));
    d.life = Some(100u8.saturating_sub(l[5]));
    d.written = Some(big(l, 48).saturating_mul(512_000));
    d.cycles = Some(big(l, 112));
    d.hours = Some(big(l, 128));
    d.errors = Some(big(l, 160));
    // Temperature alone (bit 1) is shown as a temperature, not as a failing drive.
    d.failing = l[0] & !2 != 0;
}

fn smart_question(index: u32) -> Vec<u8> {
    let mut q = vec![0u8; 33];
    q[..4].copy_from_slice(&512u32.to_le_bytes());
    // "Read the health table"; it changes nothing on the drive.
    q[4..11].copy_from_slice(&[0xD0, 1, 1, 0x4F, 0xC2, 0xA0, 0xB0]);
    q[12] = index as u8;
    q
}

fn smart(t: &[u8], d: &mut Disk) {
    if t.len() < 362 {
        return;
    }
    let mut bad = 0;
    for a in t[2..362].chunks_exact(12) {
        let (id, now) = (a[0], a[3]);
        let raw = u32::from_le_bytes([a[5], a[6], a[7], a[8]]) as u64;
        match id {
            194 => d.temp = sane(a[5] as i32).or(d.temp),
            190 if d.temp.is_none() => d.temp = sane(a[5] as i32),
            9 => d.hours = Some(raw & 0xff_ffff),
            12 => d.cycles = Some(raw),
            5 | 197 | 198 => bad += raw,
            177 | 202 | 231 | 233 if !d.hdd && d.life.is_none() && (1..=100).contains(&now) => d.life = Some(now),
            _ => {}
        }
    }
    d.errors = Some(bad);
}

fn volumes() -> Vec<(Volume, Option<u32>)> {
    let bits = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| bits & (1 << i) != 0)
        .filter_map(|i| {
            let l = (b'A' + i) as char;
            let number = Dev::open(&format!(r"\\.\{l}:"), 0)?.ask(NUMBER, &[], 12).filter(|b| u32_at(b, 0) == 7).map(|b| u32_at(&b, 4));
            number?;
            let root = HSTRING::from(format!(r"{l}:\"));
            let (mut label, mut fs, mut free, mut total) = ([0u16; 64], [0u16; 32], 0u64, 0u64);
            unsafe {
                GetVolumeInformationW(PCWSTR(root.as_ptr()), Some(&mut label), None, None, None, Some(&mut fs)).ok()?;
                GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&mut total), Some(&mut free)).ok()?;
            }
            Some((Volume { letter: l.to_string(), label: wide(&label), fs: wide(&fs), total, free }, number))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvme_health_page() {
        let mut l = vec![0u8; 512];
        l[1..3].copy_from_slice(&322i16.to_le_bytes());
        l[5] = 7;
        l[48..56].copy_from_slice(&2_000_000u64.to_le_bytes());
        l[128..136].copy_from_slice(&3140u64.to_le_bytes());
        let mut d = Disk::default();
        nvme(&l, &mut d);
        assert_eq!((d.temp, d.life, d.hours, d.written, d.failing), (Some(49), Some(93), Some(3140), Some(1_024_000_000_000), false));
        l[0] = 2;
        nvme(&l, &mut d);
        assert!(!d.failing, "hot is not failing");
        l[0] = 4;
        l[5] = 130;
        nvme(&l, &mut d);
        assert!(d.failing && d.life == Some(0));
        nvme(&[0; 512], &mut Disk::default());
        nvme(&[], &mut d);
    }

    #[test]
    fn sata_health_table() {
        let mut t = vec![0u8; 512];
        for (i, (id, now, raw)) in [(9u8, 90u8, 20_000u32), (194, 60, 36 | (18 << 16)), (5, 100, 3), (197, 100, 1), (231, 88, 0)].into_iter().enumerate() {
            let a = &mut t[2 + i * 12..14 + i * 12];
            a[0] = id;
            a[3] = now;
            a[5..9].copy_from_slice(&raw.to_le_bytes());
        }
        let mut d = Disk::default();
        smart(&t, &mut d);
        assert_eq!((d.temp, d.hours, d.errors, d.life), (Some(36), Some(20_000), Some(4), Some(88)));
        let mut h = Disk { hdd: true, ..Default::default() };
        smart(&t, &mut h);
        assert_eq!(h.life, None, "a hard disk has no wear level");
        smart(&t[..100], &mut Disk::default());
    }
}
