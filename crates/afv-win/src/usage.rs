//! Nutzungsstatistik senden (Logik und Format: `afv_core::usage`). Höchstens einmal am Tag, im
//! Hintergrund, erst wenn nach dem Start alles geladen ist; kurzes Zeitlimit, kein Wiederholen, keine
//! Meldung bei Fehlern. Kennung und Zähler liegen unter `HKEY_CURRENT_USER\Software\AllFileViewer`.
use std::ffi::c_void;
use std::time::Duration;

use afv_core::usage as core;
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{BOOL, HSTRING, PCWSTR, s, w};

use crate::setup::{set_setting_dword, set_setting_str, setting_dword, setting_str};

const ID: &str = "UsageId";
const SECS: &str = "UsageSec";
const DAY: &str = "UsageDay";
const HINT: &str = "UsageHint";
/// Zeitlimit je Anfrage (Webspace schonen, Programm nie aufhalten)
const TIMEOUT: Duration = Duration::from_secs(5);

/// Hinweis beim ersten Start (Text: Recht).
pub const HINT_TEXT: &str = "AllFileViewer sendet einmal am Tag eine Nutzungsstatistik: Programmversion, Laufzeit und eine zufällige Kennung dieser Installation, keine Dateinamen oder Inhalte. Mehr unter F1 › Über.";

fn today() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    core::day(t.wYear, t.wMonth, t.wDay)
}

fn timing_run() -> bool {
    std::env::var_os("AFV_TIMING").is_some()
}

/// Heute noch nicht gemeldet?
pub fn due() -> bool {
    !timing_run() && setting_str(DAY).is_none_or(|d| d != today())
}

/// Hinweis noch nicht gezeigt? Merkt ihn sich zugleich als gezeigt.
pub fn take_hint() -> bool {
    if timing_run() || setting_dword(HINT).is_some() {
        return false;
    }
    let _ = set_setting_dword(HINT, 1);
    true
}

/// Laufzeit dieses Fensters beim Beenden dazuzählen.
pub fn add_runtime(d: Duration) {
    if timing_run() {
        return;
    }
    let secs = core::add_secs(setting_dword(SECS).unwrap_or(0), d.as_secs());
    let _ = set_setting_dword(SECS, secs);
}

/// Vorhandene Kennung oder eine neue (gespeichert). None: kein Zufall oder nicht speicherbar.
fn installation() -> Option<String> {
    if let Some(id) = setting_str(ID).filter(|s| core::valid_id(s)) {
        return Some(id);
    }
    let mut b = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().ok()?;
    let id = core::id_from(b);
    set_setting_str(ID, &id).ok()?;
    Some(id)
}

/// Tagesmeldung im Hintergrund. Der Tag gilt schon mit dem Versuch als erledigt.
pub fn report() {
    if !due() {
        return;
    }
    let _ = set_setting_str(DAY, &today());
    let Some(id) = installation() else { return };
    let sent = core::minutes(setting_dword(SECS).unwrap_or(0));
    let _ = std::thread::Builder::new().name("usage".into()).spawn(move || {
        if post("melden", &core::report_body(&id, afv_core::VERSION, sent)) == Some(204) {
            let _ = set_setting_dword(SECS, core::settle(setting_dword(SECS).unwrap_or(0), sent));
        }
    });
}

/// Deinstallation: Daten dieser Installation auf dem Server löschen lassen (einmal, wartet höchstens
/// das Zeitlimit). Die Kennung verschwindet danach mit den Einstellungen.
pub fn forget() {
    if let Some(id) = setting_str(ID).filter(|s| core::valid_id(s)) {
        let _ = post("loeschen", &core::delete_body(&id));
    }
}

type Handle = *mut c_void;

/// POST an `HOST/PATH/<action>` über WinHTTP (erst hier geladen). Status der Antwort; None = keine Verbindung.
fn post(action: &str, body: &str) -> Option<u16> {
    type Open = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> Handle;
    type Timeouts = unsafe extern "system" fn(Handle, i32, i32, i32, i32) -> BOOL;
    type Connect = unsafe extern "system" fn(Handle, PCWSTR, u16, u32) -> Handle;
    type OpenRequest = unsafe extern "system" fn(Handle, PCWSTR, PCWSTR, PCWSTR, PCWSTR, *const PCWSTR, u32) -> Handle;
    type Send = unsafe extern "system" fn(Handle, PCWSTR, u32, *const c_void, u32, u32, usize) -> BOOL;
    type Receive = unsafe extern "system" fn(Handle, *mut c_void) -> BOOL;
    type Query = unsafe extern "system" fn(Handle, u32, PCWSTR, *mut c_void, *mut u32, *mut u32) -> BOOL;
    type Close = unsafe extern "system" fn(Handle) -> BOOL;
    const ACCESS_AUTOMATIC_PROXY: u32 = 4;
    const FLAG_SECURE: u32 = 0x0080_0000;
    const QUERY_STATUS_NUMBER: u32 = 19 | 0x2000_0000;
    unsafe {
        let lib = LoadLibraryExW(w!("winhttp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let open: Open = std::mem::transmute(GetProcAddress(lib, s!("WinHttpOpen"))?);
        let timeouts: Timeouts = std::mem::transmute(GetProcAddress(lib, s!("WinHttpSetTimeouts"))?);
        let connect: Connect = std::mem::transmute(GetProcAddress(lib, s!("WinHttpConnect"))?);
        let open_request: OpenRequest = std::mem::transmute(GetProcAddress(lib, s!("WinHttpOpenRequest"))?);
        let send: Send = std::mem::transmute(GetProcAddress(lib, s!("WinHttpSendRequest"))?);
        let receive: Receive = std::mem::transmute(GetProcAddress(lib, s!("WinHttpReceiveResponse"))?);
        let query: Query = std::mem::transmute(GetProcAddress(lib, s!("WinHttpQueryHeaders"))?);
        let close: Close = std::mem::transmute(GetProcAddress(lib, s!("WinHttpCloseHandle"))?);

        let agent = HSTRING::from(format!("{}/{} (+https://{}/allfileviewer/)", afv_core::PRODUCT_NAME, afv_core::VERSION, core::HOST));
        let session = open(PCWSTR(agent.as_ptr()), ACCESS_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return None;
        }
        let ms = TIMEOUT.as_millis() as i32;
        let _ = timeouts(session, ms, ms, ms, ms);
        let host = HSTRING::from(core::HOST);
        let conn = connect(session, PCWSTR(host.as_ptr()), 443, 0);
        let mut status = None;
        if !conn.is_null() {
            let path = HSTRING::from(format!("{}/{action}", core::PATH));
            let req = open_request(conn, w!("POST"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), FLAG_SECURE);
            if !req.is_null() {
                let headers = HSTRING::from("Content-Type: application/json\r\n");
                let len = body.len() as u32;
                if send(req, PCWSTR(headers.as_ptr()), u32::MAX, body.as_ptr().cast(), len, len, 0).as_bool()
                    && receive(req, std::ptr::null_mut()).as_bool()
                {
                    let (mut code, mut size) = (0u32, 4u32);
                    if query(req, QUERY_STATUS_NUMBER, PCWSTR::null(), (&mut code as *mut u32).cast(), &mut size, std::ptr::null_mut()).as_bool() {
                        status = Some(code as u16);
                    }
                }
                close(req);
            }
            close(conn);
        }
        close(session);
        status
    }
}
