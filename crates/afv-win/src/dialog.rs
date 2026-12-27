//! Windows-Aufgabendialog (comctl32 v6 über das Manifest in assets/app.manifest), dynamisch geladen:
//! fehlt er, meldet `load` das, statt den Start der Exe zu gefährden. Genutzt vom Setup-Assistenten
//! (afv-setup) und von der Update-Frage.

use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::Controls::TASKDIALOGCONFIG;
use windows::core::{BOOL, HRESULT, s, w};

pub type TaskDialogIndirect = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

pub fn load() -> Result<TaskDialogIndirect, String> {
    unsafe {
        let lib = LoadLibraryExW(w!("comctl32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| e.message())?;
        let f = GetProcAddress(lib, s!("TaskDialogIndirect")).ok_or("Aufgabendialog nicht verfügbar")?;
        Ok(std::mem::transmute::<unsafe extern "system" fn() -> isize, TaskDialogIndirect>(f))
    }
}

/// Deutsche Windows-Oberfläche? Sonst Englisch.
pub fn german() -> bool {
    windows_language() == 0x07
}

/// Primärsprache der Windows-Oberfläche: 0x07 = Deutsch, 0x09 = Englisch.
pub fn windows_language() -> u16 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // Primärsprache in den unteren 10 Bit.
    (unsafe { GetUserDefaultUILanguage() }) & 0x3ff
}
