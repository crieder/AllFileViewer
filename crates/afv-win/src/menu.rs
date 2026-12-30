//! Eigenes dunkles Kontextmenü (GUI-Vorgabe 1.7.0): Fläche SURFACE() mit Rahmen, Zeilen 30 px, Häkchen
//! links, Kürzel rechtsbündig in gedämpfter Farbe; der Pfeil eines Untermenüs steht in der
//! Kürzelspalte statt in einer eigenen ganz rechts. Wie `TrackPopupMenu`: `popup` kehrt erst nach der
//! Auswahl zurück und gibt die Befehlsnummer.
//!
//! Jede Ebene ist ein eigenes Popup-Fenster ohne Aktivierung (die Tastatur bleibt beim Hauptfenster,
//! die Schleife hier fängt ihre Tasten ab) und zeichnet mit Direct2D auf dem Gerät des Hauptfensters.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::gpu::theme::*;
use crate::gpu::{Face, Font, Gpu, rect};

const ROW_H: f32 = 30.0;
const SEP_H: f32 = 9.0;
const PAD: f32 = 4.0;
const CHECK_W: f32 = 32.0;
const GAP: f32 = 32.0;
const RIGHT: f32 = 12.0;
const MIN_W: f32 = 240.0;
const MAX_W: f32 = 360.0;
/// Untermenü öffnet nach so langem Verweilen.
const SUB_DELAY: u32 = 250;
const TIMER_SUB: usize = 1;
/// Prüft, ob das Fenster den Fokus verloren hat (dann schließt das Menü).
const TIMER_FOCUS: usize = 2;

thread_local! {
    /// Von der Fensterprozedur gesetzt, wenn Windows das Menü abbricht (Mausfang verloren u. Ä.).
    static CANCEL: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone)]
pub struct Item {
    pub id: usize,
    pub text: String,
    pub key: String,
    pub enabled: bool,
    pub checked: bool,
    /// Warnsymbol in der Spalte für den Haken.
    pub warn: bool,
    /// Gesperrt: Grund für die Mouse-Over-Information.
    pub why: &'static str,
    pub sub: Vec<Item>,
}

impl Item {
    pub fn new(id: usize, text: impl Into<String>, key: &str) -> Item {
        Item { id, text: text.into(), key: key.into(), enabled: true, checked: false, warn: false, why: "", sub: Vec::new() }
    }

    pub fn sep() -> Item {
        Item::new(0, "", "")
    }

    pub fn sub(text: &str, items: Vec<Item>) -> Item {
        Item { sub: items, ..Item::new(usize::MAX, text, "") }
    }

    pub fn enabled(self, on: bool) -> Item {
        Item { enabled: on, ..self }
    }

    pub fn checked(self, on: bool) -> Item {
        Item { checked: on, ..self }
    }

    pub fn warn(self) -> Item {
        Item { warn: true, ..self }
    }

    /// Gesperrt mit Grund, wenn `why` nicht leer ist.
    pub fn locked_if(self, why: &'static str) -> Item {
        Item { enabled: self.enabled && why.is_empty(), why, ..self }
    }

    fn is_sep(&self) -> bool {
        self.text.is_empty()
    }

    fn usable(&self) -> bool {
        !self.is_sep() && self.enabled
    }
}

/// Wo das Menü erscheint (Bildschirmkoordinaten).
#[derive(Clone, Copy)]
pub enum Anchor {
    /// Linke obere Ecke am Mauszeiger.
    Point(i32, i32),
    /// Rechts bündig über einem Knopf (Statuszeile).
    Above { right: i32, bottom: i32 },
}

struct Level {
    items: Vec<Item>,
    hwnd: HWND,
    gpu: Option<Gpu>,
    /// Bildschirmposition und Größe in Pixeln.
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    sel: Option<usize>,
    /// Breite der Kürzelspalte und das Kürzel jeder Zeile.
    key_w: f32,
    keys: Vec<f32>,
    /// Zeile der Ebene darüber, zu der dieses Untermenü gehört.
    parent_row: Option<usize>,
    /// Niedriger Bildschirm: Bildlauf und seine größte Weite in Pixeln.
    scroll: f32,
    max: f32,
}

/// Oberkante der Zeile `i` im Menü.
fn row_top(items: &[Item], i: usize, u: f32) -> f32 {
    PAD * u + items[..i].iter().map(|it| if it.is_sep() { SEP_H } else { ROW_H }).sum::<f32>() * u
}

impl Level {
    /// Zeile unter dem Bildschirmpunkt.
    fn row_at(&self, sx: i32, sy: i32, u: f32) -> Option<usize> {
        if !self.contains(sx, sy) {
            return None;
        }
        let y = (sy - self.y) as f32 + self.scroll;
        (0..self.items.len()).find(|&i| {
            let top = row_top(&self.items, i, u);
            let h = if self.items[i].is_sep() { SEP_H } else { ROW_H } * u;
            y >= top && y < top + h
        })
    }

    fn scroll_to(&mut self, y: f32) {
        self.scroll = y.clamp(0.0, self.max);
    }

    /// Gewählte Zeile in den sichtbaren Teil rollen.
    fn reveal(&mut self, u: f32) {
        let Some(i) = self.sel else { return };
        let (top, h) = (row_top(&self.items, i, u), self.h as f32);
        if top - PAD * u < self.scroll {
            self.scroll_to(top - PAD * u);
        } else if top + (ROW_H + PAD) * u > self.scroll + h {
            self.scroll_to(top + (ROW_H + PAD) * u - h);
        }
    }

    fn contains(&self, sx: i32, sy: i32) -> bool {
        sx >= self.x && sx < self.x + self.w && sy >= self.y && sy < self.y + self.h
    }
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CANCELMODE => {
            CANCEL.with(|c| c.set(true));
            LRESULT(0)
        }
        WM_CAPTURECHANGED if lp.0 as *mut core::ffi::c_void != hwnd.0 => {
            CANCEL.with(|c| c.set(true));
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
            lpfnWndProc: Some(menu_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("AFVMenu"),
            ..Default::default()
        };
        RegisterClassExW(&class);
    });
}

/// Arbeitsbereich des Bildschirms unter dem Punkt.
pub fn work_area(x: i32, y: i32) -> RECT {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        mi.rcWork
    }
}

struct Menu {
    owner: HWND,
    d3d: Option<ID3D11Device>,
    u: f32,
    levels: Vec<Level>,
    /// Zuletzt über die Tastatur bedient: Fokusrahmen zeigen.
    keyboard: bool,
    /// Maustaste bzw. Eingabe- oder Leertaste gehalten: die gewählte Zeile erscheint gedrückt.
    down: bool,
    key: Option<VIRTUAL_KEY>,
    /// Wartet auf das Öffnen dieses Untermenüs (Ebene, Zeile).
    pending: Option<(usize, usize)>,
}

impl Menu {
    /// Ebene anlegen und zeigen; `(x, y)` = gewünschte linke obere Ecke, `flip_x` = Breite, um die
    /// nach links ausgewichen wird, wenn rechts der Platz fehlt.
    fn open(&mut self, items: Vec<Item>, x: i32, y: i32, flip_x: i32, anchor_above: bool) {
        let u = self.u;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("AFVMenu"),
                w!(""),
                WS_POPUP,
                x,
                y,
                1,
                1,
                Some(self.owner),
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )
        };
        let Ok(hwnd) = hwnd else { return };
        // Windows 11: runde Ecken (8 px) und Rahmen in LINE(); ältere Systeme ignorieren das.
        unsafe {
            let round: u32 = 2;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&round as *const u32).cast(), 4);
            let line: u32 = crate::gpu::theme::line_colorref();
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&line as *const u32).cast(), 4);
        }
        let mut gpu = Gpu::for_window(self.d3d.clone(), hwnd, 1, 1).ok();
        // Breite aus der breitesten Zeile (Text + Lücke + eigenes Kürzel), höchstens MAX_W; erst
        // darüber wird gekürzt. Die Kürzelspalte ist so breit wie das längste Kürzel (rechtsbündig).
        let (mut row_w, mut key_w) = (0.0f32, 0.0f32);
        let mut keys = vec![0.0f32; items.len()];
        if let Some(g) = gpu.as_mut() {
            for (i, it) in items.iter().enumerate().filter(|(_, i)| !i.is_sep()) {
                let k = if !it.sub.is_empty() { 10.0 * u } else if it.key.is_empty() { 0.0 } else { g.measure(&it.key, Font::new(13.0 * u), 0.0).0 };
                keys[i] = k;
                key_w = key_w.max(k);
                row_w = row_w.max(g.measure(&it.text, Font::new(13.0 * u), 0.0).0 + GAP * u + k);
            }
        }
        let wf = (CHECK_W * u + row_w + RIGHT * u).clamp(MIN_W * u, MAX_W * u);
        let hf = 2.0 * PAD * u + items.iter().map(|i| if i.is_sep() { SEP_H } else { ROW_H }).sum::<f32>() * u;
        let work = work_area(x, y);
        // Mehr Zeilen als der Bildschirm hoch ist: Menü auf dessen Höhe, der Rest rollt.
        let (w, full) = (wf.ceil() as i32, hf.ceil() as i32);
        let h = full.min(work.bottom - work.top);
        let mut x = if anchor_above { x - w } else { x };
        let mut y = if anchor_above { y - h } else { y };
        // Rechts kein Platz: Untermenü links neben die Zeile, Menü am Zeiger links davon.
        if x + w > work.right {
            x = if flip_x > 0 {
                x - w - flip_x
            } else if anchor_above {
                work.right - w
            } else {
                x - w
            };
        }
        // Unten kein Platz: Menü am Zeiger nach oben aufklappen, sonst an den Rand schieben.
        if y + h > work.bottom {
            y = if self.levels.is_empty() && !anchor_above && y - h >= work.top { y - h } else { work.bottom - h };
        }
        x = x.max(work.left);
        y = y.max(work.top);
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        if let Some(g) = gpu.as_mut() {
            let _ = g.resize(w as u32, h as u32);
        }
        self.levels.push(Level { items, hwnd, gpu, x, y, w, h, sel: None, key_w, keys, parent_row: None, scroll: 0.0, max: (full - h) as f32 });
    }

    /// Untermenü der Zeile `row` in Ebene `lv` öffnen (tiefere Ebenen schließen).
    fn open_sub(&mut self, lv: usize, row: usize, select_first: bool) {
        self.close_from(lv + 1);
        let l = &self.levels[lv];
        let Some(it) = l.items.get(row) else { return };
        if it.sub.is_empty() || !it.enabled {
            return;
        }
        let items = it.sub.clone();
        let top = l.y + (row_top(&l.items, row, self.u) - l.scroll) as i32 - (PAD * self.u) as i32;
        let (x, w) = (l.x + l.w - (4.0 * self.u) as i32, l.w - (8.0 * self.u) as i32);
        let before = self.levels.len();
        self.open(items, x, top, w, false);
        if self.levels.len() > before {
            if let Some(last) = self.levels.last_mut() {
                last.parent_row = Some(row);
                if select_first {
                    last.sel = last.items.iter().position(Item::usable);
                }
            }
        }
    }

    fn close_from(&mut self, lv: usize) {
        while self.levels.len() > lv {
            if let Some(mut l) = self.levels.pop() {
                l.gpu = None;
                unsafe {
                    let _ = DestroyWindow(l.hwnd);
                }
            }
        }
    }

    fn render(&mut self) {
        let (u, keyboard, down) = (self.u, self.keyboard, self.down || self.key.is_some());
        let n = self.levels.len();
        for (lv, l) in self.levels.iter_mut().enumerate() {
            let Some(g) = l.gpu.as_mut() else { continue };
            let (w, h) = (l.w as f32, l.h as f32);
            g.begin(SURFACE());
            g.outline(rect(0.5, 0.5, w - 1.0, h - 1.0), LINE(), 1.0);
            let label = Font::new(13.0 * u);
            for (i, it) in l.items.iter().enumerate() {
                let top = row_top(&l.items, i, u) - l.scroll;
                if it.is_sep() {
                    g.fill(rect(12.0 * u, top + 4.0 * u, w - 24.0 * u, 1.0 * u), HOVER(), 1.0);
                    continue;
                }
                let alpha = if it.enabled { 1.0 } else { 0.45 };
                // Hover auch auf der Zeile, deren Untermenü offen ist.
                if l.sel == Some(i) && it.enabled {
                    let r = rect(4.0 * u, top, w - 8.0 * u, ROW_H * u);
                    g.round(r, 4.0 * u, HOVER(), 1.0);
                    g.press(r, 4.0 * u, Face::Row, if down && lv + 1 == n { 1.0 } else { 0.0 }, u);
                    if keyboard && lv + 1 == n {
                        g.round_line(r, 4.0 * u, ACCENT(), 1.0, 1.0 * u);
                    }
                }
                if it.checked {
                    g.label("\u{E73E}", rect(0.0, top, CHECK_W * u, ROW_H * u), ACCENT(), alpha, Font::new(12.0 * u).icons().center());
                }
                if it.warn {
                    g.label("\u{E7BA}", rect(0.0, top, CHECK_W * u, ROW_H * u), WARN(), alpha, Font::new(12.0 * u).icons().center());
                }
                let right = w - RIGHT * u;
                // Der Text reicht bis zum eigenen Kürzel der Zeile (nicht bis zur ganzen Spalte).
                let text_w = (right - l.keys[i] - GAP * u - CHECK_W * u).max(0.0);
                g.label(&it.text, rect(CHECK_W * u, top, text_w, ROW_H * u), TEXT(), alpha, label);
                if !it.sub.is_empty() {
                    g.label("\u{E76C}", rect(right - l.key_w, top, l.key_w, ROW_H * u), MUTED(), alpha, Font::new(10.0 * u).icons().right());
                } else if !it.key.is_empty() {
                    g.label(&it.key, rect(right - l.key_w, top, l.key_w, ROW_H * u), MUTED(), alpha, label.right());
                }
            }
            if l.max > 0.0 {
                let thumb = (h * h / (h + l.max)).max(24.0 * u);
                g.round(rect(w - 5.0 * u, (h - thumb) * l.scroll / l.max, 3.0 * u, thumb), 1.5 * u, MUTED(), 0.6);
            }
            let _ = g.end();
        }
    }

    /// Nächste benutzbare Zeile in Richtung `dir` (mit Umlauf).
    fn step(&mut self, dir: isize) {
        let u = self.u;
        let Some(l) = self.levels.last_mut() else { return };
        let n = l.items.len() as isize;
        let mut i = l.sel.map_or(if dir > 0 { -1 } else { n }, |s| s as isize);
        for _ in 0..n {
            i = (i + dir).rem_euclid(n);
            if l.items[i as usize].usable() {
                l.sel = Some(i as usize);
                l.reveal(u);
                return;
            }
        }
    }

    /// Zeile wählen: Untermenü öffnen oder Befehl zurückgeben.
    fn activate(&mut self, lv: usize, row: usize) -> Option<usize> {
        let it = self.levels.get(lv)?.items.get(row)?;
        if !it.usable() {
            return None;
        }
        if it.sub.is_empty() {
            return Some(it.id);
        }
        self.open_sub(lv, row, self.keyboard);
        None
    }

    /// Ebene und Zeile unter dem Bildschirmpunkt (oberste Ebene zuerst).
    fn hit(&self, x: i32, y: i32) -> Option<(usize, Option<usize>)> {
        self.levels.iter().enumerate().rev().find(|(_, l)| l.contains(x, y)).map(|(lv, l)| (lv, l.row_at(x, y, self.u)))
    }

    fn mouse_move(&mut self, x: i32, y: i32) {
        let Some((lv, row)) = self.hit(x, y) else {
            // Außerhalb: nur die Markierung der tiefsten Ebene ohne offenes Untermenü löschen.
            if let Some(l) = self.levels.last_mut() {
                l.sel = None;
            }
            return;
        };
        self.keyboard = false;
        // Schräg ins offene Untermenü gezogen: unterwegs gestreifte Zeilen gelten nicht.
        if lv > 0 && self.pending.is_some_and(|(plv, _)| lv > plv) {
            self.pending = None;
            self.levels[lv - 1].sel = self.levels[lv].parent_row;
        }
        // Auf Trennlinie oder gesperrter Zeile bleibt die Zeile eines offenen Untermenüs markiert.
        let usable = row.filter(|&r| self.levels[lv].items[r].usable()).or(self.open_row(lv));
        if self.levels[lv].sel != usable {
            self.levels[lv].sel = usable;
            self.pending = None;
            if let Some(r) = usable {
                // Untermenü öffnen bzw. ein offenes (anderer Zeile) schließen, nach kurzem Verweilen.
                if !self.levels[lv].items[r].sub.is_empty() || lv + 1 < self.levels.len() {
                    self.pending = Some((lv, r));
                    unsafe {
                        SetTimer(Some(self.levels[0].hwnd), TIMER_SUB, SUB_DELAY, None);
                    }
                }
            }
        }
    }

    /// Grund einer gesperrten Zeile unter dem Bildschirmpunkt, Fläche im Fenster der obersten Ebene.
    fn tip_at(&self, x: i32, y: i32) -> Option<crate::tip::Target> {
        let (lv, row) = self.hit(x, y)?;
        let (l, root) = (&self.levels[lv], &self.levels[0]);
        let it = l.items.get(row?).filter(|it| !it.why.is_empty())?;
        let top = row_top(&l.items, row?, self.u) - l.scroll;
        let area = [(l.x - root.x) as f32, (l.y - root.y) as f32 + top, l.w as f32, ROW_H * self.u];
        Some((area, crate::tip::Tip::new(it.text.as_str(), it.why)))
    }

    fn sub_timer(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.levels[0].hwnd), TIMER_SUB);
        }
        let Some((lv, r)) = self.pending.take() else { return };
        if lv < self.levels.len() && self.levels[lv].sel == Some(r) {
            if self.levels[lv].items[r].sub.is_empty() {
                self.close_from(lv + 1);
            } else if !(lv + 1 < self.levels.len() && self.open_row(lv) == Some(r)) {
                self.open_sub(lv, r, false);
            }
        }
    }

    /// Zeile, deren Untermenü als Ebene `lv + 1` offen ist.
    fn open_row(&self, lv: usize) -> Option<usize> {
        self.levels.get(lv + 1)?.parent_row
    }

    /// Taste: Some(Some(id)) = gewählt, Some(None) = abgebrochen, None = weiter.
    fn key(&mut self, vk: VIRTUAL_KEY) -> Option<Option<usize>> {
        self.keyboard = true;
        let lv = self.levels.len() - 1;
        match vk {
            VK_ESCAPE | VK_LEFT if lv > 0 => self.close_from(lv),
            VK_ESCAPE | VK_MENU | VK_F10 => return Some(None),
            VK_DOWN => self.step(1),
            VK_UP => self.step(-1),
            VK_RIGHT => {
                if let Some(r) = self.levels[lv].sel {
                    if !self.levels[lv].items[r].sub.is_empty() {
                        self.open_sub(lv, r, true);
                    }
                }
            }
            // Ausgelöst wird beim Loslassen (`key_up`), bis dahin erscheint die Zeile gedrückt.
            VK_RETURN | VK_SPACE => self.key = Some(vk),
            _ => {}
        }
        None
    }

    /// Taste losgelassen: Eingabe- und Leertaste wählen die Zeile.
    fn key_up(&mut self, vk: VIRTUAL_KEY) -> Option<usize> {
        self.key.take_if(|k| *k == vk)?;
        let lv = self.levels.len() - 1;
        self.activate(lv, self.levels[lv].sel?)
    }

    /// Mausrad: ein zu hohes Menü rollen.
    fn wheel(&mut self, x: i32, y: i32, delta: f32) {
        let u = self.u;
        let Some((lv, _)) = self.hit(x, y) else { return };
        if self.levels[lv].max > 0.0 {
            self.close_from(lv + 1);
            let l = &mut self.levels[lv];
            l.scroll_to(l.scroll - delta / 120.0 * 3.0 * ROW_H * u);
            self.mouse_move(x, y);
        }
    }
}

/// Menü zeigen und auf die Wahl warten. `keyboard` = per Tastatur geöffnet (erste Zeile gewählt).
pub fn popup(owner: HWND, d3d: Option<ID3D11Device>, items: Vec<Item>, at: Anchor, keyboard: bool) -> Option<usize> {
    register();
    CANCEL.with(|c| c.set(false));
    let u = unsafe { GetDpiForWindow(owner) }.max(96) as f32 / 96.0;
    let mut m = Menu { owner, d3d, u, levels: Vec::new(), keyboard, down: false, key: None, pending: None };
    match at {
        Anchor::Point(x, y) => m.open(items, x, y, 0, false),
        Anchor::Above { right, bottom } => m.open(items, right, bottom, 0, true),
    }
    if m.levels.is_empty() {
        return None;
    }
    if keyboard {
        m.step(1);
    }
    let root = m.levels[0].hwnd;
    let result = unsafe {
        SetCapture(root);
        SetTimer(Some(root), TIMER_FOCUS, 200, None);
        m.render();
        let mut msg = MSG::default();
        let mut tips = crate::tip::Tips::default();
        let d3d = m.d3d.clone();
        let result = loop {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                // WM_QUIT für die Hauptschleife aufheben.
                PostQuitMessage(msg.wParam.0 as i32);
                break None;
            }
            let (sx, sy) = (msg.pt.x, msg.pt.y);
            if d3d.as_ref().is_some_and(|d| tips.message(root, d, &msg, || m.tip_at(sx, sy))) {
                continue;
            }
            // Neu zeichnen nur nach Maus, Tasten und Untermenü-Timer (nicht bei Nachrichten anderer Fenster).
            let mut changed = true;
            match msg.message {
                WM_MOUSEMOVE => m.mouse_move(sx, sy),
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN => {
                    m.down = msg.message != WM_MBUTTONDOWN;
                    match m.hit(sx, sy) {
                        None => break None,
                        Some((lv, Some(r))) if !m.levels[lv].items[r].sub.is_empty() => {
                            let _ = m.activate(lv, r);
                        }
                        Some(_) => {}
                    }
                }
                // Loslassen löst nur Befehle aus; Untermenüs öffnen beim Drücken.
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    m.down = false;
                    if let Some((lv, Some(r))) = m.hit(sx, sy) {
                        if m.levels[lv].items[r].sub.is_empty() {
                            if let Some(id) = m.activate(lv, r) {
                                break Some(id);
                            }
                        }
                    }
                }
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    if let Some(r) = m.key(VIRTUAL_KEY(msg.wParam.0 as u16)) {
                        break r;
                    }
                }
                WM_KEYUP => {
                    if let Some(id) = m.key_up(VIRTUAL_KEY(msg.wParam.0 as u16)) {
                        break Some(id);
                    }
                }
                WM_MOUSEWHEEL => m.wheel(sx, sy, ((msg.wParam.0 >> 16) & 0xffff) as i16 as f32),
                WM_SYSKEYUP => m.key = None,
                WM_CHAR | WM_SYSCHAR => {}
                WM_TIMER if msg.hwnd == root && msg.wParam.0 == TIMER_SUB => m.sub_timer(),
                WM_TIMER if msg.hwnd == root && msg.wParam.0 == TIMER_FOCUS => {
                    let fg = GetForegroundWindow();
                    if fg != owner && GetAncestor(fg, GA_ROOTOWNER) != owner {
                        break None;
                    }
                    changed = false;
                }
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    changed = false;
                }
            }
            if CANCEL.with(|c| c.get()) {
                break None;
            }
            if changed {
                m.render();
            }
        };
        drop(tips);
        let _ = KillTimer(Some(root), TIMER_FOCUS);
        let _ = KillTimer(Some(root), TIMER_SUB);
        let _ = ReleaseCapture();
        result
    };
    m.close_from(0);
    result
}
