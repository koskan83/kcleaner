//! Settings of Windows that "Βελτιστοποίηση" can change, and undo.
//!
//! Settings of this user, and policies and services for the whole computer, which need an administrator. The old values
//! are kept in the registry, so they can be brought back at any time.

use std::io;
use winreg::enums::*;
use winreg::{HKCU, HKLM, RegKey};

const SAVED: &str = r"Software\KCleaner\Tweaks";
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const EDGE: &str = r"SOFTWARE\Policies\Microsoft\Edge";
const SYSTEM_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\System";
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services\";
const DISABLED: u32 = 4;

pub struct Tweak {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// Selected unless the user says otherwise.
    pub default: bool,
    /// Only an administrator can change it.
    pub admin: bool,
    /// For the whole computer, not only for this user.
    all_users: bool,
    /// Key, value and what it becomes.
    values: &'static [(&'static str, &'static str, u32)],
}

pub static TWEAKS: &[Tweak] = &[
    Tweak {
        id: "suggestions",
        name: "Χωρίς διαφημίσεις και προτάσεις των Windows",
        description: "Στην Έναρξη, στις Ρυθμίσεις και στις ειδοποιήσεις, και χωρίς εφαρμογές που εγκαθίστανται μόνες τους",
        default: true,
        admin: false,
        all_users: false,
        values: &[
            (CONTENT, "SystemPaneSuggestionsEnabled", 0),
            (CONTENT, "SoftLandingEnabled", 0),
            (CONTENT, "SilentInstalledAppsEnabled", 0),
            (CONTENT, "PreInstalledAppsEnabled", 0),
            (CONTENT, "OemPreInstalledAppsEnabled", 0),
            (CONTENT, "SubscribedContent-310093Enabled", 0),
            (CONTENT, "SubscribedContent-338388Enabled", 0),
            (CONTENT, "SubscribedContent-338389Enabled", 0),
            (CONTENT, "SubscribedContent-338393Enabled", 0),
            (CONTENT, "SubscribedContent-353694Enabled", 0),
            (CONTENT, "SubscribedContent-353696Enabled", 0),
            (ADVANCED, "Start_IrisRecommendations", 0),
            (ADVANCED, "ShowSyncProviderNotifications", 0),
            (r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", "ScoobeSystemSettingEnabled", 0),
        ],
    },
    Tweak {
        id: "advertising-id",
        name: "Χωρίς αναγνωριστικό διαφήμισης",
        description: "Οι εφαρμογές και τα Windows δεν χρησιμοποιούν τα στοιχεία σου για να σου δείχνουν διαφημίσεις",
        default: true,
        admin: false,
        all_users: false,
        values: &[
            (r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0),
            (r"Software\Microsoft\Windows\CurrentVersion\Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", 0),
        ],
    },
    Tweak {
        id: "web-search",
        name: "Αναζήτηση χωρίς Bing",
        description: "Η Έναρξη ψάχνει μόνο στον υπολογιστή, όχι στο internet",
        default: true,
        // Of this user, but Windows lets only administrators write policies.
        admin: true,
        all_users: false,
        values: &[(r"Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1)],
    },
    Tweak {
        id: "widgets",
        name: "Χωρίς Widgets",
        description: "Κλείνει τα νέα και τον καιρό στη γραμμή εργασιών, που τρέχουν συνέχεια στο παρασκήνιο",
        default: true,
        admin: true,
        all_users: true,
        values: &[(r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0)],
    },
    Tweak {
        id: "edge-background",
        name: "Ο Edge δεν τρέχει όταν είναι κλειστός",
        description: "Λιγότερη μνήμη. Ο Edge θα γράφει στις ρυθμίσεις του ότι τον διαχειρίζεται ο οργανισμός σου",
        default: true,
        admin: true,
        all_users: true,
        values: &[(EDGE, "StartupBoostEnabled", 0), (EDGE, "BackgroundModeEnabled", 0)],
    },
    Tweak {
        id: "telemetry",
        name: "Λιγότερα στοιχεία στη Microsoft",
        description: "Μόνο τα απαραίτητα διαγνωστικά, χωρίς ιστορικό δραστηριότητας. Όχι αν είσαι στο Windows Insider, που τα θέλει",
        default: true,
        admin: true,
        all_users: true,
        values: &[
            (r"SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", 1),
            (SYSTEM_POLICY, "PublishUserActivities", 0),
            (SYSTEM_POLICY, "UploadUserActivities", 0),
            (r"SYSTEM\CurrentControlSet\Services\DiagTrack", "Start", DISABLED),
        ],
    },
    Tweak {
        id: "recall",
        name: "Χωρίς Recall",
        description: "Τα Windows δεν κρατούν εικόνες από την οθόνη σου. Αφορά υπολογιστές Copilot+",
        default: true,
        admin: true,
        all_users: true,
        values: &[(r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI", "DisableAIDataAnalysis", 1)],
    },
    Tweak {
        id: "delivery",
        name: "Χωρίς αποστολή ενημερώσεων σε άλλους",
        description: "Οι ενημερώσεις κατεβαίνουν μόνο από τη Microsoft και δεν πιάνουν τη γραμμή σου για άλλους υπολογιστές",
        default: true,
        admin: true,
        all_users: true,
        values: &[(r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", 0)],
    },
    Tweak {
        id: "maps-service",
        name: "Χωρίς την υπηρεσία των χαρτών",
        description: "Ξεκινά με τα Windows μόνο για χάρτες που έχεις κατεβάσει για χρήση χωρίς internet",
        default: true,
        admin: true,
        all_users: true,
        values: &[(r"SYSTEM\CurrentControlSet\Services\MapsBroker", "Start", DISABLED)],
    },
    Tweak {
        id: "game-recording",
        name: "Χωρίς καταγραφή παιχνιδιών",
        description: "Λίγο πιο γρήγορα παιχνίδια, αλλά το Win+G δεν θα γράφει βίντεο",
        default: false,
        admin: false,
        all_users: false,
        values: &[
            (r"System\GameConfigStore", "GameDVR_Enabled", 0),
            (r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0),
            // The Xbox button of a controller would look for the Game Bar.
            (r"Software\Microsoft\GameBar", "UseNexusForGameBarEnabled", 0),
        ],
    },
];

fn read(root: &RegKey, key: &str, value: &str) -> Option<u32> {
    root.open_subkey_with_flags(key, KEY_READ).ok()?.get_value(value).ok()
}

/// A service that this Windows does not have. Writing its key would create half a service.
fn no_such_service(root: &RegKey, key: &str) -> bool {
    key.starts_with(SERVICES) && root.open_subkey_with_flags(key, KEY_READ).is_err()
}

/// Whether this computer gets the test versions of Windows, which stop without the optional diagnostics.
pub fn is_insider() -> bool {
    let key = HKLM.open_subkey_with_flags(r"SOFTWARE\Microsoft\WindowsSelfHost\Applicability", KEY_READ);
    key.and_then(|k| k.get_value::<String, _>("BranchName")).is_ok_and(|branch| !branch.is_empty())
}

impl Tweak {
    fn root(&self) -> &'static RegKey {
        if self.all_users { HKLM } else { HKCU }
    }

    pub fn is_applied(&self) -> bool {
        self.is_applied_in(self.root())
    }

    pub fn apply(&self) -> io::Result<()> {
        self.apply_in(self.root())
    }

    /// Whether KCleaner changed it and can bring back the old values.
    pub fn can_undo(&self) -> bool {
        self.root().open_subkey_with_flags(format!(r"{SAVED}\{}", self.id), KEY_READ).is_ok()
    }

    pub fn undo(&self) -> io::Result<()> {
        self.undo_in(self.root())
    }

    fn is_applied_in(&self, root: &RegKey) -> bool {
        self.values.iter().all(|(key, value, new)| no_such_service(root, key) || read(root, key, value) == Some(*new))
    }

    fn apply_in(&self, root: &RegKey) -> io::Result<()> {
        let (saved, _) = root.create_subkey(format!(r"{SAVED}\{}", self.id))?;
        for (key, value, new) in self.values.iter().filter(|(key, ..)| !no_such_service(root, key)) {
            let name = format!("{}|{value}", key.replace('\\', "/"));
            // Applied twice in a row, the first old value is the real one.
            if saved.get_raw_value(&name).is_err() {
                // Empty: there was no value.
                let old = read(root, key, value).map(|v| v.to_string()).unwrap_or_default();
                saved.set_value(name, &old)?;
            }
            root.create_subkey(key)?.0.set_value(value, new)?;
        }
        Ok(())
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
    let tweak = TWEAKS.iter().find(|t| t.id == "game-recording").unwrap();
    let [(key, value, _), (key_2, value_2, _), ..] = tweak.values else { panic!() };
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

#[test]
fn a_missing_service_is_not_created() {
    let path = format!(r"Software\KCleaner\Test-service-{}", std::process::id());
    let (root, _) = HKCU.create_subkey(&path).unwrap();
    let tweak = TWEAKS.iter().find(|t| t.id == "maps-service").unwrap();
    let (key, value, _) = tweak.values[0];
    assert!(tweak.is_applied_in(&root), "nothing to turn off");
    tweak.apply_in(&root).unwrap();
    assert!(root.open_subkey(key).is_err());
    tweak.undo_in(&root).unwrap();

    root.create_subkey(key).unwrap().0.set_value(value, &2u32).unwrap();
    tweak.apply_in(&root).unwrap();
    assert_eq!(read(&root, key, value), Some(DISABLED));
    tweak.undo_in(&root).unwrap();
    assert_eq!(read(&root, key, value), Some(2));
    HKCU.delete_subkey_all(path).unwrap();
}

#[test]
fn what_is_for_all_users_needs_an_administrator() {
    assert!(TWEAKS.iter().all(|t| t.admin || !t.all_users));
}
