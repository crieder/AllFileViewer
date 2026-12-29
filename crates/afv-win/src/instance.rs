//! Ein Start mit Datei gibt sie an ein offenes Fenster weiter und endet; ohne Datei entsteht ein
//! weiteres Fenster (eigener Prozess).

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR};

/// WM_CLOSE mit diesem WPARAM: die Installation schließt das Fenster (keine Rückfrage).
pub const CLOSE_FOR_INSTALL: usize = 0xAF1C;

/// Kennung der WM_COPYDATA-Nachricht „Datei öffnen“.
pub const COPYDATA_OPEN: usize = 0xAF01;

/// Gibt true zurück, wenn eine laufende Instanz übernommen hat (dieser Prozess endet dann).
pub fn forward_to_running(path: Option<&Path>) -> bool {
    unsafe {
        // Das zuletzt aktive Fenster (FindWindow liefert das oberste).
        let Some(hwnd) = find_window() else { return false };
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
    find_class(afv_core::PRODUCT_NAME)
}

fn find_class(name: &str) -> Option<HWND> {
    unsafe { FindWindowW(&HSTRING::from(name), PCWSTR::null()).ok() }
}

pub fn window_open() -> bool {
    find_window().is_some()
}

/// Ein weiteres Viewer-Fenster außer `own` offen?
pub fn other_window(own: HWND) -> bool {
    let name = HSTRING::from(afv_core::PRODUCT_NAME);
    let mut after = None;
    while let Ok(h) = unsafe { FindWindowExW(None, after, &name, PCWSTR::null()) } {
        if h != own {
            return true;
        }
        after = Some(h);
    }
    false
}

/// Alle Viewer-Fenster schließen, auch die der Versionen bis 1.9.4 (Update, Deinstallation) und je bis zu 10 s warten, bis ihr
/// Prozess beendet ist (danach ist die Exe frei zum Ersetzen).
pub fn close_running() {
    let mut tried = Vec::new();
    for _ in 0..16 {
        // Ein Fenster, das nach 10 s noch da ist (Dialog offen), nicht erneut abwarten.
        let Some(hwnd) = [afv_core::PRODUCT_NAME, afv_core::OLD_NAME].into_iter().filter_map(find_class).find(|h| !tried.contains(h)) else { return };
        tried.push(hwnd);
        close_one(hwnd);
    }
}

fn close_one(hwnd: HWND) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok();
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(CLOSE_FOR_INSTALL), LPARAM(0));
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
