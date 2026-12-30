//! Processor temperature and power, and the board's fans, through the PawnIO driver.
//!
//! Only when the person asks for it, and only as administrator. Values are only
//! read from the processor; nothing is ever written to it. If KCleaner added the
//! driver, KCleaner removes it again, with what its own uninstaller leaves behind.

use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD, RegCloseKey, RegDeleteKeyW, RegOpenKeyExW, RegSetKeyValueW};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::{PCWSTR, w};

const SETUP: &[u8] = include_bytes!("../../vendor/pawnio/PawnIO_setup.exe");
const INTEL: &[u8] = include_bytes!("../../vendor/pawnio/IntelMSR.bin");

const AMD: &[u8] = include_bytes!("../../vendor/pawnio/AMDFamily17.bin");
const BOARD: &[u8] = include_bytes!("../../vendor/pawnio/LpcIO.bin");

const LOAD: u32 = (41394 << 16) | (0x821 << 2);
const RUN: u32 = (41394 << 16) | (0x841 << 2);
const NO_WINDOW: u32 = 0x0800_0000;

const LIMIT: u32 = 0x1A2;
const HEAT: u32 = 0x1B1;
const UNIT: u32 = 0x606;
const ENERGY: u32 = 0x611;
const AMD_UNIT: u32 = 0xC001_0299;
const AMD_ENERGY: u32 = 0xC001_029B;
/// Where AMD's processors (Zen) keep their temperature.
const AMD_HEAT: u32 = 0x0005_9800;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum State {
    #[default]
    Off,
    Working,
    On,
    Failed(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Heat {
    pub temp: f32,
    pub limit: f32,
    pub watts: Option<f32>,
}

/// The driver with one of its modules loaded.
struct Port(HANDLE);

impl Drop for Port {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Port {
    fn open(module: &[u8]) -> Result<Port, String> {
        unsafe {
            let dev = CreateFileW(w!(r"\\?\GLOBALROOT\Device\PawnIO"), 0xC000_0000, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).map_err(|e| e.message())?;
            let p = Port(dev);
            DeviceIoControl(dev, LOAD, Some(module.as_ptr().cast()), module.len() as u32, None, 0, Some(&mut 0), None).map_err(|e| e.message())?;
            Ok(p)
        }
    }

    /// Calls a function of the module; `out` says whether it answers.
    fn call(&self, name: &str, args: &[u32], out: bool) -> Option<u64> {
        let mut q = [0u8; 48];
        q[..name.len()].copy_from_slice(name.as_bytes());
        for (i, a) in args.iter().enumerate() {
            q[32 + i * 8..36 + i * 8].copy_from_slice(&a.to_le_bytes());
        }
        let (mut o, mut n) = ([0u8; 8], 0u32);
        unsafe { DeviceIoControl(self.0, RUN, Some(q.as_ptr().cast()), 32 + 8 * args.len() as u32, Some(o.as_mut_ptr().cast()), if out { 8 } else { 0 }, Some(&mut n), None).ok()? };
        (!out || n == 8).then(|| u64::from_le_bytes(o))
    }
}

struct Reader {
    port: Port,
    amd: bool,
    limit: f32,
    /// Taken off the value of some early Ryzens, which report more on purpose.
    extra: f32,
    /// Joules in one step of the counter.
    unit: f64,
    was: Option<(u32, Instant)>,
}

// The handle is only used behind the lock.
unsafe impl Send for Reader {}

unsafe impl Send for Fans {}

static READER: Mutex<Option<Reader>> = Mutex::new(None);
static FANS: Mutex<Option<Fans>> = Mutex::new(None);
static STATE: Mutex<State> = Mutex::new(State::Off);

pub fn state() -> State {
    STATE.lock().map(|s| s.clone()).unwrap_or_default()
}

fn set(s: State) {
    if let Ok(mut g) = STATE.lock() {
        *g = s;
    }
}

fn is_amd(family: &str) -> bool {
    ["AMD64 Family 23", "AMD64 Family 25", "AMD64 Family 26"].iter().any(|f| family.starts_with(f))
}

/// Intel's Core processors and AMD's Ryzen (Zen).
pub fn supported(family: &str) -> bool {
    family.starts_with("Intel64 Family 6") || is_amd(family)
}

// ------------------------------------------------------------------ reading

/// Degrees from the sensor's value: it counts down from the limit.
fn degrees(raw: u64, limit: f32) -> Option<f32> {
    // Bit 31: the value is valid.
    (raw & 0x8000_0000 != 0).then(|| limit - (raw >> 16 & 0x7f) as f32).filter(|t| (1.0..=125.0).contains(t))
}

fn watts(was: u32, now: u32, secs: f64, unit: f64) -> Option<f32> {
    // The counter starts again from zero now and then.
    let w = now.wrapping_sub(was) as f64 * unit / secs;
    (secs > 0.05 && w < 2000.0).then_some(w as f32)
}

/// The value of AMD's sensor, in eighths of a degree.
fn degrees_amd(raw: u32, extra: f32) -> Option<f32> {
    let mut t = (raw >> 21) as f32 * 0.125;
    // Another scale, which begins at -49.
    if raw & 0x8_0000 != 0 || raw & 0x3_0000 == 0x3_0000 {
        t -= 49.0;
    }
    Some(t - extra).filter(|t| (1.0..=125.0).contains(t))
}

fn amd_extra(name: &str) -> f32 {
    let has = |l: &[&str]| l.iter().any(|w| name.contains(w));
    if has(&["1600X", "1700X", "1800X"]) { 20.0 } else if has(&["2700X"]) { 10.0 } else if has(&["Threadripper 19", "Threadripper 29"]) { 27.0 } else { 0.0 }
}

impl Reader {
    fn open(family: &str, name: &str) -> Result<Reader, String> {
        let amd = is_amd(family);
        let port = Port::open(if amd { AMD } else { INTEL })?;
        // AMD's chip does not tell its limit; 95 is that of most desktop ones.
        let mut r = Reader { port, amd, limit: 95.0, extra: if amd { amd_extra(name) } else { 0.0 }, unit: 0.0, was: None };
        if !amd {
            r.limit = r.ask(LIMIT).map(|v| (v >> 16 & 0xff) as f32).filter(|l| (50.0..=125.0).contains(l)).ok_or("limit")?;
        }
        r.unit = r.ask(if amd { AMD_UNIT } else { UNIT }).map_or(0.0, |v| 1.0 / (1u64 << (v >> 8 & 0x1f)) as f64);
        Ok(r)
    }

    fn ask(&self, what: u32) -> Option<u64> {
        self.port.call("ioctl_read_msr", &[what], true)
    }

    fn heat(&mut self) -> Option<Heat> {
        let temp = if self.amd { degrees_amd(self.port.call("ioctl_read_smn", &[AMD_HEAT], true)? as u32, self.extra) } else { degrees(self.ask(HEAT)?, self.limit) }?;
        let now = self.ask(if self.amd { AMD_ENERGY } else { ENERGY }).map(|v| (v as u32, Instant::now()));
        let w = match (self.was, now) {
            (Some(a), Some(b)) if self.unit > 0.0 => watts(a.0, b.0, (b.1 - a.1).as_secs_f64(), self.unit),
            _ => None,
        };
        self.was = now;
        Some(Heat { temp, limit: self.limit, watts: w })
    }
}

// --------------------------------------------------------------- board fans

/// Fan speeds from the board's monitoring chip (ITE's, as on most Gigabyte
/// boards). Only its number for "which value next" is set, as every such
/// program does; no fan and no setting is changed.
struct Fans {
    port: Port,
    base: u32,
    turn: HANDLE,
}

/// The chips whose fan values are known to lie at the same places.
const CHIPS: [u32; 8] = [0x8613, 0x8620, 0x8628, 0x8686, 0x8688, 0x8689, 0x8696, 0x8728];
const LOW: [u32; 6] = [0x0d, 0x0e, 0x0f, 0x80, 0x82, 0x4c];
const HIGH: [u32; 6] = [0x18, 0x19, 0x1a, 0x81, 0x83, 0x4d];

impl Drop for Fans {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.turn);
        }
    }
}

fn rpm(count: u32) -> Option<u32> {
    // The chip counts how long one turn takes; all ones: it stands still.
    (count > 0x3f && count < 0xffff).then(|| (675_000.0 / count as f32) as u32).filter(|r| *r < 20_000)
}

/// Programs of this kind take turns by a name they all know.
fn in_turn<T>(turn: HANDLE, f: impl FnOnce() -> T) -> Option<T> {
    use windows::Win32::System::Threading::{ReleaseMutex, WaitForSingleObject};
    unsafe {
        // 0: our turn, 0x80: ours because the other program ended.
        if !matches!(WaitForSingleObject(turn, 100).0, 0 | 0x80) {
            return None;
        }
        let r = f();
        let _ = ReleaseMutex(turn);
        Some(r)
    }
}

impl Fans {
    fn open() -> Option<Fans> {
        let turn = unsafe { windows::Win32::System::Threading::CreateMutexW(None, false, w!(r"Global\Access_ISABUS.HTP.Method")).ok()? };
        let mut f = Fans { port: Port::open(BOARD).ok()?, base: 0, turn };
        let p = &f.port;
        let base = in_turn(turn, || {
            p.call("ioctl_select_slot", &[0], false)?;
            // The chip listens only after these four.
            for b in [0x87, 0x01, 0x55, 0x55] {
                p.call("ioctl_pio_outb", &[0x2e, b], false)?;
            }
            let look = || {
                let id = p.call("ioctl_superio_inw", &[0x20], true)? as u32;
                if !CHIPS.contains(&id) {
                    return None;
                }
                p.call("ioctl_find_bars", &[], false)?;
                p.call("ioctl_superio_outb", &[0x07, 0x04], false)?;
                let a = p.call("ioctl_superio_inw", &[0x60], true)? as u32;
                (a >= 0x100 && a & 0xf007 == 0).then_some(a)
            };
            let r = look();
            p.call("ioctl_superio_outb", &[0x02, 0x02], false);
            r
        })??;
        f.base = base;
        // ITE signs its chips with one of these.
        let who = in_turn(turn, || f.get(0x58))??;
        matches!(who, 0x90 | 0x7f).then_some(f)
    }

    fn get(&self, what: u32) -> Option<u32> {
        self.port.call("ioctl_pio_outb", &[self.base + 5, what], false)?;
        self.port.call("ioctl_pio_inb", &[self.base + 6], true).map(|v| v as u32)
    }

    fn read(&self) -> Vec<u32> {
        let one = |l: u32, h: u32| rpm(self.get(l)? | self.get(h)? << 8);
        in_turn(self.turn, || LOW.iter().zip(HIGH).map(|(l, h)| one(*l, h).unwrap_or(0)).collect()).unwrap_or_default()
    }
}

/// Turns a minute of each plug; 0 where nothing turns.
pub fn fans() -> Vec<u32> {
    FANS.lock().ok().and_then(|g| g.as_ref().map(|f| f.read())).unwrap_or_default()
}

/// None while it is switched off.
pub fn read() -> Option<Heat> {
    READER.lock().ok()?.as_mut()?.heat()
}

// ------------------------------------------------------- adding and removing

const MARK: PCWSTR = w!(r"SOFTWARE\KCleaner");
const UNINSTALL: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO");

fn key(path: PCWSTR) -> bool {
    let mut h = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, None, KEY_READ, &mut h).is_ok();
        if ok {
            let _ = RegCloseKey(h);
        }
        ok
    }
}

/// KCleaner added the driver, now or before a crash.
pub fn ours() -> bool {
    key(MARK)
}

fn present() -> bool {
    key(w!(r"SYSTEM\CurrentControlSet\Services\PawnIO"))
}

/// Switches the temperature on, on a thread of its own.
pub fn start(family: String, name: String, wake: impl Fn() + Send + 'static) {
    if matches!(state(), State::Working | State::On) {
        return;
    }
    set(State::Working);
    std::thread::spawn(move || {
        let r = begin(&family, &name);
        set(match &r {
            Ok(()) => State::On,
            Err(e) => State::Failed(e.clone()),
        });
        if r.is_err() {
            remove();
        }
        wake();
    });
}

fn begin(family: &str, name: &str) -> Result<(), String> {
    // Another program may have brought it already; then it is left alone later.
    let mut r = if present() { Reader::open(family, name) } else { Err("PawnIO".into()) };
    // A service without its uninstaller is only a leftover of someone else's.
    let left = !key(UNINSTALL);
    if r.is_err() && (left || ours()) {
        let v = 1u32;
        let marked = unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, MARK, w!("PawnIO"), REG_DWORD.0, Some((&raw const v).cast()), 4) };
        if marked.is_err() {
            return Err(marked.to_hresult().message());
        }
        setup("-install")?;
        // The device appears a moment after the installer ends.
        for _ in 0..20 {
            r = Reader::open(family, name);
            if r.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    *READER.lock().map_err(|_| "lock")? = Some(r?);
    // A board without a known chip simply shows no fans.
    *FANS.lock().map_err(|_| "lock")? = Fans::open();
    Ok(())
}

/// Ends reading, and takes the driver away if KCleaner brought it.
pub fn remove() {
    if let Ok(mut g) = READER.lock() {
        *g = None;
    }
    if let Ok(mut g) = FANS.lock() {
        *g = None;
    }
    if state() == State::On {
        set(State::Off);
    }
    if !ours() || !super::system::is_admin() {
        return;
    }
    if key(UNINSTALL) {
        let _ = setup("-uninstall");
    }
    // Its uninstaller leaves the driver package and the service behind.
    if let Some(sys) = system() {
        for inf in packages(&sys) {
            let _ = Command::new(sys.join("pnputil.exe")).args(["/delete-driver", &inf, "/uninstall"]).creation_flags(NO_WINDOW).output();
        }
        if present() {
            let _ = Command::new(sys.join("sc.exe")).args(["delete", "PawnIO"]).creation_flags(NO_WINDOW).output();
        }
    }
    // The mark stays until everything is really gone, so that it is tried again.
    if !present() {
        unsafe {
            let _ = RegDeleteKeyW(HKEY_LOCAL_MACHINE, MARK);
        }
    }
}

fn system() -> Option<PathBuf> {
    let mut b = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut b)) } as usize;
    (n > 0 && n < b.len()).then(|| PathBuf::from(String::from_utf16_lossy(&b[..n])))
}

/// Driver packages (oem12.inf…) that are PawnIO's own.
fn packages(sys: &Path) -> Vec<String> {
    let Some(dir) = sys.parent().map(|p| p.join("INF")) else { return Vec::new() };
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .filter(|(n, p)| {
            let n = n.to_lowercase();
            n.starts_with("oem") && n.ends_with(".inf") && std::fs::read(p).is_ok_and(|b| is_pawnio(&b))
        })
        .map(|(n, _)| n)
        .collect()
}

fn is_pawnio(inf: &[u8]) -> bool {
    // Such files are plain text or 16-bit; without the zeros both read the same.
    let t: String = inf.iter().filter(|b| **b != 0).map(|b| (*b as char).to_ascii_lowercase()).collect();
    t.lines().any(|l| l.split(';').next().unwrap_or("").split_whitespace().collect::<String>().contains("catalogfile=pawnio.cat"))
}

/// Runs the signed installer from a folder only administrators can write to.
fn setup(what: &str) -> Result<(), String> {
    use std::io::Write;
    let base = unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).map_err(|e| e.message())?;
        let s = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
        PathBuf::from(s)
    };
    let dir = base.join(format!("KCleaner-{}", std::process::id()));
    let run = || -> std::io::Result<Option<i32>> {
        std::fs::create_dir(&dir)?;
        let exe = dir.join("PawnIO_setup.exe");
        // 0x1: others may read it, but not change it, until it is started.
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).share_mode(1).open(&exe)?;
        f.write_all(SETUP)?;
        drop(f);
        let mut c = Command::new(&exe).args([what, "-silent"]).current_dir(&dir).creation_flags(NO_WINDOW).spawn()?;
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(s) = c.try_wait()? {
                return Ok(s.code());
            }
            if Instant::now() > end {
                let _ = c.kill();
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let r = run();
    // The file may be held for a moment after the program ends.
    for _ in 0..20 {
        if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    match r {
        // 3010: done, but Windows wants a restart.
        Ok(Some(0 | 3010)) => Ok(()),
        Ok(c) => Err(format!("PawnIO {}", c.map_or("timeout".into(), |c| c.to_string()))),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensor_values() {
        assert_eq!(degrees(0x8000_0000 | 31 << 16, 100.0), Some(69.0));
        assert_eq!(degrees(0x8000_0000, 100.0), Some(100.0));
        assert_eq!(degrees(31 << 16, 100.0), None, "not valid yet");
        assert_eq!(degrees(0x8000_0000 | 0x7f << 16, 100.0), None);
    }

    #[test]
    fn power_survives_the_counter_starting_again() {
        let unit = 1.0 / 16384.0;
        assert_eq!(watts(0, 16384 * 30, 1.0, unit), Some(30.0));
        assert_eq!(watts(u32::MAX - 16383, 16384 * 29, 1.0, unit), Some(30.0));
        assert_eq!(watts(0, 5, 0.0, unit), None);
    }

    #[test]
    fn only_pawnios_own_package_is_removed() {
        assert!(is_pawnio(b"[Version]\r\nCatalogFile = PawnIO.cat\r\n"));
        let wide: Vec<u8> = "CatalogFile=pawnio.cat".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        assert!(is_pawnio(&wide));
        assert!(!is_pawnio(b"; works with PawnIO\r\nCatalogFile=other.cat"));
        assert!(!is_pawnio(b"; CatalogFile=pawnio.cat"));
    }

    #[test]
    fn processors() {
        assert!(supported("Intel64 Family 6 Model 183 Stepping 1"));
        assert!(supported("AMD64 Family 25 Model 33 Stepping 2"));
        assert!(!supported("AMD64 Family 21 Model 2 Stepping 0") && !supported("ARMv8") && !supported(""));
        assert_eq!((amd_extra("AMD Ryzen 7 2700X"), amd_extra("AMD Ryzen 7 5800X")), (10.0, 0.0));
    }

    #[test]
    fn amd_sensor() {
        assert_eq!(degrees_amd(400 << 21, 0.0), Some(50.0));
        assert_eq!(degrees_amd(800 << 21 | 0x8_0000, 0.0), Some(51.0));
        assert_eq!(degrees_amd(560 << 21, 20.0), Some(50.0));
        assert_eq!(degrees_amd(0, 0.0), None);
    }

    #[test]
    fn fan_speeds() {
        assert_eq!(rpm(675), Some(1000));
        assert_eq!((rpm(0xffff), rpm(0), rpm(0x40)), (None, None, Some(10546)));
    }
}
