//! Graphics cards: DXGI for what they are, NVIDIA's own library or Windows'
//! driver counters for temperature and load.

use std::ffi::{c_char, c_void};
use std::sync::OnceLock;

use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIDevice, IDXGIFactory1};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{Interface, PCSTR, w};

use super::{Gpu, GpuLive, wide};

pub fn list() -> Vec<Gpu> {
    let mut out: Vec<Gpu> = Vec::new();
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        for i in 0.. {
            let Ok(a) = f.EnumAdapters1(i) else { break };
            let Ok(d) = a.GetDesc1() else { continue };
            // 2 = drawn by the processor ("Microsoft Basic Render Driver").
            if d.Flags & 2 != 0 {
                continue;
            }
            let driver = a.CheckInterfaceSupport(&IDXGIDevice::IID).map(|v| format!("{}.{}.{}.{}", v >> 48, v >> 32 & 0xffff, v >> 16 & 0xffff, v & 0xffff)).unwrap_or_default();
            let g = Gpu { name: wide(&d.Description), vendor: d.VendorId, bytes: d.DedicatedVideoMemory as u64, shared: d.SharedSystemMemory as u64, driver, luid: (d.AdapterLuid.LowPart, d.AdapterLuid.HighPart), live: GpuLive::default() };
            if !out.iter().any(|o| o.luid == g.luid) {
                out.push(g);
            }
        }
    }
    // The card with most memory of its own first.
    out.sort_by_key(|g| std::cmp::Reverse(g.bytes));
    refresh(&mut out);
    out
}

pub fn refresh(list: &mut [Gpu]) {
    let nv = nvidia();
    for g in list {
        g.live = nv.iter().find(|(n, _)| g.vendor == 0x10de && g.name.contains(n.as_str())).map(|(_, l)| l.clone()).unwrap_or_else(|| kernel(g.luid));
    }
}

type Dev = *mut c_void;

struct Nvml {
    count: unsafe extern "C" fn(*mut u32) -> i32,
    get: unsafe extern "C" fn(u32, *mut Dev) -> i32,
    name: unsafe extern "C" fn(Dev, *mut c_char, u32) -> i32,
    temp: unsafe extern "C" fn(Dev, i32, *mut u32) -> i32,
    fan: unsafe extern "C" fn(Dev, *mut u32) -> i32,
    power: unsafe extern "C" fn(Dev, *mut u32) -> i32,
    clock: unsafe extern "C" fn(Dev, i32, *mut u32) -> i32,
    load: unsafe extern "C" fn(Dev, *mut [u32; 2]) -> i32,
    memory: unsafe extern "C" fn(Dev, *mut [u64; 3]) -> i32,
}

fn nvml() -> Option<&'static Nvml> {
    static LIB: OnceLock<Option<Nvml>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        // Only from Windows' own folder, where NVIDIA's driver puts it.
        let lib = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        macro_rules! get {
            ($n:literal) => {
                std::mem::transmute(GetProcAddress(lib, PCSTR(concat!($n, "\0").as_ptr()))?)
            };
        }
        let init: unsafe extern "C" fn() -> i32 = get!("nvmlInit_v2");
        if init() != 0 {
            return None;
        }
        Some(Nvml {
            count: get!("nvmlDeviceGetCount_v2"),
            get: get!("nvmlDeviceGetHandleByIndex_v2"),
            name: get!("nvmlDeviceGetName"),
            temp: get!("nvmlDeviceGetTemperature"),
            fan: get!("nvmlDeviceGetFanSpeed"),
            power: get!("nvmlDeviceGetPowerUsage"),
            clock: get!("nvmlDeviceGetClockInfo"),
            load: get!("nvmlDeviceGetUtilizationRates"),
            memory: get!("nvmlDeviceGetMemoryInfo"),
        })
    })
    .as_ref()
}

fn nvidia() -> Vec<(String, GpuLive)> {
    let Some(n) = nvml() else { return Vec::new() };
    let mut out = Vec::new();
    unsafe {
        let mut count = 0;
        (n.count)(&mut count);
        for i in 0..count.min(16) {
            let mut d: Dev = std::ptr::null_mut();
            if (n.get)(i, &mut d) != 0 {
                continue;
            }
            let mut name = [0 as c_char; 96];
            (n.name)(d, name.as_mut_ptr(), 96);
            let name: String = name.iter().take_while(|c| **c != 0).map(|c| *c as u8 as char).collect();
            let one = |f: &dyn Fn(*mut u32) -> i32| {
                let mut v = 0;
                (f(&mut v) == 0).then_some(v)
            };
            let (mut load, mut mem) = ([0u32; 2], [0u64; 3]);
            let load_ok = (n.load)(d, &mut load) == 0;
            let mem_ok = (n.memory)(d, &mut mem) == 0;
            out.push((
                name.trim_start_matches("NVIDIA ").to_string(),
                GpuLive {
                    temp: one(&|p| (n.temp)(d, 0, p)).map(|t| t as f32),
                    fan: one(&|p| (n.fan)(d, p)),
                    rpm: None,
                    watts: one(&|p| (n.power)(d, p)).map(|w| w as f32 / 1000.0),
                    mhz: one(&|p| (n.clock)(d, 0, p)),
                    load: load_ok.then_some(load[0]),
                    used: mem_ok.then_some(mem[2]),
                },
            ));
        }
    }
    out
}

#[repr(C)]
#[derive(Default)]
struct Perf {
    physical: u32,
    memory_hz: u64,
    memory_max: u64,
    memory_max_oc: u64,
    memory_band: u64,
    pcie_band: u64,
    rpm: u32,
    power: u32,
    /// Tenths of a degree.
    temp: u32,
    state: u8,
}

#[repr(C)]
struct OpenLuid {
    low: u32,
    high: i32,
    handle: u32,
}

#[repr(C)]
struct Query {
    handle: u32,
    kind: u32,
    data: *mut c_void,
    size: u32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn D3DKMTOpenAdapterFromLuid(p: *mut OpenLuid) -> i32;
    fn D3DKMTQueryAdapterInfo(p: *const Query) -> i32;
    fn D3DKMTCloseAdapter(p: *const u32) -> i32;
}

/// The same place Task Manager gets the temperature from, for every maker.
fn kernel(luid: (u32, i32)) -> GpuLive {
    let mut o = OpenLuid { low: luid.0, high: luid.1, handle: 0 };
    let mut p = Perf::default();
    unsafe {
        if D3DKMTOpenAdapterFromLuid(&mut o) != 0 {
            return GpuLive::default();
        }
        let q = Query { handle: o.handle, kind: 62, data: (&raw mut p).cast(), size: size_of::<Perf>() as u32 };
        let ok = D3DKMTQueryAdapterInfo(&q) == 0;
        D3DKMTCloseAdapter(&o.handle);
        if !ok {
            return GpuLive::default();
        }
    }
    GpuLive { temp: (10..=1250).contains(&p.temp).then_some(p.temp as f32 / 10.0), rpm: (p.rpm > 0).then_some(p.rpm), ..Default::default() }
}
