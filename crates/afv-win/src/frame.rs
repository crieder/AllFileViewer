//! Startfenster ohne Titelleiste: das Logo reicht bis an den oberen Rand, AFV zeichnet Titel und
//! die drei Fensterknöpfe selbst (wie Windows 11). Mit geöffneter Datei gilt wieder die normale
//! Titelleiste.
//!
//! Die Nachrichten hier laufen vor der App (ohne deren Borrow), weil SetWindowPos sie synchron schickt;
//! umgeschaltet wird aus der Nachrichtenschleife, außerhalb des Borrows.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;

static ON: AtomicBool = AtomicBool::new(false);
/// Knopf unter der Maus bzw. gedrückt: 0 keiner, sonst HTMINBUTTON/HTMAXBUTTON/HTCLOSE.
static HOVER: AtomicU8 = AtomicU8::new(0);
static PRESSED: AtomicU8 = AtomicU8::new(0);

/// Höhe der Titelzeile und Breite eines Knopfs bei 96 dpi.
pub const CAPTION: f32 = 32.0;
pub const BUTTON: f32 = 46.0;

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn hover() -> u32 {
    HOVER.load(Ordering::Relaxed) as u32
}

/// Gedrückt gehaltener Knopf (die Maus steht noch darauf).
pub fn pressed() -> u32 {
    let b = PRESSED.load(Ordering::Relaxed) as u32;
    if b == hover() { b } else { 0 }
}

/// Eigene Titelzeile ein- oder ausschalten (Fensterrahmen neu berechnen lassen).
pub fn set(hwnd: HWND, on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on {
        return;
    }
    HOVER.store(0, Ordering::Relaxed);
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) as f32 / 96.0 }
}

/// Knopf an Fensterposition (x, y in Client-Pixeln).
fn button_at(hwnd: HWND, x: i32, y: i32) -> u32 {
    let k = scale(hwnd);
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    if y as f32 >= CAPTION * k {
        return 0;
    }
    let from_right = (r.right - x) as f32 / (BUTTON * k);
    match from_right {
        f if f < 0.0 => 0,
        f if f < 1.0 => HTCLOSE,
        f if f < 2.0 => HTMAXBUTTON,
        f if f < 3.0 => HTMINBUTTON,
        _ => 0,
    }
}

fn redraw(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// Nachricht für die eigene Titelzeile behandeln; None = normal weiter.
pub fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !on() {
        return None;
    }
    match msg {
        // Client-Fläche bis zum oberen Rand; Seiten und unten behalten den Rahmen zum Ziehen.
        WM_NCCALCSIZE if wp.0 == 1 => unsafe {
            let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
            let top = p.rgrc[0].top;
            DefWindowProcW(hwnd, msg, wp, lp);
            p.rgrc[0].top = top;
            // Maximiert ragt das Fenster um den Rahmen über den Bildschirm hinaus.
            if IsZoomed(hwnd).as_bool() {
                let dpi = GetDpiForWindow(hwnd);
                p.rgrc[0].top += GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            }
            Some(LRESULT(0))
        },
        WM_NCHITTEST => unsafe {
            let hit = DefWindowProcW(hwnd, msg, wp, lp);
            if hit.0 as u32 != HTCLIENT {
                return Some(hit);
            }
            let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let _ = ScreenToClient(hwnd, &mut pt);
            let dpi = GetDpiForWindow(hwnd);
            let k = dpi as f32 / 96.0;
            let border = GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            if !IsZoomed(hwnd).as_bool() && pt.y < border {
                return Some(LRESULT(HTTOP as isize));
            }
            match button_at(hwnd, pt.x, pt.y) {
                0 if (pt.y as f32) < CAPTION * k => Some(LRESULT(HTCAPTION as isize)),
                0 => Some(hit),
                b => Some(LRESULT(b as isize)),
            }
        },
        WM_NCMOUSEMOVE => {
            let b = match wp.0 as u32 {
                c @ (HTMINBUTTON | HTMAXBUTTON | HTCLOSE) => c as u8,
                _ => 0,
            };
            // Außerhalb losgelassen: der Knopf gilt nicht mehr als gedrückt.
            if unsafe { GetKeyState(VK_LBUTTON.0 as i32) } >= 0 {
                PRESSED.store(0, Ordering::Relaxed);
            }
            if HOVER.swap(b, Ordering::Relaxed) != b {
                redraw(hwnd);
            }
            unsafe {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            None
        }
        WM_NCMOUSELEAVE | WM_MOUSEMOVE => {
            if HOVER.swap(0, Ordering::Relaxed) != 0 {
                redraw(hwnd);
            }
            None
        }
        // Knöpfe selbst bedienen: DefWindowProc zeichnete sonst die alten Windows-Knöpfe hinein.
        WM_NCLBUTTONDOWN if matches!(wp.0 as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) => {
            PRESSED.store(wp.0 as u8, Ordering::Relaxed);
            redraw(hwnd);
            Some(LRESULT(0))
        }
        WM_NCLBUTTONUP if matches!(wp.0 as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) => {
            let b = PRESSED.swap(0, Ordering::Relaxed) as u32;
            redraw(hwnd);
            if b == wp.0 as u32 {
                unsafe {
                    match b {
                        HTMINBUTTON => {
                            let _ = ShowWindow(hwnd, SW_MINIMIZE);
                        }
                        HTMAXBUTTON => {
                            let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                        }
                        _ => {
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}
