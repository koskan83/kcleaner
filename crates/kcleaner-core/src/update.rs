//! New versions of KCleaner, from the releases of its GitHub repository.
//!
//! It asks GitHub for the last release and sends nothing about the computer or the user. Besides this, only installing
//! and updating programs uses the internet.

use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const REPOSITORY: &str = "koskan83/kcleaner";
const FILE: &str = "kcleaner.exe";
const MAX_BYTES: u64 = 200 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// Without the `v` of the tag.
    pub version: String,
    url: String,
    /// In lower case, as GitHub counted it when the file was uploaded.
    sha256: String,
}

fn agent(seconds: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder().https_only(true).user_agent("kcleaner").timeout_global(Some(Duration::from_secs(seconds)));
    config.build().into()
}

/// What GitHub says about the last release. `None`: there is no release.
fn latest(repository: &str) -> Result<Option<String>, String> {
    let url = format!("https://api.github.com/repos/{repository}/releases/latest");
    match agent(20).get(url).header("Accept", "application/vnd.github+json").call() {
        Ok(mut answer) => answer.body_mut().read_to_string().map(Some).map_err(|e| e.to_string()),
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The last release, if it is newer than `current`.
pub fn check(current: &str) -> Result<Option<Update>, String> {
    latest(REPOSITORY)?.map_or(Ok(None), |text| newer(&text, current))
}

/// The address and the SHA-256 of a file of a release. Files from anywhere else than the repository are refused.
fn file_of(release: &serde_json::Value, repository: &str, name: &str) -> Result<(String, String), String> {
    let file = release["assets"].as_array().into_iter().flatten().find(|a| a["name"] == name).ok_or(format!("Η τελευταία έκδοση δεν έχει {name}"))?;
    let place = format!("https://github.com/{repository}/releases/download/");
    let url = file["browser_download_url"].as_str().filter(|u| u.starts_with(&place)).ok_or("Άγνωστη διεύθυνση αρχείου")?;
    let sha256 = file["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).ok_or("Λείπει το άθροισμα ελέγχου")?;
    Ok((url.into(), sha256.to_lowercase()))
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut answer = agent(900).get(url).call().map_err(|e| e.to_string())?;
    answer.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|e| e.to_string())
}

/// A file of the last release of a repository, and the SHA-256 that it must have.
pub(crate) fn download_latest(repository: &str, name: &str) -> Result<(Vec<u8>, String), String> {
    let text = latest(repository)?.ok_or("Δεν υπάρχει έκδοση στο GitHub")?;
    let release = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let (url, sha256) = file_of(&release, repository, name)?;
    Ok((download(&url)?, sha256))
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn newer(text: &str, current: &str) -> Result<Option<Update>, String> {
    let release: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let version = release["tag_name"].as_str().unwrap_or_default().trim_start_matches('v');
    let numbers = numbers(version).ok_or("Άγνωστος αριθμός έκδοσης")?;
    if Some(numbers) <= self::numbers(current) {
        return Ok(None);
    }
    let (url, sha256) = file_of(&release, REPOSITORY, FILE)?;
    Ok(Some(Update { version: version.into(), url, sha256 }))
}

/// `1.10.0` is after `1.9.2`. `None` for anything else than three numbers, so test versions are never installed.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// Downloads the new version and puts it in the place of this program. It is used from the next start.
pub fn install(update: &Update) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    replace(&exe, &download(&update.url)?, &update.sha256)
}

fn beside(exe: &Path, ending: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

/// Windows lets a program that runs be renamed, but not overwritten.
fn replace(exe: &Path, bytes: &[u8], expected: &str) -> Result<(), String> {
    if sha256(bytes) != expected {
        return Err("Το αρχείο δεν κατέβηκε σωστά".into());
    }
    let (new, old) = (beside(exe, ".new"), beside(exe, ".old"));
    let text = |e: std::io::Error| e.to_string();
    let _ = fs::remove_file(&old);
    let written = fs::write(&new, bytes).and_then(|()| fs::rename(exe, &old));
    if let Err(e) = written {
        let _ = fs::remove_file(&new);
        return Err(text(e));
    }
    fs::rename(&new, exe).map_err(|e| {
        // The program must never be missing.
        let _ = fs::rename(&old, exe);
        let _ = fs::remove_file(&new);
        text(e)
    })
}

/// Deletes the version before the last update. If that one is still closing, the next start does it.
pub fn remove_old() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(beside(&exe, ".old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, url: &str, digest: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"name":"other.txt"}},{{"name":"kcleaner.exe","browser_download_url":"{url}","digest":{digest}}}]}}"#
        )
    }

    #[test]
    fn only_newer_versions_from_the_right_place() {
        let url = format!("https://github.com/{REPOSITORY}/releases/download/v0.10.0/kcleaner.exe");
        let good = release("v0.10.0", &url, r#""sha256:AB""#);
        let update = newer(&good, "0.9.3").unwrap().unwrap();
        assert_eq!((update.version.as_str(), update.sha256.as_str()), ("0.10.0", "ab"));
        assert_eq!(newer(&good, "0.10.0"), Ok(None));
        assert_eq!(newer(&good, "1.0.0"), Ok(None));
        assert!(newer(&release("v0.10.0", "https://example.com/kcleaner.exe", r#""sha256:AB""#), "0.9.3").is_err());
        assert!(newer(&release("v0.10.0", &url, "null"), "0.9.3").is_err());
        assert!(newer(&release("v0.10.0-beta", &url, r#""sha256:AB""#), "0.9.3").is_err());
        assert!(newer(r#"{"tag_name":"v2.0.0","assets":[]}"#, "0.9.3").is_err());
        assert!(newer("<html>", "0.9.3").is_err());
    }

    #[test]
    fn replaces_only_with_the_right_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let exe = dir.path().join("kcleaner.exe");
        fs::write(&exe, "one").unwrap();
        fs::write(beside(&exe, ".old"), "zero").unwrap();
        assert!(replace(&exe, b"two", "00").is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"one");
        let hash = "3fc4ccfe745870e2c0d99f71f30ff0656c8dedd41cc1d7d3d376b0dbe685e2f3";
        replace(&exe, b"two", hash).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"two");
        assert_eq!(fs::read(beside(&exe, ".old")).unwrap(), b"one");
        assert!(!beside(&exe, ".new").exists());
    }

    #[test]
    fn replaces_a_program_that_runs() {
        let dir = tempfile::TempDir::new().unwrap();
        let exe = dir.path().join("kcleaner.exe");
        let ping = crate::win::known_folder(crate::win::Folder::Windows).unwrap().join(r"System32\ping.exe");
        fs::copy(ping, &exe).unwrap();
        let mut running = std::process::Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let hash = "3fc4ccfe745870e2c0d99f71f30ff0656c8dedd41cc1d7d3d376b0dbe685e2f3";
        let result = replace(&exe, b"two", hash);
        let still_runs = running.try_wait().unwrap().is_none();
        running.kill().unwrap();
        running.wait().unwrap();
        assert_eq!(result, Ok(()));
        assert!(still_runs);
        assert_eq!(fs::read(&exe).unwrap(), b"two");
    }
}
