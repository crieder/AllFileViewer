//! Gemeinsamer Rahmen der eigenen Dialoge („Update bereit“, „Defekte Einträge bereinigen“): Fenster ohne
//! Windows-Titelleiste, Kopfband mit Logo zum Ziehen, Schließknopf und Knöpfe der Fußleiste.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use crate::gpu::theme::*;
use crate::gpu::{Face, Font, Gpu, Rgb, accent_ink, hex, mix, rect};

/// Übliche Breite, Kopfband, seitlicher Rand und Fußleiste bei 96 dpi.
pub const W: f32 = 520.0;
pub const HEAD: f32 = 104.0;
pub const SIDE: f32 = 24.0;
pub const FOOT: f32 = 64.0;

thread_local! {
    /// Kopfband (Ziehen) und Schließknopf in Client-Pixeln, für WM_NCHITTEST.
    static HIT: Cell<(i32, RECT)> = const { Cell::new((0, RECT { left: 0, top: 0, right: 0, bottom: 0 })) };
    /// Fenster per Alt+F4 oder Systemmenü geschlossen.
    static CLOSED: Cell<bool> = const { Cell::new(false) };
    /// Windows verlangt neu zu zeichnen.
    static PAINT: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => {
            let mut p = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
            }
            let (head, close) = HIT.with(Cell::get);
            let in_close = p.x >= close.left && p.x < close.right && p.y >= close.top && p.y < close.bottom;
            LRESULT(if p.y < head && !in_close { HTCAPTION as isize } else { HTCLIENT as isize })
        }
        WM_CLOSE => {
            CLOSED.with(|c| c.set(true));
            LRESULT(0)
        }
        WM_PAINT => {
            PAINT.with(|c| c.set(true));
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("AFVDialog"),
            ..Default::default()
        };
        RegisterClassExW(&class);
    });
}

/// Alt+F4 oder Systemmenü seit dem letzten Aufruf?
pub fn take_closed() -> bool {
    CLOSED.with(|c| c.replace(false))
}

/// Verlangt Windows neu zu zeichnen?
pub fn take_paint() -> bool {
    PAINT.with(|c| c.replace(false))
}

/// Skalierung des Fensters (1 = 96 dpi).
pub fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0
}

/// Dialogfenster; beim Fallenlassen schließt es und gibt das Hauptfenster frei.
pub struct Frame {
    pub hwnd: HWND,
    owner: HWND,
    owner_on: bool,
    /// Skalierung (1 = 96 dpi).
    pub u: f32,
    /// Breite bei 96 dpi.
    pub w: f32,
}

impl Frame {
    /// Fenster anlegen, noch unsichtbar. None = es ging nicht.
    pub fn new(owner: HWND) -> Option<(Frame, Gpu)> {
        register();
        take_closed();
        let u = scale(owner);
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("AFVDialog"),
                &HSTRING::from(afv_core::PRODUCT_NAME),
                WS_POPUP | WS_SYSMENU,
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )
            .ok()?
        };
        unsafe {
            let round: u32 = 2;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&round as *const u32).cast(), 4);
            let line: u32 = line_colorref();
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&line as *const u32).cast(), 4);
        }
        let frame = Frame { hwnd, owner, owner_on: unsafe { IsWindowEnabled(owner) }.as_bool(), u, w: W };
        let gpu = Gpu::for_window(None, hwnd, 1, 1).ok()?;
        Some((frame, gpu))
    }

    /// Arbeitsbereich des Bildschirms.
    pub fn work_area(&self) -> RECT {
        unsafe {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(self.owner, MONITOR_DEFAULTTONEAREST), &mut mi);
            mi.rcWork
        }
    }

    /// Mit der Höhe `h` (Pixel) mittig über dem Programmfenster zeigen und das Hauptfenster sperren.
    pub fn show(&self, gpu: &mut Gpu, h: f32) {
        let (wi, hi, wa) = ((self.w * self.u).ceil() as i32, h.ceil() as i32, self.work_area());
        self.set_hit();
        let _ = gpu.resize(wi as u32, hi as u32);
        unsafe {
            let mut or = RECT::default();
            let _ = GetWindowRect(self.owner, &mut or);
            let base = if IsWindowVisible(self.owner).as_bool() && !IsIconic(self.owner).as_bool() { or } else { wa };
            let x = (base.left + (base.right - base.left - wi) / 2).clamp(wa.left, (wa.right - wi).max(wa.left));
            let y = (base.top + (base.bottom - base.top - hi) / 2).clamp(wa.top, (wa.bottom - hi).max(wa.top));
            let _ = EnableWindow(self.owner, false);
            let _ = SetWindowPos(self.hwnd, None, x, y, wi, hi, SWP_NOZORDER | SWP_SHOWWINDOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    fn set_hit(&self) {
        let (cx, cy, cs) = close_rect(self.w, self.u);
        HIT.with(|c| c.set(((HEAD * self.u) as i32, RECT { left: cx as i32, top: cy as i32, right: (cx + cs) as i32, bottom: (cy + cs) as i32 })));
    }

    /// Neue Größe; Mitte und Oberkante bleiben stehen, solange Platz ist.
    pub fn grow(&self, gpu: &mut Gpu, h: f32) {
        let (wi, hi, wa) = ((self.w * self.u).ceil() as i32, h.ceil() as i32, self.work_area());
        self.set_hit();
        unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut r);
            let _ = gpu.resize(wi as u32, hi as u32);
            let x = (r.left + (r.right - r.left - wi) / 2).clamp(wa.left, (wa.right - wi).max(wa.left));
            let y = r.top.min(wa.bottom - hi).max(wa.top);
            let _ = SetWindowPos(self.hwnd, None, x, y, wi, hi, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            let _ = EnableWindow(self.owner, self.owner_on);
            let _ = DestroyWindow(self.hwnd);
            if IsWindowVisible(self.owner).as_bool() {
                let _ = SetForegroundWindow(self.owner);
            }
        }
    }
}

/// Lage des Schließknopfs: links, oben, Kantenlänge.
pub fn close_rect(w: f32, u: f32) -> (f32, f32, f32) {
    ((w - 40.0) * u, 8.0 * u, 32.0 * u)
}

/// Kopfband mit Verlauf, Logo, Titel, Satz darunter und Schließknopf (`held` = gedrückt 0 … 1).
pub fn draw_head(g: &mut Gpu, w: f32, u: f32, title: &str, sub: &str, hot: bool, held: f32) {
    let ww = w * u;
    g.vgradient(rect(0.0, 0.0, ww, HEAD * u), &[(0.0, hex(0x18215a), 1.0), (1.0, hex(0x080d22), 1.0)]);
    g.logo(52.0 * u, 52.0 * u, 56.0 / 232.0 * u, 1.0, true);
    g.label(title, rect(96.0 * u, 27.0 * u, ww - 150.0 * u, 28.0 * u), hex(0xeef1ff), 1.0, Font::new(20.0 * u).bold());
    // Lange Sätze etwas kleiner, damit sie ganz dastehen.
    let small = [14.0, 13.0].map(|s| Font::new(s * u));
    let font = if g.measure(sub, small[0], 0.0).0 > ww - 120.0 * u { small[1] } else { small[0] };
    g.label(sub, rect(96.0 * u, 57.0 * u, ww - 116.0 * u, 20.0 * u), hex(0xa9b0d6), 1.0, font);
    let (cx, cy, cs) = close_rect(w, u);
    if hot {
        g.round(rect(cx, cy, cs, cs), 4.0 * u, hex(0x2a2f4a), 1.0);
    }
    g.press(rect(cx, cy, cs, cs), 4.0 * u, Face::Plain, held, u);
    g.label("\u{E8BB}", rect(cx, cy, cs, cs), hex(0xa9b0d6), 1.0, Font::new(10.0 * u).icons().center());
}

/// Fläche der Fußleiste ab `top`.
pub fn draw_foot(g: &Gpu, w: f32, u: f32, top: f32, h: f32) {
    g.fill(rect(0.0, top, w * u, h - top), SURFACE(), 1.0);
    g.fill(rect(0.0, top, w * u, u), LINE(), 1.0);
}

/// Aussehen eines Knopfs der Fußleiste.
#[derive(Clone, Copy, Default)]
pub struct Look {
    /// Hauptknopf in der Akzentfarbe.
    pub main: bool,
    pub hot: bool,
    /// Gedrückt, 0 … 1.
    pub held: f32,
    pub focus: bool,
    pub off: bool,
}

/// Breite eines Knopfs für den Text.
pub fn button_w(g: &mut Gpu, u: f32, text: &str, main: bool) -> f32 {
    let f = Font::new(14.0 * u);
    (g.measure(text, if main { f.bold() } else { f }, 0.0).0 + 32.0 * u).max(120.0 * u)
}

/// Knopf zeichnen; `icon` steht links vom Text (originales Schild von Windows).
pub fn draw_button(g: &mut Gpu, u: f32, r: D2D_RECT_F, text: &str, look: Look, icon: Option<&crate::gpu::Bitmap>) {
    let (rad, alpha) = (4.0 * u, if look.off { 0.45 } else { 1.0 });
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let font = Font::new(14.0 * u);
    if look.main {
        g.round(r, rad, if look.hot && !look.off { mix(ACCENT(), Rgb(1.0, 1.0, 1.0), 0.08) } else { ACCENT() }, alpha);
        g.press(r, rad, Face::Accent, look.held, u);
    } else {
        if look.hot && !look.off {
            g.round(r, rad, HOVER(), 1.0);
        }
        g.press(r, rad, Face::Neutral, look.held, u);
        g.round_line(rect(r.left + 0.5 * u, r.top + 0.5 * u, w - u, h - u), rad, LINE(), alpha, u);
    }
    let (ink, font) = if look.main { (accent_ink(look.held), font.bold()) } else { (TEXT(), font) };
    match icon {
        Some(b) => {
            let tw = g.measure(text, font, 0.0).0;
            let x = (r.left + (w - tw - 24.0 * u) / 2.0).round();
            g.draw(b, rect(x, (r.top + (h - 16.0 * u) / 2.0).round(), 16.0 * u, 16.0 * u), None, true);
            g.label(text, rect(x + 24.0 * u, r.top, tw + 2.0 * u, h), ink, alpha, font);
        }
        None => g.label(text, r, ink, alpha, font.center()),
    }
    if look.focus {
        focus_ring(g, u, r);
    }
}

/// Fokusrahmen mit 2 px Abstand um ein Element.
pub fn focus_ring(g: &Gpu, u: f32, r: D2D_RECT_F) {
    g.round_line(rect(r.left - 3.0 * u, r.top - 3.0 * u, r.right - r.left + 6.0 * u, r.bottom - r.top + 6.0 * u), 6.0 * u, ACCENT(), 1.0, 2.0 * u);
}

/// Schildsymbol von Windows in `px` Pixeln für Aktionen mit Administratorrechten.
pub fn shield(g: &Gpu, px: i32) -> Option<crate::gpu::Bitmap> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::Shell::{SHGSI_ICONLOCATION, SHGetStockIconInfo, SHSTOCKICONINFO, SIID_SHIELD};
    unsafe {
        let mut info = SHSTOCKICONINFO { cbSize: size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
        SHGetStockIconInfo(SIID_SHIELD, SHGSI_ICONLOCATION, &mut info).ok()?;
        let mut icon = [HICON::default()];
        if PrivateExtractIconsW(&info.szPath, info.iIcon, px, px, Some(&mut icon), None, 0) == 0 || icon[0].is_invalid() {
            return None;
        }
        // In ein leeres 32-Bit-Bild zeichnen: Das Symbol hat einen Alphakanal, er bleibt dabei erhalten.
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: px, biHeight: -px, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let dc = CreateCompatibleDC(None);
        let dib = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0);
        let bmp = dib.ok().and_then(|dib| {
            let old = SelectObject(dc, dib.into());
            let drawn = DrawIconEx(dc, 0, 0, icon[0], px, px, 0, None, DI_NORMAL).is_ok();
            let _ = GdiFlush();
            let data = std::slice::from_raw_parts(bits.cast::<u8>(), (px * px * 4) as usize);
            let bmp = if drawn { g.bitmap(px as u32, px as u32, data).ok() } else { None };
            SelectObject(dc, old);
            let _ = DeleteObject(dib.into());
            bmp
        });
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(icon[0]);
        bmp
    }
}
