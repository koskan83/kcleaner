//! Settings of Windows that "Βελτιστοποίηση" can change, and undo.
//!
//! Only settings of this user, which Windows itself offers in its Settings. The old values are kept in the registry,
//! so they can be brought back at any time.

use std::io;
use winreg::enums::*;
use winreg::{HKCU, RegKey};

const SAVED: &str = r"Software\KCleaner\Tweaks";
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";

pub struct Tweak {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// Selected unless the user says otherwise.
    pub default: bool,
    /// Key, value and what it becomes.
    values: &'static [(&'static str, &'static str, u32)],
}

pub static TWEAKS: &[Tweak] = &[
    Tweak {
        id: "suggestions",
        name: "Χωρίς διαφημίσεις και προτάσεις των Windows",
        description: "Στην Έναρξη, στις Ρυθμίσεις και στις ειδοποιήσεις, και χωρίς εφαρμογές που εγκαθίστανται μόνες τους",
        default: true,
        values: &[
            (CONTENT, "SystemPaneSuggestionsEnabled", 0),
            (CONTENT, "SoftLandingEnabled", 0),
            (CONTENT, "SilentInstalledAppsEnabled", 0),
            (CONTENT, "SubscribedContent-338388Enabled", 0),
            (CONTENT, "SubscribedContent-338389Enabled", 0),
            (CONTENT, "SubscribedContent-338393Enabled", 0),
            (CONTENT, "SubscribedContent-353694Enabled", 0),
            (CONTENT, "SubscribedContent-353696Enabled", 0),
            (r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "Start_IrisRecommendations", 0),
        ],
    },
    Tweak {
        id: "advertising-id",
        name: "Χωρίς αναγνωριστικό διαφήμισης",
        description: "Οι εφαρμογές δεν μοιράζονται έναν κοινό αριθμό για να σου δείχνουν διαφημίσεις",
        default: true,
        values: &[(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0)],
    },
    Tweak {
        id: "game-recording",
        name: "Χωρίς καταγραφή παιχνιδιών",
        description: "Λίγο πιο γρήγορα παιχνίδια, αλλά το Win+G δεν θα γράφει βίντεο",
        default: false,
        values: &[
            (r"System\GameConfigStore", "GameDVR_Enabled", 0),
            (r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0),
        ],
    },
];

fn read(root: &RegKey, key: &str, value: &str) -> Option<u32> {
    root.open_subkey_with_flags(key, KEY_READ).ok()?.get_value(value).ok()
}

impl Tweak {
    pub fn is_applied(&self) -> bool {
        self.is_applied_in(HKCU)
    }

    pub fn apply(&self) -> io::Result<()> {
        self.apply_in(HKCU)
    }

    /// Whether KCleaner changed it and can bring back the old values.
    pub fn can_undo(&self) -> bool {
        HKCU.open_subkey_with_flags(format!(r"{SAVED}\{}", self.id), KEY_READ).is_ok()
    }

    pub fn undo(&self) -> io::Result<()> {
        self.undo_in(HKCU)
    }

    fn is_applied_in(&self, root: &RegKey) -> bool {
        self.values.iter().all(|(key, value, new)| read(root, key, value) == Some(*new))
    }

    fn apply_in(&self, root: &RegKey) -> io::Result<()> {
        let saved_path = format!(r"{SAVED}\{}", self.id);
        // Applied twice in a row, the first old values are the real ones.
        if root.open_subkey_with_flags(&saved_path, KEY_READ).is_err() {
            let (saved, _) = root.create_subkey(&saved_path)?;
            for (key, value, _) in self.values {
                // Empty: there was no value.
                let old = read(root, key, value).map(|v| v.to_string()).unwrap_or_default();
                saved.set_value(format!("{}|{value}", key.replace('\\', "/")), &old)?;
            }
        }
        self.values.iter().try_for_each(|(key, value, new)| root.create_subkey(key)?.0.set_value(value, new))
    }

    fn undo_in(&self, root: &RegKey) -> io::Result<()> {
        let saved_path = format!(r"{SAVED}\{}", self.id);
        let saved = root.open_subkey_with_flags(&saved_path, KEY_READ)?;
        for (key, value, _) in self.values {
            let Ok(old) = saved.get_value::<String, _>(format!("{}|{value}", key.replace('\\', "/"))) else { continue };
            let (key, _) = root.create_subkey(key)?;
            match old.parse::<u32>() {
                Ok(old) => key.set_value(value, &old)?,
                Err(_) => match key.delete_value(value) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                },
            }
        }
        root.delete_subkey_all(saved_path)
    }
}

#[test]
fn undo_brings_back_the_old_values() {
    // A key of its own: the real settings are not touched.
    let path = format!(r"Software\KCleaner\Test-{}", std::process::id());
    let (root, _) = HKCU.create_subkey(&path).unwrap();
    let tweak = &TWEAKS[2];
    let [(key, value, _), (key_2, value_2, _)] = tweak.values else { panic!() };
    root.create_subkey(key).unwrap().0.set_value(value, &7u32).unwrap();

    assert!(!tweak.is_applied_in(&root));
    tweak.apply_in(&root).unwrap();
    tweak.apply_in(&root).unwrap();
    assert!(tweak.is_applied_in(&root));
    tweak.undo_in(&root).unwrap();
    assert_eq!(read(&root, key, value), Some(7));
    assert_eq!(read(&root, key_2, value_2), None, "it was not there before");
    assert!(tweak.undo_in(&root).is_err(), "nothing left to undo");
    HKCU.delete_subkey_all(path).unwrap();
}
