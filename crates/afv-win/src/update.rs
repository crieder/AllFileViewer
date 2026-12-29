//! Auto-Update: Ist nach dem Start alles geladen (erste Datei angezeigt, keine Arbeit mehr), holt
//! ein Hintergrund-Thread höchstens einmal je Stunde `latest.json` des Kanals. Ist eine neuere Version da,
//! lädt er das Paket still, prüft es und entpackt es; beim Beenden fragt das Fenster, ob es jetzt
//! installiert werden soll (sonst beim nächsten Beenden wieder). Strg+U sucht sofort bzw. installiert
//! ein geladenes Update gleich.
//!
//! Das Paket (ZIP mit Exe, pdfium.dll und Lizenzhinweisen) muss zur SHA-256 aus `latest.json` passen;
//! Version und SHA-256 sind mit dem privaten Release-Schlüssel signiert (ECDSA P-256 über SHA-256,
//! geprüft mit Windows CNG gegen `PUBLIC_KEY`). `--install` aus dem entpackten Ordner ersetzt dann die
//! Dateien (es schließt offene Fenster).
//!
//! Nur eine installierte Fassung sucht Updates (nicht die Portable aus dem Build-Ordner und nicht bei
//! Messläufen). Einstellungen unter `Software\<Produkt>`: `UpdateKanal` (stable/rc), `Updates` (0 = aus).

use afv_core::lang::t;
use afv_core::tr;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use afv_core::update::{Channel, Release, decode_signature, hex, is_newer};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HRESULT, HSTRING, PCWSTR, s, w};

use crate::decode::{Output, Sink};

pub const CHANNEL_SETTING: &str = "UpdateKanal";
pub const ENABLED_SETTING: &str = "Updates";
const LAST_CHECK_SETTING: &str = "UpdateGeprueft";
/// Zuletzt gestartete Version: Ist die laufende neuer, kommt einmal der Hinweis „Update installiert“.
const LAST_VERSION_SETTING: &str = "LetzteVersion";

/// Erster Start nach einem Update? Dann die Vorversion (leer, wenn unbekannt). Nach einer
/// Erstinstallation kommt nichts. Gemerkt wird die Version erst mit `mark_seen`, nachdem der Hinweis
/// zu sehen war (wer sofort wieder schließt, bekommt ihn beim nächsten Start).
pub fn installed_from() -> Option<String> {
    let last = crate::setup::setting_str(LAST_VERSION_SETTING);
    if last.as_deref() == Some(afv_core::VERSION) {
        return None;
    }
    let from = match last {
        Some(v) => afv_core::update::is_newer(afv_core::VERSION, &v).then_some(v),
        // Bis 1.9.1 gab es den Eintrag nicht: Hat AllroundFileViewer schon nach Updates gesucht, lief vorher
        // eine ältere Version.
        None => crate::setup::setting_str(LAST_CHECK_SETTING).map(|_| String::new()),
    };
    if from.is_none() {
        mark_seen();
    }
    from
}

/// Laufende Version merken: Der Hinweis „Update installiert“ kommt nicht noch einmal.
pub fn mark_seen() {
    let _ = crate::setup::set_setting_str(LAST_VERSION_SETTING, afv_core::VERSION);
}

/// Höchstens so oft nachsehen (stündlich: ein neues Release erscheint beim nächsten Start).
pub const INTERVAL: Duration = Duration::from_secs(3600);

/// Öffentlicher Release-Schlüssel (P-256, X‖Y als 128 Hexziffern). Leer: Auto-Update aus, bis der
/// Schlüssel erzeugt ist (tools/update-schluessel.ps1; der private Teil liegt nur im GitHub-Secret).
const PUBLIC_KEY: &str = "02fa5b9b166811a119f328beb91576c7c72a4bc78e78836de80606b021e1cb47b83f074e69f50aa9510d70cafe06a3141b36c137798fcc5e5d07dc97a082a4be";

fn public_key() -> Option<[u8; 64]> {
    if PUBLIC_KEY.len() != 128 {
        return None;
    }
    let mut k = [0u8; 64];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(&PUBLIC_KEY[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(k)
}

fn channel() -> Channel {
    Channel::parse(&crate::setup::setting_str(CHANNEL_SETTING).unwrap_or_default())
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Nur die installierte Fassung sucht Updates (nicht die Portable aus einem beliebigen Ordner).
pub fn installed() -> bool {
    crate::shell::same_file(&crate::shell::exe_dir(), &crate::setup::install_dir())
}

/// Ist eine Suche fällig (installiert, eingeschaltet, Abstand um)? Ein schon geladenes Paket
/// meldet `check` auch ohne Netz.
pub fn due() -> bool {
    let recent = crate::setup::setting_str(LAST_CHECK_SETTING)
        .and_then(|s| s.parse::<u64>().ok())
        .is_some_and(|t| now_secs().saturating_sub(t) < INTERVAL.as_secs());
    installed()
        && crate::setup::setting_dword(ENABLED_SETTING) != Some(0)
        && std::env::var_os("AFV_TIMING").is_none()
        && (!recent || prepared().is_some())
}

/// Im Hintergrund nachsehen; ein neueres Update laden, prüfen und entpacken, dann
/// `Output::UpdateReady`. `manual` (Strg+U): auch „neueste Version“ und Fehler melden.
pub fn check(sink: Sink, manual: bool) {
    if public_key().is_none() {
        return;
    }
    let _ = std::thread::Builder::new().name("update".into()).spawn(move || {
        com_init();
        let notice = |text: String, error: bool| {
            let popup = manual && !text.ends_with('…');
            sink.send(Output::Notice { text, error, popup })
        };
        if let Some((r, exe)) = prepared() {
            return sink.send(Output::UpdateReady(r, exe));
        }
        let res = fetch_latest(channel()).and_then(|(r, json)| {
            let _ = crate::setup::set_setting_str(LAST_CHECK_SETTING, &now_secs().to_string());
            if !is_newer(&r.version, afv_core::VERSION) {
                return Ok(None);
            }
            if manual {
                notice(tr!("Version {} wird geladen …", "Downloading version {}…", r.version), false);
            }
            prepare(&r, &json).map(|exe| Some((r, exe)))
        });
        match res {
            Ok(Some((r, exe))) => sink.send(Output::UpdateReady(r, exe)),
            Ok(None) if manual => notice(tr!("{} {} ist die neueste Version.", "{} {} is the latest version.", afv_core::PRODUCT_NAME, afv_core::VERSION), false),
            Err(e) if manual => notice(format!("Update: {e}"), true),
            _ => {}
        }
    });
}

/// Installation aus dem geladenen Paket starten. `restart`: danach neu starten (Strg+U); beim
/// Beenden nicht.
pub fn run_installer(exe: &Path, restart: bool) -> Result<(), String> {
    let mut c = std::process::Command::new(exe);
    c.arg("--install");
    if !restart {
        c.arg("--still");
    }
    c.spawn().map(drop).map_err(|e| e.to_string())
}

/// Update installieren? Eigenes Fenster mit gegliederten Versionshinweisen; geht das nicht, der
/// Windows-Dialog mit Hinweisen zum Aufklappen. None = kein Dialog möglich.
pub fn ask(owner: windows::Win32::Foundation::HWND, r: &Release) -> Option<bool> {
    crate::updatedlg::show(owner, r).or_else(|| ask_plain(owner, r))
}

fn ask_plain(owner: windows::Win32::Foundation::HWND, r: &Release) -> Option<bool> {
    use windows::Win32::UI::Controls::*;
    const ID_NOW: i32 = 100;
    const ID_LATER: i32 = 101;
    let f = crate::dialog::load().ok()?;
    let de = !afv_core::lang::english();
    let name = afv_core::PRODUCT_NAME;
    let t = |a: &str, b: &str| HSTRING::from(if de { a } else { b });
    let title = HSTRING::from(name);
    let main = HSTRING::from(if de { format!("Update auf {} installieren?", r.version) } else { format!("Install update {}?", r.version) });
    let text = HSTRING::from(if de {
        format!("{name} {} ist geladen und geprüft. Du verwendest gerade {}. Die Installation dauert nur einen Moment.", r.version, afv_core::VERSION)
    } else {
        format!("{name} {} has been downloaded and verified. You are using {}. Installing takes just a moment.", r.version, afv_core::VERSION)
    });
    let notes = HSTRING::from(r.notes_in(if de { "de" } else { "en" }));
    let (show, hide) = (t("Was ist neu?", "What's new?"), t("Weniger anzeigen", "Show less"));
    let (now, later) = (t("Jetzt installieren", "Install now"), t("Beim nächsten Mal", "Next time"));
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: ID_NOW, pszButtonText: PCWSTR(now.as_ptr()) },
        TASKDIALOG_BUTTON { nButtonID: ID_LATER, pszButtonText: PCWSTR(later.as_ptr()) },
    ];
    let cfg = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: ID_NOW,
        pszExpandedInformation: if notes.is_empty() { PCWSTR::null() } else { PCWSTR(notes.as_ptr()) },
        pszCollapsedControlText: PCWSTR(show.as_ptr()),
        pszExpandedControlText: PCWSTR(hide.as_ptr()),
        ..Default::default()
    };
    let mut pressed = 0i32;
    unsafe { f(&cfg, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut()) }.ok().ok()?;
    Some(pressed == ID_NOW)
}

/// Ergebnis der Suche mit Strg+U als Hinweisfenster (neueste Version, Fehler).
/// `portable`: Hinweis, dass Windows Portable keine Updates sucht (statt eines Suchergebnisses).
pub fn inform(owner: windows::Win32::Foundation::HWND, text: &str, error: bool, portable: bool) {
    use windows::Win32::UI::Controls::*;
    let Ok(f) = crate::dialog::load() else { return };
    let de = !afv_core::lang::english();
    let title = HSTRING::from(afv_core::PRODUCT_NAME);
    let main = HSTRING::from(match (error, de) {
        _ if portable => "Windows Portable",
        (false, true) => "Kein Update nötig",
        (false, false) => "You are up to date",
        (true, true) => "Update-Suche fehlgeschlagen",
        (true, false) => "Update check failed",
    });
    let text = HSTRING::from(text);
    let cfg = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_OK_BUTTON,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: if error { TD_WARNING_ICON } else { TD_INFORMATION_ICON } },
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = f(&cfg, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    }
}

/// urlmon erwartet COM im Thread.
fn com_init() {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub(crate) fn work_dir() -> PathBuf {
    std::env::temp_dir().join(concat!(afv_core::product_file!(), "-update"))
}

/// `latest.json` holen: Release und Originaltext (wird beim Paket abgelegt).
fn fetch_latest(c: Channel) -> Result<(Release, String), String> {
    let dir = work_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("latest.json");
    // Zeitstempel in der Adresse: kein veralteter Stand aus dem Zwischenspeicher.
    download(&format!("{}?t={}", c.latest_url(), now_secs()), &file)?;
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&file);
    Ok((Release::parse(&text)?, text))
}

/// Schon geladenes, neueres Paket (aus einer früheren Sitzung): Release und Exe.
pub fn prepared() -> Option<(Release, PathBuf)> {
    let dir = work_dir().join("paket");
    let r = Release::parse(&std::fs::read_to_string(dir.join("release.json")).ok()?).ok()?;
    let exe = dir.join("neu").join(afv_core::EXE_NAME);
    if is_newer(&r.version, afv_core::VERSION) && exe.exists() {
        return Some((r, exe));
    }
    let _ = std::fs::remove_dir_all(&dir);
    None
}

/// Paket laden, prüfen und entpacken; liefert die neue Exe.
fn prepare(r: &Release, json: &str) -> Result<PathBuf, String> {
    let key = public_key().ok_or(t("kein Release-Schlüssel", "no release key"))?;
    let dir = work_dir().join("paket");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip = dir.join("paket.zip");
    download(&r.url, &zip)?;
    let data = std::fs::read(&zip).map_err(|e| e.to_string())?;
    let digest = sha256(&data)?;
    if hex(&digest) != r.sha256 {
        return Err(t("Prüfsumme stimmt nicht", "checksum mismatch").into());
    }
    let sig = decode_signature(&r.signature).ok_or(t("Signatur unlesbar", "signature not readable"))?;
    if !verify(&key, &sha256(r.signed_message().as_bytes())?, &sig) {
        return Err(t("Signatur ungültig", "invalid signature").into());
    }
    let files = afv_core::archive::extract_all(&zip, &dir.join("neu"))?;
    let _ = std::fs::remove_file(&zip);
    let exe = files.iter().find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(afv_core::EXE_NAME))).ok_or(t("Programm fehlt im Paket", "program missing in the package"))?.clone();
    // Erst zuletzt: nur ein vollständig entpacktes Paket gilt als geladen.
    std::fs::write(dir.join("release.json"), json).map_err(|e| e.to_string())?;
    Ok(exe)
}

/// Datei über urlmon laden (HTTPS, Weiterleitungen, Proxy wie im System); erst bei Bedarf geladen.
fn download(url: &str, to: &Path) -> Result<(), String> {
    type DownloadFn = unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, u32, *mut c_void) -> HRESULT;
    let f: DownloadFn = unsafe {
        let lib = LoadLibraryExW(w!("urlmon.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| e.message().to_string())?;
        std::mem::transmute(GetProcAddress(lib, s!("URLDownloadToFileW")).ok_or(t("urlmon.dll ohne Download", "urlmon.dll without download"))?)
    };
    let (u, t) = (HSTRING::from(url), HSTRING::from(to.as_os_str()));
    unsafe { f(std::ptr::null_mut(), PCWSTR(u.as_ptr()), PCWSTR(t.as_ptr()), 0, std::ptr::null_mut()) }
        .ok()
        .map_err(|e| format!("{url}: {}", e.message()))
}

fn sha256(data: &[u8]) -> Result<[u8; 32], String> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) }.ok().map_err(|e| e.message().to_string())?;
    Ok(out)
}

/// ECDSA-P-256-Signatur (r‖s) über den SHA-256-Wert prüfen.
fn verify(key: &[u8; 64], digest: &[u8; 32], sig: &[u8; 64]) -> bool {
    let mut blob = Vec::with_capacity(8 + 64);
    blob.extend(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend(32u32.to_le_bytes());
    blob.extend(key);
    unsafe {
        let mut h = BCRYPT_KEY_HANDLE::default();
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut h, &blob, 0).is_err() {
            return false;
        }
        let ok = BCryptVerifySignature(h, None, digest, sig, BCRYPT_FLAGS(0)).is_ok();
        let _ = BCryptDestroyKey(h);
        ok
    }
}
