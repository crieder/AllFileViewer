//! Installation pro Benutzer, ohne Admin: Programmordner unter %LOCALAPPDATA%\Programs,
//! Startmenü-Verknüpfung, Eintrag in „Installierte Apps“, Eintrag im Rechtsklick-Menü
//! jeder Datei und Registrierung als Kandidat
//! für alle Dateitypen. Je Endung gibt es eine eigene ProgID (`<Produkt>.<endung>`) mit eigenem
//! Symbol (Endung in der Farbe der Typgruppe, siehe `icons`). UserChoice bleibt unberührt:
//! den Standard wählt der Benutzer selbst (Windows-Dialog über Strg+D oder die Einstellungen).
//!
//! Aufrufe: `allfileviewer.exe --install [--still]` (aus einem beliebigen Ordner, kopiert sich
//! selbst; `--still` startet danach kein Fenster), `--register` (nur Registrierung am aktuellen
//! Ort), `--uninstall` (rückstandslos entfernen). `--kanal-rc` / `--kanal-stable` wählen den
//! Update-Kanal, `--updates-an` / `--updates-aus` die automatische Suche nach Updates.
//! Ein Leertasten-Dienst älterer Versionen wird bei Installation und Registrierung beendet und
//! samt Autostart entfernt.

use afv_core::lang::t;
use afv_core::tr;
use std::path::{Path, PathBuf};

use afv_core::PRODUCT_NAME;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{IShellLinkW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, PCWSTR, w};

/// ProgID-Präfix; je Endung `<Produkt>.<endung>`.
const PROGID_PREFIX: &str = concat!(afv_core::product_name!(), ".");
/// Gemeinsame ProgID älterer Versionen (bleibt, falls ein Benutzer sie schon als Standard gewählt hat).
const OLD_PROGID: &str = concat!(afv_core::product_name!(), ".Datei");
pub(crate) const APP_KEY: &str = concat!(r"Software\", afv_core::product_name!());
const CLASSES: &str = r"Software\Classes";
/// Direkter Eintrag „AllFileViewer“ im Rechtsklick-Menü jeder Datei (ohne Untermenü, ohne Extended).
const CONTEXT_MENU: &str = concat!(r"Software\Classes\*\shell\", afv_core::product_name!());
const UNINSTALL: &str = concat!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\", afv_core::product_name!());
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Leertasten-Dienst älterer Versionen: Autostart-Wert, Einstellung, Fensterklasse.
const OLD_SPACE_RUN: &str = concat!(afv_core::product_name!(), " Leertaste");
const OLD_SPACE_SETTING: &str = "Leertaste";
const OLD_SPACE_CLASS: &str = concat!(afv_core::product_name!(), "-Leertaste");
/// Frühere Standardprogramme je Endung (ProgID), siehe `remember_original`.
const ORIGINALS: &str = concat!(r"Software\", afv_core::product_name!(), r"\Vorgaenger");
const PUBLISHER: &str = "Software.Solutions.ForYou.at";
/// Dateien, die zur Installation gehören.
const FILES: [&str; 5] = [afv_core::EXE_NAME, "afv-cad.exe", "pdfium.dll", "LICENSE.txt", "THIRD-PARTY-NOTICES.txt"];

pub use afv_core::install_dir;

fn start_menu_link() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(r"Microsoft\Windows\Start Menu\Programs")
        .join(format!("{PRODUCT_NAME}.lnk"))
}

/// Befehlszeile auswerten. `Some(code)`: Setup-Aufruf erledigt, Programm endet.
pub fn handle_args() -> Option<i32> {
    let arg = std::env::args_os().nth(1)?;
    let flag = |f: &str| std::env::args_os().skip(2).any(|a| a == f);
    let res = match arg.to_str()? {
        "--install" => install(!flag("--still")),
        // Update-Kanal und automatische Suche nach Updates (Werte unter Software\<Produkt>).
        "--kanal-rc" => set_str(APP_KEY, crate::update::CHANNEL_SETTING, "rc"),
        "--kanal-stable" => set_str(APP_KEY, crate::update::CHANNEL_SETTING, "stable"),
        "--updates-an" => set_dword(APP_KEY, crate::update::ENABLED_SETTING, 1),
        "--updates-aus" => set_dword(APP_KEY, crate::update::ENABLED_SETTING, 0),
        "--register" => std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| register(&exe)),
        "--uninstall" => uninstall(),
        // Update-Fenster mit einer lokalen latest.json zeigen (Abnahme durch Design, Prüfungen).
        "--update-vorschau" => {
            let path = std::env::args_os().nth(2)?;
            let json = std::fs::read_to_string(path).ok()?;
            let r = afv_core::update::Release::parse(&json).ok()?;
            let yes = crate::update::ask(windows::Win32::Foundation::HWND::default(), &r);
            return Some(if yes == Some(true) { 0 } else { 2 });
        }
        // Hinweis „Update installiert“ seit Version <arg> zeigen (Test und Aufnahmen; "-" = unbekannt).
        "--update-hinweis" => {
            let from = std::env::args().nth(2).unwrap_or_default();
            crate::updatedlg::show_installed(windows::Win32::Foundation::HWND::default(), from.trim_start_matches('-'));
            return Some(0);
        }
        // Autostart eines alten Leertasten-Dienstes, der die Installation überlebt hat.
        "--leertaste" => {
            remove_space_service();
            return Some(0);
        }
        _ => return None,
    };
    Some(match res {
        Ok(()) => 0,
        Err(e) => {
            let _ = std::fs::write(afv_core::setup_error_file(), e);
            // Aufruf aus dem Startfenster: Fehler dort als Hinweis zeigen (kein Dialog).
            if arg == "--install" && std::env::args_os().nth(2).is_none() {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--setup-fehler").spawn();
                }
            }
            1
        }
    })
}

/// Sich selbst (samt PDFium) in den Programmordner kopieren, registrieren und starten.
fn install(show: bool) -> Result<(), String> {
    let src = crate::shell::exe_dir();
    let dst = install_dir();
    if !crate::shell::same_file(&src, &dst) {
        std::fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
        // Update: alter Leertasten-Dienst und offenes Viewer-Fenster halten die alte Exe, vorher beenden.
        remove_space_service();
        crate::instance::close_running();
        // Die Exe selbst, auch wenn sie umbenannt wurde („AllFileViewer (1).exe“).
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        copy_retry(&me, &dst.join(FILES[0])).map_err(|e| format!("{}: {e}", FILES[0]))?;
        for f in &FILES[1..] {
            let from = src.join(f);
            if from.exists() {
                copy_retry(&from, &dst.join(f)).map_err(|e| format!("{f}: {e}"))?;
            }
        }
    }
    let exe = dst.join(FILES[0]);
    register(&exe)?;
    if !show {
        return Ok(());
    }
    // Erster Start mit dem Startfenster (dort der Weg zu den Standard-Apps). Vorher warten, bis
    // das Portable-Fenster, das die Installation angestoßen hat, zu ist (Einzelinstanz).
    for _ in 0..50 {
        if !crate::instance::window_open() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = std::process::Command::new(&exe).current_dir(&dst).spawn();
    Ok(())
}

/// Kopieren; ist das Ziel noch gesperrt (Prozess endet gerade), bis zu 3 s erneut versuchen.
fn copy_retry(from: &Path, to: &Path) -> std::io::Result<u64> {
    let mut tries = 0;
    loop {
        match std::fs::copy(from, to) {
            Err(_) if tries < 30 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

/// Registrierung am Ort von `exe`: Kandidat für alle Dateitypen, Startmenü, „Installierte Apps“.
pub fn register(exe: &Path) -> Result<(), String> {
    remove_space_service();
    let exe_s = exe.to_string_lossy();
    let dir = exe.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let icon = format!("\"{exe_s}\",0");
    register_app(exe)?;
    set_str(CONTEXT_MENU, "MUIVerb", PRODUCT_NAME)?;
    set_str(CONTEXT_MENU, "Icon", &format!("{exe_s},0"))?;
    set_str(&format!(r"{CONTEXT_MENU}\command"), "", &format!("\"{exe_s}\" \"%1\""))?;
    // Symbole neu zeichnen (Farben können sich mit der Version ändern). Schlägt das fehl, gilt das
    // Programmsymbol; kein Grund, die Installation abzubrechen.
    let icons = crate::icons::write_all(&icons_dir()).is_ok();
    for ext in afv_core::formats::all_extensions() {
        remember_original(ext);
        register_ext(exe, ext, icons.then(|| icons_dir().join(format!("{ext}.ico"))))?;
    }
    // Ältere Versionen: gemeinsame ProgID nicht mehr anbieten (Schlüssel bleibt für gewählte Standards).
    for ext in afv_core::formats::all_extensions() {
        delete_value(&format!(r"{CLASSES}\.{ext}\OpenWithProgids"), OLD_PROGID);
    }
    if old_progid_exists() {
        set_str(&format!(r"{CLASSES}\{OLD_PROGID}\shell\open\command"), "", &format!("\"{exe_s}\" \"%1\""))?;
    }
    // „Installierte Apps“ (Einstellungen), nur wenn im Programmordner installiert.
    if crate::shell::same_file(Path::new(&dir), &install_dir()) {
        set_str(UNINSTALL, "DisplayName", PRODUCT_NAME)?;
        set_str(UNINSTALL, "DisplayVersion", afv_core::VERSION)?;
        set_str(UNINSTALL, "Publisher", PUBLISHER)?;
        set_str(UNINSTALL, "DisplayIcon", &icon)?;
        set_str(UNINSTALL, "InstallLocation", &dir)?;
        set_str(UNINSTALL, "UninstallString", &format!("\"{exe_s}\" --uninstall"))?;
        set_dword(UNINSTALL, "NoModify", 1)?;
        set_dword(UNINSTALL, "NoRepair", 1)?;
        let kb = FILES.iter().filter_map(|f| std::fs::metadata(exe.with_file_name(f)).ok()).map(|m| m.len()).sum::<u64>() / 1024;
        set_dword(UNINSTALL, "EstimatedSize", kb as u32)?;
        let _ = create_link(exe, &start_menu_link());
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

/// Anwendung selbst: Capabilities, Applications-Eintrag, RegisteredApplications.
fn register_app(exe: &Path) -> Result<(), String> {
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    let apps = format!(r"{CLASSES}\Applications\{}", afv_core::EXE_NAME);
    set_str(&format!(r"{apps}\shell\open\command"), "", &cmd)?;
    set_str(&format!(r"{APP_KEY}\Capabilities"), "ApplicationName", PRODUCT_NAME)?;
    set_str(&format!(r"{APP_KEY}\Capabilities"), "ApplicationDescription", t("Schneller Datei-Viewer", "Fast file viewer"))?;
    set_str(r"Software\RegisteredApplications", PRODUCT_NAME, &format!(r"{APP_KEY}\Capabilities"))
}

/// Eine Endung: eigene ProgID mit Symbol und Befehl, als Kandidat eintragen.
fn register_ext(exe: &Path, ext: &str, icon: Option<PathBuf>) -> Result<(), String> {
    let progid = format!("{PROGID_PREFIX}{ext}");
    let prog = format!(r"{CLASSES}\{progid}");
    let icon = match icon {
        Some(p) => p.display().to_string(),
        None => format!("\"{}\",0", exe.display()),
    };
    set_str(&prog, "", &tr!("{}-Datei ({PRODUCT_NAME})", "{} file ({PRODUCT_NAME})", ext.to_ascii_uppercase()))?;
    set_str(&format!(r"{prog}\DefaultIcon"), "", &icon)?;
    set_str(&format!(r"{prog}\shell\open\command"), "", &format!("\"{}\" \"%1\"", exe.display()))?;
    // Bilder und Videos: Windows zeigt die Miniaturansicht ohne aufgesetztes Programmsymbol.
    if afv_core::formats::kind_of(Path::new(&format!("a.{ext}"))).is_some_and(|k| {
        matches!(k.group(), afv_core::formats::Group::Photo | afv_core::formats::Group::Video)
    }) {
        set_str(&prog, "TypeOverlay", "")?;
    }
    set_value(&format!(r"{CLASSES}\.{ext}\OpenWithProgids"), &progid, REG_NONE, &[])?;
    set_str(&format!(r"{APP_KEY}\Capabilities\FileAssociations"), &format!(".{ext}"), &progid)?;
    set_str(&format!(r"{CLASSES}\Applications\{}\SupportedTypes", afv_core::EXE_NAME), &format!(".{ext}"), "")
}

/// Strg+D: die Endung als Kandidat bereitstellen (installierte Exe, sonst diese), mit Symbol.
pub fn prepare_default(ext: &str) -> Result<(), String> {
    remember_original(ext);
    let installed = install_dir().join(FILES[0]);
    let exe = if installed.exists() { installed } else { std::env::current_exe().map_err(|e| e.to_string())? };
    if !is_registered() {
        register_app(&exe)?;
    }
    let icon = icons_dir().join(format!("{ext}.ico"));
    let icon = (icon.exists() || crate::icons::write_one(&icons_dir(), ext).is_ok()).then_some(icon);
    register_ext(&exe, ext, icon)?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

/// Ist der Viewer Standard für die Endung (UserChoice zeigt auf eine eigene ProgID)?
pub fn is_default_for(ext: &str) -> bool {
    user_choice(ext).is_some_and(|p| is_ours(ext, &p))
}

/// Gewählte App der Endung; neuere Windows-11-Versionen führen sie unter `UserChoiceLatest`.
fn user_choice(ext: &str) -> Option<String> {
    let base = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{ext}");
    read_str(&format!(r"{base}\UserChoiceLatest\ProgId"), "ProgId")
        .or_else(|| read_str(&format!(r"{base}\UserChoiceLatest"), "ProgId"))
        .or_else(|| read_str(&format!(r"{base}\UserChoice"), "ProgId"))
}

fn is_ours(ext: &str, progid: &str) -> bool {
    [format!("{PROGID_PREFIX}{ext}"), OLD_PROGID.to_string(), format!(r"Applications\{}", afv_core::EXE_NAME)]
        .iter()
        .any(|o| progid.eq_ignore_ascii_case(o))
}

/// Bisheriges Standardprogramm der Endung merken, solange es nicht der Viewer ist (Installation,
/// Strg+D, Enter): Wird der Viewer Standard, öffnet Enter die Datei weiter dort.
pub fn remember_original(ext: &str) {
    if let Some(p) = user_choice(ext).filter(|p| !is_ours(ext, p)) {
        let _ = set_str(ORIGINALS, ext, &p);
    }
}

/// Gemerktes früheres Standardprogramm (ProgID) der Endung.
pub fn original(ext: &str) -> Option<String> {
    read_str(ORIGINALS, ext).filter(|p| !p.is_empty())
}

/// Ordner der Dateisymbole.
fn icons_dir() -> PathBuf {
    crate::shell::data_dir().join("Symbole")
}

fn old_progid_exists() -> bool {
    key_exists(&format!(r"{CLASSES}\{OLD_PROGID}"))
}

/// Leertasten-Dienst älterer Versionen beenden und samt Autostart und Einstellung entfernen.
fn remove_space_service() {
    delete_value(RUN, OLD_SPACE_RUN);
    delete_value(APP_KEY, OLD_SPACE_SETTING);
    unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, HWND_MESSAGE, PostMessageW, WM_CLOSE};
        if let Ok(h) = FindWindowExW(Some(HWND_MESSAGE), None, &HSTRING::from(OLD_SPACE_CLASS), PCWSTR::null()) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Alle eigenen Einträge entfernen; Einträge anderer Programme bleiben unberührt.
pub fn unregister() {
    for ext in afv_core::formats::all_extensions() {
        let owp = format!(r"{CLASSES}\.{ext}\OpenWithProgids");
        let progid = format!("{PROGID_PREFIX}{ext}");
        delete_value(&owp, &progid);
        delete_value(&owp, OLD_PROGID);
        delete_if_empty(&owp);
        delete_if_empty(&format!(r"{CLASSES}\.{ext}"));
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"{CLASSES}\{progid}")));
        }
    }
    for k in [CONTEXT_MENU.to_string(), format!(r"{CLASSES}\{OLD_PROGID}"), format!(r"{CLASSES}\Applications\{}", afv_core::EXE_NAME), APP_KEY.to_string(), UNINSTALL.to_string()] {
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(k.as_str()));
        }
    }
    delete_value(r"Software\RegisteredApplications", PRODUCT_NAME);
    remove_space_service();
    let _ = std::fs::remove_file(start_menu_link());
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Registrierung, Programmordner und Daten (Position, Zielordner) entfernen.
fn uninstall() -> Result<(), String> {
    crate::instance::close_running();
    crate::usage::forget();
    unregister();
    let _ = std::fs::remove_dir_all(crate::shell::data_dir());
    // Die laufende Exe kann sich nicht selbst löschen: das übernimmt cmd, kurz nach dem Ende.
    let dir = install_dir();
    if dir.exists() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // raw_arg: cmd versteht die Rust-Quotierung (\") nicht.
        std::process::Command::new("cmd")
            .raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", dir.display()))
            .current_dir(std::env::temp_dir())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Windows-Einstellungen bei „Standard-Apps → AllFileViewer“ öffnen.
pub fn open_default_apps() {
    let uri = HSTRING::from(format!("ms-settings:defaultapps?registeredAppUser={PRODUCT_NAME}"));
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), &uri, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Ist der Viewer registriert (Capabilities vorhanden)?
pub fn is_registered() -> bool {
    key_exists(&format!(r"{APP_KEY}\Capabilities"))
}

fn key_exists(path: &str) -> bool {
    let mut key = HKEY::default();
    let ok = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key) } == ERROR_SUCCESS;
    if ok {
        unsafe {
            let _ = RegCloseKey(key);
        }
    }
    ok
}

// ---------------------------------------------------------------------------
// Registry-Helfer (nur HKCU)

fn set_value(path: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Result<(), String> {
    let mut key = HKEY::default();
    unsafe {
        let r = RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, None, &mut key, None);
        if r != ERROR_SUCCESS {
            return Err(format!("{path}: {r:?}"));
        }
        let r = RegSetValueExW(key, &HSTRING::from(name), None, kind, Some(data));
        let _ = RegCloseKey(key);
        if r != ERROR_SUCCESS {
            return Err(format!("{path}\\{name}: {r:?}"));
        }
    }
    Ok(())
}

/// DWORD-Einstellung unter `Software\<Produkt>`.
pub(crate) fn setting_dword(name: &str) -> Option<u32> {
    let (mut v, mut size) = (0u32, 4u32);
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(APP_KEY), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut size))
    };
    (r == ERROR_SUCCESS).then_some(v)
}

/// Darstellung (Menü › Einstellungen): 0 = dunkel, 1 = hell, 2 oder nichts = wie Windows (Standard).
pub(crate) const THEME_SETTING: &str = "Darstellung";

/// Sprache (Menü › Einstellungen): 0 = wie Windows (Standard), 1 = Deutsch, 2 = Englisch.
pub(crate) const LANG_SETTING: &str = "Sprache";

/// Sprache der Oberfläche nach der Einstellung setzen.
pub(crate) fn apply_language() {
    afv_core::lang::set_english(match setting_dword(LANG_SETTING) {
        Some(1) => false,
        Some(2) => true,
        _ => !crate::dialog::german(),
    });
}

/// Soll AllFileViewer hell erscheinen?
pub(crate) fn light_theme() -> bool {
    match setting_dword(THEME_SETTING) {
        Some(0) => false,
        Some(1) => true,
        _ => {
            let (mut v, mut size) = (0u32, 4u32);
            let r = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                    w!("AppsUseLightTheme"),
                    RRF_RT_REG_DWORD,
                    None,
                    Some(&mut v as *mut u32 as *mut _),
                    Some(&mut size),
                )
            };
            // Ohne den Wert ist Windows hell.
            r != ERROR_SUCCESS || v == 1
        }
    }
}

/// Text-Einstellung unter `Software\<Produkt>`.
pub(crate) fn setting_str(name: &str) -> Option<String> {
    read_str(APP_KEY, name)
}

fn read_str(path: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}

pub(crate) fn set_setting_dword(name: &str, value: u32) -> Result<(), String> {
    set_dword(APP_KEY, name, value)
}

pub(crate) fn set_setting_str(name: &str, value: &str) -> Result<(), String> {
    set_str(APP_KEY, name, value)
}

fn set_str(path: &str, name: &str, value: &str) -> Result<(), String> {
    let bytes: Vec<u8> = value.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
    set_value(path, name, REG_SZ, &bytes)
}

fn set_dword(path: &str, name: &str, value: u32) -> Result<(), String> {
    set_value(path, name, REG_DWORD, &value.to_le_bytes())
}

pub(crate) fn delete_setting(name: &str) {
    delete_value(APP_KEY, name);
}

fn delete_value(path: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name));
    }
}

/// Schlüssel löschen, wenn er weder Werte noch Unterschlüssel hat.
fn delete_if_empty(path: &str) {
    let mut key = HKEY::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return;
        }
        let (mut subkeys, mut values) = (0u32, 0u32);
        let r = RegQueryInfoKeyW(key, None, None, None, Some(&mut subkeys), None, None, Some(&mut values), None, None, None, None);
        let _ = RegCloseKey(key);
        if r == ERROR_SUCCESS && subkeys == 0 && values == 0 {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(path));
        }
    }
}

fn create_link(target: &Path, link: &Path) -> windows::core::Result<()> {
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        sl.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(dir) = target.parent() {
            sl.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        sl.SetDescription(&HSTRING::from(t("Schneller Datei-Viewer", "Fast file viewer")))?;
        let pf: IPersistFile = sl.cast()?;
        pf.Save(&HSTRING::from(link.as_os_str()), true)
    }
}
