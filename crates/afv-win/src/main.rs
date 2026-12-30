//! AllroundFileViewer für Windows: natives Fenster, GPU-Darstellung, kein WebView.
#![windows_subsystem = "windows"]

mod about;
mod actions;
mod app;
mod cadhelper;
mod cleandlg;
mod cleanup;
mod convert;
mod usage;
mod decode;
mod dialog;
mod dlgwin;
mod eventdlg;
mod tip;
mod explorer;
mod frame;
mod gpu;
mod icons;
mod imgedit;
mod instance;
mod media;
mod menu;
mod model;
mod ocr;
mod paged;
mod paste;
mod preview;
mod props;
mod setup;
mod shell;
mod textdoc;
mod timing;
mod update;
mod updatedlg;
mod watch;

use afv_core::tr;
use std::cell::RefCell;
use std::path::PathBuf;

use afv_core::state::{Position, StateStore};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR};

use app::App;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Nachrichten, die während einer laufenden Behandlung ankamen (Wiedereintritt).
    static DEFERRED: RefCell<Vec<(u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
}

fn main() {
    // Aufruf mit Administratorrechten: vor allem anderen, liest und startet sonst nichts.
    if let Some(code) = cleanup::elevated_main() {
        std::process::exit(code);
    }
    timing::start();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok();
    }
    // Nicht bei Setup-Aufrufen: `--install` übernimmt die Einstellungen erst, wenn alles kopiert ist.
    if !std::env::args_os().nth(1).is_some_and(|a| a.to_string_lossy().starts_with("--")) {
        setup::take_settings();
    }
    gpu::theme::set_light(setup::light_theme());
    setup::apply_language();
    // --install, --register, --uninstall
    if let Some(code) = setup::handle_args() {
        std::process::exit(code);
    }
    usage::start();
    // Fehlgeschlagene Installation aus dem Startfenster: Startfenster mit Hinweis.
    let setup_error = std::env::args_os().nth(1).is_some_and(|a| a == "--setup-fehler");
    let arg = std::env::args_os()
        .nth(1)
        .filter(|_| !setup_error)
        .map(PathBuf::from)
        .map(|p| std::path::absolute(&p).unwrap_or(p));
    // Läuft schon ein Fenster, übernimmt es die Datei (Doppelklick im Explorer). Ohne Datei
    // (Startmenü, Strg+N) öffnet sich ein weiteres Fenster.
    if arg.is_some() && instance::forward_to_running(arg.as_deref()) {
        return;
    }
    let store = StateStore::open(&shell::data_dir());
    // Ohne Datei: Startfenster (die zuletzt geöffnete Datei bietet es als Knopf an).
    let start: Option<Position> = arg.map(|p| match store.current() {
        // Dieselbe Datei wie zuletzt: dort weitermachen, wo sie verlassen wurde.
        Some(c) if shell::same_file(&c.path, &p) => c.clone(),
        _ => Position::new(p),
    });

    // Dekodierung startet vor dem Fensteraufbau.
    let (tx, rx) = std::sync::mpsc::channel();
    let sink = decode::Sink::new(tx);
    let images = decode::start_image_workers(2, sink.clone());
    let pdf = paged::start_doc_thread(shell::exe_dir(), sink.clone());
    let screen = unsafe { (GetSystemMetrics(SM_CXSCREEN).max(640) as u32, GetSystemMetrics(SM_CYSCREEN).max(480) as u32) };
    let mut app = App::new(rx, sink, images, pdf, store, screen);
    if let Some(start) = start.filter(|_| !setup_error) {
        app.open(start.path.clone(), Some(start));
    }
    APP.with(|a| *a.borrow_mut() = Some(app));

    let Some(hwnd) = create_window(screen) else {
        drop_app();
        return;
    };
    theme_frame(hwnd);
    with_app(|a| a.attach(hwnd));
    // Nach attach: der Hinweis braucht das Fenster für seinen Zeitgeber.
    if let Some(e) = setup_error.then(afv_core::take_setup_error).flatten() {
        with_app(|a| a.toast_error(tr!("Installation fehlgeschlagen: {e}", "Installation failed: {e}")));
    }
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    with_app(|a| a.check_update());
    // Reste einer Installation bis 1.9.4, die beim Update noch gesperrt waren oder nach einem Abbruch blieben.
    if update::installed() {
        std::thread::spawn(setup::finish_take_over);
    }
    run(hwnd);
    usage::add_runtime();
    let install = with_app(|a| {
        a.shutdown();
        a.install_on_exit.take()
    })
    .flatten();
    drop_app();
    // Beim Beenden bestätigtes Update: erst jetzt (die Exe ist frei), ohne Neustart.
    if let Some(exe) = install {
        let _ = update::run_installer(&exe, false);
    }
}

/// App abbauen, solange ihre Threads noch laufen. Bliebe sie im Thread-Local, liefe ihr Drop erst
/// beim Prozessende, wenn Windows die übrigen Threads schon beendet hat: das Warten auf den
/// Schreib-Thread der Position bräche dann mit einem Absturz ab (c0000409).
fn drop_app() {
    let app = APP.with(|a| a.borrow_mut().take());
    drop(app);
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn create_window(screen: (u32, u32)) -> Option<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let name = HSTRING::from(afv_core::PRODUCT_NAME);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).ok()?,
            // Icon-Ressource 1 aus assets/app.rc
            hIcon: LoadIconW(Some(hinst.into()), PCWSTR(1 as *const u16)).unwrap_or_default(),
            lpszClassName: PCWSTR(name.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&class);
        // In die Arbeitsfläche einpassen: Bei hoher Skalierung ragte das Fenster sonst unter die Taskleiste.
        let mut area = RECT { left: 0, top: 0, right: screen.0 as i32, bottom: screen.1 as i32 };
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&mut area as *mut RECT).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        let (w, h) = (((screen.0 as f32 * 0.8) as i32).min(aw), ((screen.1 as f32 * 0.85) as i32).min(ah));
        let (x, y) = (area.left + (aw - w) / 2, area.top + (ah - h) / 2);
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            &name,
            &name,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .ok()
    }
}

/// Titelleiste in den Farben von BG und TEXT, dunkel oder hell (Windows 11; ältere Systeme ignorieren das).
pub(crate) fn theme_frame(hwnd: HWND) {
    use windows::Win32::Graphics::Dwm::*;
    let set = |attr: DWMWINDOWATTRIBUTE, v: u32| unsafe {
        let _ = DwmSetWindowAttribute(hwnd, attr, (&v as *const u32).cast(), 4);
    };
    let light = gpu::theme::is_light();
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!light));
    // COLORREF ist 0x00BBGGRR.
    set(DWMWA_CAPTION_COLOR, if light { 0x00ff_ffff } else { 0x0022_0d08 });
    set(DWMWA_TEXT_COLOR, if light { 0x0030_140d } else { 0x00ff_f1ee });
}

/// Nachrichtenschleife: wartet, wenn nichts zu tun ist; zeichnet im VSync-Takt, solange sich etwas bewegt.
fn run(hwnd: HWND) {
    let mut msg = MSG::default();
    loop {
        let quit = with_app(|a| {
            run_deferred(a);
            a.drain();
            a.frame();
            std::mem::take(&mut a.quit)
        })
        .unwrap_or(false);
        if let Some(on) = with_app(|a| a.own_caption()) {
            frame::set(hwnd, on);
        }
        if quit {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        let busy = with_app(|a| a.needs_frame()).unwrap_or(false);
        unsafe {
            if !busy {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn run_deferred(app: &mut App) {
    let pending = DEFERRED.with(|d| std::mem::take(&mut *d.borrow_mut()));
    for (msg, wp, lp) in pending {
        app.handle(msg, wp, lp);
    }
}

/// Mindestgröße 480 × 360 bei 100 %, darunter passt der Programmname nicht mehr; nie größer als die
/// Arbeitsfläche des Bildschirms.
fn min_size(hwnd: HWND, m: &mut MINMAXINFO) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) as i32;
        let (mut w, mut h) = (480 * dpi / 96, 360 * dpi / 96);
        if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            w = w.min(mi.rcWork.right - mi.rcWork.left);
            h = h.min(mi.rcWork.bottom - mi.rcWork.top);
        }
        m.ptMinTrackSize = windows::Win32::Foundation::POINT { x: w, y: h };
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_GETMINMAXINFO => {
            min_size(hwnd, unsafe { &mut *(lp.0 as *mut MINMAXINFO) });
            return LRESULT(0);
        }
        // Eingabefeld der Dateiinformationen dunkel (auch während die App beschäftigt ist).
        WM_CTLCOLOREDIT => return app::edit_colors(wp),
        _ => {}
    }
    if let Some(r) = frame::handle(hwnd, msg, wp, lp) {
        return r;
    }
    let handled = APP.with(|a| match a.try_borrow_mut() {
        Ok(mut g) => g.as_mut().and_then(|app| app.handle(msg, wp, lp)),
        Err(_) => {
            // Wiedereintritt (z. B. WM_SIZE aus SetWindowPos): später nachholen.
            // WM_DPICHANGED nicht: sein LPARAM zeigt auf einen Puffer, der danach ungültig ist.
            if matches!(msg, WM_SIZE | WM_PAINT | app::WM_PREVIEW) {
                DEFERRED.with(|d| d.borrow_mut().push((msg, wp, lp)));
            }
            None
        }
    });
    match handled {
        Some(r) => r,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
