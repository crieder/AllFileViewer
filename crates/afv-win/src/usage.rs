//! Nutzungsstatistik senden (Logik und Format: `afv_core::usage`). Beim Start und während AllFileViewer
//! läuft höchstens alle 3 Stunden, im Hintergrund, erst wenn alles geladen ist; kurzes Zeitlimit, bei
//! Fehlern still beim nächsten Mal wieder. Kennung und Zähler liegen unter `HKEY_CURRENT_USER\Software\AllFileViewer`.
//!
//! Recht (`recht-afv-nutzungsstatistik.md`): Vor der ersten Übermittlung erscheint einmal der Hinweis
//! (Setup: letzte Seite, sonst Fenster mit „OK“). Widerspruch mit `--statistik-aus` (Löschanfrage,
//! Kennung weg; ohne Verbindung beim nächsten Start nachgeholt), `--statistik-an` mit neuer Kennung.
use std::ffi::c_void;
use std::time::Duration;

use afv_core::usage as logic;
use windows::Win32::Foundation::HWND;
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{BOOL, HSTRING, PCWSTR, s, w};

use crate::setup::{delete_setting, set_setting_dword, set_setting_str, setting_dword, setting_str};

const ID: &str = "UsageId";
const SECS: &str = "UsageSec";
/// Letzte Meldung (Unix-Sekunden)
const LAST: &str = "UsageLast";
/// Bis 1.9.1: Tag der letzten Meldung (wird beim nächsten Melden entfernt)
const OLD_DAY: &str = "UsageDay";
/// 1 = Hinweis gezeigt (Setup oder Fenster)
pub(crate) const HINT: &str = "UsageHint";
/// 1 = widersprochen (`--statistik-aus`)
const OFF: &str = "UsageOff";
/// Kennung, deren Löschanfrage der Server noch nicht angenommen hat
const PENDING: &str = "UsageDelete";
/// Zeitlimit je Schritt einer Anfrage (Namensauflösung, Verbindung, Senden, Antwort)
const TIMEOUT: Duration = Duration::from_secs(2);
/// Pause zwischen zwei Anfragen desselben Laufs (PHP auf dem Webspace verträgt keine Serien)
const GAP: Duration = Duration::from_secs(10);
/// So lange wartet das Beenden höchstens auf eine laufende Meldung
const EXIT_WAIT: Duration = Duration::from_secs(2);

/// Laufende Meldung (das Beenden wartet kurz darauf, damit eine angenommene Meldung verrechnet wird)
static JOB: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(None);
/// Seit wann die Laufzeit dieses Fensters noch nicht in `SECS` steht (`start`, dann jede Meldung).
static SINCE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Hinweis vor der ersten Übermittlung (Recht, Abschnitt 5; wörtlich).
pub const HINT_DE: &str = "AllFileViewer sendet beim Start und danach höchstens alle drei Stunden, solange es läuft, eine Nutzungsstatistik (Programmversion, Art der Installation, Datum, gerundete Laufzeit und eine zufällige Kennung, keine Dateinamen oder Inhalte). Du kannst jederzeit mit allfileviewer.exe --statistik-aus widersprechen. Mehr dazu in der Hilfe unter „Über“.";
pub const HINT_EN: &str = "At startup and then at most every three hours while it is running, AllFileViewer sends usage statistics (program version, installation type, date, rounded run time and a random ID, no file names or contents). You can object at any time with allfileviewer.exe --statistik-aus. More in the help under “Über”.";

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Programmstart: ab jetzt zählt die Laufzeit.
pub fn start() {
    if let Ok(mut g) = SINCE.lock() {
        *g = Some(std::time::Instant::now());
    }
}

/// Laufzeit seit `start` bzw. der letzten Meldung in `SECS` übernehmen (nicht nach einem Widerspruch).
fn bank_runtime() {
    let Some(d) = SINCE.lock().ok().and_then(|mut g| g.replace(std::time::Instant::now())).map(|t| t.elapsed()) else { return };
    if timing_run() || off() {
        return;
    }
    let secs = logic::add_secs(setting_dword(SECS).unwrap_or(0), d.as_secs());
    let _ = set_setting_dword(SECS, secs);
}

/// Messläufe und Debug-Builds melden nicht (Statistik sauber halten).
fn timing_run() -> bool {
    cfg!(debug_assertions) || std::env::var_os("AFV_TIMING").is_some()
}

fn pending() -> Option<String> {
    let id = setting_str(PENDING)?;
    if logic::valid_id(&id) {
        return Some(id);
    }
    delete_setting(PENDING);
    None
}

fn off() -> bool {
    setting_dword(OFF) == Some(1)
}

/// Etwas zu tun (Meldung nach 3 Stunden oder offene Löschanfrage)?
pub fn due() -> bool {
    !timing_run() && (pending().is_some() || (!off() && logic::due_again(setting_str(LAST).and_then(|s| s.parse().ok()), now_secs())))
}

/// Beim Beenden: kurz auf eine laufende Meldung warten, dann die restliche Laufzeit dieses Fensters
/// dazuzählen (nicht nach einem Widerspruch).
pub fn add_runtime() {
    if let Some(job) = JOB.lock().ok().and_then(|mut g| g.take()) {
        let end = std::time::Instant::now() + EXIT_WAIT;
        while !job.is_finished() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    bank_runtime();
}

/// Vorhandene Kennung oder eine neue (gespeichert). None: kein Zufall oder nicht speicherbar.
fn installation() -> Option<String> {
    if let Some(id) = setting_str(ID).filter(|s| logic::valid_id(s)) {
        return Some(id);
    }
    let mut b = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().ok()?;
    let id = logic::id_from(b);
    set_setting_str(ID, &id).ok()?;
    Some(id)
}

/// Lauf nach dem Laden (beim Start und alle 3 Stunden): offene Löschanfrage nachholen, dann (nach dem
/// Hinweis) melden. Der Zeitpunkt gilt schon mit dem Versuch als erledigt. `owner`: Fenster für den Hinweis.
pub fn report(owner: HWND) {
    if !due() {
        return;
    }
    let pending = pending();
    let art = if crate::update::installed() { "setup" } else { "portable" };
    let mut report = None;
    if !off() {
        if setting_dword(HINT) != Some(1) {
            show_hint(owner);
            let _ = set_setting_dword(HINT, 1);
        }
        let _ = set_setting_str(LAST, &now_secs().to_string());
        delete_setting(OLD_DAY);
        // Laufzeit dieses Fensters bis jetzt mitschicken (bei langen Läufen alle 3 Stunden).
        bank_runtime();
        if let Some(id) = installation() {
            report = Some((id, logic::minutes(setting_dword(SECS).unwrap_or(0))));
        }
    }
    let job = std::thread::Builder::new().name("usage".into()).spawn(move || {
        if let Some(id) = pending.as_deref() {
            if post("loeschen", &logic::delete_body(id)) == Some(204) {
                delete_setting(PENDING);
            }
            // Webspace schonen: nie zwei Anfragen direkt hintereinander.
            if report.is_some() {
                std::thread::sleep(GAP);
            }
        }
        if let Some((id, sent)) = report
            && post("melden", &logic::report_body(&id, afv_core::VERSION, art, sent)) == Some(204)
        {
            let _ = set_setting_dword(SECS, logic::settle(setting_dword(SECS).unwrap_or(0), sent));
        }
    });
    if let (Ok(h), Ok(mut g)) = (job, JOB.lock()) {
        *g = Some(h);
    }
}

/// `--statistik-aus`: nichts mehr senden, Kennung löschen, Löschanfrage jetzt (sonst beim nächsten
/// Start); das Ergebnis zeigt ein kurzes Fenster.
pub fn object() -> Result<(), String> {
    set_setting_dword(OFF, 1)?;
    let mut sent = true;
    if let Some(id) = setting_str(ID).filter(|s| logic::valid_id(s)) {
        set_setting_str(PENDING, &id)?;
        delete_setting(ID);
        sent = post("loeschen", &logic::delete_body(&id)) == Some(204);
        if sent {
            delete_setting(PENDING);
        }
    }
    delete_setting(SECS);
    delete_setting(LAST);
    delete_setting(OLD_DAY);
    let de = crate::dialog::german();
    let text = match (sent, de) {
        (true, true) => "Widerspruch gespeichert. AllFileViewer sendet ab jetzt nichts mehr; die Löschbitte ist beim Server angekommen.",
        (false, true) => "Widerspruch gespeichert. AllFileViewer sendet ab jetzt nichts mehr; die Löschbitte wird beim nächsten Start nachgeholt.",
        (true, false) => "Objection saved. AllFileViewer stops sending; the deletion request has reached the server.",
        (false, false) => "Objection saved. AllFileViewer stops sending; the deletion request will be sent at the next start.",
    };
    message(HWND::default(), text);
    Ok(())
}

/// `--statistik-an`: wieder senden, beim nächsten Lauf mit neuer Kennung.
pub fn resume() -> Result<(), String> {
    delete_setting(OFF);
    let de = crate::dialog::german();
    message(
        HWND::default(),
        if de { "Nutzungsstatistik wieder an (mit neuer Kennung)." } else { "Usage statistics on again (with a new ID)." },
    );
    Ok(())
}

/// Deinstallation: Daten dieser Installation auf dem Server löschen lassen (einmal, wartet höchstens
/// das Zeitlimit). Die Kennung verschwindet danach mit den Einstellungen.
pub fn forget() {
    for name in [ID, PENDING] {
        if let Some(id) = setting_str(name).filter(|s| logic::valid_id(s)) {
            let _ = post("loeschen", &logic::delete_body(&id));
        }
    }
}

/// Hinweisfenster mit „OK“ (ohne Häkchen), Deutsch oder Englisch wie die übrigen Dialoge.
fn show_hint(owner: HWND) {
    message(owner, if crate::dialog::german() { HINT_DE } else { HINT_EN });
}

/// Fenster „Nutzungsstatistik“ mit dem Text und nur „OK“.
fn message(owner: HWND, text: &str) {
    use windows::Win32::UI::Controls::*;
    let Ok(f) = crate::dialog::load() else { return };
    let de = crate::dialog::german();
    let title = HSTRING::from(afv_core::PRODUCT_NAME);
    let main = HSTRING::from(if de { "Nutzungsstatistik" } else { "Usage statistics" });
    let text = HSTRING::from(text);
    let cfg = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_OK_BUTTON,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: TD_INFORMATION_ICON },
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = f(&cfg, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    }
}

type Handle = *mut c_void;

/// POST an `HOST/PATH/<action>` über WinHTTP (erst hier geladen). Status der Antwort; None = keine Verbindung.
fn post(action: &str, body: &str) -> Option<u16> {
    type Open = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> Handle;
    type Timeouts = unsafe extern "system" fn(Handle, i32, i32, i32, i32) -> BOOL;
    type Connect = unsafe extern "system" fn(Handle, PCWSTR, u16, u32) -> Handle;
    type OpenRequest = unsafe extern "system" fn(Handle, PCWSTR, PCWSTR, PCWSTR, PCWSTR, *const PCWSTR, u32) -> Handle;
    type SendRequest = unsafe extern "system" fn(Handle, PCWSTR, u32, *const c_void, u32, u32, usize) -> BOOL;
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
        let send: SendRequest = std::mem::transmute(GetProcAddress(lib, s!("WinHttpSendRequest"))?);
        let receive: Receive = std::mem::transmute(GetProcAddress(lib, s!("WinHttpReceiveResponse"))?);
        let query: Query = std::mem::transmute(GetProcAddress(lib, s!("WinHttpQueryHeaders"))?);
        let close: Close = std::mem::transmute(GetProcAddress(lib, s!("WinHttpCloseHandle"))?);

        let agent = HSTRING::from(format!("{}/{} (+https://{}/allfileviewer/)", afv_core::PRODUCT_NAME, afv_core::VERSION, logic::HOST));
        let session = open(PCWSTR(agent.as_ptr()), ACCESS_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return None;
        }
        let ms = TIMEOUT.as_millis() as i32;
        let _ = timeouts(session, ms, ms, ms, ms);
        let host = HSTRING::from(logic::HOST);
        let conn = connect(session, PCWSTR(host.as_ptr()), 443, 0);
        let mut status = None;
        if !conn.is_null() {
            let path = HSTRING::from(format!("{}/{action}", logic::PATH));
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
                let _ = close(req);
            }
            let _ = close(conn);
        }
        let _ = close(session);
        status
    }
}
