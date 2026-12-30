// From DiskScope 0.3.2, Copyright (c) 2026 Nosfer82. Used in KCleaner with permission, under GPL-3.0-only.

//! The places that belong to Windows and to programs. KCleaner never deletes them from the map.

use std::path::{Path, PathBuf};

/// The same path without the `\\?\` prefix, which the Windows shell and our
/// own comparisons do not understand.
#[cfg(windows)]
pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        // Only drive paths have a plain form; volume GUID paths stay as they are.
        if rest.as_bytes().get(1) == Some(&b':') { PathBuf::from(rest) } else { p.to_path_buf() }
    } else {
        p.to_path_buf()
    }
}

/// `\\server\C$\Windows` is the system folder of a computer just as much as
/// `C:\Windows`: turn an administrative share into the drive it stands for.
#[cfg(windows)]
fn admin_share_drive(s: &str) -> Option<String> {
    let mut parts = s.strip_prefix(r"\\")?.splitn(3, '\\');
    let (_server, share, rest) = (parts.next()?, parts.next()?, parts.next().unwrap_or(""));
    let b = share.as_bytes();
    (b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b'$').then(|| format!("{}:\\{rest}", b[0] as char))
}

/// One spelling per place, for comparing. The end separator goes, so a volume
/// root becomes `c:` (Windows) or nothing at all (`/`).
#[cfg(windows)]
fn norm(p: &Path) -> String {
    let s = plain(p).to_string_lossy().replace('/', "\\");
    let s = admin_share_drive(&s).unwrap_or(s);
    s.trim_end_matches('\\').to_lowercase()
}

#[cfg(not(windows))]
fn norm(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches('/').to_string()
}

const SEP: char = std::path::MAIN_SEPARATOR;

/// Files and folders in the root of a drive that Windows starts from or
/// recovers with (lower case).
#[cfg(windows)]
const ROOT_ITEMS: [&str; 10] =
    ["bootmgr", "bootnxt", "boot", "efi", "recovery", "pagefile.sys", "hiberfil.sys", "swapfile.sys", "$winreagent", "$sysreset"];

/// Knows the system locations that need an extra confirmation: a volume root,
/// Windows, Program Files, ProgramData (and anything inside those), start-up
/// files, the user profile and AppData folders themselves, and any folder
/// containing one of them.
pub struct Guard {
    /// Everything inside these is protected too.
    inside: Vec<String>,
    /// Only these folders themselves.
    itself: Vec<String>,
    /// Folders already looked up, with where they really are.
    parents: std::collections::HashMap<PathBuf, Option<PathBuf>>,
}

impl Default for Guard {
    fn default() -> Self {
        let var = |v: &str| std::env::var_os(v).map(PathBuf::from);
        #[cfg(windows)]
        let (inside, itself) = {
            let inside: Vec<PathBuf> = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"].into_iter().filter_map(var).collect();
            let mut itself: Vec<PathBuf> = ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP"].into_iter().filter_map(var).collect();
            itself.extend(var("LOCALAPPDATA").map(|p| p.join("Temp")));
            itself.extend(var("LOCALAPPDATA").and_then(|p| p.parent().map(|p| p.join("LocalLow"))));
            itself.extend(var("SystemDrive").map(|d| PathBuf::from(format!("{}\\", d.to_string_lossy())).join("Users")));
            (inside, itself)
        };
        #[cfg(not(windows))]
        let (inside, itself) = {
            let inside: Vec<PathBuf> = ["/System", "/usr", "/bin", "/sbin", "/etc", "/lib", "/lib64", "/boot", "/Library"].into_iter().map(PathBuf::from).collect();
            let mut itself: Vec<PathBuf> = ["/var", "/home", "/Users", "/Applications", "/opt", "/tmp"].into_iter().map(PathBuf::from).collect();
            itself.extend(var("HOME"));
            (inside, itself)
        };
        let all = |v: Vec<PathBuf>| v.iter().map(|p| norm(p)).filter(|s| !s.is_empty()).collect();
        Guard { inside: all(inside), itself: all(itself), parents: Default::default() }
    }
}

impl Guard {
    pub fn protects(&mut self, p: &Path) -> bool {
        if self.protects_name(p) {
            return true;
        }
        // The same place under another name: a short name (PROGRA~1), a drive
        // letter made with `subst`, a folder reached through a link. Only the
        // folder it is in is followed: deleting a link leaves its target alone.
        let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else { return true };
        if !self.parents.contains_key(dir) {
            self.parents.insert(dir.to_path_buf(), dir.canonicalize().ok());
        }
        let Some(real) = self.parents[dir].as_ref().map(|d| d.join(name)) else { return false };
        self.protects_name(&real)
    }

    fn protects_name(&self, p: &Path) -> bool {
        let s = norm(p);
        if p.parent().is_none() || s.is_empty() || (cfg!(windows) && s.ends_with(':')) {
            return true; // volume root
        }
        #[cfg(windows)]
        {
            let mut parts = s.split(SEP);
            // These two, and anything inside them.
            if parts.clone().any(|x| x == "system volume information" || x == "$recycle.bin") {
                return true;
            }
            if parts.next().is_some_and(|d| d.ends_with(':')) && parts.next().is_some_and(|x| ROOT_ITEMS.contains(&x)) {
                return true;
            }
        }
        let within = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|rest| rest.is_empty() || rest.starts_with(SEP));
        // p is or contains one of them, or is inside one.
        self.inside.iter().chain(&self.itself).any(|r| within(r, &s)) || self.inside.iter().any(|r| within(&s, r))
    }
}

/// See [`Guard`]; use that directly for many paths.
pub fn is_protected(p: &Path) -> bool {
    Guard::default().protects(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_paths() {
        #[cfg(windows)]
        {
            assert!(is_protected(Path::new("C:\\")));
            assert!(is_protected(Path::new("C:\\Windows")));
            assert!(is_protected(Path::new("C:\\Windows\\System32\\drivers")));
            assert!(is_protected(Path::new("C:\\Program Files")));
            assert!(is_protected(Path::new("C:\\Users")));
            let profile = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
            assert!(is_protected(&profile));
            assert!(!is_protected(&profile.join("Downloads").join("big.iso")));
            assert!(!is_protected(Path::new("E:\\Games\\old")));
            assert!(is_protected(Path::new("E:\\System Volume Information")));
            // Inside them, and the same places written in other ways.
            assert!(is_protected(Path::new("C:\\$Recycle.Bin\\S-1-5-21-1\\$RABC.txt")));
            assert!(is_protected(Path::new("E:\\System Volume Information\\tracking.log")));
            assert!(is_protected(Path::new(r"\\?\C:\Windows")));
            assert!(is_protected(Path::new(r"\\?\C:\Windows\System32")));
            assert!(is_protected(Path::new(r"\\?\C:\")));
            assert!(is_protected(Path::new(r"\\localhost\C$\Windows\System32")));
            assert!(!is_protected(Path::new(r"\\?\E:\Games\old")));
            assert!(!is_protected(Path::new(r"\\nas\films\old")));
            assert!(!is_protected(Path::new("E:\\my $recycle.bin notes")));
            // Programs, their data, and what Windows starts from.
            assert!(is_protected(Path::new("C:\\Program Files\\Common Files")));
            assert!(is_protected(Path::new("C:\\ProgramData\\Microsoft\\Windows")));
            assert!(is_protected(Path::new("C:\\bootmgr")));
            assert!(is_protected(Path::new("C:\\pagefile.sys")));
            assert!(is_protected(Path::new("C:\\Recovery\\WindowsRE")));
            assert!(is_protected(Path::new("D:\\EFI")));
            assert!(!is_protected(Path::new("E:\\old\\boot")));
            assert!(!is_protected(Path::new("C:\\Program Files old")));
            for v in ["APPDATA", "LOCALAPPDATA", "TEMP"] {
                let p = PathBuf::from(std::env::var_os(v).unwrap());
                assert!(is_protected(&p), "{v}");
                assert!(!is_protected(&p.join("some program").join("cache")), "{v}");
            }
            // The short name of Program Files, where the drive has them.
            if Path::new("C:\\PROGRA~1").exists() {
                assert!(is_protected(Path::new("C:\\PROGRA~1\\Common Files")));
            }
        }
        #[cfg(not(windows))]
        {
            assert!(is_protected(Path::new("/")));
            assert!(is_protected(Path::new("/usr")));
            assert!(is_protected(Path::new("/usr/lib")));
            assert!(is_protected(Path::new("/etc/passwd")));
            assert!(!is_protected(Path::new("/x")), "a short name is not the root");
            assert!(!is_protected(Path::new("/usrlocal")));
            let home = PathBuf::from(std::env::var_os("HOME").unwrap());
            assert!(is_protected(&home));
            assert!(is_protected(Path::new("/home")) && !is_protected(&home.join("films/old")));
        }
    }

    #[test]
    fn a_protected_place_reached_through_a_link_is_still_protected() {
        let d = tempfile::tempdir().unwrap();
        let link = d.path().join("j");
        #[cfg(windows)]
        let (target, inside) = (std::env::var_os("SystemRoot").unwrap(), "System32");
        #[cfg(unix)]
        let (target, inside) = ("/usr", "lib");
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&target).output().is_ok_and(|o| o.status.success());
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(target, &link).is_ok();
        assert!(linked);
        assert!(is_protected(&link.join(inside)));
        assert!(!is_protected(&link), "deleting the link itself is harmless");
        std::fs::remove_dir(&link).unwrap(); // only the link
    }
}
