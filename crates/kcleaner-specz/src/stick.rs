//! Is a USB stick or card as large as it says? Fills its free space with a
//! pattern, reads it back past every cache, and removes its files again.
//! Files that are already there are never opened.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const FOLDER: &str = "STICKZ_TEST";
/// Written and compared at once.
pub const BLOCK: usize = 1 << 20;
/// FAT32 allows no file of 4 GB.
const FILE_BLOCKS: u64 = 1024;
/// Left free, so that the stick stays usable.
const SPARE: u64 = 16 << 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Writing,
    Reading,
    Cleaning,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Everything came back as it was written.
    Real { tested: u64 },
    /// So much is really there, about.
    Fake { good: u64, tested: u64 },
    Stopped,
    Failed(String),
}

pub struct Job {
    pub total: u64,
    pub done: AtomicU64,
    pub step: Mutex<(Step, Instant)>,
    pub stop: AtomicBool,
    pub verdict: Mutex<Option<Verdict>>,
    /// Bytes each second.
    pub write: AtomicU64,
    pub read: AtomicU64,
}

/// Sectors must start at such addresses when Windows' cache is left out.
#[repr(align(4096))]
#[derive(Clone)]
#[allow(dead_code)] // only used as bytes
struct Page([u8; 4096]);

pub struct Buffer(Vec<Page>);

impl Buffer {
    pub fn new() -> Buffer {
        Buffer(vec![Page([0; 4096]); BLOCK / 4096])
    }
    pub fn bytes(&mut self) -> &mut [u8] {
        let n = self.0.len() * 4096;
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), n) }
    }
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new()
    }
}

/// Each block holds other data, and carries its own number.
pub fn pattern(b: &mut [u8], block: u64) {
    let mut x = block.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5353_5A5A_1234_5678;
    for c in b.as_chunks_mut::<8>().0 {
        // xorshift*: quick, and no two blocks look alike.
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        *c = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    }
    b[..8].copy_from_slice(&block.to_le_bytes());
}

fn file(dir: &Path, block: u64) -> PathBuf {
    dir.join(format!("{:05}.tmp", block / FILE_BLOCKS))
}

/// NO_BUFFERING and WRITE_THROUGH: what is read comes from the stick itself.
fn open(p: &Path, write: bool) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    if write { o.write(true).create(true).truncate(true) } else { o.read(true) };
    o.custom_flags(0x2000_0000 | 0x8000_0000).open(p)
}

/// How many blocks can be tested in so much free space.
pub fn blocks(free: u64) -> u64 {
    free.saturating_sub(SPARE) / BLOCK as u64
}

pub fn clean(root: &Path) {
    let dir = root.join(FOLDER);
    // Only files with our own names.
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.len() == 9 && n.ends_with(".tmp") && n[..5].bytes().all(|c| c.is_ascii_digit()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let _ = std::fs::remove_dir(dir);
}

pub fn start(root: PathBuf, free: u64, wake: impl Fn() + Send + 'static) -> Arc<Job> {
    let n = blocks(free);
    let job = Arc::new(Job { total: n * BLOCK as u64, done: AtomicU64::new(0), step: Mutex::new((Step::Writing, Instant::now())), stop: AtomicBool::new(false), verdict: Mutex::new(None), write: AtomicU64::new(0), read: AtomicU64::new(0) });
    let mine = job.clone();
    std::thread::spawn(move || {
        clean(&root);
        let v = run(&root.join(FOLDER), n, &mine).unwrap_or_else(|e| Verdict::Failed(e.to_string()));
        begin(&mine, Step::Cleaning);
        clean(&root);
        if let Ok(mut g) = mine.verdict.lock() {
            *g = Some(v);
        }
        wake();
    });
    job
}

fn begin(job: &Job, s: Step) {
    job.done.store(0, Relaxed);
    if let Ok(mut g) = job.step.lock() {
        *g = (s, Instant::now());
    }
}

fn run(dir: &Path, n: u64, job: &Job) -> std::io::Result<Verdict> {
    std::fs::create_dir_all(dir)?;
    let mut b = Buffer::new();
    let t = Instant::now();
    let mut f: Option<File> = None;
    let mut written = n;
    for i in 0..n {
        if job.stop.load(Relaxed) {
            return Ok(Verdict::Stopped);
        }
        pattern(b.bytes(), i);
        let r = (|| {
            if i % FILE_BLOCKS == 0 {
                f = Some(open(&file(dir, i), true)?);
            }
            f.as_mut().map_or(Ok(()), |f| f.write_all(b.bytes()))
        })();
        if let Err(e) = r {
            if i == 0 {
                return Err(e);
            }
            // Some fakes refuse to write past their real end.
            written = i;
            break;
        }
        job.done.store((i + 1) * BLOCK as u64, Relaxed);
        job.write.store(((i + 1) as f64 * BLOCK as f64 / t.elapsed().as_secs_f64().max(0.001)) as u64, Relaxed);
    }
    drop(f);
    begin(job, Step::Reading);
    let (t, mut good, mut want) = (Instant::now(), 0u64, vec![0u8; BLOCK]);
    let mut f: Option<File> = None;
    for i in 0..written {
        if job.stop.load(Relaxed) {
            return Ok(Verdict::Stopped);
        }
        if i % FILE_BLOCKS == 0 {
            f = open(&file(dir, i), false).ok();
        }
        pattern(&mut want, i);
        let same = f.as_mut().is_some_and(|f| f.seek(SeekFrom::Start(i % FILE_BLOCKS * BLOCK as u64)).is_ok() && f.read_exact(b.bytes()).is_ok()) && b.bytes() == want.as_slice();
        good += same as u64;
        job.done.store((i + 1) * BLOCK as u64, Relaxed);
        job.read.store(((i + 1) as f64 * BLOCK as f64 / t.elapsed().as_secs_f64().max(0.001)) as u64, Relaxed);
    }
    let (good, tested) = (good * BLOCK as u64, n * BLOCK as u64);
    Ok(if good == tested { Verdict::Real { tested } } else { Verdict::Fake { good, tested } })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stick {
    pub root: PathBuf,
    pub name: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

impl Stick {
    /// Something is already on it.
    pub fn used(&self) -> bool {
        self.total.saturating_sub(self.free) > 64 << 20
    }
}

/// Sticks and cards; never a drive that is built in.
pub fn sticks() -> Vec<Stick> {
    let mut out: Vec<Stick> = crate::hw::disks::list()
        .into_iter()
        .filter(|d| d.removable || d.bus == "SD")
        .flat_map(|d| d.volumes.into_iter().map(move |v| Stick { root: format!("{}:\\", v.letter).into(), name: d.name.clone(), label: v.label, total: v.total, free: v.free }))
        .collect();
    // For trying the window without a stick: a folder that plays one.
    #[cfg(debug_assertions)]
    if let Some(f) = std::env::var_os("STICKZ_PRETEND") {
        out.insert(0, Stick { root: f.into(), name: "Test folder".into(), label: String::new(), total: 6 << 30, free: 5 << 30 });
    }
    #[cfg(not(debug_assertions))]
    let _ = &mut out;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stickz-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_real_stick_passes_and_is_left_clean() {
        let d = temp("real");
        std::fs::write(d.join("mine.txt"), "keep").unwrap();
        let j = start(d.clone(), SPARE + 20 * BLOCK as u64, || ());
        while j.verdict.lock().unwrap().is_none() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(*j.verdict.lock().unwrap(), Some(Verdict::Real { tested: 20 * BLOCK as u64 }));
        let left: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["mine.txt"]);
        std::fs::remove_file(d.join("mine.txt")).unwrap();
        std::fs::remove_dir(&d).unwrap();
    }

    #[test]
    fn a_fake_that_starts_over_is_found() {
        // Its real size is 4 blocks; later ones land on the earlier ones.
        let mut chip = vec![vec![0u8; BLOCK]; 4];
        for i in 0..10u64 {
            pattern(&mut chip[(i % 4) as usize], i);
        }
        let mut want = vec![0u8; BLOCK];
        let good = (0..10u64).filter(|i| { pattern(&mut want, *i); chip[(i % 4) as usize] == want }).count();
        assert_eq!(good, 4);
    }

    #[test]
    fn only_our_own_files_are_removed() {
        let d = temp("clean");
        let f = d.join(FOLDER);
        std::fs::create_dir_all(&f).unwrap();
        for n in ["00000.tmp", "photo.jpg", "1234.tmp"] {
            std::fs::write(f.join(n), "x").unwrap();
        }
        clean(&d);
        assert!(!f.join("00000.tmp").exists() && f.join("photo.jpg").exists() && f.join("1234.tmp").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn stopping_and_small_sticks() {
        assert_eq!((blocks(0), blocks(SPARE), blocks(SPARE + BLOCK as u64 * 3 + 5)), (0, 0, 3));
        let d = temp("stop");
        let j = start(d.clone(), SPARE + 4000 * BLOCK as u64, || ());
        j.stop.store(true, Relaxed);
        while j.verdict.lock().unwrap().is_none() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(*j.verdict.lock().unwrap(), Some(Verdict::Stopped));
        assert!(!d.join(FOLDER).exists());
        std::fs::remove_dir(&d).unwrap();
    }
}
