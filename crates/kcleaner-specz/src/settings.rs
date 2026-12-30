//! The language of the words, and where the health of the drives is remembered.

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    El,
    En,
}

impl Lang {
    /// The words for this language.
    pub fn t<'a>(self, en: &'a str, el: &'a str) -> &'a str {
        if self == Lang::El { el } else { en }
    }
}

/// `%AppData%\KCleaner`, where KCleaner keeps the rest too.
pub fn folder() -> PathBuf {
    let roaming = unsafe {
        SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None).ok().map(|p| {
            let text = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            PathBuf::from(text)
        })
    };
    let folder = roaming.unwrap_or_else(std::env::temp_dir).join("KCleaner");
    let _ = std::fs::create_dir_all(&folder);
    folder
}
