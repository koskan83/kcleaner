//! Values that change, measured once a second on a thread of their own.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{GetIfEntry2, MIB_IF_ROW2};
use windows::Win32::System::Performance::{PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::w;

use super::{Disk, Gpu, GpuLive, Pc, disks, gpu, pawn, system};

/// Seconds kept for the graphs, on whatever page the window is.
pub const KEEP: usize = 600;
/// A graph is at least this long, so that the first seconds do not fill it.
pub const LEAST: usize = 120;

#[derive(Debug, Clone, Default)]
pub struct Sample {
    /// Percent.
    pub cpu: f32,
    pub mhz: Option<f32>,
    pub heat: Option<pawn::Heat>,
    pub fans: Vec<u32>,
    pub mem: u64,
    pub gpus: Vec<GpuLive>,
    /// Drive number and °C.
    pub disks: Vec<(u32, i32)>,
    /// Bytes each second.
    pub down: f64,
    pub up: f64,
}

#[derive(Default)]
pub struct Live {
    pub log: Mutex<VecDeque<Sample>>,
    stop: AtomicBool,
}

impl Live {
    pub fn last(&self) -> Option<Sample> {
        self.log.lock().ok()?.back().cloned()
    }
    /// All that was measured, for the one that comes after.
    pub fn take(&self) -> VecDeque<Sample> {
        self.log.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default()
    }
    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }
}

/// Real clock speed: Windows counts how fast the processor runs against its base.
struct Clock(PDH_HQUERY, PDH_HCOUNTER);

impl Clock {
    fn new() -> Option<Clock> {
        unsafe {
            let (mut q, mut c) = (PDH_HQUERY::default(), PDH_HCOUNTER::default());
            if PdhOpenQueryW(None, 0, &mut q) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(q, w!(r"\Processor Information(_Total)\% Processor Performance"), 0, &mut c) != 0 {
                PdhCloseQuery(q);
                return None;
            }
            PdhCollectQueryData(q);
            Some(Clock(q, c))
        }
    }
    fn percent(&self) -> Option<f64> {
        unsafe {
            PdhCollectQueryData(self.0);
            let mut v = PDH_FMT_COUNTERVALUE::default();
            (PdhGetFormattedCounterValue(self.1, PDH_FMT_DOUBLE, None, &mut v) == 0 && v.CStatus == 0).then(|| v.Anonymous.doubleValue)
        }
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.0) };
    }
}

fn times() -> (u64, u64) {
    let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    unsafe { let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)); }
    // Kernel time already contains the idle time.
    (n(i), n(k) + n(u))
}

fn traffic(index: u32) -> Option<(u64, u64)> {
    let mut r = MIB_IF_ROW2 { InterfaceIndex: index, ..Default::default() };
    unsafe { (GetIfEntry2(&mut r).0 == 0).then_some((r.InOctets, r.OutOctets)) }
}

/// `before` is what was measured until now: after a refresh the graphs go on.
pub fn start(pc: &Pc, before: VecDeque<Sample>, wake: impl Fn() + Send + 'static) -> Arc<Live> {
    let live = Arc::new(Live { log: Mutex::new(before), ..Live::default() });
    let mine = live.clone();
    let (base, mut gpus, mut drives): (f32, Vec<Gpu>, Vec<Disk>) = (pc.cpu.base_mhz as f32, pc.gpus.clone(), pc.disks.clone());
    let net = pc.nets.iter().find(|n| n.real && n.up).map(|n| n.index);
    std::thread::spawn(move || {
        let clock = Clock::new();
        let mut was = (times(), net.and_then(traffic), Instant::now());
        let mut round = 0u32;
        while !mine.stop.load(Relaxed) {
            std::thread::sleep(Duration::from_secs(1));
            let now = (times(), net.and_then(traffic), Instant::now());
            let (idle, all) = (now.0.0.saturating_sub(was.0.0), now.0.1.saturating_sub(was.0.1));
            let secs = (now.2 - was.2).as_secs_f64().max(0.1);
            gpu::refresh(&mut gpus);
            if round % 10 == 0 {
                drives.iter_mut().for_each(disks::refresh);
            }
            round += 1;
            let rate = |f: fn((u64, u64)) -> u64| match (was.1, now.1) {
                (Some(a), Some(b)) => f(b).saturating_sub(f(a)) as f64 / secs,
                _ => 0.0,
            };
            let s = Sample {
                cpu: if all > 0 { 100.0 * (1.0 - idle as f32 / all as f32) } else { 0.0 }.clamp(0.0, 100.0),
                mhz: clock.as_ref().and_then(|c| c.percent()).map(|p| p as f32 / 100.0 * base).filter(|m| *m > 1.0),
                heat: pawn::read(),
                fans: pawn::fans(),
                mem: system::memory().1,
                gpus: gpus.iter().map(|g| g.live.clone()).collect(),
                disks: drives.iter().filter_map(|d| Some((d.index, d.temp?))).collect(),
                down: rate(|x| x.0),
                up: rate(|x| x.1),
            };
            was = now;
            if let Ok(mut l) = mine.log.lock() {
                l.push_back(s);
                while l.len() > KEEP {
                    l.pop_front();
                }
            }
            wake();
        }
    });
    live
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refresh_goes_on_with_the_same_graph() {
        let first = start(&Pc::default(), VecDeque::new(), || {});
        first.log.lock().unwrap().extend((0..KEEP).map(|i| Sample { mem: i as u64, ..Sample::default() }));
        first.stop();
        let second = start(&Pc::default(), first.take(), || {});
        std::thread::sleep(Duration::from_millis(2500));
        second.stop();
        let l = second.log.lock().unwrap();
        // The oldest seconds made room for the new ones; the rest is still there.
        assert_eq!(l.len(), KEEP);
        assert!((1..5).contains(&l[0].mem), "{}", l[0].mem);
        assert!(l.iter().zip(l.iter().skip(1)).take(KEEP - 6).all(|(a, b)| a.mem + 1 == b.mem));
    }
}
