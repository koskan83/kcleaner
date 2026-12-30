//! Smaller readings: safety of Windows, battery wear, how fast cards are connected.

use std::ffi::c_void;

use serde::{Deserialize, Serialize};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{CloseHandle, DEVPROPKEY, GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::core::{GUID, HSTRING, PCSTR, PCWSTR, w};

use super::wide;

// ------------------------------------------------------------------- safety

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Safety {
    pub antivirus: Option<bool>,
    pub firewall: Option<bool>,
    pub updates: Option<bool>,
    /// 0: none.
    pub tpm: Option<u32>,
    /// The drive Windows is on.
    pub encrypted: Option<bool>,
    pub genuine: Option<bool>,
}

/// These libraries are missing on some editions, so they are looked for.
unsafe fn find(dll: &str, name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe {
        let lib = LoadLibraryExW(&HSTRING::from(dll), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        GetProcAddress(lib, PCSTR(name.as_ptr()))
    }
}

pub fn safety() -> Safety {
    unsafe {
        type Health = unsafe extern "system" fn(u32, *mut i32) -> i32;
        let health = find("wscapi.dll", b"WscGetSecurityProviderHealth\0").map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Health>(f));
        let well = |what: u32| {
            let mut v = -1;
            // 0 good, 1 not watched, 2 poor, 3 put off.
            (health?(what, &mut v) == 0 && v != 1).then_some(v == 0)
        };
        type Tpm = unsafe extern "system" fn(u32, *mut [u32; 4]) -> u32;
        let tpm = find("tbs.dll", b"Tbsi_GetDeviceInfo\0").map(|f| {
            let f = std::mem::transmute::<unsafe extern "system" fn() -> isize, Tpm>(f);
            let mut i = [0u32; 4];
            if f(16, &mut i) == 0 { i[1] } else { 0 }
        });
        type Genuine = unsafe extern "system" fn(*const GUID, *mut i32, *mut c_void) -> i32;
        let genuine = find("slwga.dll", b"SLIsGenuineLocal\0").and_then(|f| {
            let f = std::mem::transmute::<unsafe extern "system" fn() -> isize, Genuine>(f);
            let windows = GUID::from_u128(0x55c92734_d682_4d71_983e_d6ec3f16059f);
            let mut s = -1;
            (f(&windows, &mut s, std::ptr::null_mut()) == 0).then_some(s == 0)
        });
        Safety { antivirus: well(4), firewall: well(1), updates: well(2), tpm, encrypted: encrypted(), genuine }
    }
}

fn encrypted() -> Option<bool> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let ask = || {
            let drive = std::env::var("SystemDrive").unwrap_or("C:".into()) + "\\";
            let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(drive), None).ok()?;
            let mut key = Default::default();
            PSGetPropertyKeyFromName(w!("System.Volume.BitLockerProtection"), &mut key).ok()?;
            // 1 on, 2 off, 3 being encrypted, 4 being decrypted, 5 paused, 6 locked.
            match item.GetInt32(&key).ok()? { 1 | 3 | 5 | 6 => Some(true), 2 | 4 => Some(false), _ => None }
        };
        let r = ask();
        if com.is_ok() {
            CoUninitialize();
        }
        r
    }
}

// ------------------------------------------------------------------ battery

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wear {
    /// In thousandths of a watt-hour.
    pub new: u32,
    pub now: u32,
    pub cycles: u32,
}

impl Wear {
    pub fn percent(&self) -> Option<f32> {
        (self.new > 0 && self.now > 0).then(|| (self.now as f32 / self.new as f32 * 100.0).min(100.0))
    }
}

fn wear_of(b: &[u8]) -> Option<Wear> {
    let n = |i: usize| b.get(i..i + 4).map(|v| u32::from_le_bytes(v.try_into().unwrap()));
    // All ones: the battery does not say.
    let known = |v: Option<u32>| v.filter(|v| *v != u32::MAX).unwrap_or(0);
    let w = Wear { new: known(n(12)), now: known(n(16)), cycles: known(n(32)) };
    // 0x40000000: only relative numbers, still good for a percentage.
    (w.new > 0).then_some(w)
}

pub fn batteries() -> Vec<Wear> {
    let mut out = Vec::new();
    let class = GUID::from_u128(0x72631e54_78a4_11d0_bcf7_00aa00b7b32a);
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(Some(&class), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else { return out };
        for i in 0..8 {
            let mut face = SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(set, None, &class, i, &mut face).is_err() {
                break;
            }
            let mut b = [0u32; 300];
            // The size of the fixed part, as this call wants it.
            b[0] = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &face, Some(b.as_mut_ptr().cast()), 1200, None, None).is_err() {
                continue;
            }
            let path = PCWSTR(b.as_ptr().cast::<u16>().add(2));
            let Ok(h) = CreateFileW(path, GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) else { continue };
            let (zero, mut tag, mut n) = (0u32, 0u32, 0u32);
            if DeviceIoControl(h, 0x294040, Some((&raw const zero).cast()), 4, Some((&raw mut tag).cast()), 4, Some(&mut n), None).is_ok() && tag != 0 {
                let q = [tag, 0, 0];
                let mut o = [0u8; 36];
                if DeviceIoControl(h, 0x294044, Some(q.as_ptr().cast()), 12, Some(o.as_mut_ptr().cast()), 36, Some(&mut n), None).is_ok() {
                    out.extend(wear_of(&o));
                }
            }
            let _ = CloseHandle(h);
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    out
}

// -------------------------------------------------------------- connections

/// How a card talks to the board: lanes and generation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    pub name: String,
    pub graphics: bool,
    pub lanes: u32,
    pub lanes_max: u32,
    pub speed: u32,
    pub speed_max: u32,
}

impl Link {
    pub fn slow(&self) -> bool {
        // A resting graphics card slows its connection down on purpose.
        self.lanes < self.lanes_max || (!self.graphics && self.speed < self.speed_max)
    }
}

pub fn links() -> Vec<Link> {
    let mut out: Vec<Link> = Vec::new();
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(None, w!("PCI"), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) else { return out };
        for i in 0.. {
            let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(set, i, &mut info).is_err() {
                break;
            }
            let text = |what| {
                let mut b = [0u8; 512];
                let _ = SetupDiGetDeviceRegistryPropertyW(set, &info, what, None, Some(&mut b), None);
                wide(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
            };
            let class = text(SPDRP_CLASS);
            let name = Some(text(SPDRP_FRIENDLYNAME)).filter(|n| !n.is_empty()).unwrap_or_else(|| text(SPDRP_DEVICEDESC));
            let nvme = class == "SCSIAdapter" && (name.contains("NVM") || text(SPDRP_SERVICE).to_lowercase().contains("nvme"));
            if class != "Display" && !nvme {
                continue;
            }
            let num = |pid| {
                let key = DEVPROPKEY { fmtid: GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62), pid };
                let (mut b, mut t) = ([0u8; 4], Default::default());
                SetupDiGetDevicePropertyW(set, &info, &key, &mut t, Some(&mut b), None, 0).is_ok().then(|| u32::from_le_bytes(b)).unwrap_or(0)
            };
            let l = Link { name: if nvme { "NVMe".into() } else { name }, graphics: !nvme, speed: num(9), lanes: num(10), speed_max: num(11), lanes_max: num(12) };
            // Graphics inside the processor have no such connection.
            if l.lanes > 0 && l.lanes_max > 0 {
                out.push(l);
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    let many = out.iter().filter(|l| !l.graphics).count() > 1;
    let mut n = 0;
    for l in out.iter_mut().filter(|l| !l.graphics) {
        n += 1;
        if many {
            l.name = format!("NVMe {n}");
        }
    }
    out.sort_by_key(|l| !l.graphics);
    out
}

// ------------------------------------------------------------------- intel

/// Intel's 13th and 14th generation desktop processors that can wear out
/// early without the corrected microcode (0x12F or later).
pub fn raptor(family: &str, name: &str) -> bool {
    let n = name.to_uppercase();
    let gen_ok = |p: &str| ["13", "14"].iter().any(|g| n.contains(&format!("{p}-{g}")));
    let desk = !["H", "HX", "U", "P", "T"].iter().any(|e| n.split_whitespace().any(|w| w.starts_with('I') && w.ends_with(e)));
    (family.contains("Model 183 ") || family.contains("Model 191 ")) && desk && (gen_ok("I7") || gen_ok("I9") || n.contains("I5-13600K") || n.contains("I5-14600K"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_answer() {
        let mut b = [0u8; 36];
        b[12..16].copy_from_slice(&50_000u32.to_le_bytes());
        b[16..20].copy_from_slice(&40_000u32.to_le_bytes());
        b[32..36].copy_from_slice(&312u32.to_le_bytes());
        let w = wear_of(&b).unwrap();
        assert_eq!((w.percent(), w.cycles), (Some(80.0), 312));
        b[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(wear_of(&b).unwrap().percent(), None);
        assert_eq!(wear_of(&[0; 36]), None);
        assert_eq!(wear_of(&[1; 5]), None);
    }

    #[test]
    fn slow_connections() {
        let l = |graphics, lanes, speed| Link { graphics, lanes, lanes_max: 16, speed, speed_max: 4, ..Default::default() };
        assert!(!l(true, 16, 1).slow(), "a resting graphics card");
        assert!(l(true, 8, 4).slow() && l(false, 16, 3).slow() && !l(false, 16, 4).slow());
    }

    #[test]
    fn which_intel_processors() {
        let f = "Intel64 Family 6 Model 183 Stepping 1";
        for (n, y) in [("Intel Core i7-14700", true), ("Intel Core i9-13900K", true), ("Intel Core i5-13600K", true), ("Intel Core i5-13400", false), ("Intel Core i9-13980HX", false), ("Intel Core i7-14700T", false)] {
            assert_eq!(raptor(f, n), y, "{n}");
        }
        assert!(!raptor("Intel64 Family 6 Model 151 Stepping 2", "Intel Core i7-12700"));
    }
}
