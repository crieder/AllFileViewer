//! Über-Fenster: Impressum, Datenschutz, Lizenz und Haftung (Texte aus docs/UEBER.md).
//! Windows-Aufgabendialog (comctl32 v6 über das Manifest in assets/app.manifest), dynamisch geladen:
//! fehlt er, meldet `show` das, statt den Start der Exe zu gefährden.
//! Die E-Mail-Adresse steht nicht im Text; der Link legt sie erst beim Klick in die Zwischenablage.
//! Der MIT-Text steht im aufklappbaren Teil; THIRD-PARTY-NOTICES.txt öffnet die mitgelieferte Datei.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::Controls::{
    TASKDIALOGCONFIG, TDCBF_CLOSE_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_ENABLE_HYPERLINKS, TDF_POSITION_RELATIVE_TO_WINDOW,
    TDM_CLICK_BUTTON, TDN_HYPERLINK_CLICKED,
};
use windows::Win32::UI::WindowsAndMessaging::{IDCLOSE, SendMessageW, SetWindowTextW};
use windows::core::{BOOL, HRESULT, HSTRING, PCWSTR, s, w};

const EMAIL: &str = "office@software.solutions.foryou.at";

/// Was nach dem Schließen geöffnet werden soll.
#[derive(Clone, Copy, PartialEq)]
pub enum Open {
    Notices,
}

/// Texte (docs/UEBER.md, Markdown): erst Deutsch, nach `---` Englisch.
const UEBER: &str = include_str!("../../../docs/UEBER.md");
const LICENSE: &str = include_str!("../../../LICENSE");

struct Lang {
    title: &'static str,
    copied: &'static str,
    email: &'static str,
    more: &'static str,
    less: &'static str,
    /// Überschrift, ab der der Text im aufklappbaren Teil steht (Lizenz und Haftung).
    split: &'static str,
    part: usize,
}

const DE: Lang = Lang {
    title: concat!("Über ", afv_core::product_name!()),
    copied: "E-Mail-Adresse kopiert",
    email: "E-Mail-Adresse kopieren",
    more: "Lizenz und Haftung anzeigen",
    less: "Lizenz und Haftung ausblenden",
    split: "## Lizenz und Haftung",
    part: 0,
};

const EN: Lang = Lang {
    title: concat!("About ", afv_core::product_name!()),
    copied: "Email address copied",
    email: "Copy email address",
    more: "Show license and liability",
    less: "Hide license and liability",
    split: "## License and liability",
    part: 1,
};

/// Markdown von UEBER.md in Text für den Aufgabendialog: Überschriften ohne `#`, `**` und `` ` `` weg,
/// Absätze zu einer Zeile, `\` am Zeilenende als Umbruch. Platzhalter ersetzt; E-Mail und
/// Drittlizenzen als Links.
fn plain(md: &str, l: &Lang) -> String {
    let md = md
        .replace("{VERSION}", afv_core::VERSION)
        .replace("{EMAIL_KOPIEREN}", &format!("<a href=\"mail\">{}</a>", l.email))
        .replace("{EMAIL_COPY}", &format!("<a href=\"mail\">{}</a>", l.email))
        .replace("{LICENSE}", &LICENSE.replace('\r', ""))
        .replace("{THIRD_PARTY}", "<a href=\"notices\">THIRD-PARTY-NOTICES.txt</a>");
    let mut out = String::new();
    for para in md.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        let mut lines = para.lines().peekable();
        while let Some(line) = lines.next() {
            let line = line.trim_start_matches('#').trim().replace("**", "").replace('`', "");
            let (text, hard) = match line.strip_suffix('\\') {
                Some(t) => (t.to_string(), true),
                None => (line, false),
            };
            out.push_str(&text);
            if lines.peek().is_some() {
                out.push(if hard { '\n' } else { ' ' });
            }
        }
    }
    out
}

/// Deutsch bei deutscher Windows-Oberfläche, sonst Englisch.
fn lang() -> &'static Lang {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // Primärsprache in den unteren 10 Bit; 0x07 = Deutsch.
    if unsafe { GetUserDefaultUILanguage() } & 0x3ff == 0x07 { &DE } else { &EN }
}

struct State {
    lang: &'static Lang,
    open: Cell<Option<Open>>,
}

type TaskDialogIndirect = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// Zeigt das Über-Fenster (modal zum Hauptfenster). Ok: was danach zu öffnen ist.
pub fn show(owner: HWND) -> Result<Option<Open>, String> {
    let f = unsafe {
        let lib = LoadLibraryExW(w!("comctl32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| e.message())?;
        GetProcAddress(lib, s!("TaskDialogIndirect")).ok_or("Aufgabendialog nicht verfügbar")?
    };
    let f: TaskDialogIndirect = unsafe { std::mem::transmute(f) };
    let state = State { lang: lang(), open: Cell::new(None) };
    let l = state.lang;
    // Checkout unter Windows kann CRLF liefern.
    let ueber = UEBER.replace('\r', "");
    let md = ueber.split("\n---\n").nth(l.part).unwrap_or(&ueber);
    let (main, more) = md.split_once(l.split).map_or((md, String::new()), |(a, b)| (a, format!("{}{b}", l.split)));
    let title = HSTRING::from(l.title);
    let text = HSTRING::from(plain(main, l));
    let expanded = HSTRING::from(plain(&more, l));
    let (more_label, less_label) = (HSTRING::from(l.more), HSTRING::from(l.less));
    let cfg = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ENABLE_HYPERLINKS | TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_CLOSE_BUTTON,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        pszExpandedInformation: if expanded.is_empty() { PCWSTR::null() } else { PCWSTR(expanded.as_ptr()) },
        pszCollapsedControlText: PCWSTR(more_label.as_ptr()),
        pszExpandedControlText: PCWSTR(less_label.as_ptr()),
        pfCallback: Some(callback),
        lpCallbackData: &state as *const State as isize,
        cxWidth: 300,
        ..Default::default()
    };
    unsafe { f(&cfg, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) }.ok().map_err(|e| e.message())?;
    Ok(state.open.get())
}

unsafe extern "system" fn callback(hwnd: HWND, msg: u32, _wp: WPARAM, lp: LPARAM, data: isize) -> HRESULT {
    if msg as i32 != TDN_HYPERLINK_CLICKED.0 {
        return S_OK;
    }
    // SAFETY: `data` zeigt auf `State` in `show`, das während des Dialogs lebt.
    let state = unsafe { &*(data as *const State) };
    let href = unsafe { PCWSTR(lp.0 as *const u16).to_string() }.unwrap_or_default();
    match href.as_str() {
        "mail" => {
            crate::actions::copy_text(hwnd, EMAIL);
            let title = HSTRING::from(format!("{} – {}", state.lang.title, state.lang.copied));
            let _ = unsafe { SetWindowTextW(hwnd, &title) };
        }
        "notices" => {
            state.open.set(Some(Open::Notices));
            unsafe { SendMessageW(hwnd, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(IDCLOSE.0 as usize)), None) };
        }
        _ => {}
    }
    S_OK
}
