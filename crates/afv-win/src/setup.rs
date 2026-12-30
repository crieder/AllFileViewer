//! Installation pro Benutzer, ohne Admin: Programmordner unter %LOCALAPPDATA%\Programs,
//! Startmenü-Verknüpfung, Eintrag in „Installierte Apps“, Eintrag im Rechtsklick-Menü
//! jeder Datei und Registrierung als Kandidat
//! für alle Dateitypen. Je Endung gibt es eine eigene ProgID (`<Produkt>.<endung>`) mit eigenem
//! Symbol (Endung in der Farbe der Typgruppe, siehe `icons`). UserChoice bleibt unberührt: Strg+D
//! trägt den Viewer nur bei Endungen ohne Wahl des Benutzers selbst ein, sonst wählt der Benutzer
//! im Fenster von Windows. Einzige Ausnahme ist `clear_dead_end`: gelöscht wird dort, nie geschrieben.
//!
//! Aufrufe: `allroundfileviewer.exe --install [--still]` (aus einem beliebigen Ordner, kopiert sich
//! selbst; `--still` startet danach kein Fenster), `--register` (nur Registrierung am aktuellen
//! Ort), `--uninstall` (rückstandslos entfernen). `--kanal-rc` / `--kanal-stable` wählen den
//! Update-Kanal, `--updates-an` / `--updates-aus` die automatische Suche nach Updates.
//! Ein Leertasten-Dienst älterer Versionen wird bei Installation und Registrierung beendet und
//! samt Autostart entfernt.

use afv_core::lang::t;
use afv_core::tr;
use std::path::{Path, PathBuf};

use afv_core::PRODUCT_NAME;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile};
use windows::Win32::Storage::FileSystem::{CommitTransaction, CreateTransaction};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{
    AL_EFFECTIVE, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME, AT_FILEEXTENSION, ApplicationAssociationRegistration, AssocIsDangerous, AssocQueryStringW,
    IApplicationAssociationRegistration, IShellLinkW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, Owned, PCWSTR, PWSTR, w};

/// ProgID-Präfix; je Endung `<Produkt>.<endung>`.
const PROGID_PREFIX: &str = concat!(afv_core::product_name!(), ".");
/// Gemeinsame ProgID älterer Versionen (bleibt, falls ein Benutzer sie schon als Standard gewählt hat).
const OLD_PROGID: &str = "AllFileViewer.Datei";
/// ProgID-Präfix bis 1.9.4.
const OLD_PREFIX: &str = "AllFileViewer.";
const OLD_APP_KEY: &str = r"Software\AllFileViewer";
const OLD_UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AllFileViewer";
/// 1 = Einstellungen der Versionen bis 1.9.4 sind übernommen, 2 = danach ist auch aufgeräumt.
const TAKEN_SETTING: &str = "Uebernommen";
/// Gesetzt, solange `take_over` läuft: Nach einem Abbruch holt der nächste Start den Rest nach.
const PENDING_SETTING: &str = "UebernahmeOffen";
pub(crate) const APP_KEY: &str = concat!(r"Software\", afv_core::product_name!());
const CLASSES: &str = r"Software\Classes";
/// Direkter Eintrag „AllroundFileViewer“ im Rechtsklick-Menü jeder Datei (ohne Untermenü, ohne Extended).
const CONTEXT_MENU: &str = concat!(r"Software\Classes\*\shell\", afv_core::product_name!());
const UNINSTALL: &str = concat!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\", afv_core::product_name!());
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Leertasten-Dienst älterer Versionen: Autostart-Wert, Einstellung, Fensterklasse.
const OLD_SPACE_RUN: &str = "AllFileViewer Leertaste";
const OLD_SPACE_SETTING: &str = "Leertaste";
const OLD_SPACE_CLASS: &str = "AllFileViewer-Leertaste";
/// Frühere Standardprogramme je Endung (ProgID), siehe `remember_original`.
const ORIGINALS: &str = concat!(r"Software\", afv_core::product_name!(), r"\Vorgaenger");
const PUBLISHER: &str = "Software.Solutions.ForYou.at";
/// Dateien, die zur Installation gehören.
const FILES: [&str; 6] = [afv_core::EXE_NAME, "afv-cad.exe", "pdfium.dll", "LICENSE.txt", "NOTICE.txt", "THIRD-PARTY-NOTICES.txt"];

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
        // Startet diese Exe und lädt PDFium? Prüft die Installation, bevor sie eine alte ersetzt.
        "--startprobe" => return Some(i32::from(afv_core::pdf::Pdfium::load(&crate::shell::exe_dir()).is_err())),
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
        // Eine Fassung unter dem alten Namen läuft weiter, bis die neue vollständig ist und startet.
        let fresh = !dst.join(FILES[0]).exists();
        if !fresh {
            remove_space_service();
            crate::instance::close_running();
        }
        // Die Exe selbst, auch wenn sie umbenannt wurde („AllroundFileViewer (1).exe“).
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let copied = (|| {
            copy_retry(&me, &dst.join(FILES[0])).map_err(|e| format!("{}: {e}", FILES[0]))?;
            for f in &FILES[1..] {
                let from = src.join(f);
                if from.exists() {
                    copy_retry(&from, &dst.join(f)).map_err(|e| format!("{f}: {e}"))?;
                }
            }
            match std::process::Command::new(dst.join(FILES[0])).arg("--startprobe").status() {
                Ok(s) if s.success() => Ok(()),
                _ => Err(t("Das Programm startet nach dem Kopieren nicht.", "The program does not start after copying.").to_string()),
            }
        })();
        if let Err(e) = copied {
            if fresh {
                let _ = std::fs::remove_dir_all(&dst);
            }
            return Err(e);
        }
        crate::instance::close_running();
        take_settings();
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

/// Einstellungen, Statistikkennung und gemerkte Standardprogramme der Versionen bis 1.9.4 einmal
/// übernehmen (Installation und erster Start, auch von Windows Portable). Die alten Werte bleiben stehen,
/// bis `take_over` die alte Installation entfernt.
pub fn take_settings() {
    if setting_dword(TAKEN_SETTING).is_some() || !key_exists(OLD_APP_KEY) {
        return;
    }
    // Über einen Zwischenschlüssel ohne die Dateitypen: Sie gehören noch zum alten Namen und
    // überschrieben sonst, was `register` für den neuen schon eingetragen hat.
    let temp = format!("{APP_KEY}.neu");
    let mut ok = copy_key(OLD_APP_KEY, &temp);
    delete_tree(&format!(r"{temp}\Capabilities"));
    ok = ok && copy_key(&temp, APP_KEY);
    delete_tree(&temp);
    if !ok {
        return;
    }
    // Letzte Position und Zielordner; die Symbole entstehen neu.
    let (old, new) = (crate::shell::data_dir().with_file_name(afv_core::OLD_NAME), crate::shell::data_dir());
    let _ = std::fs::create_dir_all(&new);
    for e in std::fs::read_dir(&old).into_iter().flatten().flatten() {
        let to = new.join(e.file_name());
        if e.path().is_file() && !to.exists() {
            let _ = std::fs::copy(e.path(), to);
        }
    }
    let _ = set_dword(APP_KEY, TAKEN_SETTING, 1);
}

fn copy_key(from: &str, to: &str) -> bool {
    let (mut a, mut b) = (HKEY::default(), HKEY::default());
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(from), None, KEY_READ, &mut a) != ERROR_SUCCESS {
            return false;
        }
        let r = RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(to), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, None, &mut b, None);
        let ok = r == ERROR_SUCCESS && RegCopyTreeW(a, PCWSTR::null(), b) == ERROR_SUCCESS;
        if r == ERROR_SUCCESS {
            let _ = RegCloseKey(b);
        }
        let _ = RegCloseKey(a);
        ok
    }
}

fn delete_tree(path: &str) {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path));
    }
}

/// Alte Installation (bis 1.9.4) ablösen, nachdem die neue vollständig registriert ist. Hat der Benutzer
/// das Programm unter dem alten Namen als Standard gewählt, steht die alte ProgID in `UserChoice`; dort
/// schreibt nur Windows. Für genau diese Endungen bleibt sie deshalb bestehen und startet die neue Exe.
/// Läuft bei jeder Installation: wechselt der Benutzer später, verschwindet die alte ProgID.
fn take_over(exe: &Path) {
    if key_exists(OLD_UNINSTALL) || key_exists(OLD_APP_KEY) {
        let _ = set_dword(APP_KEY, PENDING_SETTING, 1);
    }
    // Die alte Fassung wurde wieder installiert: noch einmal ganz ablösen.
    if key_exists(OLD_UNINSTALL) && setting_dword(TAKEN_SETTING) == Some(2) {
        let _ = set_dword(APP_KEY, TAKEN_SETTING, 1);
    }
    let old_app = format!("{}.exe", afv_core::OLD_FILE);
    let mut app_chosen = false;
    let mut shared_chosen = false;
    let mut exts: std::collections::BTreeSet<String> = afv_core::formats::all_extensions().map(String::from).collect();
    exts.extend(sub_keys(CLASSES).iter().filter_map(|k| k.strip_prefix(OLD_PREFIX)).filter(|e| *e != "Datei").map(String::from));
    for ext in &exts {
        let old = format!("{OLD_PREFIX}{ext}");
        let chosen = chosen_old(ext);
        app_chosen |= chosen.as_deref().is_some_and(|p| p.starts_with("Applications"));
        shared_chosen |= chosen.as_deref() == Some(OLD_PROGID);
        // Mit Strg+D ohne Fenster eingetragen: dort steht jetzt die neue ProgID.
        if chosen.as_ref() != Some(&old) && class_default(ext).is_some_and(|p| p.eq_ignore_ascii_case(&old)) {
            if !key_exists(&format!(r"{CLASSES}\{PROGID_PREFIX}{ext}")) {
                let _ = register_ext(exe, ext, None);
            }
            let _ = set_str(&format!(r"{CLASSES}\.{ext}"), "", &format!("{PROGID_PREFIX}{ext}"));
        }
        let owp = format!(r"{CLASSES}\.{ext}\OpenWithProgids");
        if chosen.is_some() {
            let icon = icons_dir().join(format!("{ext}.ico"));
            let _ = register_ext(exe, ext, icon.exists().then_some(icon));
        }
        if chosen.as_ref() != Some(&old) {
            delete_tree(&format!(r"{CLASSES}\{old}"));
            delete_value(&owp, &old);
        }
        delete_if_empty(&owp);
        delete_if_empty(&format!(r"{CLASSES}\.{ext}"));
    }
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    for (chosen, class) in [(app_chosen, format!(r"Applications\{old_app}")), (shared_chosen, OLD_PROGID.to_string())] {
        let key = format!(r"{CLASSES}\{class}");
        delete_tree(&key);
        if chosen {
            let _ = set_str(&format!(r"{key}\shell\open\command"), "", &cmd);
            let _ = set_str(&key, "FriendlyAppName", PRODUCT_NAME);
        }
    }
    let old_exe = afv_core::old_install_dir().join(&old_app);
    move_links(&old_exe, exe);
    delete_tree(&format!(r"{CLASSES}\*\shell\{}", afv_core::OLD_NAME));
    delete_value(r"Software\RegisteredApplications", afv_core::OLD_NAME);
    forget_cached_name(&old_exe);
    let _ = std::fs::remove_file(start_menu_link().with_file_name(format!("{}.lnk", afv_core::OLD_NAME)));
    delete_tree(OLD_UNINSTALL);
    take_settings();
    delete_value(APP_KEY, PENDING_SETTING);
    remove_old_files();
}

/// Beim Start der installierten Fassung, im eigenen Thread: unterbrochene Übernahme abschließen, sonst nur
/// Reste löschen.
pub fn finish_take_over() {
    if setting_dword(PENDING_SETTING).is_some() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let _ = register(&install_dir().join(FILES[0]));
            CoUninitialize();
        }
    } else if setting_dword(TAKEN_SETTING) != Some(2) {
        remove_old_files();
        // Nur einmal: Danach gehören Schlüssel und Ordner einer portabel weiter genutzten alten Fassung.
        if !key_exists(OLD_APP_KEY) && !afv_core::old_install_dir().exists() {
            let _ = set_dword(APP_KEY, TAKEN_SETTING, 2);
        }
    }
}

/// Einstellungen, Programm- und Datenordner und geladene Updates der Versionen bis 1.9.4 löschen, außer es
/// gibt (wieder) eine eingetragene alte Installation oder die Einstellungen sind noch nicht übernommen.
/// Was gerade noch gesperrt ist oder die alte Fassung beim Beenden neu anlegt, nimmt der erste Start mit.
fn remove_old_files() {
    let taken = setting_dword(TAKEN_SETTING);
    if taken == Some(2) || key_exists(OLD_UNINSTALL) || (key_exists(OLD_APP_KEY) && taken.is_none()) {
        return;
    }
    delete_tree(OLD_APP_KEY);
    for dir in [
        afv_core::old_install_dir(),
        crate::shell::data_dir().with_file_name(afv_core::OLD_NAME),
        std::env::temp_dir().join(format!("{}-update", afv_core::OLD_FILE)),
    ] {
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// Verknüpfungen auf Desktop und Taskleiste, die auf die alte Exe zeigen, auf die neue umstellen.
fn move_links(old: &Path, new: &Path) {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
    let desktop = unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KNOWN_FOLDER_FLAG(0), None) }.ok().map(|p| unsafe {
        let s = PathBuf::from(p.to_string().unwrap_or_default());
        CoTaskMemFree(Some(p.0 as *const _));
        s
    });
    let pins = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"));
    for (dir, rename) in [(desktop, true), (pins, false)] {
        let Some(dir) = dir else { continue };
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let link = e.path();
            if !link.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) || !matches!(retarget(&link, old, new), Ok(true)) {
                continue;
            }
            // Namen angehefteter Verknüpfungen merkt sich die Taskleiste, die bleiben.
            let name = link.file_name().map(|n| n.to_string_lossy().replace(afv_core::OLD_NAME, PRODUCT_NAME)).unwrap_or_default();
            let to = link.with_file_name(name);
            if rename && to != link && !to.exists() {
                let _ = std::fs::rename(&link, &to);
            }
        }
    }
}

/// Zeigt die Verknüpfung auf `old`, dann auf `new` umstellen (Argumente und Tastenkombination bleiben).
fn retarget(link: &Path, old: &Path, new: &Path) -> windows::core::Result<bool> {
    use windows::Win32::System::Com::STGM_READWRITE;
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let pf: IPersistFile = sl.cast()?;
        pf.Load(&HSTRING::from(link.as_os_str()), STGM_READWRITE)?;
        let mut buf = [0u16; 1024];
        sl.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
        let target = String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())]);
        if !target.eq_ignore_ascii_case(&old.to_string_lossy()) {
            return Ok(false);
        }
        sl.SetPath(&HSTRING::from(new.as_os_str()))?;
        if let Some(dir) = new.parent() {
            sl.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        sl.SetIconLocation(&HSTRING::from(new.as_os_str()), 0)?;
        pf.Save(&HSTRING::from(link.as_os_str()), true)?;
        Ok(true)
    }
}

/// Namen der Unterschlüssel.
fn sub_keys(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut key = HKEY::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return out;
        }
        let mut buf = [0u16; 256];
        loop {
            let mut len = buf.len() as u32;
            if RegEnumKeyExW(key, out.len() as u32, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        let _ = RegCloseKey(key);
    }
    out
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
    // Ein gesperrter Dateityp darf die übrigen nicht aufhalten; erst wenn keiner geht, ist es ein Fehler.
    let (mut any, mut failed) = (false, Ok(()));
    for ext in afv_core::formats::all_extensions() {
        remember_original(ext);
        match register_ext(exe, ext, icons.then(|| icons_dir().join(format!("{ext}.ico")))) {
            Ok(()) => any = true,
            e => failed = e,
        }
    }
    if !any {
        failed?;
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
        take_over(exe);
    }
    associations_changed();
    Ok(())
}

/// Anwendung selbst: Capabilities, Applications-Eintrag, RegisteredApplications.
fn register_app(exe: &Path) -> Result<(), String> {
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    let apps = format!(r"{CLASSES}\Applications\{}", afv_core::EXE_NAME);
    set_str(&format!(r"{apps}\shell\open\command"), "", &cmd)?;
    // Name und Symbol in „Öffnen mit“; sonst nimmt Windows den Dateinamen aus seinem Zwischenspeicher.
    set_str(&apps, "FriendlyAppName", PRODUCT_NAME)?;
    set_str(&format!(r"{apps}\DefaultIcon"), "", &format!("\"{}\",0", exe.display()))?;
    forget_cached_name(exe);
    set_str(&format!(r"{APP_KEY}\Capabilities"), "ApplicationName", PRODUCT_NAME)?;
    set_str(&format!(r"{APP_KEY}\Capabilities"), "ApplicationDescription", t("Schneller Datei-Viewer", "Fast file viewer"))?;
    set_str(r"Software\RegisteredApplications", PRODUCT_NAME, &format!(r"{APP_KEY}\Capabilities"))
}

/// Namen dieser Exe aus dem Zwischenspeicher von Windows löschen (kann noch „allroundfileviewer.exe“ sein).
fn forget_cached_name(exe: &Path) {
    const MUI_CACHE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
    for v in ["FriendlyAppName", "ApplicationCompany"] {
        delete_value(MUI_CACHE, &format!("{}.{v}", exe.display()));
    }
}

/// ProgID einer Endung mit Name, Symbol und Befehl.
fn write_progid(exe: &Path, ext: &str, progid: &str, icon: Option<PathBuf>) -> Result<(), String> {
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
    Ok(())
}

/// Eine Endung: eigene ProgID, als Kandidat eintragen.
fn register_ext(exe: &Path, ext: &str, icon: Option<PathBuf>) -> Result<(), String> {
    let new = format!("{PROGID_PREFIX}{ext}");
    let owp = format!(r"{CLASSES}\.{ext}\OpenWithProgids");
    let assoc = format!(r"{APP_KEY}\Capabilities\FileAssociations");
    let types = format!(r"{CLASSES}\Applications\{}\SupportedTypes", afv_core::EXE_NAME);
    let dot = format!(".{ext}");
    if let Some(old) = chosen_old(ext) {
        delete_value(&owp, &new);
        delete_value(&assoc, &dot);
        delete_value(&types, &dot);
        delete_tree(&format!(r"{CLASSES}\{new}"));
        if old.starts_with(OLD_PREFIX) {
            // Die gemeinsame Kennung „Datei“ gilt für alle Endungen, `take_over` schreibt sie einmal.
            if old != OLD_PROGID {
                write_progid(exe, ext, &old, icon)?;
            }
            set_value(&owp, &old, REG_NONE, &[])?;
            set_str(&assoc, &dot, &old)?;
        }
        return Ok(());
    }
    write_progid(exe, ext, &new, icon)?;
    set_value(&owp, &new, REG_NONE, &[])?;
    // Kennungen bis 1.9.4 nicht mehr anbieten.
    delete_value(&owp, &format!("{OLD_PREFIX}{ext}"));
    delete_value(&owp, OLD_PROGID);
    set_str(&assoc, &dot, &new)?;
    set_str(&types, &dot, "")
}

/// Hat der Benutzer den Viewer unter dem Namen bis 1.9.4 gewählt? Dann bleibt für die Endung genau diese
/// Kennung angemeldet: Eine zweite, neue Kennung hielte Windows für ein neues Programm und fragte beim
/// Öffnen wieder nach der App.
fn chosen_old(ext: &str) -> Option<String> {
    let p = user_choice(ext)?;
    [format!("{OLD_PREFIX}{ext}"), OLD_PROGID.to_string(), format!(r"Applications\{}.exe", afv_core::OLD_FILE)]
        .into_iter()
        .find(|o| p.eq_ignore_ascii_case(o))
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
    associations_changed();
    Ok(())
}

/// Ist der Viewer Standard für die Endung (Wahl des Benutzers, ohne eine der Eintrag der Endung)?
pub fn is_default_for(ext: &str) -> bool {
    user_choice(ext).or_else(|| class_default(ext)).is_some_and(|p| is_ours(ext, &p))
}

/// Eintrag der Endung unter `Software\Classes` (gilt, solange der Benutzer nichts gewählt hat).
fn class_default(ext: &str) -> Option<String> {
    read_str(&format!(r"{CLASSES}\.{ext}"), "").filter(|p| !p.is_empty())
}

/// Endungen, die Windows ausführt (.exe, .bat, .reg …): dort nie selbst eintragen.
pub fn is_dangerous(ext: &str) -> bool {
    unsafe { AssocIsDangerous(&HSTRING::from(format!(".{ext}"))).as_bool() }
}

/// Programm (ProgID), mit dem Windows die Endung gerade öffnet.
pub(crate) fn effective(ext: &str) -> Option<String> {
    unsafe {
        let reg: IApplicationAssociationRegistration = CoCreateInstance(&ApplicationAssociationRegistration, None, CLSCTX_INPROC_SERVER).ok()?;
        let p = reg.QueryCurrentDefault(&HSTRING::from(format!(".{ext}")), AT_FILEEXTENSION, AL_EFFECTIVE).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Öffnet Windows die Endung gerade mit dem Viewer?
pub fn opens_with_us(ext: &str) -> bool {
    effective(ext).is_some_and(|p| is_ours(ext, &p))
}

/// Derselbe Weg wie Strg+D, nur ohne Fenster von Windows. Ob Windows die Endung danach so öffnet, sagt
/// `opens_with_us`. false = der Viewer ließ sich nicht einmal zur Wahl stellen.
pub fn link(ext: &str) -> bool {
    let ready = prepare_default(ext).is_ok();
    if ready {
        set_class_default(ext);
    }
    ready
}

fn assoc_string(class: &str, what: ASSOCSTR) -> Option<String> {
    let mut buf = [0u16; 520];
    let mut len = buf.len() as u32;
    let r = unsafe { AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, what, &HSTRING::from(class), PCWSTR::null(), Some(PWSTR(buf.as_mut_ptr())), &mut len) };
    let s = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1).min(buf.len())]);
    (r.is_ok() && !s.is_empty()).then_some(s)
}

/// Name des funktionierenden Standardprogramms der Endung, wenn es nicht der Viewer ist.
pub fn default_app(ext: &str) -> Option<String> {
    let id = effective(ext).filter(|p| !is_ours(ext, p))?;
    // Store-Apps haben keine eigene Programmdatei in der Zuordnung.
    let gone = assoc_string(&id, ASSOCSTR_EXECUTABLE).is_some_and(|e| Path::new(&e).is_absolute() && !Path::new(&e).exists());
    if gone { None } else { assoc_string(&id, ASSOCSTR_FRIENDLYAPPNAME) }
}

/// Strg+D bei einer Endung ohne Wahl des Benutzers: den Viewer direkt eintragen, ganz ohne Fenster.
/// Der alte Wert wird gemerkt und beim Entfernen zurückgesetzt. false = Windows nimmt weiter ein
/// anderes Programm (dann ist alles wie vorher) oder es gibt schon eine Wahl.
pub fn set_class_default(ext: &str) -> bool {
    if user_choice(ext).is_some() || is_dangerous(ext) {
        return false;
    }
    if let Some(p) = effective(ext).filter(|p| !is_ours(ext, p)) {
        let _ = set_str(ORIGINALS, ext, &p);
    }
    let old = value_to_keep(ext, class_default(ext));
    let done = old.as_ref().is_none_or(|old| {
        set_str(ORIGINALS, &format!(".{ext}"), old).is_ok() && set_str(&format!(r"{CLASSES}\.{ext}"), "", &format!("{PROGID_PREFIX}{ext}")).is_ok()
    });
    associations_changed();
    if done && opens_with_us(ext) {
        return true;
    }
    if old.is_some() {
        restore_class_default(ext);
        associations_changed();
    }
    false
}

/// Alter Eintrag der Endung, der vor dem eigenen gemerkt wird (leer = es gab keinen). None = dort
/// steht schon der Viewer: Der früher gemerkte Wert bleibt, sonst ginge er verloren.
fn value_to_keep(ext: &str, current: Option<String>) -> Option<String> {
    let old = current.unwrap_or_default();
    (!is_ours(ext, &old)).then_some(old)
}

/// Eintrag der Endung zurücksetzen, wenn dort noch der Viewer steht.
fn restore_class_default(ext: &str) {
    let key = format!(r"{CLASSES}\.{ext}");
    if class_default(ext).is_some_and(|p| is_ours(ext, &p)) {
        match read_str(ORIGINALS, &format!(".{ext}")).filter(|p| !p.is_empty()) {
            Some(old) => {
                let _ = set_str(&key, "", &old);
            }
            None => delete_value(&key, ""),
        }
    }
    delete_value(ORIGINALS, &format!(".{ext}"));
}

/// Zeigt Windows die Auswahl mit den Knöpfen „Immer“ und „Nur einmal“ (Windows 11 ab 22H2)? Davor
/// gibt es ein Kästchen und „OK“.
pub fn has_always_button() -> bool {
    let mut buf = [0u16; 16];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    r != ERROR_SUCCESS || String::from_utf16_lossy(&buf).trim_end_matches('\0').parse::<u32>().is_ok_and(|b| b >= 22621)
}

/// Gewählte App der Endung; neuere Windows-11-Versionen führen sie unter `UserChoiceLatest`.
fn user_choice(ext: &str) -> Option<String> {
    let base = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{ext}");
    read_str(&format!(r"{base}\UserChoiceLatest\ProgId"), "ProgId")
        .or_else(|| read_str(&format!(r"{base}\UserChoiceLatest"), "ProgId"))
        .or_else(|| read_str(&format!(r"{base}\UserChoice"), "ProgId"))
}

/// Sackgasse: Die Wahl zeigt auf ein Programm mit `NoOpenWith` (z. B. das klassische notepad.exe).
/// Windows lässt dann „Immer“ im Auswahlfenster und „Ändern …“ in den Eigenschaften weg.
/// Liefert den Namen dieses Programms.
pub fn dead_end(ext: &str) -> Option<String> {
    let progid = user_choice(ext)?;
    let class = HSTRING::from(&progid);
    let blocked = unsafe { RegGetValueW(HKEY_CLASSES_ROOT, &class, w!("NoOpenWith"), RRF_RT_ANY, None, None, None) } == ERROR_SUCCESS;
    blocked.then(|| assoc_string(&progid, ASSOCSTR_FRIENDLYAPPNAME).unwrap_or_else(|| progid.trim_start_matches(r"Applications\").to_string()))
}

/// Aus der Sackgasse heraus: die Wahl des Benutzers für diese Endung löschen (auf seinen Klick).
/// false = Windows lässt es nicht zu, dann ist nichts geändert; Rechte werden nie angepasst.
pub fn clear_dead_end(ext: &str) -> bool {
    let base = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{ext}");
    // Als Transaktion: entweder verschwinden alle Schlüssel oder keiner (Schließen ohne Commit = zurück).
    let deleted = unsafe {
        CreateTransaction(std::ptr::null_mut(), std::ptr::null_mut(), 0, 0, 0, 0, PCWSTR::null()).is_ok_and(|h| {
            let tx = Owned::new(h);
            [r"UserChoiceLatest\ProgId", "UserChoiceLatest", "UserChoice"].iter().map(|k| format!(r"{base}\{k}")).filter(|k| key_exists(k)).all(|k| {
                RegDeleteKeyTransactedW(HKEY_CURRENT_USER, &HSTRING::from(k), KEY_WOW64_64KEY.0, None, *tx, None) == ERROR_SUCCESS
            }) && CommitTransaction(*tx).is_ok()
        })
    };
    if !deleted {
        return false;
    }
    // Von Windows zur alten Wahl angelegt; hätte sonst Vorrang vor dem Eintrag der Endung.
    delete_value(&format!(r"{base}\OpenWithProgids"), &format!("{ext}_auto_file"));
    associations_changed();
    user_choice(ext).is_none()
}

fn is_ours(ext: &str, progid: &str) -> bool {
    // Auch die Namen bis 1.9.4: Der Benutzer kann sie als Standard gewählt haben, siehe `take_over`.
    [
        format!("{PROGID_PREFIX}{ext}"),
        format!(r"Applications\{}", afv_core::EXE_NAME),
        format!("{OLD_PREFIX}{ext}"),
        format!(r"Applications\{}.exe", afv_core::OLD_FILE),
        OLD_PROGID.to_string(),
    ]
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
    // Auch Endungen, die der Benutzer mit Strg+D dazugenommen hat.
    let mut exts: std::collections::BTreeSet<String> = afv_core::formats::all_extensions().map(String::from).collect();
    exts.extend(value_names(&format!(r"{APP_KEY}\Capabilities\FileAssociations")).iter().filter_map(|n| n.strip_prefix('.')).map(String::from));
    exts.extend(sub_keys(CLASSES).iter().filter_map(|k| k.strip_prefix(OLD_PREFIX)).map(String::from));
    for ext in &exts {
        restore_class_default(ext);
        let owp = format!(r"{CLASSES}\.{ext}\OpenWithProgids");
        let progid = format!("{PROGID_PREFIX}{ext}");
        delete_value(&owp, &progid);
        delete_value(&owp, OLD_PROGID);
        delete_value(&owp, &format!("{OLD_PREFIX}{ext}"));
        delete_if_empty(&owp);
        delete_if_empty(&format!(r"{CLASSES}\.{ext}"));
        delete_tree(&format!(r"{CLASSES}\{progid}"));
        delete_tree(&format!(r"{CLASSES}\{OLD_PREFIX}{ext}"));
    }
    for k in [
        CONTEXT_MENU.to_string(),
        format!(r"{CLASSES}\{OLD_PROGID}"),
        format!(r"{CLASSES}\Applications\{}", afv_core::EXE_NAME),
        format!(r"{CLASSES}\Applications\{}.exe", afv_core::OLD_FILE),
        APP_KEY.to_string(),
        UNINSTALL.to_string(),
    ] {
        delete_tree(&k);
    }
    delete_value(r"Software\RegisteredApplications", PRODUCT_NAME);
    remove_space_service();
    let _ = std::fs::remove_file(start_menu_link());
    associations_changed();
}

/// Registrierung, Programmordner und Daten (Position, Zielordner) entfernen.
fn uninstall() -> Result<(), String> {
    crate::instance::close_running();
    crate::usage::forget();
    unregister();
    let _ = std::fs::remove_dir_all(crate::shell::data_dir());
    let _ = std::fs::remove_dir_all(crate::update::work_dir());
    // Die laufende Exe kann sich nicht selbst löschen: das übernimmt cmd, kurz nach dem Ende.
    let dir = install_dir();
    // Mit Meldung am Schluss liefe die Exe noch, wenn ihr Ordner verschwinden soll: vorher hinauslegen.
    let note = crate::cleanup::is_admin_user() && crate::cleanup::machine_backup();
    let aside = std::env::temp_dir().join(format!("{}-{}.exe", afv_core::product_file!(), std::process::id()));
    let moved = note && std::env::current_exe().is_ok_and(|e| e.starts_with(&dir) && std::fs::rename(&e, &aside).is_ok());
    if dir.exists() {
        delete_later(&format!("rmdir /s /q \"{}\"", dir.display()))?;
    }
    if note {
        let main = t("AllroundFileViewer wurde entfernt.", "AllroundFileViewer has been removed.");
        let text = t(
            "Die Sicherung der Einträge, die für alle Benutzer bereinigt wurden, bleibt in Windows. Installierst Du AllroundFileViewer wieder, kannst Du sie damit wiederherstellen.",
            "The backup of the entries cleaned up for all users stays in Windows. If you install AllroundFileViewer again, you can use it to restore them.",
        );
        crate::actions::ask_or(HWND::default(), main, text, None, "OK", true);
    }
    if moved {
        delete_later(&format!("del /q \"{}\"", aside.display()))?;
    }
    Ok(())
}

/// Löschbefehl, den cmd zwei Sekunden später ausführt, wenn dieses Programm beendet ist.
fn delete_later(command: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // raw_arg: cmd versteht die Rust-Quotierung (\") nicht.
    let mut cmd = std::process::Command::new("cmd");
    cmd.raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & {command}")).current_dir(std::env::temp_dir()).creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Windows-Einstellungen bei „Standard-Apps → AllroundFileViewer“ öffnen.
pub fn open_default_apps() {
    let uri = HSTRING::from(format!("ms-settings:defaultapps?registeredAppUser={PRODUCT_NAME}"));
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), &uri, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Windows liest Programme und Symbole der Dateitypen neu.
pub(crate) fn associations_changed() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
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

/// Darstellung (Menü › Einstellungen): 0 oder nichts = dunkel (Standard), 1 = hell, 2 = System.
pub(crate) const THEME_SETTING: &str = "Darstellung";

/// Eingeblendete Leisten der letzten Sitzung, Bits: 1 Dateiinformationen,
/// 2 Navigationszeile, 4 Filmstreifen.
pub(crate) const VIEWS_SETTING: &str = "Ansichten";

/// Sprache (Menü › Einstellungen): 0 = System (Standard), 1 = Deutsch, 2 = Englisch.
pub(crate) const LANG_SETTING: &str = "Sprache";

/// Sprache der Oberfläche nach der Einstellung setzen.
pub(crate) fn apply_language() {
    afv_core::lang::set_english(match setting_dword(LANG_SETTING) {
        Some(1) => false,
        Some(2) => true,
        _ => !crate::dialog::german(),
    });
}

/// Soll AllroundFileViewer hell erscheinen?
pub(crate) fn light_theme() -> bool {
    match setting_dword(THEME_SETTING) {
        Some(1) => true,
        Some(2) => {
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
        _ => false,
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

/// Namen aller Werte eines Schlüssels.
fn value_names(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut key = HKEY::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return out;
        }
        let mut buf = [0u16; 256];
        loop {
            let mut len = buf.len() as u32;
            if RegEnumValueW(key, out.len() as u32, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        let _ = RegCloseKey(key);
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_entry_is_never_kept_as_original() {
        let keep = |v: &str| value_to_keep("md", Some(v.to_string()));
        assert_eq!(value_to_keep("md", None).as_deref(), Some(""));
        assert_eq!(keep("md_auto_file").as_deref(), Some("md_auto_file"));
        assert_eq!(keep("AllroundFileViewer.md"), None);
        assert_eq!(keep("allroundfileviewer.MD"), None);
        assert_eq!(keep(OLD_PROGID), None);
        // Bis 1.9.4 hieß das Programm anders: auch diese Einträge sind eigene.
        assert_eq!(keep("AllFileViewer.md"), None);
        assert_eq!(keep(r"Applications\allfileviewer.exe"), None);
        assert_eq!(keep(r"Applications\allroundfileviewer.exe"), None);
    }
}
