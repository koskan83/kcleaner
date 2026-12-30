// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! Search queries and the largest-files list.
//!
//! Syntax (terms separated by spaces, all must match):
//! - `*.iso`, `report?` — wildcard match on the name; text without wildcards
//!   matches anywhere in the name. Case-insensitive.
//! - `ext:mp4` — extension.
//! - `>1g`, `<10m`, `>=500k`, `<=2m` — size (k, m, g, t = 1024-based units).
//! - `older:365`, `newer:7` — modified more / less than N days ago.
//! - `dir:` — match folders instead of files (`!dir:` — files, as usual).
//! - `!term` — negate a term.

use rayon::prelude::*;

use crate::tree::{DELETED, Tree};
use crate::treemap::SizeMode;

#[derive(Debug, Clone, PartialEq)]
enum Cond {
    Name(String),
    Ext(String),
    Bigger(u64),
    AtLeast(u64),
    Smaller(u64),
    AtMost(u64),
    /// Seconds.
    Older(i64),
    Newer(i64),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Query {
    terms: Vec<(bool, Cond)>,
    pub dirs: bool,
}

pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    let s = s.strip_suffix('b').unwrap_or(&s);
    let (num, mult) = match s.chars().last()? {
        'k' => (&s[..s.len() - 1], 1u64 << 10),
        'm' => (&s[..s.len() - 1], 1 << 20),
        'g' => (&s[..s.len() - 1], 1 << 30),
        't' => (&s[..s.len() - 1], 1 << 40),
        _ => (s, 1),
    };
    let v: f64 = num.replace(',', ".").parse().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    Some((v * mult as f64) as u64)
}

/// A number of days, as seconds. Huge numbers just mean "always".
fn days(v: &str) -> Option<i64> {
    v.parse::<i64>().ok().filter(|d| *d >= 0).map(|d| d.saturating_mul(86_400))
}

impl Query {
    pub fn parse(input: &str) -> Result<Query, String> {
        let mut q = Query::default();
        for raw in input.split_whitespace() {
            let (neg, term) = match raw.strip_prefix('!') {
                Some(t) => (true, t),
                None => (false, raw),
            };
            let lower = term.to_lowercase();
            if lower == "dir:" || lower == "folder:" || lower == "φάκελος:" {
                q.dirs = !neg;
                continue;
            }
            let cond = if let Some(v) = lower.strip_prefix(">=") {
                Cond::AtLeast(parse_size(v).ok_or_else(|| format!("size? {term}"))?)
            } else if let Some(v) = lower.strip_prefix('>') {
                Cond::Bigger(parse_size(v).ok_or_else(|| format!("size? {term}"))?)
            } else if let Some(v) = lower.strip_prefix("<=") {
                Cond::AtMost(parse_size(v).ok_or_else(|| format!("size? {term}"))?)
            } else if let Some(v) = lower.strip_prefix('<') {
                Cond::Smaller(parse_size(v).ok_or_else(|| format!("size? {term}"))?)
            } else if let Some(v) = lower.strip_prefix("older:") {
                Cond::Older(days(v).ok_or_else(|| format!("days? {term}"))?)
            } else if let Some(v) = lower.strip_prefix("newer:") {
                Cond::Newer(days(v).ok_or_else(|| format!("days? {term}"))?)
            } else if let Some(v) = lower.strip_prefix("ext:") {
                Cond::Ext(v.trim_start_matches('.').to_string())
            } else if term.is_empty() {
                continue;
            } else {
                Cond::Name(lower)
            };
            q.terms.push((neg, cond));
        }
        Ok(q)
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty() && !self.dirs
    }

    /// Does node `i` match? `now` is the current time in Unix seconds.
    pub fn matches(&self, t: &Tree, i: u32, now: i64, mode: SizeMode) -> bool {
        if t.is_dir(i) != self.dirs {
            return false;
        }
        let mtime = t.mtime[i as usize];
        self.terms.iter().all(|(neg, c)| {
            // A file without a known date is neither old nor new.
            if mtime <= 0 && matches!(c, Cond::Older(_) | Cond::Newer(_)) {
                return false;
            }
            let ok = match c {
                Cond::Name(p) => name_match(p, t.name(i)),
                Cond::Ext(e) => t.ext_name(i) == e,
                Cond::Bigger(n) => mode.of(t, i) > *n,
                Cond::AtLeast(n) => mode.of(t, i) >= *n,
                Cond::Smaller(n) => mode.of(t, i) < *n,
                Cond::AtMost(n) => mode.of(t, i) <= *n,
                Cond::Older(s) => mtime < now.saturating_sub(*s),
                Cond::Newer(s) => mtime >= now.saturating_sub(*s),
            };
            ok != *neg
        })
    }
}

/// Does `name` match the pattern (already lower case)? Millions of names pass
/// through here, so plain ASCII ones are compared where they are.
fn name_match(pattern: &str, name: &str) -> bool {
    let wild = pattern.contains(['*', '?']);
    if !name.is_ascii() {
        let name = name.to_lowercase();
        return if wild { glob(pattern, &name) } else { name.contains(pattern) };
    }
    if !pattern.is_ascii() {
        return false;
    }
    let (p, s) = (pattern.as_bytes(), name.as_bytes());
    if wild { glob_on(p, s, b'*', b'?', |a, b| a == b.to_ascii_lowercase()) } else { p.is_empty() || s.windows(p.len()).any(|w| w.eq_ignore_ascii_case(p)) }
}

/// Wildcard match (`*` any run, `?` one character).
pub fn glob(p: &str, s: &str) -> bool {
    // Work on chars so `?` matches one Greek letter, not one byte.
    let p: Vec<char> = p.chars().collect();
    let s: Vec<char> = s.chars().collect();
    glob_on(&p, &s, '*', '?', |a, b| a == b)
}

/// Iterative, with backtracking to the last `*`.
fn glob_on<T: PartialEq + Copy>(p: &[T], s: &[T], any: T, one: T, same: impl Fn(T, T) -> bool) -> bool {
    let (mut pi, mut si) = (0, 0);
    let (mut star, mut mark) = (usize::MAX, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == one || same(p[pi], s[si])) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == any {
            star = pi;
            mark = si;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == any {
        pi += 1;
    }
    pi == p.len()
}

/// Matching nodes under `root`, largest first, at most `limit`.
pub fn search(t: &Tree, root: u32, q: &Query, now: i64, mode: SizeMode, limit: usize) -> Vec<u32> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        if t.flags[i as usize] & DELETED != 0 {
            continue;
        }
        if i != root && t.is_dir(i) == q.dirs {
            out.push(i);
        }
        if t.is_dir(i) {
            stack.extend(t.children(i));
        }
    }
    let mut out: Vec<u32> = out.into_par_iter().filter(|&i| q.matches(t, i, now, mode)).collect();
    out.sort_unstable_by_key(|&i| std::cmp::Reverse(mode.of(t, i)));
    out.truncate(limit);
    out
}

/// The `n` largest files under `root`, largest first.
pub fn largest_files(t: &Tree, root: u32, n: usize, mode: SizeMode) -> Vec<u32> {
    let mut files = Vec::new();
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        if t.flags[i as usize] & DELETED != 0 {
            continue;
        }
        if t.is_dir(i) {
            stack.extend(t.children(i));
        } else {
            files.push(i);
        }
    }
    let key = |i: &u32| std::cmp::Reverse(mode.of(t, *i));
    if files.len() > n && n > 0 {
        files.select_nth_unstable_by_key(n - 1, key);
        files.truncate(n);
    }
    files.sort_unstable_by_key(key);
    files.truncate(n);
    files
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::{find, sample};

    #[test]
    fn parse_size_ops() {
        assert_eq!(parse_size("1k"), Some(1024));
        assert_eq!(parse_size("1.5M"), Some(1572864));
        assert_eq!(parse_size("2gb"), Some(2 << 30));
        assert_eq!(parse_size("1,5k"), Some(1536));
        assert_eq!(parse_size("abc"), None);
        assert!(Query::parse(">x").is_err());
        let q = Query::parse(">1k <2k").unwrap();
        let t = sample();
        assert!(!q.matches(&t, find(&t, "x.txt"), 0, SizeMode::Logical));
        let q = Query::parse(">500").unwrap();
        assert!(q.matches(&t, find(&t, "y.mp4"), 0, SizeMode::Logical));
    }

    #[test]
    fn names_match_in_any_case_and_script() {
        for (p, name, yes) in [
            ("*.iso", "Ubuntu.ISO", true), ("*.iso", "iso.txt", false), ("read", "README.md", true), ("r?ad*", "README.md", true),
            ("λογ*", "ΛΟΓΑΡΙΑΣΜΟΣ.pdf", true), ("λογ", "Ο λογαριασμός", true), ("λογ", "logs", false), ("?.txt", "ω.txt", true), ("*", "a", true),
        ] {
            assert_eq!(name_match(p, name), yes, "{p} {name}");
        }
    }

    #[test]
    fn limits_can_include_the_size_itself() {
        let t = sample();
        let y = find(&t, "y.mp4");
        let n = t.size[y as usize];
        let hit = |q: String| Query::parse(&q).unwrap().matches(&t, y, 0, SizeMode::Logical);
        assert!(hit(format!(">={n}")) && hit(format!("<={n}")));
        assert!(!hit(format!(">{n}")) && !hit(format!("<{n}")));
        assert!(!hit(format!(">={}", n + 1)) && !hit(format!("<={}", n - 1)));
    }

    #[test]
    fn strange_numbers_are_refused_or_harmless() {
        for bad in [">inf", "<inf", ">=nan", ">-1", "older:-5", "older:x", "newer:"] {
            assert!(Query::parse(bad).is_err(), "{bad}");
        }
        let mut t = sample();
        let now = 1_000 * 86_400;
        t.mtime.iter_mut().for_each(|m| *m = now);
        let x = find(&t, "x.txt");
        assert!(!Query::parse("older:999999999999999").unwrap().matches(&t, x, now, SizeMode::Logical));
        assert!(Query::parse("newer:999999999999999").unwrap().matches(&t, x, now, SizeMode::Logical));
        t.mtime[x as usize] = 0; // date unknown
        for q in ["older:1", "!older:1", "newer:1", "!newer:1"] {
            assert!(!Query::parse(q).unwrap().matches(&t, x, now, SizeMode::Logical), "{q}");
        }
    }

    #[test]
    fn not_dir_means_files() {
        assert!(Query::parse("dir: a").unwrap().dirs);
        assert!(!Query::parse("!dir: a").unwrap().dirs);
    }

    #[test]
    fn glob_case_insensitive() {
        let t = sample();
        let q = Query::parse("*.MP4").unwrap();
        assert!(q.matches(&t, find(&t, "y.mp4"), 0, SizeMode::Logical));
        assert!(!q.matches(&t, find(&t, "x.txt"), 0, SizeMode::Logical));
        assert!(glob("a?c*", "abcdef"));
        assert!(!glob("a?c", "abcd"));
        assert!(glob("φ*ο", "φάκελο"));
        assert!(Query::parse("TOP").unwrap().matches(&t, find(&t, "top.iso"), 0, SizeMode::Logical));
        assert!(Query::parse("ext:.iso").unwrap().matches(&t, find(&t, "top.iso"), 0, SizeMode::Logical));
    }

    #[test]
    fn negation_and_dirs() {
        let t = sample();
        let res = search(&t, 0, &Query::parse("!*.iso").unwrap(), 0, SizeMode::Logical, 100);
        assert_eq!(res.len(), 3);
        assert!(!res.contains(&find(&t, "top.iso")));
        let dirs = search(&t, 0, &Query::parse("dir: a").unwrap(), 0, SizeMode::Logical, 100);
        assert_eq!(dirs, vec![find(&t, "a")]);
    }

    #[test]
    fn older_than() {
        let mut t = sample();
        let now = 1_000 * 86_400;
        let x = find(&t, "x.txt");
        t.mtime.iter_mut().for_each(|m| *m = now);
        t.mtime[x as usize] = now - 400 * 86_400;
        let res = search(&t, 0, &Query::parse("older:365").unwrap(), now, SizeMode::Logical, 100);
        assert_eq!(res, vec![x]);
        let res = search(&t, 0, &Query::parse("newer:30").unwrap(), now, SizeMode::Logical, 100);
        assert_eq!(res.len(), 3);
    }

    #[test]
    fn largest_top_n_sorted() {
        let t = sample();
        let l = largest_files(&t, 0, 2, SizeMode::Logical);
        assert_eq!(l, vec![find(&t, "top.iso"), find(&t, "y.mp4")]);
        assert_eq!(largest_files(&t, 0, 100, SizeMode::Logical).len(), 4);
        assert!(largest_files(&t, find(&t, "b"), 10, SizeMode::Logical).is_empty());
    }
}
