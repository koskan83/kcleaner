// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! Known junk: caches, temp folders and rebuildable build output.
//! Only suggestions; the user decides what to delete.

use crate::tree::{DELETED, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    /// Rebuilt or re-downloaded automatically.
    Safe,
    /// Usually fine, but look first (may hold something you want).
    CheckFirst,
}

#[derive(Debug)]
pub struct JunkRule {
    pub id: &'static str,
    /// Path components from the end, case-insensitive; `*` matches any one name.
    /// The last one is the folder's (or file's) own name.
    pub tail: &'static [&'static str],
    /// A file or folder with one of these names must exist beside the match.
    pub marker: &'static [&'static str],
    /// Match files whose name starts with tail's last part (instead of folders).
    pub file_prefix: bool,
    pub risk: Risk,
    pub en: &'static str,
    pub el: &'static str,
}

impl JunkRule {
    /// Folders that Windows and running programs expect to exist: only what is
    /// inside them is offered for deletion.
    pub fn contents_only(&self) -> bool {
        matches!(self.id, "win-user-temp" | "win-temp" | "win-update-dl" | "crashdumps" | "minidump")
    }
}

use Risk::*;

pub static RULES: &[JunkRule] = &[
    JunkRule { id: "node_modules", tail: &["node_modules"], marker: &["package.json"], file_prefix: false, risk: Safe,
        en: "Node.js packages; restored by `npm install`.", el: "Πακέτα Node.js· επανέρχονται με `npm install`." },
    JunkRule { id: "rust-target", tail: &["target"], marker: &["Cargo.toml"], file_prefix: false, risk: Safe,
        en: "Rust build output; rebuilt by `cargo build`.", el: "Αρχεία μεταγλώττισης Rust· ξαναφτιάχνονται με `cargo build`." },
    JunkRule { id: "pycache", tail: &["__pycache__"], marker: &[], file_prefix: false, risk: Safe,
        en: "Python bytecode cache; recreated automatically.", el: "Cache της Python· ξαναδημιουργείται αυτόματα." },
    JunkRule { id: "py-tool-cache", tail: &[".pytest_cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "pytest cache.", el: "Cache του pytest." },
    JunkRule { id: "mypy-cache", tail: &[".mypy_cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "mypy cache.", el: "Cache του mypy." },
    JunkRule { id: "ruff-cache", tail: &[".ruff_cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "Ruff cache.", el: "Cache του Ruff." },
    JunkRule { id: "next", tail: &[".next"], marker: &["package.json"], file_prefix: false, risk: Safe,
        en: "Next.js build output.", el: "Αρχεία build του Next.js." },
    JunkRule { id: "parcel", tail: &[".parcel-cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "Parcel bundler cache.", el: "Cache του Parcel." },
    JunkRule { id: "turbo", tail: &[".turbo"], marker: &["package.json"], file_prefix: false, risk: Safe,
        en: "Turborepo cache.", el: "Cache του Turborepo." },
    JunkRule { id: "gradle-project", tail: &[".gradle"], marker: &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"], file_prefix: false, risk: Safe,
        en: "Gradle project cache.", el: "Cache έργου Gradle." },
    JunkRule { id: "dotnet-obj", tail: &["obj"], marker: &["*.csproj", "*.vbproj", "*.fsproj"], file_prefix: false, risk: Safe,
        en: ".NET intermediate build files.", el: "Ενδιάμεσα αρχεία build του .NET." },
    JunkRule { id: "win-user-temp", tail: &["AppData", "Local", "Temp"], marker: &[], file_prefix: false, risk: Safe,
        en: "Your temporary files. Files in use are skipped by Windows.", el: "Τα προσωρινά σας αρχεία. Όσα χρησιμοποιούνται δεν διαγράφονται." },
    JunkRule { id: "win-temp", tail: &["Windows", "Temp"], marker: &[], file_prefix: false, risk: CheckFirst,
        en: "Windows temporary files (needs admin for some).", el: "Προσωρινά αρχεία των Windows (κάποια θέλουν διαχειριστή)." },
    JunkRule { id: "win-update-dl", tail: &["Windows", "SoftwareDistribution", "Download"], marker: &[], file_prefix: false, risk: CheckFirst,
        en: "Downloaded Windows Update files. Better cleaned with Disk Cleanup.", el: "Λήψεις του Windows Update. Καλύτερα με την Εκκαθάριση δίσκου." },
    JunkRule { id: "crashdumps", tail: &["AppData", "Local", "CrashDumps"], marker: &[], file_prefix: false, risk: Safe,
        en: "Crash dumps of programs.", el: "Αρχεία κατάρρευσης προγραμμάτων." },
    JunkRule { id: "minidump", tail: &["Windows", "Minidump"], marker: &[], file_prefix: false, risk: Safe,
        en: "Windows crash dumps.", el: "Αρχεία κατάρρευσης των Windows." },
    JunkRule { id: "chrome-cache", tail: &["Google", "Chrome", "User Data", "*", "Cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "Chrome browser cache. Close Chrome first.", el: "Cache του Chrome. Κλείστε πρώτα τον Chrome." },
    JunkRule { id: "chrome-code-cache", tail: &["Google", "Chrome", "User Data", "*", "Code Cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "Chrome code cache.", el: "Cache κώδικα του Chrome." },
    JunkRule { id: "edge-cache", tail: &["Microsoft", "Edge", "User Data", "*", "Cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "Edge browser cache. Close Edge first.", el: "Cache του Edge. Κλείστε πρώτα τον Edge." },
    JunkRule { id: "edge-code-cache", tail: &["Microsoft", "Edge", "User Data", "*", "Code Cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "Edge code cache.", el: "Cache κώδικα του Edge." },
    JunkRule { id: "firefox-cache", tail: &["Mozilla", "Firefox", "Profiles", "*", "cache2"], marker: &[], file_prefix: false, risk: Safe,
        en: "Firefox cache. Close Firefox first.", el: "Cache του Firefox. Κλείστε πρώτα τον Firefox." },
    JunkRule { id: "npm-cache", tail: &["AppData", "Local", "npm-cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "npm download cache.", el: "Cache λήψεων του npm." },
    JunkRule { id: "yarn-cache", tail: &["Yarn", "Cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "Yarn download cache.", el: "Cache λήψεων του Yarn." },
    JunkRule { id: "pip-cache", tail: &["pip", "cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "pip download cache.", el: "Cache λήψεων του pip." },
    JunkRule { id: "uv-cache", tail: &["uv", "cache"], marker: &[], file_prefix: false, risk: Safe,
        en: "uv download cache.", el: "Cache λήψεων του uv." },
    JunkRule { id: "nuget", tail: &[".nuget", "packages"], marker: &[], file_prefix: false, risk: CheckFirst,
        en: "NuGet package cache; re-downloaded when needed.", el: "Cache πακέτων NuGet· ξανακατεβαίνουν όταν χρειαστούν." },
    JunkRule { id: "cargo-registry-cache", tail: &[".cargo", "registry", "cache"], marker: &[], file_prefix: false, risk: CheckFirst,
        en: "Downloaded Rust crate archives.", el: "Ληφθέντα πακέτα Rust." },
    JunkRule { id: "thumbcache", tail: &["Microsoft", "Windows", "Explorer", "thumbcache_"], marker: &[], file_prefix: true, risk: Safe,
        en: "Explorer thumbnail cache.", el: "Cache μικρογραφιών της Εξερεύνησης." },
    JunkRule { id: "xdg-cache", tail: &[".cache"], marker: &[], file_prefix: false, risk: CheckFirst,
        en: "Per-user caches of apps and tools (e.g. AI models, pip, uv). Check what is inside.", el: "Cache εφαρμογών και εργαλείων (π.χ. μοντέλα AI, pip, uv). Ελέγξτε τι περιέχει." },
    JunkRule { id: "mac-caches", tail: &["Library", "Caches"], marker: &[], file_prefix: false, risk: CheckFirst,
        en: "Application caches (macOS).", el: "Cache εφαρμογών (macOS)." },
    JunkRule { id: "xcode-derived", tail: &["Xcode", "DerivedData"], marker: &[], file_prefix: false, risk: Safe,
        en: "Xcode build output.", el: "Αρχεία build του Xcode." },
];

#[derive(Debug, Clone, Copy)]
pub struct JunkHit {
    pub node: u32,
    pub rule: &'static JunkRule,
}

impl JunkHit {
    /// What the Delete button of this suggestion removes.
    pub fn targets(&self, t: &Tree) -> Vec<u32> {
        if self.rule.contents_only() { t.live_children(self.node).collect() } else { vec![self.node] }
    }
}

/// What deleting `nodes` on the junk page means: for folders that must stay,
/// their contents. The same for its button, the menus, the toolbar and the
/// Delete key.
pub fn delete_targets(t: &Tree, hits: &[JunkHit], nodes: Vec<u32>) -> Vec<u32> {
    nodes.into_iter().flat_map(|n| hits.iter().find(|h| h.node == n).map_or_else(|| vec![n], |h| h.targets(t))).collect()
}

/// Case-insensitive match against a rule word (all rule words are ASCII).
fn eq_ci(a: &str, b: &str) -> bool {
    b == "*" || a.eq_ignore_ascii_case(b)
}

fn starts_with_ci(name: &str, prefix: &str) -> bool {
    name.len() >= prefix.len() && name.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// Does node `i` match `rule`? Checks the name, then ancestors, then the marker.
/// `above` holds the names of the folders the scan started in, nearest first,
/// so that scanning only `…\AppData\Local` still finds `Temp`.
fn matches(t: &Tree, above: &[String], i: u32, rule: &JunkRule) -> bool {
    let last = rule.tail[rule.tail.len() - 1];
    let name = t.name(i);
    if rule.file_prefix {
        if t.is_dir(i) || !starts_with_ci(name, last) {
            return false;
        }
    } else if !t.is_dir(i) || !eq_ci(name, last) {
        return false;
    }
    let mut anc = t.ancestors(i).filter(|&a| a != 0).map(|a| t.name(a)).chain(above.iter().map(String::as_str));
    for want in rule.tail[..rule.tail.len() - 1].iter().rev() {
        if !anc.next().is_some_and(|a| eq_ci(a, want)) {
            return false;
        }
    }
    if rule.marker.is_empty() {
        return true;
    }
    let parent = t.parent[i as usize];
    if parent == crate::tree::NONE {
        return false;
    }
    t.children(parent).any(|s| {
        let n = t.name(s);
        rule.marker.iter().any(|m| {
            if let Some(ext) = m.strip_prefix('*') {
                n.len() >= ext.len() && n.as_bytes()[n.len() - ext.len()..].eq_ignore_ascii_case(ext.as_bytes())
            } else {
                n.eq_ignore_ascii_case(m)
            }
        })
    })
}

/// A cheap first look, so that of millions of names only a few are compared
/// with every rule: which name lengths occur for each first letter.
struct Quick {
    folder_lengths: [u64; 256],
}

impl Quick {
    fn new() -> Quick {
        let mut folder_lengths = [0u64; 256];
        for r in RULES.iter().filter(|r| !r.file_prefix) {
            let last = r.tail[r.tail.len() - 1].as_bytes();
            folder_lengths[last[0].to_ascii_lowercase() as usize] |= 1 << last.len();
        }
        Quick { folder_lengths }
    }

    fn may_match(&self, name: &str, dir: bool) -> bool {
        let b = name.as_bytes();
        if dir {
            !b.is_empty() && b.len() < 64 && self.folder_lengths[b[0].to_ascii_lowercase() as usize] >> b.len() & 1 == 1
        } else {
            RULES.iter().any(|r| r.file_prefix && starts_with_ci(name, r.tail[r.tail.len() - 1]))
        }
    }
}

/// All junk under `root` (a matched folder is not searched further).
pub fn find_junk(t: &Tree, root: u32) -> Vec<JunkHit> {
    let above: Vec<String> = t
        .root_path
        .components()
        .rev()
        .filter_map(|c| match c {
            std::path::Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let quick = Quick::new();
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        if t.flags[i as usize] & DELETED != 0 {
            continue;
        }
        if i != root
            && quick.may_match(t.name(i), t.is_dir(i))
            && let Some(rule) = RULES.iter().find(|r| matches(t, &above, i, r))
        {
            if t.size[i as usize] > 0 {
                out.push(JunkHit { node: i, rule });
            }
            continue;
        }
        if t.is_dir(i) {
            stack.extend(t.children(i));
        }
    }
    out.sort_unstable_by_key(|h| std::cmp::Reverse(t.size[h.node as usize]));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::{dir, file, find};
    use std::path::PathBuf;

    fn tree() -> Tree {
        let web = dir("web", vec![file("package.json", 10)], vec![dir("node_modules", vec![file("a.js", 500)], vec![])]);
        let notweb = dir("notweb", vec![], vec![dir("node_modules", vec![file("b.js", 700)], vec![])]);
        let rust = dir("rust", vec![file("Cargo.toml", 5)], vec![dir("target", vec![file("x.rlib", 900)], vec![])]);
        let plain = dir("plain", vec![], vec![dir("target", vec![file("aim.png", 50)], vec![])]);
        let temp = dir("AppData", vec![], vec![dir("Local", vec![], vec![dir("Temp", vec![file("t.tmp", 300)], vec![])])]);
        let user = dir("me", vec![], vec![temp]);
        let root = dir("C:\\", vec![], vec![web, notweb, rust, plain, user]);
        Tree::from_dir_node(PathBuf::from("C:\\"), root)
    }

    #[test]
    fn node_modules_needs_package_json() {
        let t = tree();
        let hits = find_junk(&t, 0);
        let ids: Vec<(&str, &str)> = hits.iter().map(|h| (h.rule.id, t.name(t.parent[h.node as usize]))).collect();
        assert!(ids.contains(&("node_modules", "web")));
        assert!(!ids.contains(&("node_modules", "notweb")));
    }

    #[test]
    fn target_needs_cargo_toml() {
        let t = tree();
        let hits = find_junk(&t, 0);
        assert!(hits.iter().any(|h| h.rule.id == "rust-target" && t.name(t.parent[h.node as usize]) == "rust"));
        assert!(!hits.iter().any(|h| t.name(t.parent[h.node as usize]) == "plain"));
    }

    #[test]
    fn rules_look_above_the_scanned_folder() {
        let scan = |at: &str| {
            let root = dir("x", vec![], vec![dir("Temp", vec![file("t.tmp", 300)], vec![]), dir("npm-cache", vec![file("p", 9)], vec![])]);
            let t = Tree::from_dir_node(PathBuf::from(at), root);
            find_junk(&t, 0).iter().map(|h| h.rule.id).collect::<Vec<_>>()
        };
        #[cfg(windows)]
        let (yes, no) = (r"C:\Users\me\AppData\Local", r"C:\Users\me\Local");
        #[cfg(not(windows))]
        let (yes, no) = ("/c/Users/me/AppData/Local", "/c/Users/me/Local");
        assert_eq!(scan(yes), ["win-user-temp", "npm-cache"]);
        assert!(scan(no).is_empty());
    }

    #[test]
    fn the_quick_look_lets_every_rule_through() {
        let q = Quick::new();
        for r in RULES {
            let last = r.tail[r.tail.len() - 1];
            assert!(!last.is_empty() && last.len() < 64 && last != "*", "{}", r.id);
            for name in [last.to_string(), last.to_uppercase(), last.to_lowercase()] {
                assert!(q.may_match(&name, !r.file_prefix), "{}", r.id);
            }
        }
        assert!(!q.may_match("holiday.jpg", false) && !q.may_match("Documents", true));
    }

    #[test]
    fn temp_folders_themselves_are_kept() {
        let t = tree();
        let hits = find_junk(&t, 0);
        let temp = hits.iter().find(|h| h.rule.id == "win-user-temp").unwrap();
        assert_eq!(temp.targets(&t), vec![find(&t, "t.tmp")]);
        let modules = hits.iter().find(|h| h.rule.id == "node_modules").unwrap();
        assert_eq!(modules.targets(&t), vec![modules.node]);
        // The Delete key and the toolbar only know the selected folder.
        assert_eq!(delete_targets(&t, &hits, vec![temp.node]), vec![find(&t, "t.tmp")]);
        let other = find(&t, "plain");
        assert_eq!(delete_targets(&t, &hits, vec![modules.node, other]), vec![modules.node, other]);
    }

    #[test]
    fn path_rule_matches_ancestors() {
        let t = tree();
        let hits = find_junk(&t, 0);
        let temp = find(&t, "Temp");
        assert!(hits.iter().any(|h| h.node == temp && h.rule.id == "win-user-temp"));
        assert_eq!(hits.len(), 3);
        // Sorted largest first: target 900, temp 300... node_modules 500.
        assert_eq!(hits[0].rule.id, "rust-target");
    }
}
