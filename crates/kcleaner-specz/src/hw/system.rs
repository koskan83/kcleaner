//! Windows, processor, memory in use, screens, network, battery.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Gdi::{DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW};
use windows::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_QWORD, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY};
use windows::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, RelationAll, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PCWSTR, w};

use super::{Battery, Cpu, Net, Os, Screen, wide};

fn reg_text(key: &str, name: &str) -> String {
    let mut b = [0u16; 512];
    let mut n = 1024u32;
    unsafe {
        if RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).is_err() {
            return String::new();
        }
    }
    wide(&b)
}

fn reg_num(key: &str, name: &str) -> Option<u64> {
    let mut v = 0u64;
    let mut n = 8u32;
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD | RRF_RT_REG_QWORD, None, Some((&raw mut v).cast()), Some(&mut n)).is_ok().then_some(v) }
}

fn reg_key(key: &str) -> bool {
    let mut h = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), None, KEY_READ, &mut h).is_ok();
        if ok {
            let _ = RegCloseKey(h);
        }
        ok
    }
}

pub fn is_admin() -> bool {
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let ok = GetTokenInformation(t, TokenElevation, Some((&raw mut e).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        ok && e.TokenIsElevated != 0
    }
}

pub fn os() -> Os {
    const K: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = reg_text(K, "CurrentBuildNumber");
    let mut name = reg_text(K, "ProductName");
    // Windows 11 still calls itself 10 here.
    if build.parse::<u32>().unwrap_or(0) >= 22000 {
        name = name.replace("Windows 10", "Windows 11");
    }
    let env = |n: &str| std::env::var(n).unwrap_or_default();
    Os {
        name,
        version: reg_text(K, "DisplayVersion"),
        build: format!("{build}.{}", reg_num(K, "UBR").unwrap_or(0)),
        installed: reg_num(K, "InstallDate").unwrap_or(0),
        up_secs: unsafe { GetTickCount64() } / 1000,
        restart: reg_key(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending") || reg_key(r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired"),
        secure_boot: reg_num(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled").map(|v| v != 0),
        computer: env("COMPUTERNAME"),
        user: env("USERNAME"),
    }
}

pub fn memory() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { if GlobalMemoryStatusEx(&mut m).is_err() { return (0, 0) } }
    (m.ullTotalPhys, m.ullTotalPhys - m.ullAvailPhys)
}

pub fn cpu() -> Cpu {
    const K: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
    let mut c = Cpu { name: tidy_cpu(&reg_text(K, "ProcessorNameString")), base_mhz: reg_num(K, "~MHz").unwrap_or(0) as u32, family: reg_text(K, "Identifier"), microcode: microcode(K), ..Default::default() };
    unsafe {
        let mut n = 0u32;
        let _ = GetLogicalProcessorInformationEx(RelationAll, None, &mut n);
        // In 8-byte units, because the entries hold 64-bit numbers.
        let mut b = vec![0u64; (n as usize).div_ceil(8)];
        if GetLogicalProcessorInformationEx(RelationAll, Some(b.as_mut_ptr().cast()), &mut n).is_ok() {
            let start = b.as_ptr().cast::<u8>();
            let mut at = 0usize;
            let mut classes = Vec::new();
            while at + 8 <= n as usize {
                let e = &*start.add(at).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
                match e.Relationship.0 {
                    0 => {
                        let p = &e.Anonymous.Processor;
                        c.cores += 1;
                        classes.push(p.EfficiencyClass);
                        c.threads += p.GroupMask[0].Mask.count_ones();
                    }
                    2 => {
                        let k = &e.Anonymous.Cache;
                        match k.Level {
                            2 => c.l2 += k.CacheSize as u64,
                            3 => c.l3 += k.CacheSize as u64,
                            _ => {}
                        }
                    }
                    _ => {}
                }
                if e.Size == 0 {
                    break;
                }
                at += e.Size as usize;
            }
            let top = classes.iter().max().copied().unwrap_or(0);
            if classes.iter().any(|x| *x != top) {
                c.fast = classes.iter().filter(|x| **x == top).count() as u32;
            }
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::is_x86_feature_detected as has;
        for (n, y) in [("SSE4.2", has!("sse4.2")), ("AVX", has!("avx")), ("AVX2", has!("avx2")), ("AVX-512", has!("avx512f")), ("AES", has!("aes")), ("SHA", has!("sha"))] {
            if y {
                c.features.push(n.into());
            }
        }
    }
    c
}

fn microcode(key: &str) -> u32 {
    let (mut b, mut n) = ([0u8; 8], 8u32);
    unsafe {
        if RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), w!("Update Revision"), RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).is_err() {
            return 0;
        }
    }
    // Four bytes, or eight with the number in the second half.
    let at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    if n == 8 && at(4) != 0 { at(4) } else { at(0) }
}

pub fn tidy_cpu(s: &str) -> String {
    let mut t = s.replace("(R)", "").replace("(TM)", "").replace("(tm)", "").replace(" CPU", "").replace(" Processor", "");
    if let Some(i) = t.find(" @ ") {
        t.truncate(i);
    }
    // "AMD Ryzen 7 5800X 8-Core"
    let words: Vec<&str> = t.split_whitespace().filter(|w| !w.ends_with("-Core")).collect();
    words.join(" ")
}

pub fn screens() -> Vec<Screen> {
    let mut out = Vec::new();
    unsafe {
        for i in 0..32 {
            let mut a = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(PCWSTR::null(), i, &mut a, 0).as_bool() {
                break;
            }
            // 1: part of the desktop, 4: the main one.
            if a.StateFlags.0 & 1 == 0 {
                continue;
            }
            let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if !EnumDisplaySettingsW(PCWSTR(a.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut m).as_bool() {
                continue;
            }
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let _ = EnumDisplayDevicesW(PCWSTR(a.DeviceName.as_ptr()), 0, &mut d, 0);
            out.push(Screen { name: wide(&d.DeviceString), w: m.dmPelsWidth, h: m.dmPelsHeight, hz: m.dmDisplayFrequency, main: a.StateFlags.0 & 4 != 0 });
        }
    }
    out.sort_by_key(|s| !s.main);
    out
}

unsafe fn address(a: &SOCKET_ADDRESS) -> Option<String> {
    unsafe {
        let s = a.lpSockaddr.as_ref()?;
        match s.sa_family {
            AF_INET => Some(std::net::Ipv4Addr::from((*a.lpSockaddr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr.to_ne_bytes()).to_string()),
            AF_INET6 => Some(std::net::Ipv6Addr::from((*a.lpSockaddr.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte).to_string()),
            _ => None,
        }
    }
}

pub fn nets() -> Vec<Net> {
    let mut out = Vec::new();
    unsafe {
        let mut n = 32 * 1024u32;
        let mut b: Vec<u64> = Vec::new();
        for _ in 0..4 {
            b = vec![0u64; (n as usize).div_ceil(8)];
            // 111: more room is needed; `n` says how much.
            match GetAdaptersAddresses(AF_UNSPEC.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(b.as_mut_ptr().cast()), &mut n) {
                0 => break,
                111 => b.clear(),
                _ => return out,
            }
        }
        if b.is_empty() {
            return out;
        }
        let mut p = b.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while let Some(a) = p.as_ref() {
            p = a.Next;
            // 6: cable, 71: Wi-Fi.
            if !matches!(a.IfType, 6 | 71) {
                continue;
            }
            let mut m = Net { name: a.FriendlyName.to_string().unwrap_or_default(), what: a.Description.to_string().unwrap_or_default(), wifi: a.IfType == 71, up: a.OperStatus.0 == 1, bits: if a.OperStatus.0 == 1 && a.ReceiveLinkSpeed != u64::MAX { a.ReceiveLinkSpeed } else { 0 }, index: a.Anonymous1.Anonymous.IfIndex, ..Default::default() };
            m.mac = a.PhysicalAddress[..(a.PhysicalAddressLength as usize).min(8)].iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join("-");
            let low = m.what.to_lowercase();
            m.real = !m.mac.is_empty() && !["virtual", "vpn", "tap-", "tailscale", "wireguard", "hyper-v", "bluetooth", "loopback", "vmware", "wintun"].iter().any(|w| low.contains(w));
            let mut u = a.FirstUnicastAddress;
            while let Some(x) = u.as_ref() {
                m.ip.extend(address(&x.Address));
                u = x.Next;
            }
            let mut g = a.FirstGatewayAddress;
            while let Some(x) = g.as_ref() {
                m.gateway.extend(address(&x.Address));
                g = x.Next;
            }
            let mut d = a.FirstDnsServerAddress;
            while let Some(x) = d.as_ref() {
                m.dns.extend(address(&x.Address));
                d = x.Next;
            }
            out.push(m);
        }
    }
    out.sort_by_key(|n| (!n.real, !n.up, n.gateway.is_empty()));
    out
}

pub fn battery() -> Option<Battery> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    // 128: there is no battery; 255: unknown.
    (s.BatteryFlag & 128 == 0 && s.BatteryFlag != 255 && s.BatteryLifePercent <= 100).then_some(Battery { percent: s.BatteryLifePercent, plugged: s.ACLineStatus == 1 })
}

#[cfg(test)]
mod tests {
    #[test]
    fn processor_names() {
        for (a, b) in [
            ("Intel(R) Core(TM) i7-14700", "Intel Core i7-14700"),
            ("Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz", "Intel Core i5-8250U"),
            ("AMD Ryzen 7 5800X 8-Core Processor             ", "AMD Ryzen 7 5800X"),
            ("AMD Ryzen 7 7840HS w/ Radeon 780M Graphics", "AMD Ryzen 7 7840HS w/ Radeon 780M Graphics"),
        ] {
            assert_eq!(super::tidy_cpu(a), b);
        }
    }
}
