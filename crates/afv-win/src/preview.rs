//! Windows-Vorschauhandler (Office, Outlook, …) in einem Kindfenster, wie im Vorschaufenster des
//! Explorers. Die Handler laufen in eigenen Prozessen (prevhost.exe bzw. vom Hersteller); Tasten,
//! die dem Viewer gehören (ESC, Blättern, F11 …), reicht der Handler über `IPreviewHandlerFrame`
//! an das Hauptfenster zurück.

use afv_core::lang::t;
use afv_core::tr;
use std::path::Path;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CoCreateInstance, IBindCtx, IStream, STGM_READ, STGM_SHARE_DENY_NONE};
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VIRTUAL_KEY, VK_BACK, VK_DELETE, VK_ESCAPE, VK_F11, VK_LEFT, VK_RETURN, VK_RIGHT};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
use windows::Win32::UI::Shell::{
    ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR_SHELLEXTENSION, AssocQueryStringW, IInitializeWithItem, IPreviewHandler, IPreviewHandlerFrame,
    IPreviewHandlerFrame_Impl, IShellItem, PREVIEWHANDLERFRAMEINFO, SHCreateItemFromParsingName, SHCreateStreamOnFileEx,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ACCEL, CreateAcceleratorTableW, CreateWindowExW, DestroyAcceleratorTable, DestroyWindow, FVIRTKEY, HACCEL, IsChild, MSG, MoveWindow, PostMessageW,
    WINDOW_EX_STYLE, WM_KEYDOWN, WM_SYSKEYDOWN, WS_CHILD, WS_CLIPCHILDREN, WS_VISIBLE,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, implement, w};

/// Shell-Erweiterung „Vorschauhandler“.
const PREVIEW_HANDLER: PCWSTR = w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}");
/// Tasten, die auch bei Fokus in der Vorschau beim Viewer ankommen.
const KEYS: [VIRTUAL_KEY; 7] = [VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_DELETE, VK_F11, VK_RETURN, VK_BACK];

/// Ist für die Endung ein Vorschauhandler registriert?
fn handler_for(path: &Path) -> Option<GUID> {
    let ext = HSTRING::from(format!(".{}", path.extension()?.to_string_lossy()));
    let mut buf = [0u16; 64];
    let mut len = buf.len() as u32;
    unsafe { AssocQueryStringW(ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR_SHELLEXTENSION, &ext, PREVIEW_HANDLER, Some(PWSTR(buf.as_mut_ptr())), &mut len) }
        .ok()
        .ok()?;
    let s = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]);
    GUID::try_from(s.trim_matches(['{', '}'])).ok()
}

/// Gibt es für die Endung (ohne Punkt) eine Windows-Vorschau?
pub fn has_handler(ext: &str) -> bool {
    handler_for(Path::new(&format!("a.{ext}"))).is_some()
}

/// Rahmen für den Handler: liefert die Tastentabelle und nimmt deren Tasten entgegen.
/// Fenster und Tabelle als Zahl, weil COM-Objekte Send + Sync sein müssen (Handles sind Zeiger).
#[implement(IPreviewHandlerFrame)]
struct Frame {
    main: isize,
    accel: isize,
}

impl IPreviewHandlerFrame_Impl for Frame_Impl {
    fn GetWindowContext(&self) -> windows::core::Result<PREVIEWHANDLERFRAMEINFO> {
        Ok(PREVIEWHANDLERFRAMEINFO { haccel: HACCEL(self.accel as *mut _), cAccelEntries: KEYS.len() as u32 })
    }

    fn TranslateAccelerator(&self, msg: *const MSG) -> windows::core::Result<()> {
        let m = unsafe { &*msg };
        if m.message == WM_KEYDOWN || m.message == WM_SYSKEYDOWN {
            unsafe {
                let main = HWND(self.main as *mut _);
                // ESC im Dokument führt nur aus dem Dokument heraus (zurück zum Viewer), beendet nicht.
                if m.wParam.0 as u16 != VK_ESCAPE.0 {
                    let _ = PostMessageW(Some(main), m.message, m.wParam, m.lParam);
                }
                let _ = SetFocus(Some(main));
            }
        }
        Ok(())
    }
}

pub struct PreviewHost {
    handler: IPreviewHandler,
    child: HWND,
    accel: HACCEL,
    rect: RECT,
    /// Änderungszeit der Datei beim Laden: Ist sie danach anders, zeigt der Host einen alten Stand.
    pub modified: Option<std::time::SystemTime>,
}

impl PreviewHost {
    /// Vorschau von `path` im Bereich `r` des Hauptfensters zeigen. Blockiert, bis der Handler
    /// die Datei geladen hat (bei Office beim ersten Mal etwa eine Sekunde).
    pub fn open(main: HWND, path: &Path, r: RECT) -> Result<PreviewHost, String> {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let clsid = handler_for(path).ok_or(t("Für diesen Dateityp ist keine Windows-Vorschau installiert.", "No Windows preview is installed for this file type."))?;
        let err = |e: windows::core::Error| tr!("Windows-Vorschau nicht möglich: {}", "Windows preview not possible: {}", e.message());
        unsafe {
            let focus = GetFocus();
            let handler: IPreviewHandler = CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER)
                .or_else(|_| CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER))
                .map_err(err)?;
            init(&handler, path).map_err(err)?;
            let child = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                Some(main),
                None,
                None,
                None,
            )
            .map_err(err)?;
            let table: Vec<ACCEL> = KEYS.iter().map(|k| ACCEL { fVirt: FVIRTKEY, key: k.0, cmd: k.0 }).collect();
            let accel = CreateAcceleratorTableW(&table).unwrap_or_default();
            let host = PreviewHost { handler, child, accel, rect: r, modified };
            if let Ok(site) = host.handler.cast::<IObjectWithSite>() {
                let frame: IPreviewHandlerFrame = Frame { main: main.0 as isize, accel: accel.0 as isize }.into();
                let _ = site.SetSite(&frame);
            }
            let local = RECT { left: 0, top: 0, right: r.right - r.left, bottom: r.bottom - r.top };
            host.handler.SetWindow(child, &local).map_err(err)?;
            host.handler.DoPreview().map_err(err)?;
            // Tastatur bleibt beim Viewer (auch in einem offenen Eingabefeld), bis in die Vorschau geklickt wird.
            let _ = SetFocus(Some(if IsChild(main, focus).as_bool() && !IsChild(child, focus).as_bool() { focus } else { main }));
            Ok(host)
        }
    }

    /// Ein- oder ausblenden (ausgeblendet bleibt die geladene Datei im Zwischenspeicher).
    pub fn show(&mut self, on: bool) {
        use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNA, ShowWindow};
        unsafe {
            let _ = ShowWindow(self.child, if on { SW_SHOWNA } else { SW_HIDE });
        }
        if on {
            // Beim Wiederzeigen sicher an die aktuelle Fläche anpassen.
            self.rect = RECT::default();
        }
    }

    /// Bereich ändern (Fenstergröße, Dateiinformationen, Filmstreifen).
    pub fn place(&mut self, r: RECT) {
        if r == self.rect {
            return;
        }
        self.rect = r;
        unsafe {
            let _ = MoveWindow(self.child, r.left, r.top, r.right - r.left, r.bottom - r.top, true);
            let local = RECT { left: 0, top: 0, right: r.right - r.left, bottom: r.bottom - r.top };
            let _ = self.handler.SetRect(&local);
        }
    }
}

impl Drop for PreviewHost {
    fn drop(&mut self) {
        unsafe {
            let _ = self.handler.Unload();
            if let Ok(site) = self.handler.cast::<IObjectWithSite>() {
                let _ = site.SetSite(None::<&IUnknown>);
            }
            let _ = DestroyWindow(self.child);
            if !self.accel.is_invalid() {
                let _ = DestroyAcceleratorTable(self.accel);
            }
        }
    }
}

/// Handler mit der Datei verbinden: Pfad, Datenstrom oder Shell-Element, je nachdem was er kann.
unsafe fn init(handler: &IPreviewHandler, path: &Path) -> windows::core::Result<()> {
    let p = HSTRING::from(path.as_os_str());
    unsafe {
        if let Ok(i) = handler.cast::<IInitializeWithFile>() {
            return i.Initialize(&p, STGM_READ.0);
        }
        if let Ok(i) = handler.cast::<IInitializeWithStream>() {
            let stream = SHCreateStreamOnFileEx(&p, (STGM_READ | STGM_SHARE_DENY_NONE).0, 0, false, None::<&IStream>)?;
            return i.Initialize(&stream, STGM_READ.0);
        }
        let item: IShellItem = SHCreateItemFromParsingName(&p, None::<&IBindCtx>)?;
        handler.cast::<IInitializeWithItem>()?.Initialize(&item, STGM_READ.0)
    }
}
