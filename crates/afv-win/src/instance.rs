//! Einzelinstanz: Ein zweiter Start gibt die Datei an das offene Fenster weiter und endet.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR};

/// Kennung der WM_COPYDATA-Nachricht „Datei öffnen“.
pub const COPYDATA_OPEN: usize = 0xAF01;

/// Gibt true zurück, wenn eine laufende Instanz übernommen hat (dieser Prozess endet dann).
pub fn forward_to_running(path: Option<&Path>) -> bool {
    let name = afv_core::PRODUCT_NAME;
    unsafe {
        let mutex = CreateMutexW(None, false, &HSTRING::from(format!("Local\\{name}-Instanz")));
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        // Den Mutex bis zum Prozessende halten.
        std::mem::forget(mutex);
        if !exists {
            return false;
        }
        let Ok(hwnd) = FindWindowW(&HSTRING::from(name), PCWSTR::null()) else { return false };
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let wide: Vec<u16> = path.map(|p| p.as_os_str().encode_wide().collect()).unwrap_or_default();
        let cds = COPYDATASTRUCT {
            dwData: COPYDATA_OPEN,
            cbData: (wide.len() * 2) as u32,
            lpData: wide.as_ptr() as *mut _,
        };
        SendMessageW(hwnd, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&cds as *const _ as isize)));
        true
    }
}

/// Liest den Pfad aus einer WM_COPYDATA-Nachricht (leer = nur nach vorne holen).
pub fn received_path(lp: LPARAM) -> Option<Option<PathBuf>> {
    let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
    if cds.dwData != COPYDATA_OPEN {
        return None;
    }
    let n = cds.cbData as usize / 2;
    if n == 0 || cds.lpData.is_null() {
        return Some(None);
    }
    let wide = unsafe { std::slice::from_raw_parts(cds.lpData as *const u16, n) };
    Some(Some(PathBuf::from(OsString::from_wide(wide))))
}

/// Hauptfenster des Viewers (falls offen).
pub fn find_window() -> Option<HWND> {
    unsafe { FindWindowW(&HSTRING::from(afv_core::PRODUCT_NAME), PCWSTR::null()).ok() }
}

pub fn window_open() -> bool {
    find_window().is_some()
}

/// Offenes Viewer-Fenster schließen (Update, Deinstallation).
/// Offenes Fenster schließen und bis zu 10 s warten, bis sein Prozess beendet ist (danach ist die
/// Exe frei zum Ersetzen; das Beenden stoppt erst die Dekoder-Threads).
pub fn close_running() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    let Some(hwnd) = find_window() else { return };
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok();
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        if let Some(h) = process {
            WaitForSingleObject(h, 10_000);
            let _ = CloseHandle(h);
        }
    }
}

/// Fenster nach vorne holen (auch aus dem minimierten Zustand).
pub fn bring_to_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}
