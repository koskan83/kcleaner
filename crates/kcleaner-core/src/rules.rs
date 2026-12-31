//! The cleaning rules: read from `rules.toml`, which is built into the program.

use crate::win;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Windows,
    Browsers,
    Apps,
    Dev,
}

impl Category {
    pub const ALL: [Category; 4] = [Category::Windows, Category::Browsers, Category::Apps, Category::Dev];

    pub fn title(self) -> &'static str {
        match self {
            Category::Windows => "Windows",
            Category::Browsers => "Browsers",
            Category::Apps => "Εφαρμογές",
            Category::Dev => "Προγραμματισμός",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    Local,
    Roaming,
    Home,
    ProgramData,
    Windows,
}

/// Where each [`Base`] is on this computer.
#[derive(Clone, Debug)]
pub struct Bases {
    pub local: PathBuf,
    pub roaming: PathBuf,
    pub home: PathBuf,
    pub program_data: PathBuf,
    pub windows: PathBuf,
}

impl Bases {
    /// Asks Windows. Environment variables are not used: any program can change them.
    pub fn system() -> Option<Bases> {
        Some(Bases {
            local: win::known_folder(win::Folder::Local)?,
            roaming: win::known_folder(win::Folder::Roaming)?,
            home: win::known_folder(win::Folder::Home)?,
            program_data: win::known_folder(win::Folder::ProgramData)?,
            windows: win::known_folder(win::Folder::Windows)?,
        })
    }

    pub fn get(&self, base: Base) -> &Path {
        match base {
            Base::Local => &self.local,
            Base::Roaming => &self.roaming,
            Base::Home => &self.home,
            Base::ProgramData => &self.program_data,
            Base::Windows => &self.windows,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Special {
    RecycleBin,
    /// What cargo built, wherever it is on the disks.
    RustBuilds,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub base: Base,
    pub paths: Vec<String>,
    #[serde(default = "all_files")]
    pub files: Vec<String>,
    #[serde(default = "yes")]
    pub recursive: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub category: Category,
    pub name: String,
    pub description: String,
    /// What the user loses or has to wait for, shown before cleaning.
    #[serde(default)]
    pub warning: String,
    /// Selected the first time the program runs.
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub admin: bool,
    #[serde(default)]
    pub min_age_days: u64,
    #[serde(default)]
    pub processes: Vec<String>,
    #[serde(default)]
    pub targets: Vec<Target>,
    #[serde(default)]
    pub special: Option<Special>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chromium {
    id: String,
    name: String,
    process: String,
    roots: Vec<Root>,
}

#[derive(Deserialize)]
struct Root {
    base: Base,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    rule: Vec<Rule>,
    chromium: Vec<Chromium>,
}

fn yes() -> bool {
    true
}

fn all_files() -> Vec<String> {
    vec!["*".into()]
}

/// All the rules, grouped by category.
pub fn builtin() -> Vec<Rule> {
    let file: RuleFile = toml::from_str(include_str!("rules.toml")).expect("rules.toml is checked by the tests");
    let mut rules: Vec<Rule> = file.chromium.iter().flat_map(chromium_rules).chain(file.rule).collect();
    rules.sort_by_key(|r| r.category as u8);
    rules
}

fn chromium_rules(browser: &Chromium) -> Vec<Rule> {
    // Some data is kept next to the profiles and some inside each one.
    let targets = |folders: &[&str], files: &[&str], recursive: bool| -> Vec<Target> {
        let paths = |root: &str| {
            let join = |parts: [&str; 3]| parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join("/");
            folders.iter().flat_map(|f| [join([root, "", f]), join([root, "*", f])]).collect()
        };
        let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
        browser
            .roots
            .iter()
            .map(|r| Target { base: r.base, paths: paths(&r.path), files: files.clone(), recursive })
            .collect()
    };
    let rule = |kind: &str, name: &str, description: &str, warning: &str, targets| Rule {
        id: format!("{}.{kind}", browser.id),
        category: Category::Browsers,
        name: format!("{}: {name}", browser.name),
        description: description.into(),
        warning: warning.into(),
        default: kind == "cache",
        admin: false,
        min_age_days: 0,
        processes: vec![browser.process.clone()],
        targets,
        special: None,
    };
    let cache = ["Cache", "Code Cache", "GPUCache", "ShaderCache", "GrShaderCache", "GraphiteDawnCache", "DawnGraphiteCache", "DawnWebGPUCache"];
    vec![
        rule("cache", "cache", "Αντίγραφα σελίδων και εικόνων", "", targets(&cache, &["*"], true)),
        rule(
            "ai",
            "μοντέλα AI",
            "Μοντέλα που κατέβασε ο browser για τοπική χρήση",
            "Ο browser μπορεί να τα ξανακατεβάσει.",
            targets(&["OptGuideOnDeviceModel", "OptGuideOnDeviceClassifierModel"], &["*"], true),
        ),
        rule(
            "history",
            "ιστορικό",
            "Σελίδες που επισκέφτηκες και η λίστα λήψεων",
            "Χάνεται το ιστορικό όλων των προφίλ.",
            targets(&[""], &["History", "History-journal", "Visited Links"], false),
        ),
        rule(
            "cookies",
            "cookies",
            "Συνδέσεις και προτιμήσεις ιστοσελίδων",
            "Θα αποσυνδεθείς από όλες τις ιστοσελίδες.",
            targets(&["", "Network"], &["Cookies", "Cookies-journal"], false),
        ),
    ]
}

/// `*` matches any run of characters; upper and lower case are the same, as in Windows.
pub fn matches(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some(('*', rest)) => (0..=n.len()).any(|i| go(rest, &n[i..])),
            Some((c, rest)) => n.split_first().is_some_and(|(d, n)| c == d && go(rest, n)),
        }
    }
    let chars = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
    pattern == "*" || go(&chars(pattern), &chars(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn patterns() {
        assert!(matches("thumbcache_*.db", "ThumbCache_96.db"));
        assert!(matches("*", ""));
        assert!(!matches("*.dmp", "a.dmp.txt"));
        assert!(!matches("Cookies", "Cookies-journal"));
    }

    #[test]
    fn rules_name_specific_folders() {
        let rules = builtin();
        let ids: HashSet<_> = rules.iter().map(|r| &r.id).collect();
        assert_eq!(ids.len(), rules.len(), "ids are unique");
        for rule in &rules {
            assert_eq!(rule.targets.is_empty(), rule.special.is_some(), "{}", rule.id);
            for path in rule.targets.iter().flat_map(|t| &t.paths) {
                let parts: Vec<_> = path.split('/').collect();
                let plain = |p: &&str| !p.is_empty() && *p != "." && *p != ".." && !p.contains([':', '\\']);
                assert!(parts.iter().all(plain), "{}: {path}", rule.id);
                assert!(!parts[0].contains('*'), "{}: {path}", rule.id);
            }
        }
    }

    #[test]
    fn what_hurts_to_lose_is_off_and_has_a_warning() {
        for rule in builtin() {
            let personal = ["history", "cookies", "recycle-bin", "recent"].iter().any(|k| rule.id.ends_with(k));
            assert!(!personal || (!rule.default && !rule.warning.is_empty()), "{}", rule.id);
        }
    }
}
