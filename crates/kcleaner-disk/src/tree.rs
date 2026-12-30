// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! Flat arena holding the scanned file tree.
//!
//! Nodes are numbered with `u32`. Node 0 is the scan root. The children of a
//! node are stored contiguously (`first_child .. first_child + child_count`),
//! and every child has a larger index than its parent, so directory totals can
//! be computed with a single reverse pass.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

pub const DIR: u8 = 1;
pub const LINK: u8 = 2;
pub const CLOUD: u8 = 4;
pub const COMPRESSED: u8 = 8;
pub const ERROR: u8 = 16;
pub const DELETED: u8 = 32;
/// Folder not fully scanned: the scan was stopped, or something in it could
/// not be read.
pub const INCOMPLETE: u8 = 64;
/// Name that cannot be rebuilt exactly (invalid Unicode, or ends in a dot/space
/// on Windows); never deleted, because Windows could act on a different file.
pub const ODD_NAME: u8 = 128;

pub const NONE: u32 = u32::MAX;

/// One file found during the scan (before it is placed in the arena).
#[derive(Debug, Clone, Default)]
pub struct FileRec {
    pub name: String,
    pub size: u64,
    pub alloc: u64,
    pub mtime: i64,
    pub flags: u8,
}

/// A scanned directory, as produced by the scanner (nested form).
#[derive(Debug, Default)]
pub struct DirNode {
    pub name: String,
    pub mtime: i64,
    pub flags: u8,
    pub files: Vec<FileRec>,
    pub dirs: Vec<DirNode>,
}

#[derive(Debug, Default, Clone)]
pub struct Tree {
    /// Absolute path of the scan root.
    pub root_path: PathBuf,
    name_bytes: Vec<u8>,
    name_pos: Vec<(u32, u32)>,
    pub parent: Vec<u32>,
    pub first_child: Vec<u32>,
    pub child_count: Vec<u32>,
    pub size: Vec<u64>,
    pub alloc: Vec<u64>,
    /// Number of files in the subtree (1 for a file).
    pub files: Vec<u64>,
    pub mtime: Vec<i64>,
    pub flags: Vec<u8>,
    /// Index into `exts` (0 = no extension). Directories use 0.
    pub ext: Vec<u16>,
    pub exts: Vec<String>,
}

impl Tree {
    pub fn len(&self) -> usize {
        self.parent.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parent.is_empty()
    }

    pub fn name(&self, i: u32) -> &str {
        let (start, len) = self.name_pos[i as usize];
        // Names are always pushed from valid `&str`s.
        std::str::from_utf8(&self.name_bytes[start as usize..(start + len) as usize]).unwrap_or("?")
    }

    pub fn children(&self, i: u32) -> Range<u32> {
        let f = self.first_child[i as usize];
        f..f + self.child_count[i as usize]
    }

    /// Children that have not been deleted.
    pub fn live_children(&self, i: u32) -> impl Iterator<Item = u32> + '_ {
        self.children(i).filter(move |&c| !self.has(c, DELETED))
    }

    pub fn has(&self, i: u32, flag: u8) -> bool {
        self.flags[i as usize] & flag != 0
    }

    pub fn is_dir(&self, i: u32) -> bool {
        self.has(i, DIR)
    }

    pub fn ext_name(&self, i: u32) -> &str {
        &self.exts[self.ext[i as usize] as usize]
    }

    /// Ancestors of `i`, nearest first, ending with the root. Does not include `i`.
    pub fn ancestors(&self, i: u32) -> impl Iterator<Item = u32> + '_ {
        let mut cur = self.parent[i as usize];
        std::iter::from_fn(move || {
            if cur == NONE {
                None
            } else {
                let r = cur;
                cur = self.parent[cur as usize];
                Some(r)
            }
        })
    }

    pub fn is_ancestor_or_self(&self, anc: u32, i: u32) -> bool {
        anc == i || self.ancestors(i).any(|a| a == anc)
    }

    /// Full path of node `i`.
    pub fn path(&self, i: u32) -> PathBuf {
        let mut parts: Vec<&str> = Vec::new();
        let mut cur = i;
        while cur != 0 && cur != NONE {
            parts.push(self.name(cur));
            cur = self.parent[cur as usize];
        }
        let mut p = self.root_path.clone();
        for part in parts.iter().rev() {
            p.push(part);
        }
        p
    }

    /// Mark `i` (and therefore its subtree) as deleted and subtract its totals
    /// from every ancestor. Returns false if it was already deleted.
    pub fn remove(&mut self, i: u32) -> bool {
        if self.has(i, DELETED) || self.has_deleted_ancestor(i) {
            return false;
        }
        self.flags[i as usize] |= DELETED;
        let (s, a, f) = (self.size[i as usize], self.alloc[i as usize], self.files[i as usize]);
        let ancestors: Vec<u32> = self.ancestors(i).collect();
        for p in ancestors {
            let p = p as usize;
            self.size[p] -= s;
            self.alloc[p] -= a;
            self.files[p] -= f;
        }
        true
    }

    fn has_deleted_ancestor(&self, i: u32) -> bool {
        self.ancestors(i).any(|a| self.has(a, DELETED))
    }

    /// True if `i` or any ancestor was deleted.
    pub fn is_gone(&self, i: u32) -> bool {
        self.has(i, DELETED) || self.has_deleted_ancestor(i)
    }

    /// True if `i` or anything below it has one of the `mask` flags.
    pub fn subtree_has(&self, i: u32, mask: u8) -> bool {
        let mut stack = vec![i];
        while let Some(x) = stack.pop() {
            if self.flags[x as usize] & mask != 0 {
                return true;
            }
            if self.is_dir(x) {
                stack.extend(self.children(x));
            }
        }
        false
    }

    /// Number of folders in the subtree of `i`, including `i` if it is a folder.
    pub fn count_dirs(&self, i: u32) -> u64 {
        let mut n = 0;
        let mut stack = vec![i];
        while let Some(x) = stack.pop() {
            if self.is_dir(x) && !self.has(x, DELETED) {
                n += 1;
                stack.extend(self.children(x));
            }
        }
        n
    }

    /// Build the arena from the scanner's nested form.
    pub fn from_dir_node(root_path: PathBuf, root: DirNode) -> Tree {
        let mut b = Builder::default();
        b.tree.root_path = root_path;
        b.tree.exts.push(String::new());
        b.push_node(&root.name, NONE, root.mtime, root.flags | DIR, 0, 0, 0);
        // BFS: when a directory is taken off the queue its children are pushed
        // as one contiguous block.
        let mut queue: std::collections::VecDeque<(u32, DirNode)> = std::collections::VecDeque::new();
        queue.push_back((0, root));
        while let Some((idx, dir)) = queue.pop_front() {
            let first = b.tree.len() as u32;
            let count = (dir.dirs.len() + dir.files.len()) as u32;
            b.tree.first_child[idx as usize] = first;
            b.tree.child_count[idx as usize] = count;
            let mut sub = Vec::with_capacity(dir.dirs.len());
            for d in dir.dirs.into_iter() {
                let i = b.push_node(&d.name, idx, d.mtime, d.flags | DIR, 0, 0, 0);
                sub.push((i, d));
            }
            for f in dir.files.iter() {
                let ext = b.ext_id(&f.name);
                b.push_node(&f.name, idx, f.mtime, f.flags & !DIR, f.size, f.alloc, ext);
            }
            for s in sub {
                queue.push_back(s);
            }
        }
        b.tree.finalize();
        b.tree.shrink_to_fit();
        b.tree
    }

    /// Give back the spare capacity left over from building.
    pub fn shrink_to_fit(&mut self) {
        self.name_bytes.shrink_to_fit();
        self.name_pos.shrink_to_fit();
        self.parent.shrink_to_fit();
        self.first_child.shrink_to_fit();
        self.child_count.shrink_to_fit();
        self.size.shrink_to_fit();
        self.alloc.shrink_to_fit();
        self.files.shrink_to_fit();
        self.mtime.shrink_to_fit();
        self.flags.shrink_to_fit();
        self.ext.shrink_to_fit();
    }

    /// Recompute directory totals from the leaves.
    pub fn finalize(&mut self) {
        for i in 0..self.len() {
            if self.is_dir(i as u32) {
                self.size[i] = 0;
                self.alloc[i] = 0;
                self.files[i] = 0;
            } else {
                // Links are listed but are not files of their own.
                self.files[i] = if self.flags[i] & LINK != 0 { 0 } else { 1 };
            }
        }
        for i in (1..self.len()).rev() {
            if self.has(i as u32, DELETED) {
                continue;
            }
            let p = self.parent[i] as usize;
            self.size[p] += self.size[i];
            self.alloc[p] += self.alloc[i];
            self.files[p] += self.files[i];
        }
    }
}

#[derive(Default)]
struct Builder {
    tree: Tree,
    ext_ids: HashMap<String, u16>,
}

impl Builder {
    #[allow(clippy::too_many_arguments)]
    fn push_node(&mut self, name: &str, parent: u32, mtime: i64, flags: u8, size: u64, alloc: u64, ext: u16) -> u32 {
        let t = &mut self.tree;
        let idx = t.parent.len() as u32;
        let start = t.name_bytes.len() as u32;
        t.name_bytes.extend_from_slice(name.as_bytes());
        t.name_pos.push((start, name.len() as u32));
        t.parent.push(parent);
        t.first_child.push(0);
        t.child_count.push(0);
        t.size.push(size);
        t.alloc.push(alloc);
        t.files.push(if flags & (DIR | LINK) != 0 { 0 } else { 1 });
        t.mtime.push(mtime);
        t.flags.push(flags);
        t.ext.push(ext);
        idx
    }

    fn ext_id(&mut self, name: &str) -> u16 {
        let Some(ext) = extension_of(name) else { return 0 };
        if let Some(&id) = self.ext_ids.get(&ext) {
            return id;
        }
        if self.tree.exts.len() >= u16::MAX as usize {
            return 0;
        }
        let id = self.tree.exts.len() as u16;
        self.tree.exts.push(ext.clone());
        self.ext_ids.insert(ext, id);
        id
    }
}

/// Lower-case extension without the dot, if the name has a sensible one.
pub fn extension_of(name: &str) -> Option<String> {
    let ext = Path::new(name).extension()?.to_str()?;
    if ext.is_empty() || ext.len() > 16 {
        return None;
    }
    Some(ext.to_lowercase())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn file(name: &str, size: u64) -> FileRec {
        FileRec { name: name.into(), size, alloc: size.div_ceil(4096) * 4096, mtime: 0, flags: 0 }
    }

    pub fn dir(name: &str, files: Vec<FileRec>, dirs: Vec<DirNode>) -> DirNode {
        DirNode { name: name.into(), mtime: 0, flags: DIR, files, dirs }
    }

    /// root
    /// ├── a/ (x.txt 100, y.mp4 1000, deep/ (z.bin 10))
    /// ├── b/ (empty)
    /// └── top.iso 5000
    pub fn sample() -> Tree {
        let deep = dir("deep", vec![file("z.bin", 10)], vec![]);
        let a = dir("a", vec![file("x.txt", 100), file("y.mp4", 1000)], vec![deep]);
        let b = dir("b", vec![], vec![]);
        let root = dir("root", vec![file("top.iso", 5000)], vec![a, b]);
        Tree::from_dir_node(PathBuf::from("R:\\root"), root)
    }

    pub fn find(t: &Tree, name: &str) -> u32 {
        (0..t.len() as u32).find(|&i| t.name(i) == name).expect(name)
    }

    #[test]
    fn totals_sum_children() {
        let t = sample();
        assert_eq!(t.size[0], 6110);
        assert_eq!(t.size[find(&t, "a") as usize], 1110);
        assert_eq!(t.size[find(&t, "deep") as usize], 10);
        // top.iso 8192 + x.txt 4096 + y.mp4 4096 + z.bin 4096
        assert_eq!(t.alloc[0], 8192 + 4096 * 3);
        for i in 0..t.len() as u32 {
            if t.is_dir(i) {
                let s: u64 = t.children(i).map(|c| t.size[c as usize]).sum();
                assert_eq!(s, t.size[i as usize], "node {}", t.name(i));
            }
        }
    }

    #[test]
    fn file_counts() {
        let t = sample();
        assert_eq!(t.files[0], 4);
        assert_eq!(t.files[find(&t, "a") as usize], 3);
        assert_eq!(t.files[find(&t, "b") as usize], 0);
        assert_eq!(t.count_dirs(0), 4);
    }

    #[test]
    fn children_are_contiguous_and_after_parent() {
        let t = sample();
        for i in 0..t.len() as u32 {
            for c in t.children(i) {
                assert_eq!(t.parent[c as usize], i);
                assert!(c > i);
            }
        }
    }

    #[test]
    fn remove_subtracts_up_chain() {
        let mut t = sample();
        let deep = find(&t, "deep");
        assert!(t.remove(deep));
        assert_eq!(t.size[0], 6100);
        assert_eq!(t.size[find(&t, "a") as usize], 1100);
        assert_eq!(t.files[0], 3);
        assert!(!t.remove(deep), "second remove is a no-op");
        let z = find(&t, "z.bin");
        assert!(!t.remove(z), "child of deleted folder");
        assert!(t.is_gone(z));
        assert_eq!(t.size[0], 6100);
        assert_eq!(t.live_children(find(&t, "a")).count(), 2);
    }

    #[test]
    fn empty_dir_zero() {
        let t = Tree::from_dir_node(PathBuf::from("X:\\"), dir("", vec![], vec![]));
        assert_eq!(t.len(), 1);
        assert_eq!(t.size[0], 0);
        assert_eq!(t.files[0], 0);
        assert!(t.children(0).is_empty());
    }

    #[test]
    fn path_joins_names() {
        let t = sample();
        assert_eq!(t.path(0), PathBuf::from("R:\\root"));
        assert_eq!(t.path(find(&t, "z.bin")), PathBuf::from("R:\\root").join("a").join("deep").join("z.bin"));
    }

    #[test]
    fn extensions_interned_lowercase() {
        let t = Tree::from_dir_node(
            PathBuf::from("X:\\"),
            dir("", vec![file("A.MP4", 1), file("b.mp4", 1), file("noext", 1), file(".hidden", 1)], vec![]),
        );
        let a = find(&t, "A.MP4");
        let b = find(&t, "b.mp4");
        assert_eq!(t.ext_name(a), "mp4");
        assert_eq!(t.ext[a as usize], t.ext[b as usize]);
        assert_eq!(t.ext_name(find(&t, "noext")), "");
        assert_eq!(t.ext_name(find(&t, ".hidden")), "");
    }
}
