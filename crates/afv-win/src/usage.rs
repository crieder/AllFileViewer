//! Nutzungsstatistik senden (Logik und Format: `afv_core::usage`). Beim Start und während AllroundFileViewer
//! läuft höchstens alle 3 Stunden, im Hintergrund, erst wenn alles geladen ist; kurzes Zeitlimit, bei
//! Fehlern still beim nächsten Mal wieder. Kennung und Zähler liegen unter `HKEY_CURRENT_USER\Software\AllroundFileViewer`.
//!
//! Ist die Kennung auf dem Server gesperrt oder steht hier `UsageOff`, geht nichts mehr hinaus.
use std::ffi::c_void;
use std::time::Duration;

use afv_core::usage as logic;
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
/// Bis 1.9.2: Hinweis gezeigt (wird beim nächsten Melden entfernt)
const OLD_HINT: &str = "UsageHint";
/// 1 = widersprochen: nichts senden
const OFF: &str = "UsageOff";
/// Bis 1.9.2: Kennung, deren Löschanfrage der Server noch nicht angenommen hat (wird nachgeholt)
const PENDING: &str = "UsageDelete";
/// Zeitlimit je Schritt einer Anfrage (Namensauflösung, Verbindung, Senden, Antwort)
const TIMEOUT: Duration = Duration::from_secs(2);
/// Pause zwischen zwei Anfragen desselben Laufs (PHP auf dem Webspace verträgt keine Serien)
const GAP: Duration = Duration::from_secs(10);
/// So lange wartet das Beenden höchstens auf eine laufende Meldung
const EXIT_WAIT: Duration = Duration::from_secs(2);

/// Nur in Testbauten gesetzt (Umgebungsvariable beim Kompilieren): Port eines Testservers auf diesem
/// Rechner. Dann geht die Statistik dorthin, ohne TLS und auch in Debug-Builds.
const TEST_PORT: Option<&str> = option_env!("AFV_STATISTIK_TESTPORT");

/// Laufende Meldung (das Beenden wartet kurz darauf, damit eine angenommene Meldung verrechnet wird)
static JOB: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(None);
/// Seit wann die Laufzeit dieses Fensters noch nicht in `SECS` steht (`start`, dann jede Meldung).
static SINCE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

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
    if SILENT || off() {
        return;
    }
    let secs = logic::add_secs(setting_dword(SECS).unwrap_or(0), d.as_secs());
    let _ = set_setting_dword(SECS, secs);
}

/// Debug-Builds melden nicht (Statistik sauber halten), außer an einen Testserver.
const SILENT: bool = TEST_PORT.is_none() && cfg!(debug_assertions);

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

/// Widerspruch auf diesem Rechner festhalten: nichts mehr senden, Kennung und Zähler löschen.
fn stop() {
    let _ = set_setting_dword(OFF, 1);
    for name in [ID, SECS, LAST, OLD_DAY] {
        delete_setting(name);
    }
}

/// Etwas zu tun (Meldung nach 3 Stunden oder offene Löschanfrage)?
pub fn due() -> bool {
    !SILENT && (pending().is_some() || logic::due_again(off(), setting_str(LAST).and_then(|s| s.parse().ok()), now_secs()))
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

/// Lauf nach dem Laden (beim Start und alle 3 Stunden): offene Löschanfrage nachholen, dann melden.
/// Der Zeitpunkt gilt schon mit dem Versuch als erledigt.
pub fn report() {
    if !due() {
        return;
    }
    let pending = pending();
    let art = if crate::update::installed() { "setup" } else { "portable" };
    let mut report = None;
    if !off() {
        let _ = set_setting_str(LAST, &now_secs().to_string());
        delete_setting(OLD_DAY);
        delete_setting(OLD_HINT);
        // Laufzeit dieses Fensters bis jetzt mitschicken (bei langen Läufen alle 3 Stunden).
        bank_runtime();
        if let Some(id) = installation() {
            report = Some((id, logic::minutes(setting_dword(SECS).unwrap_or(0))));
        }
    }
    let job = std::thread::Builder::new().name("usage".into()).spawn(move || {
        if let Some(id) = pending.as_deref() {
            if sent_delete(id) {
                delete_setting(PENDING);
            }
            // Webspace schonen: nie zwei Anfragen direkt hintereinander.
            if report.is_some() {
                std::thread::sleep(GAP);
            }
        }
        let Some((id, sent)) = report else { return };
        match post("melden", &logic::report_body(&id, afv_core::VERSION, art, sent)) {
            Some((204, _)) => {
                let _ = set_setting_dword(SECS, logic::settle(setting_dword(SECS).unwrap_or(0), sent));
            }
            // Widerspruch über das Impressum: der Server kennt die Kennung als gesperrt.
            Some((status, body)) if logic::objected(status, &body) => stop(),
            _ => {}
        }
    });
    if let (Ok(h), Ok(mut g)) = (job, JOB.lock()) {
        *g = Some(h);
    }
}

/// Löschanfrage. true = erledigt: angenommen, oder der Server kennt den Widerspruch schon.
fn sent_delete(id: &str) -> bool {
    post("loeschen", &logic::delete_body(id)).is_some_and(|(status, body)| status == 204 || logic::objected(status, &body))
}

/// Deinstallation: Daten dieser Installation auf dem Server löschen lassen (einmal, wartet höchstens
/// das Zeitlimit). Die Kennung verschwindet danach mit den Einstellungen.
pub fn forget() {
    for name in [ID, PENDING] {
        if let Some(id) = setting_str(name).filter(|s| logic::valid_id(s)) {
            sent_delete(&id);
        }
    }
}

type Handle = *mut c_void;

/// POST an `HOST/PATH/<action>` über WinHTTP (erst hier geladen). Status und Anfang der Antwort; None = keine Verbindung.
fn post(action: &str, body: &str) -> Option<(u16, String)> {
    type Open = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> Handle;
    type Timeouts = unsafe extern "system" fn(Handle, i32, i32, i32, i32) -> BOOL;
    type Connect = unsafe extern "system" fn(Handle, PCWSTR, u16, u32) -> Handle;
    type OpenRequest = unsafe extern "system" fn(Handle, PCWSTR, PCWSTR, PCWSTR, PCWSTR, *const PCWSTR, u32) -> Handle;
    type SendRequest = unsafe extern "system" fn(Handle, PCWSTR, u32, *const c_void, u32, u32, usize) -> BOOL;
    type Receive = unsafe extern "system" fn(Handle, *mut c_void) -> BOOL;
    type Query = unsafe extern "system" fn(Handle, u32, PCWSTR, *mut c_void, *mut u32, *mut u32) -> BOOL;
    type Read = unsafe extern "system" fn(Handle, *mut c_void, u32, *mut u32) -> BOOL;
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
        let read: Read = std::mem::transmute(GetProcAddress(lib, s!("WinHttpReadData"))?);
        let close: Close = std::mem::transmute(GetProcAddress(lib, s!("WinHttpCloseHandle"))?);

        let agent = HSTRING::from(format!("{}/{} (+https://{}/allroundfileviewer/)", afv_core::PRODUCT_NAME, afv_core::VERSION, logic::HOST));
        let session = open(PCWSTR(agent.as_ptr()), ACCESS_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return None;
        }
        let ms = TIMEOUT.as_millis() as i32;
        let _ = timeouts(session, ms, ms, ms, ms);
        let (host, port, flags) = match TEST_PORT.and_then(|p| p.parse().ok()) {
            Some(port) => ("127.0.0.1", port, 0),
            None => (logic::HOST, 443, FLAG_SECURE),
        };
        let conn = connect(session, PCWSTR(HSTRING::from(host).as_ptr()), port, 0);
        let mut status = None;
        if !conn.is_null() {
            let path = HSTRING::from(format!("{}/{action}", logic::PATH));
            let req = open_request(conn, w!("POST"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags);
            if !req.is_null() {
                let headers = HSTRING::from("Content-Type: application/json\r\n");
                let len = body.len() as u32;
                if send(req, PCWSTR(headers.as_ptr()), u32::MAX, body.as_ptr().cast(), len, len, 0).as_bool()
                    && receive(req, std::ptr::null_mut()).as_bool()
                {
                    let (mut code, mut size) = (0u32, 4u32);
                    if query(req, QUERY_STATUS_NUMBER, PCWSTR::null(), (&mut code as *mut u32).cast(), &mut size, std::ptr::null_mut()).as_bool() {
                        // Die Antwort, die zählt, ist kurz; mehr als das wird nicht gelesen.
                        let (mut buf, mut len) = ([0u8; 256], 0usize);
                        let mut n = 0u32;
                        while len < buf.len() && read(req, buf[len..].as_mut_ptr().cast(), (buf.len() - len) as u32, &mut n).as_bool() && n > 0 {
                            len += n as usize;
                        }
                        status = Some((code as u16, String::from_utf8_lossy(&buf[..len]).into_owned()));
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
