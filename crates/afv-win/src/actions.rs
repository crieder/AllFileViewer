//! Aktionen auf Dateien: Standardeditor, Öffnen mit, Explorer, Papierkorb, Verschieben,
//! Zwischenablage, Ordnerwahl, Links.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, POINT};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW, SW_SHOWNORMAL};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn exec(hwnd: HWND, verb: PCWSTR, file: &HSTRING, params: Option<&HSTRING>, mask: u32) -> bool {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: mask | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: params.map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info).is_ok() }
}

/// Enter / Doppelklick: im Standardprogramm öffnen. Ist der Viewer selbst Standard, im früheren
/// Standardprogramm (gemerkt bei Installation und Strg+D); ohne eines der Dialog „Öffnen mit“.
pub fn open_in_default(hwnd: HWND, path: &Path) {
    let file = HSTRING::from(path.as_os_str());
    let ext = crate::shell::ext(path);
    let ok = if crate::setup::is_default_for(&ext) {
        crate::setup::original(&ext).is_some_and(|class| open_class(hwnd, &file, &class))
    } else {
        crate::setup::remember_original(&ext);
        exec(hwnd, w!("open"), &file, None, 0)
    };
    if !ok {
        open_with(hwnd, path);
    }
}

/// Mit einer bestimmten ProgID öffnen (auch Store-Apps wie „Fotos“).
fn open_class(hwnd: HWND, file: &HSTRING, class: &str) -> bool {
    let class = HSTRING::from(class);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpClass: PCWSTR(class.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info).is_ok() }
}

/// „Öffnen mit“: dasselbe Fenster wie im Explorer, also auch mit „Immer“.
/// false = Windows hat kein Fenster geöffnet.
pub fn open_with(hwnd: HWND, path: &Path) -> bool {
    // Windows meldet auch dann Erfolg, wenn kein Fenster erscheint (gesehen unter Windows 11 23H2).
    if choose_default(hwnd, path) && window_appeared() {
        return true;
    }
    if let Some((_, _, h)) = handler_list(path).iter().find(|(name, _, _)| orphan(name)) {
        // Der Rückgabewert sagt nichts: Windows meldet hier auch bei offener Auswahl einen Fehler.
        open_with_handler(h, path);
        if window_appeared() {
            return true;
        }
    }
    let file = HSTRING::from(path.as_os_str());
    let info = OPENASINFO { pcszFile: PCWSTR(file.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_EXEC };
    match unsafe { SHOpenWithDialog(Some(hwnd), &info) } {
        Ok(()) => true,
        // Abgebrochen: Das Fenster war da.
        Err(e) => e.code() == windows::Win32::Foundation::ERROR_CANCELLED.to_hresult(),
    }
}

/// Wartet bis zu 3 s, dass das Fenster eines anderen Programms nach vorne kommt.
fn window_appeared() -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < end {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            let mut msg = MSG::default();
            // Nur hineinsehen: So gilt das Fenster nicht als hängend, und keine Nachricht geht verloren.
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        }
        if pid != 0 && pid != std::process::id() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    false
}

/// Auswahl von Windows mit „Immer“ (wie im Explorer „Öffnen mit › Andere App auswählen“): was der
/// Benutzer dort wählt, gilt als Standard. Kehrt sofort zurück, das Fenster gehört Windows.
/// `SHOpenWithDialog` legt seit Windows 10 keinen Standard mehr fest, sondern verweist nur auf die
/// Einstellungen. Das Verb kommt aus dem Kontextmenü der Datei, daher `SEE_MASK_INVOKEIDLIST`.
pub fn choose_default(hwnd: HWND, path: &Path) -> bool {
    exec(hwnd, w!("openas"), &HSTRING::from(path.as_os_str()), None, SEE_MASK_INVOKEIDLIST)
}

pub fn show_in_explorer(hwnd: HWND, path: &Path) {
    let params = HSTRING::from(format!("/select,\"{}\"", path.display()));
    exec(hwnd, w!("open"), &HSTRING::from("explorer.exe"), Some(&params), 0);
}

pub fn properties(hwnd: HWND, path: &Path) {
    exec(hwnd, w!("properties"), &HSTRING::from(path.as_os_str()), None, SEE_MASK_INVOKEIDLIST);
}

pub fn open_url(hwnd: HWND, url: &str) {
    exec(hwnd, w!("open"), &HSTRING::from(url), None, 0);
}

fn file_op(hwnd: HWND, func: u32, from: &Path, to: Option<&Path>) -> bool {
    // Doppelt nullterminierte Listen.
    let mut src = wide(from);
    src.push(0);
    let mut dst = to.map(wide).unwrap_or_default();
    dst.push(0);
    let flags = FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_NOERRORUI.0 | FOF_NOCONFIRMMKDIR.0 | FOF_RENAMEONCOLLISION.0
        // Ohne Papierkorb (Netzlaufwerk): nachfragen statt endgültig löschen.
        | FOF_WANTNUKEWARNING.0;
    let mut op = SHFILEOPSTRUCTW {
        hwnd,
        wFunc: func,
        pFrom: PCWSTR(src.as_ptr()),
        pTo: if to.is_some() { PCWSTR(dst.as_ptr()) } else { PCWSTR::null() },
        fFlags: flags as u16,
        ..Default::default()
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    rc == 0 && !op.fAnyOperationsAborted.as_bool()
}

/// Entf: in den Papierkorb (rückgängig machbar, ohne Rückfrage; Fehler ohne Dialog).
/// `bin` = false: endgültig, danach wurde schon gefragt.
pub fn recycle(hwnd: HWND, path: &Path, bin: bool) -> bool {
    if bin { file_op(hwnd, FO_DELETE, path, None) } else { std::fs::remove_file(path).is_ok() }
}

/// Hat der Ort der Datei einen Papierkorb? Netz- und Wechsellaufwerke haben keinen.
pub fn has_recycle_bin(path: &Path) -> bool {
    let root: PathBuf = path.components().take(2).collect();
    crate::shell::is_fixed(&root.to_string_lossy())
}

/// Ziffer: in den Zielordner verschieben; bei Namensgleichheit wird umbenannt.
pub fn move_to(hwnd: HWND, path: &Path, dir: &Path) -> bool {
    file_op(hwnd, FO_MOVE, path, Some(dir))
}

pub fn pick_folder(hwnd: HWND, title: &str) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let _ = dlg.SetTitle(&HSTRING::from(title));
        dlg.Show(Some(hwnd)).ok()?;
        dialog_path(&dlg.GetResult().ok()?)
    }
}

/// „Speichern unter“ mit Vorschlag `name`; fragt selbst nach, bevor eine Datei ersetzt wird.
pub fn pick_save(hwnd: HWND, name: &str) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_NOREADONLYRETURN);
        let _ = dlg.SetFileName(&HSTRING::from(name));
        dlg.Show(Some(hwnd)).ok()?;
        dialog_path(&dlg.GetResult().ok()?)
    }
}

unsafe fn dialog_path(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0 as *const _));
        Some(path)
    }
}

/// Speicherblock für die Zwischenablage.
fn global(bytes: &[u8]) -> Option<HANDLE> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let p = GlobalLock(h);
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(h);
        Some(HANDLE(h.0))
    }
}

fn as_bytes<T>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((v as *const T).cast::<u8>(), size_of::<T>()) }
}

/// Strg+C: Datei (für Explorer, ohne bei einem Ausschnitt) und, falls vorhanden, Bild (BGRA, oben zuerst).
pub fn copy_to_clipboard(hwnd: HWND, path: Option<&Path>, image: Option<(u32, u32, &[u8])>) -> bool {
    let drop = path.map(|path| {
        let mut drop = Vec::new();
        let header = DROPFILES {
            pFiles: size_of::<DROPFILES>() as u32,
            pt: POINT::default(),
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        drop.extend_from_slice(as_bytes(&header));
        for u in wide(path).into_iter().chain(Some(0)) {
            drop.extend_from_slice(&u.to_le_bytes());
        }
        drop
    });
    let dib = image.map(|(w, h, px)| {
        let bih = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            // Positiv = unten zuerst: von oben nach unten gespeicherte DIBs lesen viele Programme nicht.
            biHeight: h as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: w * h * 4,
            ..Default::default()
        };
        let mut d = Vec::with_capacity(size_of::<BITMAPINFOHEADER>() + px.len());
        d.extend_from_slice(as_bytes(&bih));
        let stride = w as usize * 4;
        for row in px.chunks_exact(stride).rev() {
            d.extend_from_slice(row);
        }
        d
    });
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        // Nur bei Erfolg gehört der Speicher der Zwischenablage.
        let put = |format: u16, h: HANDLE| {
            if SetClipboardData(format as u32, Some(h)).is_err() {
                let _ = GlobalFree(Some(HGLOBAL(h.0)));
            }
        };
        if let Some(h) = drop.as_deref().and_then(global) {
            put(CF_HDROP.0, h);
        }
        if let Some(h) = dib.as_deref().and_then(global) {
            put(CF_DIB.0, h);
        }
        let _ = CloseClipboard();
    }
    true
}

pub fn copy_text(hwnd: HWND, text: &str) {
    let bytes: Vec<u8> = text.encode_utf16().chain(Some(0)).flat_map(|u| u.to_le_bytes()).collect();
    unsafe {
        if OpenClipboard(Some(hwnd)).is_ok() {
            let _ = EmptyClipboard();
            if let Some(h) = global(&bytes) {
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(h));
            }
            let _ = CloseClipboard();
        }
    }
}

/// Store-Seite der passenden Codec-Erweiterung.
pub fn store_link(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "heic" | "heif" | "hif" => "ms-windows-store://pdp/?ProductId=9PMMSR1CGPWG",
        "avif" => "ms-windows-store://pdp/?ProductId=9MVZQVXJBQ9V",
        "dng" | "cr2" | "cr3" | "crw" | "nef" | "nrw" | "arw" | "srf" | "sr2" | "orf" | "rw2" | "raf" | "srw"
        | "pef" | "erf" | "kdc" | "mrw" | "3fr" | "iiq" | "x3f" => "ms-windows-store://pdp/?ProductId=9NCTDW2W1BH8",
        _ => return None,
    })
}

/// Datei aus dem Fenster ziehen (Explorer, Mail, Upload-Feld einer Webseite …): Shell-Datenobjekt wie
/// beim Ziehen aus dem Explorer, also mit CF_HDROP und Dateiinhalt. Kehrt nach dem Ablegen zurück.
pub fn drag_file(hwnd: HWND, path: &Path) {
    use windows::Win32::System::Com::{IBindCtx, IDataObject};
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, IDropSource, OleInitialize};
    // OLE erst beim ersten Ziehen: kostet beim Start nichts.
    static OLE: std::sync::Once = std::sync::Once::new();
    unsafe {
        OLE.call_once(|| {
            let _ = OleInitialize(None);
        });
        let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path.as_os_str()), None::<&IBindCtx>) else {
            return;
        };
        let Ok(data) = item.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) else { return };
        // Temp-Dateien (Zwischenablage, Anhänge) verschwinden beim Beenden: dann keine Verknüpfung.
        let effect = if path.starts_with(std::env::temp_dir()) { DROPEFFECT_COPY } else { DROPEFFECT_COPY | DROPEFFECT_LINK };
        let _ = SHDoDragDrop(Some(hwnd), &data, None::<&IDropSource>, effect);
    }
}

/// Einträge von „Öffnen mit“ im Explorer ohne den Viewer selbst: Anzeigename, Exe und Handler.
fn handler_list(path: &Path) -> Vec<(String, String, IAssocHandler)> {
    let Some(ext) = path.extension() else { return Vec::new() };
    let ext = HSTRING::from(format!(".{}", ext.to_string_lossy()));
    let take = |p: windows::core::Result<windows::core::PWSTR>| unsafe {
        p.ok().map(|p| {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        })
    };
    let mut out: Vec<(String, String, IAssocHandler)> = Vec::new();
    unsafe {
        let Ok(list) = SHAssocEnumHandlers(&ext, ASSOC_FILTER_RECOMMENDED) else { return Vec::new() };
        loop {
            let mut one = [None];
            let mut n = 0u32;
            if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(h) = one[0].take() else { break };
            let exe = take(h.GetName()).unwrap_or_default();
            if Path::new(&exe).file_name().is_some_and(|f| f.eq_ignore_ascii_case(afv_core::EXE_NAME)) {
                continue;
            }
            if let Some(name) = take(h.GetUIName()) {
                out.push((name, exe, h));
            }
        }
    }
    out
}

/// Programme für „Öffnen in“.
pub struct Handlers {
    pub apps: Vec<(String, IAssocHandler)>,
    /// Windows nennt auch einen Eintrag ohne lesbaren Namen.
    pub no_name: bool,
    /// Einträge, deren Programmdatei fehlt.
    pub missing: Vec<String>,
}

/// Passende Programme für die Datei von A bis Z, ohne defekte Einträge. Gleichnamige bekommen ihre Version dazu.
pub fn handlers(path: &Path) -> Handlers {
    let mut out = handler_list(path);
    let no_name = out.iter().any(|(name, _, _)| orphan(name));
    let missing: Vec<String> = out.iter().filter(|h| crate::cleanup::missing(&h.1)).map(|h| h.1.clone()).collect();
    out.retain(|(name, exe, _)| real_name(name) && !missing.contains(exe));
    out.sort_by_key(|(name, exe, _)| (name.to_lowercase(), exe.to_lowercase()));
    out.dedup_by(|a, b| a.0 == b.0 && a.1.eq_ignore_ascii_case(&b.1));
    let twins: Vec<bool> = (0..out.len())
        .map(|i| (i > 0 && out[i - 1].0 == out[i].0) || out.get(i + 1).is_some_and(|n| n.0 == out[i].0))
        .collect();
    let apps = out
        .into_iter()
        .zip(twins)
        .map(|((name, exe, h), twin)| match twin.then(|| file_version(Path::new(&exe))).flatten() {
            Some(v) => (format!("{name} {v}"), h),
            None => (name, h),
        })
        .collect();
    Handlers { apps, no_name, missing }
}

/// Verwaiste Einträge liefert Windows mit leerem Namen oder nur „\“: nicht anbieten.
fn real_name(name: &str) -> bool {
    name.chars().any(char::is_alphanumeric)
}

/// „\“ nennt Windows einen Eintrag, dessen Befehl nur aus `"%1"` besteht (etwa QuickTime bei Bildern): Er öffnet
/// die Datei selbst, und Windows fragt nach der App.
fn orphan(name: &str) -> bool {
    name == "\\"
}

/// Dateiversion einer Exe („25.1.20432“), None ohne Versionsangabe.
fn file_version(exe: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW};
    let w = wide(exe);
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(w.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(w.as_ptr()), None, size, buf.as_mut_ptr().cast()).ok()?;
        let mut info: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(buf.as_ptr().cast(), w!("\\"), &mut info, &mut len).as_bool() || info.is_null() {
            return None;
        }
        let f = &*(info as *const VS_FIXEDFILEINFO);
        Some(format!("{}.{}.{}", f.dwFileVersionMS >> 16, f.dwFileVersionMS & 0xFFFF, f.dwFileVersionLS >> 16))
    }
}

/// Datei mit einem Programm aus `handlers` öffnen.
pub fn open_with_handler(handler: &IAssocHandler, path: &Path) -> bool {
    use windows::Win32::System::Com::{IBindCtx, IDataObject};
    unsafe {
        let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path.as_os_str()), None::<&IBindCtx>) else {
            return false;
        };
        let Ok(data) = item.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) else { return false };
        handler.Invoke(&data).is_ok()
    }
}

/// Leiser Klick als Rückmeldung nach dem Kopieren (Klang „Navigation“ von Windows), ohne zu warten.
pub fn click_sound() {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
    let Some(win) = std::env::var_os("WINDIR") else { return };
    let wav = Path::new(&win).join("Media").join("Windows Navigation Start.wav");
    let w = wide(&wav);
    unsafe {
        let _ = PlaySoundW(PCWSTR(w.as_ptr()), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
    }
}

use afv_core::lang::t;

/// Hinweisfenster mit „Nicht mehr anzeigen“. true = Haken gesetzt.
pub fn hint_dialog(hwnd: HWND, main: &str, text: &str) -> bool {
    use windows::Win32::UI::Controls::*;
    let Ok(f) = crate::dialog::load() else { return false };
    let (title, main, text) = (HSTRING::from(afv_core::PRODUCT_NAME), HSTRING::from(main), HSTRING::from(text));
    let check = HSTRING::from(t("Diesen Hinweis nicht mehr anzeigen", "Do not show this hint again"));
    let cfg = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: hwnd,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_OK_BUTTON,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: TD_INFORMATION_ICON },
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        pszVerificationText: PCWSTR(check.as_ptr()),
        ..Default::default()
    };
    let mut checked = BOOL(0);
    unsafe { f(&cfg, std::ptr::null_mut(), std::ptr::null_mut(), &mut checked) }.is_ok() && checked.as_bool()
}

/// Rückfrage mit einem Knopf für die Aktion und „Abbrechen“; true = Aktion gewählt. `go` = sie ist
/// vorgewählt, sonst „Abbrechen“.
pub fn ask(hwnd: HWND, main: &str, text: &str, action: &str, go: bool) -> bool {
    ask_or(hwnd, main, text, Some(action), t("Abbrechen", "Cancel"), go)
}

/// Wie `ask` mit eigener Beschriftung für den Knopf, der nur schließt; ohne `action` steht nur er da.
pub fn ask_or(hwnd: HWND, main: &str, text: &str, action: Option<&str>, close: &str, go: bool) -> bool {
    use windows::Win32::UI::Controls::*;
    let Ok(f) = crate::dialog::load() else { return false };
    // Eigener Knopf zum Schließen: den von Windows gibt es nur in der Sprache von Windows.
    let [title, main, text, act, close] = [afv_core::PRODUCT_NAME, main, text, action.unwrap_or_default(), close].map(HSTRING::from);
    let all = [(100, &act), (2, &close)].map(|(id, s)| TASKDIALOG_BUTTON { nButtonID: id, pszButtonText: PCWSTR(s.as_ptr()) }); // 2 = IDCANCEL
    let buttons = &all[usize::from(action.is_none())..];
    let cfg = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: hwnd,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: if go && action.is_some() { 100 } else { 2 },
        ..Default::default()
    };
    let mut pressed = 0i32;
    unsafe { f(&cfg, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut()) }.is_ok() && pressed == 100
}

/// Frage vor dem Ändern eines Bilds: Some(true) = Original ersetzen, Some(false) = als Kopie
/// daneben speichern, None = abbrechen.
pub fn ask_replace(hwnd: HWND, main: &str) -> Option<bool> {
    use windows::Win32::UI::Controls::*;
    let f = crate::dialog::load().ok()?;
    let (title, main) = (HSTRING::from(afv_core::PRODUCT_NAME), HSTRING::from(main));
    let copy = HSTRING::from(t("Als Kopie speichern\nDas Original bleibt unverändert.", "Save as a copy\nThe original stays unchanged."));
    let replace = HSTRING::from(t("Original ersetzen\nDie bisherige Fassung geht verloren.", "Replace the original\nThe previous version is lost."));
    // „Abbrechen“ als eigener Knopf (2 = IDCANCEL): den von Windows gibt es nur in der Sprache von Windows.
    let cancel = HSTRING::from(t("Abbrechen", "Cancel"));
    let buttons = [(100, &copy), (101, &replace), (2, &cancel)].map(|(id, s)| TASKDIALOG_BUTTON { nButtonID: id, pszButtonText: PCWSTR(s.as_ptr()) });
    let cfg = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: hwnd,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_USE_COMMAND_LINKS,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszMainInstruction: PCWSTR(main.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: 100,
        ..Default::default()
    };
    let mut pressed = 0i32;
    unsafe { f(&cfg, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut()) }.ok().ok()?;
    match pressed {
        100 => Some(false),
        101 => Some(true),
        _ => None,
    }
}

/// Dateiattribute lesen bzw. setzen (FILE_ATTRIBUTE_*).
pub fn attributes(path: &Path) -> Option<u32> {
    use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
    let a = unsafe { GetFileAttributesW(PCWSTR(wide(path).as_ptr())) };
    (a != INVALID_FILE_ATTRIBUTES).then_some(a)
}

pub fn set_attributes(path: &Path, attrs: u32) -> bool {
    use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW};
    unsafe { SetFileAttributesW(PCWSTR(wide(path).as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attrs)) }.is_ok()
}
