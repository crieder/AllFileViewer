//! Mouse-Over-Informationen: eigenes Fenster ohne Fokus (wie das Menü), damit sie auch über Eingabefeldern
//! und der Vorschau von Office-Dateien liegen. Erscheint nach kurzem Verweilen, beim Weiterwandern sofort.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::gpu::theme::*;
use crate::gpu::{Font, Gpu, hex, rect};

/// Zeitgeber im Fenster, dem die Mouse-Over-Informationen gehören.
pub const TIMER_TIP: usize = 90;
/// So lange verweilt die Maus, bis sie erscheinen.
const DELAY: Duration = Duration::from_millis(450);
/// Beim Weiterwandern innerhalb dieser Zeit erscheinen sie sofort.
const AGAIN: Duration = Duration::from_millis(400);
const FADE: Duration = Duration::from_millis(120);
/// Maße bei 96 dpi.
const MAX_W: f32 = 320.0;
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 10.0;
const GAP: f32 = 8.0;

/// Inhalt: Funktion, Tastenkürzel (`Strg+E`, deutsch) und Erklärung.
#[derive(Clone, PartialEq, Default)]
pub struct Tip {
    pub title: String,
    pub key: &'static str,
    pub text: String,
    /// Über statt unter dem Element (Symbolleiste, Statuszeile).
    pub above: bool,
}

impl Tip {
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Tip {
        Tip { title: title.into(), text: text.into(), ..Tip::default() }
    }

    pub fn key(self, key: &'static str) -> Tip {
        Tip { key, ..self }
    }

    pub fn above(self) -> Tip {
        Tip { above: true, ..self }
    }
}

/// Element (Fläche im Fenster) mit seiner Information.
pub type Target = ([f32; 4], Tip);

#[derive(Default)]
pub struct Tips {
    target: Option<Target>,
    since: Option<Instant>,
    /// Sichtbares Fenster und Beginn des Einblendens.
    shown: Option<(HWND, Gpu, Option<Instant>)>,
    hidden: Option<Instant>,
    /// Nach Klick oder Taste: dasselbe Element zeigt nichts mehr, bis die Maus es verlässt.
    quiet: Option<[f32; 4]>,
    /// Durch den Tastaturfokus gezeigt.
    keyed: bool,
    /// Dabei stand die Maus hier; Windows meldet beim Einblenden eine Bewegung, auch wenn sie ruht.
    rest: Option<POINT>,
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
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
            lpszClassName: w!("AFVTip"),
            ..Default::default()
        };
        RegisterClassExW(&class);
    });
}

fn timer(owner: HWND, ms: u32) {
    unsafe {
        SetTimer(Some(owner), TIMER_TIP, ms, None);
    }
}

fn cursor() -> Option<POINT> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.is_ok().then_some(p)
}

impl Tips {
    /// Element unter der Maus (None = keines). Aufrufen bei jeder Mausbewegung.
    pub fn over(&mut self, owner: HWND, d3d: Option<&ID3D11Device>, target: Option<Target>) {
        if self.keyed && self.rest.is_some() && self.rest == cursor() {
            return;
        }
        let at = target.as_ref().map(|t| t.0);
        if self.quiet.is_some() && self.quiet != at {
            self.quiet = None;
        }
        if target == self.target || self.quiet.is_some() {
            return;
        }
        let wander = self.shown.is_some() || self.hidden.is_some_and(|t| t.elapsed() < AGAIN);
        self.close(owner);
        self.target = target;
        if self.target.is_none() {
            return;
        }
        // Damit `WM_MOUSELEAVE` kommt; bei gefangener Maus (Menü) oder über einem Eingabefeld käme es sofort.
        let direct = || cursor().is_some_and(|p| unsafe { WindowFromPoint(p) } == owner);
        if unsafe { GetCapture() } != owner && direct() {
            let mut e = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: owner, dwHoverTime: 0 };
            unsafe {
                let _ = TrackMouseEvent(&mut e);
            }
        }
        if wander {
            self.show(owner, d3d);
        } else {
            self.since = Some(Instant::now());
            timer(owner, DELAY.as_millis() as u32);
        }
    }

    /// Mit der Tastatur gewähltes Element: sofort zeigen.
    pub fn focus(&mut self, owner: HWND, d3d: Option<&ID3D11Device>, target: Option<Target>) {
        self.close(owner);
        self.quiet = None;
        self.target = target;
        self.show(owner, d3d);
        (self.keyed, self.rest) = (self.shown.is_some(), cursor());
    }

    /// Klick, Taste oder Rollen: ausblenden, bis die Maus das Element verlässt. true = eine durch den
    /// Tastaturfokus gezeigte war zu sehen.
    pub fn dismiss(&mut self, owner: HWND) -> bool {
        let seen = self.shown.is_some() && self.keyed;
        self.quiet = self.target.as_ref().map(|t| t.0).or(self.quiet);
        self.close(owner);
        self.hidden = None;
        seen
    }

    /// Nachricht eines Fensters mit eigener Schleife (Menü, Dialog); `target` = Element unter der Maus.
    /// true = erledigt, die Schleife macht nichts weiter damit.
    pub fn message(&mut self, owner: HWND, d3d: &ID3D11Device, msg: &MSG, target: impl FnOnce() -> Option<Target>) -> bool {
        match msg.message {
            WM_MOUSEMOVE if msg.hwnd == owner => self.over(owner, Some(d3d), target()),
            WM_MOUSELEAVE if msg.hwnd == owner => self.over(owner, Some(d3d), None),
            WM_NCMOUSEMOVE => self.over(owner, Some(d3d), None),
            WM_TIMER if msg.hwnd == owner && msg.wParam.0 == TIMER_TIP => {
                self.tick(owner, Some(d3d));
                return true;
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL => {
                self.dismiss(owner);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => return self.dismiss(owner) && msg.wParam.0 == VK_ESCAPE.0 as usize,
            _ => {}
        }
        false
    }

    fn close(&mut self, owner: HWND) {
        unsafe {
            let _ = KillTimer(Some(owner), TIMER_TIP);
        }
        self.target = None;
        (self.since, self.keyed) = (None, false);
        if let Some((hwnd, gpu, _)) = self.shown.take() {
            drop(gpu);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            self.hidden = Some(Instant::now());
        }
    }

    /// Zeitgeber `TIMER_TIP` des Fensters.
    pub fn tick(&mut self, owner: HWND, d3d: Option<&ID3D11Device>) {
        if let Some((hwnd, _, start)) = &mut self.shown {
            let k = start.map_or(1.0, |s| (s.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.0));
            unsafe {
                let _ = SetLayeredWindowAttributes(*hwnd, COLORREF(0), (k * 255.0) as u8, LWA_ALPHA);
            }
            if k >= 1.0 {
                *start = None;
                unsafe {
                    let _ = KillTimer(Some(owner), TIMER_TIP);
                }
            }
        } else if self.since.is_some_and(|s| s.elapsed() + Duration::from_millis(20) >= DELAY) {
            self.show(owner, d3d);
        }
    }

    fn show(&mut self, owner: HWND, d3d: Option<&ID3D11Device>) {
        self.since = None;
        let Some((r, tip)) = self.target.as_ref() else { return };
        register();
        let u = crate::dlgwin::scale(owner);
        // WS_EX_TRANSPARENT: Klicks gehen an das Element darunter.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
                w!("AFVTip"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )
        };
        let Ok(hwnd) = hwnd else { return };
        let Ok(mut g) = Gpu::for_window(d3d.cloned(), hwnd, 1, 1) else {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        };
        let (title, text, cap) = (Font::new(13.0 * u).bold(), Font::new(12.5 * u).wrap(), Font::new(11.0 * u));
        let key = afv_core::keys::label(tip.key);
        let inner = (MAX_W - 2.0 * PAD_X) * u;
        let kw = if key.is_empty() { 0.0 } else { g.measure(&key, cap, 0.0).0 + 12.0 * u };
        let kgap = if key.is_empty() { 0.0 } else { kw + 12.0 * u };
        // Lange Überschrift (Dateiname) bricht um.
        let head = title.wrap();
        let tw = g.measure(&tip.title, title, 0.0).0.min(inner - kgap);
        let th = g.measure(&tip.title, head, inner - kgap).1.max(18.0 * u);
        let line = g.measure(&tip.text, Font { wrap: false, ..text }, 0.0).0;
        let cw = (tw + kgap).max(line.min(inner)).ceil();
        let bh = if tip.text.is_empty() { 0.0 } else { g.measure(&tip.text, text, cw).1 + 3.0 * u };
        let (w, h) = ((cw + 2.0 * PAD_X * u).ceil(), (th + bh + 2.0 * PAD_Y * u + 2.0 * u).ceil());

        // Unter dem Element, sonst darüber; immer ganz auf dem Bildschirm.
        let (mut a, mut b) = (POINT { x: r[0] as i32, y: r[1] as i32 }, POINT { x: (r[0] + r[2]) as i32, y: (r[1] + r[3]) as i32 });
        unsafe {
            let _ = ClientToScreen(owner, &mut a);
            let _ = ClientToScreen(owner, &mut b);
        }
        let area: RECT = crate::menu::work_area((a.x + b.x) / 2, (a.y + b.y) / 2);
        let (wi, hi, gap) = (w as i32, h as i32, (GAP * u) as i32);
        let (up, down) = (a.y - gap - hi, b.y + gap);
        let y = if tip.above && up >= area.top || down + hi > area.bottom { up } else { down };
        // Breite Elemente (Zeilen): am linken Rand ausrichten, Knöpfe mittig.
        let x = if b.x - a.x > wi { a.x } else { (a.x + b.x - wi) / 2 };
        let (x, y) = (x.clamp(area.left, (area.right - wi).max(area.left)), y.clamp(area.top, (area.bottom - hi).max(area.top)));

        let fade = crate::gpu::animations();
        unsafe {
            let round: u32 = 2;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&round as *const u32).cast(), 4);
            // COLORREF 0x00BBGGRR: #5a6394 bzw. #b9bfd8.
            let line: u32 = if is_light() { 0x00d8_bfb9 } else { 0x0094_635a };
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&line as *const u32).cast(), 4);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), if fade { 0 } else { 255 }, LWA_ALPHA);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, wi, hi, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        let _ = g.resize(wi as u32, hi as u32);
        g.begin(TIP());
        // Wie im Menü selbst gezeichnet: Windows 10 kennt den Rahmen des Systems nicht.
        let line = if is_light() { hex(0xb9bfd8) } else { hex(0x5a6394) };
        g.outline(rect(0.5, 0.5, w - 1.0, h - 1.0), line, 1.0);
        // Farben der sechs Lamellen des Logos.
        let colors = [0xff9a3c, 0xffd23f, 0x3ddc84, 0x22c3e6, 0x9a86ff, 0xf266c8];
        g.hgradient(rect(0.0, 0.0, w, 2.0 * u), &colors);
        let (px, py) = (PAD_X * u, PAD_Y * u + 2.0 * u);
        g.label(&tip.title, rect(px, py, cw - kgap + 1.0, th + u), TEXT(), 1.0, head);
        if !key.is_empty() {
            let k = rect(w - px - kw, py, kw, 18.0 * u);
            g.round(k, 4.0 * u, HOVER(), 1.0);
            g.round_line(k, 4.0 * u, line, 1.0, u);
            g.label(&key, k, TEXT(), 1.0, cap.center());
        }
        g.label(&tip.text, rect(px, py + th + 3.0 * u, cw + 1.0, bh), TEXT(), 1.0, text);
        let _ = g.end();
        if fade {
            timer(owner, 15);
        }
        self.shown = Some((hwnd, g, fade.then(Instant::now)));
    }
}

impl Drop for Tips {
    fn drop(&mut self) {
        if let Some((hwnd, gpu, _)) = self.shown.take() {
            drop(gpu);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}
