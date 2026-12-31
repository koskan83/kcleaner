//! What KCleaner needs to stay next to the clock: starting with Windows, running only once, and notifications.

use crate::startup::{APPROVED, RUN, is_enabled};
use crate::win::{is_fixed, wide};
use std::path::Path;
use std::process::Command;
use std::ptr::null;
use std::time::{Duration, Instant};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastTemplateType};
use windows::core::HSTRING;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
use winreg::HKCU;

/// The argument for the copy without a window.
pub const ARGUMENT: &str = "--tray";
const NAME: &str = "KCleaner";
/// Exists as long as KCleaner is next to the clock, and is set when it should leave.
const EVENT: &str = r"Local\KCleaner.Tray";

fn command(exe: &Path) -> String {
    format!("\"{}\" {ARGUMENT}", exe.display())
}

/// Whether this very file starts with Windows. The user may also have turned it off in Task Manager.
pub fn is_on() -> bool {
    let set: Option<String> = HKCU.open_subkey(RUN).and_then(|k| k.get_value(NAME)).ok();
    let approved = HKCU.open_subkey(format!(r"{APPROVED}\Run")).and_then(|k| k.get_raw_value(NAME)).map_or(true, |v| is_enabled(&v.bytes));
    approved && set.is_some_and(|c| std::env::current_exe().is_ok_and(|exe| c == command(&exe)))
}

/// From now on it starts with Windows. `start`: also now.
pub fn turn_on(start: bool) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let exe = std::env::current_exe().map_err(text)?;
    if !exe.ancestors().last().is_some_and(is_fixed) {
        return Err("Αντίγραψε πρώτα το KCleaner στον δίσκο του υπολογιστή και άνοιξέ το από εκεί".into());
    }
    HKCU.create_subkey(RUN).and_then(|(k, _)| k.set_value(NAME, &command(&exe))).map_err(text)?;
    if let Ok((key, _)) = HKCU.create_subkey(format!(r"{APPROVED}\Run")) {
        let _ = key.delete_value(NAME);
    }
    if start {
        Command::new(exe).arg(ARGUMENT).spawn().map_err(text)?;
    }
    Ok(())
}

pub fn turn_off() -> Result<(), String> {
    match HKCU.create_subkey(RUN).and_then(|(k, _)| k.delete_value(NAME)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    // SAFETY: the name ends in 0, and the handle is closed.
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, wide(EVENT).as_ptr());
        if !event.is_null() {
            SetEvent(event);
            CloseHandle(event);
        }
    }
    Ok(())
}

/// The right to be the one next to the clock.
pub struct Place(HANDLE);

// SAFETY: a handle of an event may be used from every thread.
unsafe impl Send for Place {}

impl Place {
    /// `None` if another copy is there. One that is leaving gets some time.
    pub fn take() -> Option<Place> {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            // SAFETY: the name ends in 0, and GetLastError follows at once.
            let (event, existed) = unsafe { (CreateEventW(null(), 1, 0, wide(EVENT).as_ptr()), GetLastError() == ERROR_ALREADY_EXISTS) };
            if event.is_null() {
                return None;
            }
            let place = Place(event);
            if !existed {
                return Some(place);
            }
            drop(place);
            if Instant::now() > end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Returns when the user turned it off in the window.
    pub fn wait(&self) {
        // SAFETY: the handle is open as long as this lives.
        unsafe { WaitForSingleObject(self.0, INFINITE) };
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // SAFETY: nobody else closes it.
        unsafe { CloseHandle(self.0) };
    }
}

/// Brings the window to the front, if there is one.
pub fn show_window() -> bool {
    // With the class of the window, because a folder in Explorer may have the same title.
    let (class, title) = (wide("Window Class"), wide(NAME));
    // SAFETY: both strings end in 0, and a window that is gone only makes the calls fail.
    unsafe {
        let window = FindWindowW(class.as_ptr(), title.as_ptr());
        if window.is_null() {
            return false;
        }
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
        true
    }
}

/// Tells Windows the name and the picture for the notifications.
pub fn prepare_notices(icon: &Path) -> std::io::Result<()> {
    let (key, _) = HKCU.create_subkey(format!(r"Software\Classes\AppUserModelId\{NAME}"))?;
    key.set_value("DisplayName", &NAME)?;
    key.set_value("IconUri", &icon.as_os_str())
}

/// `clicked` works as long as the program runs and the notification that is returned is kept.
pub fn notify(title: &str, text: &str, clicked: impl Fn() + Send + 'static) -> windows::core::Result<ToastNotification> {
    let xml: XmlDocument = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
    let places = xml.GetElementsByTagName(&HSTRING::from("text"))?;
    for (i, words) in [title, text].into_iter().enumerate() {
        places.Item(i as u32)?.AppendChild(&xml.CreateTextNode(&HSTRING::from(words))?)?;
    }
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    toast.Activated(&TypedEventHandler::new(move |_, _| {
        clicked();
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(NAME))?.Show(&toast)?;
    Ok(toast)
}
