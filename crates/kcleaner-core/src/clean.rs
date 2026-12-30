//! Analysis and cleaning. Only files that an analysis found can be deleted.

use crate::rules::{Bases, Rule, Special, matches};
use crate::win::{self, Refusal};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashSet};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{SystemTime, UNIX_EPOCH};

const REPARSE_POINT: u32 = 0x400;
/// 100 ns units, from the year 1601 (Windows) to 1970 (Unix).
const UNIX_EPOCH_IN_WINDOWS: u64 = 116_444_736_000_000_000;
const DAY: u64 = 86_400 * 10_000_000;

#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub size: u64,
    /// Last write, in Windows time: a file that changed after the analysis is not deleted.
    written: u64,
    /// Which of [`Found::roots`] it is in.
    root: usize,
}

#[derive(Clone, Debug)]
struct RootFolder {
    path: PathBuf,
    base: PathBuf,
}

/// What the analysis of one rule found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub items: Vec<Item>,
    pub bytes: u64,
    /// The number of files. For the Recycle Bin there are no `items`.
    pub count: u64,
    /// Folders that could not be read.
    pub unreadable: u64,
    roots: Vec<RootFolder>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub deleted: u64,
    pub freed: u64,
    pub in_use: u64,
    pub denied: u64,
    /// Changed since the analysis, or no longer in the expected place.
    pub skipped: u64,
    /// The whole rule was skipped because this program runs.
    pub blocked_by: Option<String>,
    pub error: Option<String>,
}

pub fn now() -> u64 {
    let unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    UNIX_EPOCH_IN_WINDOWS + unix.as_nanos() as u64 / 100
}

/// The program that must be closed before this rule can run, if any.
pub fn blocked_by(rule: &Rule, running: &HashSet<String>) -> Option<String> {
    rule.processes.iter().find(|p| running.contains(&p.to_lowercase())).cloned()
}

/// Finds what a rule would delete, without changing anything.
pub fn analyze(rule: &Rule, bases: &Bases, now: u64, cancel: &AtomicBool) -> Found {
    let mut found = Found::default();
    if let Some(Special::RecycleBin) = rule.special {
        (found.bytes, found.count) = win::recycle_bin().unwrap_or_default();
        return found;
    }
    let newest = now.saturating_sub(rule.min_age_days * DAY);
    let mut seen = HashSet::new();
    for target in &rule.targets {
        let base = bases.get(target.base);
        for pattern in &target.paths {
            for path in expand(base, pattern) {
                let walk = Walk { files: &target.files, recursive: target.recursive, newest, root: found.roots.len(), cancel };
                let (items, unreadable) = walk.folder(&path);
                found.items.extend(items.into_iter().filter(|i| seen.insert(i.path.clone())));
                found.unreadable += unreadable;
                found.roots.push(RootFolder { path, base: base.into() });
            }
        }
    }
    found.count = found.items.len() as u64;
    found.bytes = found.items.iter().map(|i| i.size).sum();
    found
}

/// The folders that match a pattern such as `Profiles/*/cache2`. Links are not followed.
fn expand(base: &Path, pattern: &str) -> Vec<PathBuf> {
    let real_folder = |p: &PathBuf| p.symlink_metadata().is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE_POINT == 0);
    pattern.split('/').fold(vec![base.to_path_buf()], |folders, part| {
        let next = folders.iter().flat_map(|folder| {
            if !part.contains('*') {
                return vec![folder.join(part)];
            }
            let entries = folder.read_dir().into_iter().flatten().flatten();
            entries.filter(|e| matches(part, &e.file_name().to_string_lossy())).map(|e| e.path()).collect()
        });
        next.filter(real_folder).collect()
    })
}

struct Walk<'a> {
    files: &'a [String],
    recursive: bool,
    newest: u64,
    root: usize,
    cancel: &'a AtomicBool,
}

impl Walk<'_> {
    /// The files to delete and the number of unreadable folders. Reads many folders at once: a Temp folder
    /// can have hundreds of thousands of files.
    fn folder(&self, folder: &Path) -> (Vec<Item>, u64) {
        let (mut items, mut folders) = (Vec::new(), Vec::new());
        let Ok(entries) = folder.read_dir() else { return (items, 1) };
        for entry in entries.flatten() {
            if self.cancel.load(Relaxed) {
                return (items, 0);
            }
            // On Windows this is the entry itself, never what a link points to.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & REPARSE_POINT != 0 {
                continue;
            }
            if meta.is_dir() {
                if self.recursive {
                    folders.push(entry.path());
                }
                continue;
            }
            // A file from an archive can have an old write time although it was just unpacked.
            let newest = meta.last_write_time().max(meta.creation_time());
            if newest <= self.newest && self.files.iter().any(|f| matches(f, &entry.file_name().to_string_lossy())) {
                items.push(Item { path: entry.path(), size: meta.file_size(), written: meta.last_write_time(), root: self.root });
            }
        }
        let below: Vec<_> = folders.par_iter().map(|f| self.folder(f)).collect();
        let mut unreadable = 0;
        for (more, count) in below {
            items.extend(more);
            unreadable += count;
        }
        (items, unreadable)
    }
}

/// Deletes for good what `analyze` found.
pub fn clean(rule: &Rule, found: &Found, cancel: &AtomicBool) -> Report {
    let mut report = Report::default();
    // Asked again here: the browser may have been opened after the analysis.
    if !rule.processes.is_empty() {
        match win::running_processes() {
            Ok(running) => report.blocked_by = blocked_by(rule, &running),
            Err(e) => report.error = Some(e.to_string()),
        }
        if report.blocked_by.is_some() || report.error.is_some() {
            return report;
        }
    }
    if let Some(Special::RecycleBin) = rule.special {
        if found.count > 0 {
            match win::empty_recycle_bin() {
                Ok(()) => (report.deleted, report.freed) = (found.count, found.bytes),
                Err(e) => report.error = Some(e.to_string()),
            }
        }
        return report;
    }

    // A folder that became a link to outside its base is not cleaned at all.
    let real_root = |r: &RootFolder| {
        let (root, base) = (win::real_folder(&r.path).ok()?, win::real_folder(&r.base).ok()?);
        (root != base && root.starts_with(&base)).then_some(root)
    };
    let roots: Vec<Option<PathBuf>> = found.roots.iter().map(real_root).collect();
    let mut emptied = BTreeSet::new();
    for item in &found.items {
        if cancel.load(Relaxed) {
            break;
        }
        let Some(root) = &roots[item.root] else {
            report.skipped += 1;
            continue;
        };
        match win::delete_file(&item.path, root, (item.size, item.written)) {
            Ok(()) => {
                report.deleted += 1;
                report.freed += item.size;
                let top = &found.roots[item.root].path;
                let parents = item.path.ancestors().skip(1).take_while(|p| p != top);
                emptied.extend(parents.map(|p| (p.to_path_buf(), item.root)));
            }
            Err(Refusal::InUse) => report.in_use += 1,
            Err(Refusal::Denied) => report.denied += 1,
            Err(Refusal::Changed | Refusal::Outside | Refusal::Other) => report.skipped += 1,
        }
    }
    // The deepest first. A folder that still has files stays: Windows refuses to delete it.
    for (folder, root) in emptied.iter().rev() {
        if let Some(root) = &roots[*root] {
            let _ = win::delete_empty_folder(folder, root);
        }
    }
    report
}
