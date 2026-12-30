//! The cooling test: all of the processor works for a minute while its
//! temperature is watched. It stops by itself when the limit is reached.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

use serde::{Deserialize, Serialize};

pub const SECS: f32 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Verdict {
    Strong,
    Enough,
    Weak,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub verdict: Verdict,
    pub peak: f32,
    pub limit: f32,
    pub secs: f32,
    pub watts: f32,
    /// Power in the second half; many boards allow the full power only briefly.
    #[serde(default)]
    pub held: f32,
}

pub struct Test {
    begun: Instant,
    stop: Arc<AtomicBool>,
    /// Seconds, degrees.
    pub log: Vec<(f32, f32)>,
    watts: Vec<f32>,
    limit: f32,
    pub outcome: Option<Outcome>,
}

impl Test {
    pub fn start() -> Test {
        let stop = Arc::new(AtomicBool::new(false));
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            let stop = stop.clone();
            std::thread::spawn(move || {
                use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
                // Everything else on the PC goes first.
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
                }
                let begun = Instant::now();
                // The second condition ends it even if the window hangs.
                while !stop.load(Relaxed) && begun.elapsed().as_secs_f32() < SECS + 5.0 {
                    work();
                }
            });
        }
        Test { begun: Instant::now(), stop, log: Vec::new(), watts: Vec::new(), limit: 100.0, outcome: None }
    }

    pub fn secs(&self) -> f32 {
        self.begun.elapsed().as_secs_f32()
    }

    /// Called with each new measurement.
    pub fn feed(&mut self, temp: f32, limit: f32, watts: Option<f32>) {
        if self.outcome.is_none() {
            self.limit = limit;
            self.log.push((self.secs(), temp));
            self.watts.extend(watts);
            if let Some(o) = judge(&self.log, limit, &self.watts) {
                self.outcome = Some(o);
                self.stop.store(true, Relaxed);
            }
        }
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// A slice of work that keeps the arithmetic units as busy as the chip allows.
fn work() {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // The two features were just checked.
        unsafe { wide() };
        return;
    }
    let mut v: [f64; 16] = std::array::from_fn(|i| 1.0 + i as f64 / 7.0);
    for _ in 0..20_000 {
        for x in &mut v {
            *x = (*x * 1.000_000_1 + 0.000_3).sqrt() * 1.41;
        }
    }
    std::hint::black_box(&v);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn wide() {
    use std::arch::x86_64::*;
    // Twelve at a time, so that none has to wait for the one before.
    let mut v = [_mm256_set1_pd(1.0); 12];
    let (a, b) = (_mm256_set1_pd(0.999_999), _mm256_set1_pd(0.000_001));
    for _ in 0..200_000 {
        for x in &mut v {
            *x = _mm256_fmadd_pd(*x, a, b);
        }
    }
    std::hint::black_box(&v);
}

fn judge(log: &[(f32, f32)], limit: f32, watts: &[f32]) -> Option<Outcome> {
    let secs = log.last()?.0;
    let peak = log.iter().map(|x| x.1).fold(0.0, f32::max);
    // One short peak is normal; three in a row are not.
    let hit = log.len() >= 3 && log[log.len() - 3..].iter().all(|x| x.1 >= limit - 1.0);
    let late = &watts[watts.len() / 2..];
    let held = late.iter().sum::<f32>() / late.len().max(1) as f32;
    let out = |verdict| Some(Outcome { verdict, peak, limit, secs, watts: watts.iter().copied().fold(0.0, f32::max), held });
    if hit {
        out(Verdict::Weak)
    } else if secs >= SECS {
        out(if peak >= limit - 2.0 { Verdict::Weak } else if peak >= limit - 15.0 { Verdict::Enough } else { Verdict::Strong })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts() {
        let run = |temps: &[f32], step: f32| judge(&temps.iter().enumerate().map(|(i, t)| ((i + 1) as f32 * step, *t)).collect::<Vec<_>>(), 100.0, &[]).map(|o| o.verdict);
        assert_eq!(run(&[60.0, 100.0], 1.0), None, "one peak is not the end");
        assert_eq!(run(&[60.0, 99.0, 100.0, 100.0], 1.0), Some(Verdict::Weak));
        assert_eq!(run(&[60.0, 70.0, 75.0], 20.0), Some(Verdict::Strong));
        assert_eq!(run(&[60.0, 88.0, 80.0], 20.0), Some(Verdict::Enough));
        assert_eq!(judge(&[], 100.0, &[]), None);
        let o = judge(&[(60.0, 80.0)], 100.0, &[140.0, 100.0, 60.0, 64.0]).unwrap();
        assert_eq!((o.watts, o.held), (140.0, 62.0));
    }

    #[test]
    fn stops_when_dropped() {
        let t = Test::start();
        let s = t.stop.clone();
        drop(t);
        assert!(s.load(Relaxed));
    }
}
