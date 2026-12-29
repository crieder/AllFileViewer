//! Setup-Starter: `<Produkt>-<Version>-setup.exe` ist diese kleine Exe mit angehängtem Paket
//! (dieselbe ZIP wie beim Auto-Update) und einem Schluss aus Länge und Kennung (tools/release.py).
//! Ein Aufgabendialog führt durch die Installation (Willkommen mit Lizenz, Fortschritt, Fertig mit
//! „jetzt starten“). Installiert wird mit `--install --still` der entpackten Viewer-Exe: pro Benutzer,
//! ohne Adminrechte, Startmenü, „Installierte Apps“, Dateitypen. `/S` installiert ohne Fenster
//! (Verteilung per Skript); Rückgabe 0 = Erfolg.
#![windows_subsystem = "windows"]

#[path = "../../afv-win/src/dialog.rs"]
mod dialog;

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use afv_core::{EXE_NAME, PRODUCT_NAME, VERSION};
use windows::Win32::Foundation::{HWND, LPARAM, S_FALSE, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{IDCANCEL, MB_ICONERROR, MB_OK, MessageBoxW, SendMessageW};
use windows::core::{BOOL, HRESULT, HSTRING, PCWSTR};

/// Kennung am Dateiende (davor die Länge des Pakets, u64 LE).
const MAGIC: &[u8; 8] = b"AFVSETUP";
const ID_INSTALL: i32 = 100;
const ID_DONE: i32 = 101;
/// Breite aller Seiten (Dialogeinheiten): das Fenster springt beim Wechsel nicht.
const WIDTH: u32 = 300;
const LICENSE: &str = include_str!("../../../LICENSE");

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let code = run().unwrap_or_else(|| {
        let text = HSTRING::from(format!("{PRODUCT_NAME}: Das Setup ist unvollständig (Paket fehlt). Bitte neu herunterladen."));
        unsafe { MessageBoxW(None, &text, &HSTRING::from(PRODUCT_NAME), MB_OK | MB_ICONERROR) };
        2
    });
    std::process::exit(code);
}

/// Installieren; None = kein Paket angehängt.
fn run() -> Option<i32> {
    let data = payload()?;
    let silent = std::env::args_os().skip(1).any(|a| a.eq_ignore_ascii_case("/S") || a == "--still");
    if silent {
        return Some(if install(&data).is_ok() { 0 } else { 1 });
    }
    Some(match wizard(&data) {
        Ok(true) => 0,
        Ok(false) => 1,
        // Ohne Aufgabendialog: still installieren und das Ergebnis in einem einfachen Fenster melden.
        Err(_) => {
            let r = install(&data);
            let text = HSTRING::from(match &r {
                Ok(()) => format!("{PRODUCT_NAME} {VERSION} ist installiert."),
                Err(e) => format!("{PRODUCT_NAME}: {e}"),
            });
            unsafe { MessageBoxW(None, &text, &HSTRING::from(PRODUCT_NAME), MB_OK) };
            i32::from(r.is_err())
        }
    })
}

/// Angehängtes Paket.
fn payload() -> Option<Vec<u8>> {
    let exe = std::env::current_exe().ok()?;
    let mut f = File::open(&exe).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::End(-16)).ok()?;
    let mut tail = [0u8; 16];
    f.read_exact(&mut tail).ok()?;
    if &tail[8..] != MAGIC {
        return None;
    }
    let n = u64::from_le_bytes(tail[..8].try_into().ok()?);
    if n == 0 || n > len.saturating_sub(16) {
        return None;
    }
    f.seek(SeekFrom::Start(len - 16 - n)).ok()?;
    let mut data = vec![0u8; n as usize];
    f.read_exact(&mut data).ok()?;
    Some(data)
}

/// Paket entpacken und daraus installieren; der Temp-Ordner wird danach gelöscht.
fn install(data: &[u8]) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("{}-setup-{}", afv_core::product_file!(), std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let res = (|| {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let zip = dir.join("paket.zip");
        std::fs::write(&zip, data).map_err(|e| e.to_string())?;
        let files = afv_core::archive::extract_all(&zip, &dir.join("neu"))?;
        let exe = files.iter().find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(EXE_NAME))).ok_or("Programm fehlt im Paket")?;
        let ok = std::process::Command::new(exe).args(["--install", "--still"]).status().map_err(|e| e.to_string())?.success();
        if ok { Ok(()) } else { Err(afv_core::take_setup_error().unwrap_or_else(|| "Installation fehlgeschlagen".into())) }
    })();
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn installed_exe() -> PathBuf {
    afv_core::install_dir().join(EXE_NAME)
}

struct Texts {
    title: String,
    welcome: &'static str,
    intro: String,
    install: &'static str,
    license_show: &'static str,
    license_hide: &'static str,
    busy: &'static str,
    wait: &'static str,
    done: &'static str,
    done_text: String,
    start: &'static str,
    finish: &'static str,
    failed: &'static str,
}

/// Installierte Version laut „Installierte Apps“, auch unter dem Namen bis 1.9.4; None = keine.
fn installed_version() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let dirs = [(PRODUCT_NAME, installed_exe()), (afv_core::OLD_NAME, afv_core::old_install_dir())];
    let (name, _) = dirs.into_iter().find(|(_, p)| p.exists())?;
    let key = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{name}"));
    let mut buf = [0u16; 64];
    let mut len = size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &key, windows::core::w!("DisplayVersion"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    let n = if r.is_ok() { (len as usize / 2).saturating_sub(1) } else { 0 };
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn texts(dir: &Path, installed: Option<&str>) -> Texts {
    let german = dialog::german();
    let note = match installed {
        None => String::new(),
        Some(VERSION) if german => "\n\nDiese Version ist schon installiert, sie wird noch einmal eingerichtet.".into(),
        Some(VERSION) => "\n\nThis version is already installed and will be set up again.".into(),
        Some("") if german => "\n\nDie installierte Version wird ersetzt.".into(),
        Some("") => "\n\nThe installed version will be replaced.".into(),
        Some(v) if german => format!("\n\nVersion {v} ist installiert, sie wird ersetzt."),
        Some(v) => format!("\n\nVersion {v} is installed and will be replaced."),
    };
    let dir = dir.display();
    if german {
        Texts {
            title: format!("{PRODUCT_NAME} {VERSION} – Setup"),
            welcome: concat!(afv_core::product_name!(), " installieren"),
            intro: format!(
                "Der schnelle Viewer für Bilder, PDF, Office-Dokumente, Videos, 3D-Modelle und vieles mehr.\n\n\
                 {PRODUCT_NAME} wird nur für Deinen Windows-Benutzer installiert, Administratorrechte sind nicht nötig. \
                 Updates kommen danach von selbst.{note}\n\nOrdner: {dir}"
            ),
            install: "Installieren",
            license_show: "Lizenz anzeigen (MIT)",
            license_hide: "Lizenz ausblenden",
            busy: concat!(afv_core::product_name!(), " wird installiert …"),
            wait: "Einen Moment bitte.",
            done: concat!(afv_core::product_name!(), " ist installiert"),
            done_text: "Du findest das Programm im Startmenü und im Rechtsklick-Menü jeder Datei. \
                        Als Standard-App für Bilder, PDF und mehr legst Du es im Startfenster fest.\n\n\
                        An die Taskleiste anheften: nach dem Start mit der rechten Maustaste auf das Symbol \
                        in der Taskleiste klicken und „An Taskleiste anheften“ wählen.".into(),
            start: concat!(afv_core::product_name!(), " jetzt starten"),
            finish: "Fertig",
            failed: "Die Installation hat nicht geklappt",
        }
    } else {
        Texts {
            title: format!("{PRODUCT_NAME} {VERSION} – Setup"),
            welcome: concat!("Install ", afv_core::product_name!()),
            intro: format!(
                "The fast viewer for images, PDF, Office documents, videos, 3D models and much more.\n\n\
                 {PRODUCT_NAME} is installed for your Windows user only, no administrator rights needed. \
                 Updates arrive by themselves afterwards.{note}\n\nFolder: {dir}"
            ),
            install: "Install",
            license_show: "Show license (MIT)",
            license_hide: "Hide license",
            busy: concat!("Installing ", afv_core::product_name!(), "…"),
            wait: "One moment please.",
            done: concat!(afv_core::product_name!(), " is installed"),
            done_text: "You find it in the Start menu and in the right-click menu of every file. \
                        Make it the default app for images, PDF and more from its start window.\n\n\
                        To pin it to the taskbar: after starting it, right-click its taskbar icon and choose \
                        \"Pin to taskbar\".".into(),
            start: concat!("Start ", afv_core::product_name!(), " now"),
            finish: "Done",
            failed: "The installation did not work",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Welcome,
    Busy,
    Done,
}

/// Zustand während des Dialogs; Seiten und Texte leben hier, solange der Dialog sie braucht.
struct Wizard {
    t: Texts,
    data: Arc<Vec<u8>>,
    result: Arc<Mutex<Option<Result<(), String>>>>,
    phase: Cell<Phase>,
    ok: Cell<bool>,
    /// Texte, Knöpfe und Seiten bleiben bis zum Ende (der Dialog liest sie beim Wechseln).
    strings: RefCell<Vec<HSTRING>>,
    buttons: RefCell<Vec<Vec<TASKDIALOG_BUTTON>>>,
    pages: RefCell<Vec<Box<TASKDIALOGCONFIG>>>,
}

impl Wizard {
    /// Seite aufbauen: `main`, `content`, Knöpfe (Id, Text), weitere Flags, Häkchen-Text.
    fn page(&self, main: &str, content: &str, buttons: &[(i32, &str)], flags: TASKDIALOG_FLAGS, common: TASKDIALOG_COMMON_BUTTON_FLAGS, check: Option<&str>, expanded: Option<(&str, &str, &str)>) -> *const TASKDIALOGCONFIG {
        let mut strings = self.strings.borrow_mut();
        let mut s = |t: &str| {
            strings.push(HSTRING::from(t));
            PCWSTR(strings.last().map_or(std::ptr::null(), |h| h.as_ptr()))
        };
        let title = s(&self.t.title);
        let main = s(main);
        let content = s(content);
        let check = check.map(&mut s).unwrap_or(PCWSTR::null());
        let (exp, show, hide) = expanded.map(|(a, b, c)| (s(a), s(b), s(c))).unwrap_or((PCWSTR::null(), PCWSTR::null(), PCWSTR::null()));
        let btns: Vec<TASKDIALOG_BUTTON> = buttons.iter().map(|&(id, t)| TASKDIALOG_BUTTON { nButtonID: id, pszButtonText: s(t) }).collect();
        let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let cfg = Box::new(TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            hInstance: hinst.into(),
            dwFlags: flags | TDF_CALLBACK_TIMER,
            cxWidth: WIDTH,
            dwCommonButtons: common,
            pszWindowTitle: title,
            // Programmsymbol aus den Ressourcen (Id 1).
            Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: PCWSTR(1 as *const u16) },
            pszMainInstruction: main,
            pszContent: content,
            cButtons: btns.len() as u32,
            pButtons: btns.as_ptr(),
            nDefaultButton: btns.first().map_or(0, |b| b.nButtonID),
            pszVerificationText: check,
            pszExpandedInformation: exp,
            pszCollapsedControlText: show,
            pszExpandedControlText: hide,
            pfCallback: Some(callback),
            lpCallbackData: self as *const Wizard as isize,
            ..Default::default()
        });
        // Der Vec-Puffer der Knöpfe und die Box ziehen beim Ablegen nicht um.
        self.buttons.borrow_mut().push(btns);
        let ptr: *const TASKDIALOGCONFIG = &*cfg;
        self.pages.borrow_mut().push(cfg);
        ptr
    }

    fn welcome(&self) -> *const TASKDIALOGCONFIG {
        let license = LICENSE.replace('\r', "");
        self.page(
            self.t.welcome,
            &self.t.intro,
            &[(ID_INSTALL, self.t.install)],
            TDF_ALLOW_DIALOG_CANCELLATION,
            TDCBF_CANCEL_BUTTON,
            None,
            Some((&license, self.t.license_show, self.t.license_hide)),
        )
    }

    fn busy(&self) -> *const TASKDIALOGCONFIG {
        self.page(self.t.busy, self.t.wait, &[], TDF_SHOW_MARQUEE_PROGRESS_BAR, TDCBF_CANCEL_BUTTON, None, None)
    }

    fn done(&self, res: &Result<(), String>) -> *const TASKDIALOGCONFIG {
        match res {
            Ok(()) => self.page(
                self.t.done,
                &self.t.done_text,
                &[(ID_DONE, self.t.finish)],
                TDF_VERIFICATION_FLAG_CHECKED | TDF_ALLOW_DIALOG_CANCELLATION,
                Default::default(),
                Some(self.t.start),
                None,
            ),
            Err(e) => self.page(self.t.failed, e, &[], TDF_ALLOW_DIALOG_CANCELLATION, TDCBF_CLOSE_BUTTON, None, None),
        }
    }
}

/// Assistent zeigen. Ok(true) = installiert.
fn wizard(data: &[u8]) -> Result<bool, String> {
    let f = dialog::load()?;
    let dir = afv_core::install_dir();
    let w = Wizard {
        t: texts(&dir, installed_version().as_deref()),
        data: Arc::new(data.to_vec()),
        result: Arc::new(Mutex::new(None)),
        phase: Cell::new(Phase::Welcome),
        ok: Cell::new(false),
        strings: RefCell::new(Vec::new()),
        buttons: RefCell::new(Vec::new()),
        pages: RefCell::new(Vec::new()),
    };
    let cfg = w.welcome();
    let (mut pressed, mut start) = (0i32, BOOL(0));
    unsafe { f(cfg, &mut pressed, std::ptr::null_mut(), &mut start) }.ok().map_err(|e| e.message())?;
    // Starten nur über „Fertig“, nicht beim Schließen mit X oder Esc.
    if w.ok.get() && pressed == ID_DONE && start.as_bool() {
        let exe = installed_exe();
        let _ = std::process::Command::new(&exe).current_dir(&dir).spawn();
    }
    Ok(w.ok.get())
}

fn navigate(hwnd: HWND, cfg: *const TASKDIALOGCONFIG) {
    unsafe { SendMessageW(hwnd, TDM_NAVIGATE_PAGE.0 as u32, None, Some(LPARAM(cfg as isize))) };
}

unsafe extern "system" fn callback(hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM, data: isize) -> HRESULT {
    // SAFETY: `data` zeigt auf `Wizard` in `wizard`, das während des Dialogs lebt.
    let w = unsafe { &*(data as *const Wizard) };
    let msg = msg as i32;
    if msg == TDN_BUTTON_CLICKED.0 {
        return match (w.phase.get(), wp.0 as i32) {
            (Phase::Welcome, ID_INSTALL) => {
                w.phase.set(Phase::Busy);
                navigate(hwnd, w.busy());
                S_FALSE
            }
            // Während der Installation bleibt der Dialog offen.
            (Phase::Busy, _) => S_FALSE,
            _ => S_OK,
        };
    }
    if msg == TDN_NAVIGATED.0 && w.phase.get() == Phase::Busy {
        unsafe {
            SendMessageW(hwnd, TDM_SET_PROGRESS_BAR_MARQUEE.0 as u32, Some(WPARAM(1)), Some(LPARAM(30)));
            SendMessageW(hwnd, TDM_ENABLE_BUTTON.0 as u32, Some(WPARAM(IDCANCEL.0 as usize)), Some(LPARAM(0)));
        }
        let (data, result) = (w.data.clone(), w.result.clone());
        std::thread::spawn(move || {
            let r = install(&data);
            if let Ok(mut g) = result.lock() {
                *g = Some(r);
            }
        });
    }
    if msg == TDN_TIMER.0 && w.phase.get() == Phase::Busy {
        let done = w.result.lock().ok().and_then(|mut g| g.take());
        if let Some(r) = done {
            w.ok.set(r.is_ok());
            w.phase.set(Phase::Done);
            navigate(hwnd, w.done(&r));
        }
    }
    S_OK
}
