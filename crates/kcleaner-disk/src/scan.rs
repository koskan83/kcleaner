// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! Parallel, read-only directory scanner.
//!
//! Each directory is listed once with `read_dir`; on Windows the metadata of
//! every entry comes from that listing, so no file is opened. Sub-folders are
//! scanned in parallel with rayon. Links (symlinks, junctions, mount points)
//! are recorded but never entered.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use rayon::prelude::*;

use crate::fsinfo;
use crate::tree::{DIR, DirNode, ERROR, FileRec, INCOMPLETE, LINK, ODD_NAME, Tree};

#[derive(Default)]
pub struct ScanProgress {
    pub files: AtomicU64,
    pub dirs: AtomicU64,
    pub bytes: AtomicU64,
    pub errors: AtomicU64,
    pub cancel: AtomicBool,
    pub current: Mutex<String>,
}

impl ScanProgress {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }
}

struct Ctx<'a> {
    progress: &'a ScanProgress,
    cluster: u64,
    #[cfg(unix)]
    dev: u64,
}

/// Scan `root` and return the finished tree. If cancelled, the tree holds
/// what was found so far.
pub fn scan(root: &Path, progress: &ScanProgress) -> Tree {
    let root = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    let ctx = Ctx {
        progress,
        cluster: fsinfo::cluster_size(&root),
        #[cfg(unix)]
        dev: {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(&root).map(|m| m.dev()).unwrap_or(0)
        },
    };
    let mtime = std::fs::metadata(&root).map(|m| fsinfo::mtime_secs(&m)).unwrap_or(0);
    let mut node = scan_dir(&root, display_name(&root), mtime, 0, &ctx);
    node.flags |= DIR;
    Tree::from_dir_node(root, node)
}

fn display_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// A name we cannot rebuild into exactly the same path later.
fn odd_name(os: &std::ffi::OsStr) -> bool {
    match os.to_str() {
        None => true,
        Some(s) => cfg!(windows) && (s.ends_with('.') || s.ends_with(' ')),
    }
}

fn scan_dir(path: &Path, name: String, mtime: i64, flags: u8, ctx: &Ctx) -> DirNode {
    let mut node = DirNode { name, mtime, flags: DIR | flags, files: Vec::new(), dirs: Vec::new() };
    let p = ctx.progress;
    if p.cancelled() {
        node.flags |= INCOMPLETE;
        return node;
    }
    p.dirs.fetch_add(1, Relaxed);
    if let Ok(mut cur) = p.current.try_lock() {
        cur.clear();
        cur.push_str(&path.to_string_lossy());
    }
    let rd = match std::fs::read_dir(path) {
        Ok(rd) => rd,
        Err(_) => {
            node.flags |= ERROR;
            p.errors.fetch_add(1, Relaxed);
            return node;
        }
    };
    let mut subdirs: Vec<(PathBuf, String, i64, u8)> = Vec::new();
    let (mut nfiles, mut nbytes) = (0u64, 0u64);
    // Something in here could not be read, so its size is not the whole truth:
    // deleting the folder must say so.
    let missed = |node: &mut DirNode| {
        node.flags |= INCOMPLETE;
        p.errors.fetch_add(1, Relaxed);
    };
    for entry in rd {
        let Ok(entry) = entry else {
            missed(&mut node);
            continue;
        };
        let os_name = entry.file_name();
        let odd = if odd_name(&os_name) { ODD_NAME } else { 0 };
        let name = os_name.to_string_lossy().into_owned();
        let Ok(ft) = entry.file_type() else {
            missed(&mut node);
            continue;
        };
        let md = entry.metadata();
        if ft.is_symlink() {
            let mtime = md.as_ref().map(fsinfo::mtime_secs).unwrap_or(0);
            node.files.push(FileRec { name, size: 0, alloc: 0, mtime, flags: LINK | odd });
            continue;
        }
        let Ok(md) = md else {
            missed(&mut node);
            continue;
        };
        if ft.is_dir() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if md.dev() != ctx.dev {
                    // Another file system mounted here: do not cross into it.
                    node.files.push(FileRec { name, size: 0, alloc: 0, mtime: fsinfo::mtime_secs(&md), flags: LINK });
                    continue;
                }
            }
            subdirs.push((entry.path(), name, fsinfo::mtime_secs(&md), odd));
        } else {
            let mut rec = fsinfo::file_rec(name, &md, ctx.cluster, &|| entry.path());
            rec.flags |= odd;
            nfiles += 1;
            nbytes += rec.size;
            node.files.push(rec);
        }
    }
    p.files.fetch_add(nfiles, Relaxed);
    p.bytes.fetch_add(nbytes, Relaxed);
    node.dirs = subdirs.into_par_iter().map(|(path, name, mtime, f)| scan_dir(&path, name, mtime, f, ctx)).collect();
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(p: &Path, n: usize) {
        fs::write(p, vec![7u8; n]).unwrap();
    }

    #[test]
    fn scan_sums_files() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("a.txt"), 1000);
        fs::create_dir_all(d.path().join("sub/deeper")).unwrap();
        write(&d.path().join("sub/b.bin"), 2500);
        write(&d.path().join("sub/deeper/c.mp4"), 12345);
        let prog = ScanProgress::default();
        let t = scan(d.path(), &prog);
        assert_eq!(t.size[0], 1000 + 2500 + 12345);
        assert_eq!(t.files[0], 3);
        assert_eq!(t.count_dirs(0), 3);
        assert_eq!(prog.files.load(Relaxed), 3);
        assert_eq!(prog.errors.load(Relaxed), 0);
        assert!(t.alloc[0] >= t.size[0]);
        let c = (0..t.len() as u32).find(|&i| t.name(i) == "c.mp4").unwrap();
        assert_eq!(t.path(c), std::path::absolute(d.path()).unwrap().join("sub").join("deeper").join("c.mp4"));
    }

    #[test]
    fn scan_counts_empty_dir() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("empty")).unwrap();
        let t = scan(d.path(), &ScanProgress::default());
        assert_eq!(t.size[0], 0);
        assert_eq!(t.files[0], 0);
        assert_eq!(t.count_dirs(0), 2);
    }

    #[test]
    fn scan_skips_symlink_dir() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("target");
        fs::create_dir(&target).unwrap();
        write(&target.join("big.bin"), 5000);
        let link = d.path().join("link");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(&target, &link).is_ok()
            || std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&target, &link).is_ok();
        if !made {
            eprintln!("could not create a link; skipping");
            return;
        }
        let t = scan(d.path(), &ScanProgress::default());
        assert_eq!(t.size[0], 5000, "link target must be counted once");
        let l = (0..t.len() as u32).find(|&i| t.name(i) == "link").unwrap();
        assert!(t.has(l, LINK));
        assert!(!t.is_dir(l));
        assert_eq!(t.files[0], 1, "a link is not a file");
    }

    #[test]
    fn scan_cancel_returns_partial_tree() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("a"), 10);
        let prog = ScanProgress::default();
        prog.cancel.store(true, Relaxed);
        let t = scan(d.path(), &prog);
        assert_eq!(t.len(), 1);
        assert_eq!(t.size[0], 0);
        assert!(t.has(0, INCOMPLETE), "stopped folders are marked");
    }
}
