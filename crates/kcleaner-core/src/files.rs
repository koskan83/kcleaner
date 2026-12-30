//! Big files and duplicates in a folder that the user chose. They only ever go to the Recycle Bin.

use crate::win;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS: the content is in the cloud and reading would download it.
const IN_THE_CLOUD: u32 = 0x1000 | 0x40000 | 0x400000;
/// Files here belong to Windows and to programs, not to the user.
const SYSTEM_FOLDERS: [&str; 8] =
    ["Windows", "Windows.old", "Program Files", "Program Files (x86)", "ProgramData", "$Recycle.Bin", "System Volume Information", "Recovery"];
/// Programs need their own copies here, so equal files are not waste.
const NOT_FOR_DUPLICATES: [&str; 3] = ["AppData", "node_modules", "venv"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
    /// Last write, in Windows time.
    pub written: u64,
}

/// `duplicates`: also leaves out the folders of programs and those that start with a dot, such as `.git`.
fn walk(folder: &Path, duplicates: bool, min_size: u64, cancel: &AtomicBool, seen: &AtomicU64) -> Vec<Entry> {
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    let at_drive_root = folder.parent().is_none();
    for entry in folder.read_dir().into_iter().flatten().flatten() {
        if cancel.load(Relaxed) {
            return files;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_symlink() || meta.file_attributes() & IN_THE_CLOUD != 0 {
            continue;
        }
        if meta.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is = |list: &[&str]| list.iter().any(|n| n.eq_ignore_ascii_case(&name));
            let skip = at_drive_root && is(&SYSTEM_FOLDERS) || duplicates && (name.starts_with('.') || is(&NOT_FOR_DUPLICATES));
            if !skip {
                folders.push(entry.path());
            }
            continue;
        }
        seen.fetch_add(1, Relaxed);
        if meta.file_size() >= min_size && meta.file_size() > 0 {
            files.push(Entry { path: entry.path(), size: meta.file_size(), written: meta.last_write_time() });
        }
    }
    files.par_extend(folders.par_iter().flat_map(|f| walk(f, duplicates, min_size, cancel, seen)));
    files
}

/// The biggest files below `folder`, biggest first. `seen` counts files while it runs.
pub fn largest(folder: &Path, count: usize, cancel: &AtomicBool, seen: &AtomicU64) -> Vec<Entry> {
    let mut files = walk(folder, false, 1 << 20, cancel, seen);
    files.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    files.truncate(count);
    files
}

/// Groups of files with exactly the same content, the ones that waste most first.
/// In each group the oldest file is first.
pub fn duplicates(folder: &Path, min_size: u64, cancel: &AtomicBool, seen: &AtomicU64) -> Vec<Vec<Entry>> {
    const START: u64 = 16 * 1024;
    let mut by_size: HashMap<u64, Vec<Entry>> = HashMap::new();
    for file in walk(folder, true, min_size, cancel, seen) {
        by_size.entry(file.size).or_default().push(file);
    }
    let same_size = by_size.into_values().filter(|g| g.len() > 1).flatten().collect();
    // Most files of equal size already differ in the first bytes, so few are read to the end.
    let same_start = group_by_hash(same_size, START, cancel).into_iter().flatten().collect();
    let mut groups = group_by_hash(same_start, u64::MAX, cancel);
    if cancel.load(Relaxed) {
        return Vec::new();
    }
    for group in &mut groups {
        group.sort_by(|a, b| a.written.cmp(&b.written).then_with(|| a.path.cmp(&b.path)));
    }
    groups.sort_by_key(|g| std::cmp::Reverse((g[0].size * (g.len() as u64 - 1), g[0].path.clone())));
    groups
}

fn group_by_hash(files: Vec<Entry>, limit: u64, cancel: &AtomicBool) -> Vec<Vec<Entry>> {
    let hashed: Vec<_> = files.into_par_iter().filter_map(|f| Some((hash(&f.path, limit, cancel).ok()?, f))).collect();
    let mut groups: HashMap<_, (HashSet<_>, Vec<Entry>)> = HashMap::new();
    for ((hash, id), file) in hashed {
        let (ids, group) = groups.entry((file.size, hash)).or_default();
        // Two names of one file (hard links) take the space only once.
        if ids.insert(id) {
            group.push(file);
        }
    }
    groups.into_values().map(|(_, g)| g).filter(|g| g.len() > 1).collect()
}

type FileId = (u32, u64);

fn hash(path: &Path, limit: u64, cancel: &AtomicBool) -> io::Result<(blake3::Hash, FileId)> {
    let file = File::open(path)?;
    let id = win::file_id(&file)?;
    let mut reader = file.take(limit);
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; 1 << 18];
    loop {
        if cancel.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match reader.read(&mut buffer)? {
            0 => return Ok((hasher.finalize(), id)),
            n => hasher.update(&buffer[..n]),
        };
    }
}

fn unchanged(file: &Entry) -> bool {
    file.path.symlink_metadata().is_ok_and(|m| m.is_file() && (m.file_size(), m.last_write_time()) == (file.size, file.written))
}

/// Moves a file to the Recycle Bin, if it has not changed since the search.
pub fn recycle(file: &Entry) -> Result<(), String> {
    if !unchanged(file) {
        return Err("Το αρχείο άλλαξε μετά την αναζήτηση".into());
    }
    win::recycle(&file.path)
}

/// Whether removing the `chosen` files of a group leaves at least one copy that is still there.
pub fn leaves_a_copy(group: &[Entry], chosen: &HashSet<PathBuf>) -> bool {
    group.iter().any(|f| !chosen.contains(&f.path) && unchanged(f))
}
