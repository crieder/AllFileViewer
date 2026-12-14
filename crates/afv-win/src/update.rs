//! Auto-Update: einmal am Tag im Hintergrund `latest.json` des Kanals holen; ist eine neuere Version
//! da, erscheint ein Hinweis, Strg+U installiert sie.
//!
//! Das Paket (ZIP mit Exe, pdfium.dll und Lizenzhinweisen) muss zur SHA-256 aus `latest.json` passen;
//! Version und SHA-256 sind mit dem privaten Release-Schlüssel signiert (ECDSA P-256 über SHA-256,
//! geprüft mit Windows CNG gegen `PUBLIC_KEY`). Danach übernimmt `--install` aus dem entpackten Ordner: es
//! schließt das offene Fenster, ersetzt die Dateien und startet neu.
//!
//! Nur eine installierte Fassung sucht Updates (nicht die Portable aus dem Build-Ordner und nicht bei
//! Messläufen). Einstellungen unter `Software\<Produkt>`: `UpdateKanal` (stable/rc), `Updates` (0 = aus).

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
/// Höchstens so oft nachsehen.
const INTERVAL: Duration = Duration::from_secs(20 * 3600);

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

/// Nach dem Start im Hintergrund nachsehen (wenn eingerichtet, installiert und fällig).
pub fn check_later(sink: Sink) {
    let installed = crate::shell::same_file(&crate::shell::exe_dir(), &crate::setup::install_dir());
    let due = crate::setup::setting_str(LAST_CHECK_SETTING)
        .and_then(|s| s.parse::<u64>().ok())
        .is_none_or(|t| now_secs().saturating_sub(t) >= INTERVAL.as_secs());
    if public_key().is_none()
        || !installed
        || !due
        || crate::setup::setting_dword(ENABLED_SETTING) == Some(0)
        || std::env::var_os("AFV_TIMING").is_some()
    {
        return;
    }
    let _ = std::thread::Builder::new().name("update".into()).spawn(move || {
        // Den Start nicht stören.
        std::thread::sleep(Duration::from_secs(8));
        com_init();
        // Reste eines früheren Updates (Paket, entpackte Dateien).
        let _ = std::fs::remove_dir_all(work_dir());
        match fetch_latest(channel()) {
            // Gefundenes Update beim nächsten Start wieder melden, solange es nicht installiert ist.
            Ok(r) if is_newer(&r.version, afv_core::VERSION) => sink.send(Output::UpdateAvailable(r)),
            Ok(_) => {
                let _ = crate::setup::set_setting_str(LAST_CHECK_SETTING, &now_secs().to_string());
            }
            Err(_) => {}
        }
    });
}

/// Paket laden, prüfen, entpacken und die Installation daraus starten.
pub fn install(r: Release, sink: Sink) {
    let _ = std::thread::Builder::new().name("update".into()).spawn(move || {
        com_init();
        if let Err(e) = download_and_run(&r) {
            sink.send(Output::Notice { text: format!("Update fehlgeschlagen: {e}"), error: true });
        }
    });
}

/// urlmon erwartet COM im Thread.
fn com_init() {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn work_dir() -> PathBuf {
    std::env::temp_dir().join(concat!(afv_core::product_file!(), "-update"))
}

fn fetch_latest(c: Channel) -> Result<Release, String> {
    let dir = work_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("latest.json");
    // Zeitstempel in der Adresse: kein veralteter Stand aus dem Zwischenspeicher.
    download(&format!("{}?t={}", c.latest_url(), now_secs()), &file)?;
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&file);
    Release::parse(&text)
}

fn download_and_run(r: &Release) -> Result<(), String> {
    let key = public_key().ok_or("kein Release-Schlüssel")?;
    let dir = work_dir().join("paket");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip = dir.join("paket.zip");
    download(&r.url, &zip)?;
    let data = std::fs::read(&zip).map_err(|e| e.to_string())?;
    let digest = sha256(&data)?;
    if hex(&digest) != r.sha256 {
        return Err("Prüfsumme stimmt nicht".into());
    }
    let sig = decode_signature(&r.signature).ok_or("Signatur unlesbar")?;
    if !verify(&key, &sha256(r.signed_message().as_bytes())?, &sig) {
        return Err("Signatur ungültig".into());
    }
    let files = afv_core::archive::extract_all(&zip, &dir.join("neu"))?;
    let exe = files.iter().find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(afv_core::EXE_NAME))).ok_or("Programm fehlt im Paket")?;
    std::process::Command::new(exe).arg("--install").spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Datei über urlmon laden (HTTPS, Weiterleitungen, Proxy wie im System); erst bei Bedarf geladen.
fn download(url: &str, to: &Path) -> Result<(), String> {
    type DownloadFn = unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, u32, *mut c_void) -> HRESULT;
    let f: DownloadFn = unsafe {
        let lib = LoadLibraryExW(w!("urlmon.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| e.message().to_string())?;
        std::mem::transmute(GetProcAddress(lib, s!("URLDownloadToFileW")).ok_or("urlmon.dll ohne Download")?)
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
