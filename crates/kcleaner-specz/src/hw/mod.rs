//! Reads what is inside the PC. Nothing here changes anything, and nothing
//! needs a driver or administrator rights (a few extra values appear with them).

pub mod devices;
pub mod disks;
pub mod events;
pub mod extra;
pub mod gpu;
pub mod live;
pub mod pawn;
pub mod smbios;
pub mod system;

use serde::{Deserialize, Serialize};

/// Text up to the first zero.
pub fn wide(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).trim().to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pc {
    /// Seconds since 1970.
    pub taken: u64,
    pub admin: bool,
    pub os: Os,
    pub cpu: Cpu,
    pub board: Board,
    pub mem: Mem,
    pub gpus: Vec<Gpu>,
    pub screens: Vec<Screen>,
    pub disks: Vec<Disk>,
    pub sounds: Vec<Device>,
    pub nets: Vec<Net>,
    pub devices: Vec<Device>,
    pub battery: Option<Battery>,
    pub wear: Vec<extra::Wear>,
    pub links: Vec<extra::Link>,
    pub safety: extra::Safety,
    pub trouble: events::Trouble,
    /// Turns a minute at each fan plug of the board; only with the driver.
    pub fans: Vec<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Os {
    pub name: String,
    pub version: String,
    pub build: String,
    pub installed: u64,
    pub up_secs: u64,
    pub restart: bool,
    pub secure_boot: Option<bool>,
    pub computer: String,
    pub user: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cpu {
    pub name: String,
    pub cores: u32,
    /// Fast cores, when a processor has two kinds.
    pub fast: u32,
    pub threads: u32,
    pub base_mhz: u32,
    pub l2: u64,
    pub l3: u64,
    pub socket: String,
    pub features: Vec<String>,
    pub family: String,
    /// Only while the temperature is switched on.
    pub temp: Option<f32>,
    /// Hottest since then.
    pub peak: Option<f32>,
    pub limit: Option<f32>,
    pub watts: Option<f32>,
    /// Version of the maker's own corrections that is running.
    pub microcode: u32,
    pub cool: Option<crate::cool::Outcome>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub maker: String,
    pub name: String,
    pub serial: String,
    pub bios_maker: String,
    pub bios: String,
    /// As the board writes it: MM/DD/YYYY.
    pub bios_date: String,
    pub system: String,
    pub system_serial: String,
    pub laptop: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mem {
    pub total: u64,
    pub used: u64,
    pub max_mib: u64,
    pub sticks: Vec<Stick>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stick {
    pub slot: String,
    pub bank: String,
    /// 0: the slot is empty.
    pub mib: u64,
    pub kind: String,
    pub rated: u32,
    pub now: u32,
    pub mv: u32,
    pub maker: String,
    pub model: String,
    pub serial: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Gpu {
    pub name: String,
    pub vendor: u32,
    pub bytes: u64,
    pub shared: u64,
    pub driver: String,
    #[serde(skip)]
    pub luid: (u32, i32),
    pub live: GpuLive,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuLive {
    pub temp: Option<f32>,
    pub fan: Option<u32>,
    pub rpm: Option<u32>,
    pub watts: Option<f32>,
    pub mhz: Option<u32>,
    pub load: Option<u32>,
    pub used: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Screen {
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub hz: u32,
    pub main: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Disk {
    pub index: u32,
    pub name: String,
    pub bus: String,
    pub hdd: bool,
    pub removable: bool,
    pub bytes: u64,
    pub firmware: String,
    pub serial: String,
    pub temp: Option<i32>,
    pub warn_at: Option<i32>,
    /// Percent of its life left, as the drive reports it.
    pub life: Option<u8>,
    pub written: Option<u64>,
    pub hours: Option<u64>,
    pub cycles: Option<u64>,
    pub errors: Option<u64>,
    pub failing: bool,
    pub volumes: Vec<Volume>,
    /// The same drive some time ago.
    pub before: Option<Before>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
    pub days: u64,
    pub life: Option<u8>,
    pub errors: Option<u64>,
    pub written: Option<u64>,
}

impl Disk {
    /// Percent full over all its volumes.
    pub fn full(&self) -> Option<f32> {
        let total: u64 = self.volumes.iter().map(|v| v.total).sum();
        let free: u64 = self.volumes.iter().map(|v| v.free).sum();
        (total > 0).then(|| (total - free.min(total)) as f32 / total as f32)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Volume {
    pub letter: String,
    pub label: String,
    pub fs: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Net {
    pub name: String,
    pub what: String,
    pub wifi: bool,
    pub up: bool,
    /// A real card, not a VPN or a virtual machine's.
    pub real: bool,
    pub bits: u64,
    pub ip: Vec<String>,
    pub gateway: Vec<String>,
    pub dns: Vec<String>,
    pub mac: String,
    #[serde(skip)]
    pub index: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub name: String,
    pub maker: String,
    pub class: String,
    /// Windows' problem number; 0 when all is well.
    pub problem: u32,
    /// Paired by its owner; the name is often a person's.
    pub bluetooth: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
}

impl Pc {
    pub fn read() -> Pc {
        // The slow parts side by side.
        std::thread::scope(|s| {
            let disks = s.spawn(disks::list);
            let gpus = s.spawn(gpu::list);
            let devices = s.spawn(devices::all);
            let nets = s.spawn(system::nets);
            let links = s.spawn(extra::links);
            let safety = s.spawn(extra::safety);
            let t = smbios::read();
            let (sounds, devices): (Vec<_>, Vec<_>) = devices.join().unwrap_or_default().into_iter().partition(|d| d.class == "MEDIA");
            let (total, used) = system::memory();
            let mut cpu = system::cpu();
            cpu.socket = t.socket;
            let taken = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let mut disks = disks.join().unwrap_or_default();
            crate::watch::run(&mut disks, taken);
            let trouble = events::read(&disks.iter().map(|d| (d.index, d.name.clone())).collect::<Vec<_>>());
            Pc {
                taken,
                admin: system::is_admin(),
                os: system::os(),
                cpu,
                board: t.board,
                mem: Mem { total, used, max_mib: t.max_mib, sticks: t.sticks },
                gpus: gpus.join().unwrap_or_default(),
                screens: system::screens(),
                disks,
                sounds,
                nets: nets.join().unwrap_or_default(),
                devices,
                battery: system::battery(),
                wear: extra::batteries(),
                links: links.join().unwrap_or_default(),
                safety: safety.join().unwrap_or_default(),
                trouble,
                fans: Vec::new(),
            }
        })
    }

    /// Without what identifies the person or the machine.
    pub fn without_private(&self, serials: bool, network: bool, names: bool) -> Pc {
        let mut p = self.clone();
        if !serials {
            p.board.serial.clear();
            p.board.system_serial.clear();
            p.mem.sticks.iter_mut().for_each(|s| s.serial.clear());
            p.disks.iter_mut().for_each(|d| d.serial.clear());
        }
        if !network {
            for n in &mut p.nets {
                n.ip.clear();
                n.gateway.clear();
                n.dns.clear();
                n.mac.clear();
            }
        }
        if !names {
            // Drive labels and connections often carry a name or an address too.
            p.os.computer.clear();
            p.os.user.clear();
            p.disks.iter_mut().flat_map(|d| &mut d.volumes).for_each(|v| v.label.clear());
            p.nets.iter_mut().for_each(|n| n.name.clear());
            p.devices.retain(|d| !matches!(d.class.as_str(), "Bluetooth" | "PrintQueue" | "WPD") && !d.bluetooth);
            p.sounds.retain(|d| !d.bluetooth);
        }
        p
    }
}
