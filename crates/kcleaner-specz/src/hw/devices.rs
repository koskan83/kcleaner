//! Devices as Windows' Device Manager knows them.

use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::core::PCWSTR;

use super::{Device, wide};

/// Kinds worth showing; the rest are parts of Windows itself.
const SHOWN: &[&str] = &["MEDIA", "Monitor", "Keyboard", "Mouse", "Camera", "Image", "Bluetooth", "USB", "PrintQueue", "HIDClass", "Biometric", "WPD", "Net", "Modem", "SmartCardReader", "Ports", "CDROM"];

pub fn all() -> Vec<Device> {
    let mut out: Vec<Device> = Vec::new();
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) else { return out };
        for i in 0.. {
            let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(set, i, &mut info).is_err() {
                break;
            }
            let text = |what| {
                let mut b = [0u8; 1024];
                if SetupDiGetDeviceRegistryPropertyW(set, &info, what, None, Some(&mut b), None).is_err() {
                    return String::new();
                }
                let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                wide(&w)
            };
            let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
            CM_Get_DevNode_Status(&mut status, &mut problem, info.DevInst, 0);
            // 22: switched off by the user; 45: not connected. Neither is a fault.
            let problem = if status.0 & 0x400 != 0 && !matches!(problem.0, 22 | 45) { problem.0 } else { 0 };
            let class = text(SPDRP_CLASS);
            if problem == 0 && !SHOWN.contains(&class.as_str()) {
                continue;
            }
            let name = Some(text(SPDRP_FRIENDLYNAME)).filter(|n| !n.is_empty()).unwrap_or_else(|| text(SPDRP_DEVICEDESC));
            let d = Device { name, maker: text(SPDRP_MFG), class, problem, bluetooth: text(SPDRP_ENUMERATOR_NAME).to_uppercase().starts_with("BTH") };
            // Bluetooth lists its own inner parts beside the real devices.
            let inner = d.bluetooth && ["Transport", "Protocol TDI", "Enumerator"].iter().any(|w| d.name.contains(w));
            if !d.name.is_empty() && !inner && !out.contains(&d) {
                out.push(d);
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    out.sort_by(|a, b| (a.problem == 0, &a.class, &a.name).cmp(&(b.problem == 0, &b.class, &b.name)));
    out
}
