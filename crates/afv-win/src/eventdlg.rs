//! Fenster „Termin als QR-Code“ zu einer Kalenderdatei, in der Optik von „Update bereit“. Alles entsteht auf
//! diesem PC. Der Code steht immer schwarz auf Weiß, auch in Dunkel, sonst erkennen ihn viele Kameras nicht.

use std::cell::RefCell;
use std::collections::HashMap;

use afv_core::eventqr::{self, Coded, Event};
use afv_core::lang::t;
use afv_core::tr;
use windows::Globalization::Calendar;
use windows::Win32::Foundation::{HWND, SYSTEMTIME};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation, TzSpecificLocalTimeToSystemTimeEx};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

use crate::dlgwin::{self, FOOT, Frame, HEAD, Look, SIDE, W};
use crate::gpu::theme::*;
use crate::gpu::{Font, Gpu, hex, rect};
use crate::tip::{Target, Tip, Tips};

/// Kantenlänge der weißen Fläche: auch der längste Code hat darin mindestens 3 px je Feld.
const PANEL: f32 = 336.0;
/// Fensterbreite, wenn der Code neben dem Text steht.
const WIDE: f32 = 720.0;
/// Heller Rand um den Code in Feldern, so verlangt es die Norm.
const QUIET: i32 = 4;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Prev,
    Next,
    Done,
}

struct Dlg {
    gpu: Gpu,
    u: f32,
    events: Vec<Event>,
    /// Die Datei hat mehr Termine als `MAX_EVENTS`.
    more: bool,
    index: usize,
    code: Option<Coded>,
    /// Hinweise unter dem Code; true = Warnung.
    notes: Vec<(String, bool)>,
    panel: f32,
    /// Code links, Text rechts; dort der Abstand über und unter dem Code und der Bildlauf des Textes.
    wide: bool,
    gap: f32,
    scroll: f32,
    max: f32,
    w: f32,
    h: f32,
    hits: Vec<(Hot, D2D_RECT_F)>,
    hot: Option<Hot>,
    focus: Hot,
    down: Option<Hot>,
    key: Option<VIRTUAL_KEY>,
}

impl Dlg {
    fn select(&mut self, index: usize) {
        self.index = index.min(self.events.len() - 1);
        let e = &self.events[self.index];
        self.code = e.code();
        self.notes = notes(e, self.code.as_ref());
        if self.more {
            let n = eventqr::MAX_EVENTS;
            self.notes.push((tr!("Diese Datei enthält mehr als {n} Termine. Zu sehen sind die ersten {n}.", "This file contains more than {n} events. Only the first {n} are shown."), true));
        }
    }

    /// Größe nach dem Inhalt. Ist der Bildschirm zu niedrig, steht der Code links und der Text rechts; das
    /// bleibt dann so, damit das Fenster beim Blättern nicht springt.
    fn fit(&mut self, frame: &mut Frame) {
        let u = self.u;
        let wa = frame.work_area();
        let max = (wa.bottom - wa.top) as f32;
        self.panel = (PANEL * u).floor();
        self.scroll = 0.0;
        if !self.wide {
            self.h = (self.tall(false) + FOOT * u).ceil();
            self.wide = self.h > max;
        }
        if self.wide {
            let room = max - (HEAD + FOOT) * u - self.panel;
            self.gap = (room / 2.0).clamp(8.0 * u, 20.0 * u);
            // Bei 200 % auf 1080 Zeilen fehlen neben der Taskleiste einige Pixel.
            self.panel += (room - 2.0 * self.gap).min(0.0);
            self.h = ((HEAD + FOOT) * u + self.panel + 2.0 * self.gap).ceil();
        }
        self.w = if self.wide { WIDE } else { W };
        frame.w = self.w;
    }

    fn body(&mut self) {
        if !self.wide {
            self.tall(true);
            return;
        }
        let (u, p) = (self.u, self.panel);
        let (top, view) = (HEAD * u, self.h - (HEAD + FOOT) * u);
        self.hits.clear();
        self.code_part(SIDE * u, top + self.gap, p, true);
        let x = SIDE * u + p + 24.0 * u;
        let width = self.w * u - SIDE * u - x;
        self.gpu.clip(rect(x - 6.0 * u, top, width + 12.0 * u, view));
        let y = self.head_part(x, top + self.gap - self.scroll, width, true, true);
        let y = self.notes_part(x, y, width, true, true);
        self.gpu.unclip();
        let content = y + self.scroll + self.gap - top;
        self.max = (content - view).max(0.0);
        if self.max > 0.0 {
            let thumb = (view * view / content).max(24.0 * u);
            self.gpu.round(rect(self.w * u - 10.0 * u, top + (view - thumb) * self.scroll / self.max, 4.0 * u, thumb), 2.0 * u, LINE(), 1.0);
        }
    }

    /// Alles untereinander, messen oder zeichnen; liefert die Unterkante samt Rand.
    fn tall(&mut self, draw: bool) -> f32 {
        let u = self.u;
        let (x, width) = (SIDE * u, (W - 2.0 * SIDE) * u);
        self.hits.clear();
        let y = self.head_part(x, (HEAD + 16.0) * u, width, false, draw) + 12.0 * u;
        let y = self.code_part(x, y, width, draw);
        self.notes_part(x, y, width, false, draw) + 18.0 * u
    }

    /// Auswahl, Titel, Zeit und Ort; liefert die Unterkante.
    fn head_part(&mut self, x: f32, y0: f32, width: f32, left: bool, draw: bool) -> f32 {
        let u = self.u;
        let e = &self.events[self.index];
        let g = &mut self.gpu;
        let mut y = y0;
        if self.events.len() > 1 {
            let text = tr!("Termin {} von {}", "Event {} of {}", self.index + 1, self.events.len());
            for (h, sign, x, on) in
                [(Hot::Prev, "\u{E76B}", x, self.index > 0), (Hot::Next, "\u{E76C}", x + width - 32.0 * u, self.index + 1 < self.events.len())]
            {
                let r = rect(x, y, 32.0 * u, 32.0 * u);
                if draw {
                    let hot = on && self.hot == Some(h);
                    g.round(r, 4.0 * u, if hot { LINE() } else { HOVER() }, if on { 1.0 } else { 0.4 });
                    g.label(sign, r, TEXT(), if on { 1.0 } else { 0.4 }, Font::new(12.0 * u).icons().center());
                    if self.focus == h {
                        dlgwin::focus_ring(g, u, r);
                    }
                }
                if on {
                    self.hits.push((h, r));
                }
            }
            if draw {
                g.label(&text, rect(x + 40.0 * u, y, width - 80.0 * u, 32.0 * u), MUTED(), 1.0, Font::new(13.0 * u).center());
            }
            y += 42.0 * u;
        }
        // Titel höchstens zwei Zeilen, auch der Ort; der Code nennt beides vollständig oder sagt es.
        let title = if e.title.is_empty() { t("(ohne Titel)", "(no title)") } else { &e.title };
        for (text, size, bold, max) in [(title, 16.0, true, 44.0), (e.when.as_str(), 13.0, false, 36.0), (e.place.as_str(), 13.0, false, 36.0)] {
            if text.is_empty() {
                continue;
            }
            let font = Font::new(size * u).wrap();
            let font = if bold { font.bold() } else { font };
            let font = if left { font } else { font.center() };
            let full = g.measure(text, font, width).1;
            let h = full.min(max * u);
            if draw {
                let top = y.max(HEAD * u);
                g.clip(rect(x, top, width, (y + h + u - top).max(0.0)));
                g.label(text, rect(x, y, width, full + u), if bold { TEXT() } else { MUTED() }, 1.0, font);
                g.unclip();
            }
            y += h + 3.0 * u;
        }
        y
    }

    /// Der Code auf seiner weißen Fläche oder der Grund, warum es keinen gibt; liefert die Unterkante.
    fn code_part(&mut self, x: f32, y: f32, width: f32, draw: bool) -> f32 {
        let (u, p) = (self.u, self.panel);
        let g = &mut self.gpu;
        let Some(c) = &self.code else {
            let s = t("Der Beginn dieses Termins ist nicht lesbar, deshalb gibt es keinen QR-Code.", "The start of this event cannot be read, so there is no QR code.");
            let font = Font::new(13.0 * u).wrap();
            let h = g.measure(s, font, width - 24.0 * u).1;
            if draw {
                g.label("\u{E7BA}", rect(x, y, 16.0 * u, 18.0 * u), WARN(), 1.0, Font::new(14.0 * u).icons());
                g.label(s, rect(x + 24.0 * u, y, width - 24.0 * u, h + u), TEXT(), 1.0, font);
            }
            return y + h;
        };
        if draw {
            let r = rect((x + (width - p) / 2.0).round(), y.round(), p, p);
            g.round(r, 8.0 * u, hex(0xffffff), 1.0);
            if is_light() {
                g.round_line(r, 8.0 * u, LINE(), 1.0, u);
            }
            let n = c.qr.size();
            // Ganze Pixel je Feld, damit die Kanten scharf bleiben.
            let k = (p / (n + 2 * QUIET) as f32).floor().max(1.0);
            let (x0, y0) = (r.left + ((p - k * n as f32) / 2.0).floor(), r.top + ((p - k * n as f32) / 2.0).floor());
            for row in 0..n {
                let mut col = 0;
                while col < n {
                    let start = col;
                    while col < n && c.qr.get_module(col, row) {
                        col += 1;
                    }
                    if col > start {
                        g.fill(rect(x0 + start as f32 * k, y0 + row as f32 * k, (col - start) as f32 * k, k), hex(0), 1.0);
                    }
                    col += 1;
                }
            }
        }
        y + p
    }

    fn notes_part(&mut self, x: f32, y0: f32, width: f32, left: bool, draw: bool) -> f32 {
        let u = self.u;
        let g = &mut self.gpu;
        let mut y = y0;
        for (i, (s, warn)) in self.notes.iter().enumerate() {
            y += if i == 0 { 12.0 } else { 4.0 } * u;
            let font = Font::new(12.0 * u).wrap();
            let ix = if *warn { 22.0 * u } else { 0.0 };
            let (w, h) = g.measure(s, font, width - ix);
            if draw {
                // Umbrochene Zeilen ohne Warnzeichen stehen jede für sich mittig.
                let (font, x, w) = match (left, *warn) {
                    (true, _) => (font, x, width - ix),
                    (_, true) => (font, x + ((width - ix - w) / 2.0).max(0.0), w),
                    _ => (font.center(), x, width),
                };
                if *warn {
                    g.label("\u{E7BA}", rect(x, y, 16.0 * u, 16.0 * u), WARN(), 1.0, Font::new(13.0 * u).icons());
                }
                g.label(s, rect(x + ix, y, w + u, h + u), if *warn { TEXT() } else { MUTED() }, 1.0, font);
            }
            y += h;
        }
        y
    }

    fn done_rect(&mut self) -> D2D_RECT_F {
        let u = self.u;
        let w = dlgwin::button_w(&mut self.gpu, u, t("Schließen", "Close"), true);
        rect((self.w - SIDE) * u - w, self.h - (FOOT - 16.0) * u, w, 32.0 * u)
    }

    fn hit(&mut self, x: f32, y: f32) -> Option<Hot> {
        let inside = |r: &D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let (cx, cy, cs) = dlgwin::close_rect(self.w, self.u);
        if inside(&rect(cx, cy, cs, cs)) {
            return Some(Hot::Close);
        }
        if inside(&self.done_rect()) {
            return Some(Hot::Done);
        }
        let shown = y >= HEAD * self.u && y < self.h - FOOT * self.u;
        self.hits.iter().find(|(_, r)| shown && inside(r)).map(|h| h.0)
    }

    fn tip(&self, h: Hot) -> Option<Target> {
        let r = self.hits.iter().find(|x| x.0 == h)?.1;
        let tip = match h {
            Hot::Prev => Tip::new(t("Voriger Termin", "Previous event"), t("Zeigt den Termin davor in dieser Datei.", "Shows the event before this one in the file.")).key("←"),
            Hot::Next => Tip::new(t("Nächster Termin", "Next event"), t("Zeigt den Termin danach in dieser Datei.", "Shows the event after this one in the file.")).key("→"),
            Hot::Close | Hot::Done => return None,
        };
        Some(([r.left, r.top, r.right - r.left, r.bottom - r.top], tip))
    }

    /// Text neben dem Code rollen, wenn er nicht ganz hineinpasst.
    fn roll(&mut self, steps: f32) {
        self.scroll = (self.scroll + steps * 32.0 * self.u).clamp(0.0, self.max);
    }

    fn step(&mut self, back: bool) {
        let mut v: Vec<Hot> = self.hits.iter().map(|h| h.0).filter(|h| matches!(h, Hot::Prev | Hot::Next)).collect();
        v.push(Hot::Done);
        let at = v.iter().position(|h| *h == self.focus).unwrap_or(v.len() - 1);
        self.focus = v[(at + if back { v.len() - 1 } else { 1 }) % v.len()];
    }

    fn held(&self, h: Hot) -> f32 {
        if self.down == Some(h) && self.hot == Some(h) || self.key.is_some() && self.focus == h { 1.0 } else { 0.0 }
    }

    fn render(&mut self) {
        let (u, w, h) = (self.u, self.w, self.h);
        self.gpu.begin(BG());
        self.body();
        let (close, held) = (self.held(Hot::Close), self.held(Hot::Done));
        let (r, hot, focus) = (self.done_rect(), self.hot, self.focus);
        let g = &mut self.gpu;
        let sub = t("Mit der Kamera des Handys scannen und auf den Hinweis tippen.", "Scan with your phone’s camera and tap the notification.");
        dlgwin::draw_head(g, w, u, t("Termin als QR-Code", "Event as QR code"), sub, hot == Some(Hot::Close), close);
        dlgwin::draw_foot(g, w, u, h - FOOT * u, h);
        let look = Look { main: true, hot: hot == Some(Hot::Done), held, focus: focus == Hot::Done, off: false };
        dlgwin::draw_button(g, u, r, t("Schließen", "Close"), look, None);
        g.outline(rect(0.5, 0.5, w * u - 1.0, h - 1.0), LINE(), 1.0);
        let _ = g.end();
    }
}

/// Was der Benutzer zum Code wissen muss.
fn notes(e: &Event, code: Option<&Coded>) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    if e.canceled {
        out.push((t("Dieser Termin ist abgesagt.", "This event has been canceled.").to_string(), true));
    }
    let Some(c) = code else { return out };
    if let Some(z) = &e.unknown_zone {
        out.push((tr!("Die Zeitzone „{z}“ ist unbekannt. Das Handy übernimmt die Uhrzeit so, wie sie hier steht.", "The time zone “{z}” is unknown. The phone takes the time exactly as shown here."), true));
    }
    if e.in_code_repeats() {
        out.push((t("Der Termin wiederholt sich. Manche Handys übernehmen nur den ersten.", "This event repeats. Some phones only add the first one.").to_string(), false));
    }
    if !c.shortened.is_empty() {
        out.push((tr!("Gekürzt: {}.", "Shortened: {}.", c.shortened.join(", ")), false));
    }
    if !c.left_out.is_empty() {
        out.push((tr!("Nicht im QR-Code: {}.", "Not in the QR code: {}.", c.left_out.join(", ")), false));
    }
    out
}

pub fn read(path: &std::path::Path) -> Result<String, String> {
    Ok(afv_core::text::decode(&crate::textdoc::read(path)?))
}

/// Termine einer Kalenderdatei; Zeiten in der Zeitzone dieses PCs. true = es gibt noch mehr.
pub fn load(path: &std::path::Path) -> Result<(Vec<Event>, bool), String> {
    let mut events = eventqr::events(&read(path)?, crate::app::utc_to_local, to_utc);
    let more = events.len() > eventqr::MAX_EVENTS;
    events.truncate(eventqr::MAX_EVENTS);
    Ok((events, more))
}

/// Fenster zeigen, zuerst den nächsten noch nicht vergangenen Termin.
pub fn show(owner: HWND, events: Vec<Event>, more: bool) {
    if events.is_empty() {
        return;
    }
    let Some((mut frame, gpu)) = Frame::new(owner) else { return };
    let (hwnd, u) = (frame.hwnd, frame.u);
    let now = crate::app::utc_to_local(utc_now()).unwrap_or_default();
    let first = eventqr::next(&events, now, crate::app::utc_to_local);
    let mut d = Dlg { gpu, u, events, more, index: 0, code: None, notes: Vec::new(), panel: 0.0, wide: false, gap: 0.0, scroll: 0.0, max: 0.0, w: W, h: 0.0, hits: Vec::new(), hot: None, focus: Hot::Done, down: None, key: None };
    d.select(first);
    d.fit(&mut frame);
    frame.show(&mut d.gpu, d.h);
    unsafe {
        d.render();
        let mut msg = MSG::default();
        let mut tips = Tips::default();
        let d3d = d.gpu.d3d.clone();
        loop {
            if dlgwin::take_closed() {
                break;
            }
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            let mine = msg.hwnd == hwnd;
            let (mx, my) = ((msg.lParam.0 & 0xffff) as i16 as f32, ((msg.lParam.0 >> 16) & 0xffff) as i16 as f32);
            if tips.message(hwnd, &d3d, &msg, || d.hit(mx, my).and_then(|h| d.tip(h))) {
                continue;
            }
            let mut changed = true;
            let mut go = None;
            let mut fired = None;
            match msg.message {
                WM_MOUSEMOVE if mine => {
                    let hot = d.hit(mx, my);
                    changed = hot != d.hot;
                    d.hot = hot;
                }
                WM_NCMOUSEMOVE if mine => {
                    changed = d.hot.take().is_some();
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                WM_LBUTTONDOWN if mine => {
                    d.down = d.hit(mx, my);
                    d.hot = d.down;
                    let _ = SetCapture(hwnd);
                }
                WM_LBUTTONUP if mine => {
                    let _ = ReleaseCapture();
                    let at = d.hit(mx, my);
                    fired = d.down.take().filter(|h| at == Some(*h));
                }
                WM_MOUSEWHEEL => d.roll(-(((msg.wParam.0 >> 16) & 0xffff) as i16 as f32) / 120.0),
                WM_KEYDOWN => match VIRTUAL_KEY(msg.wParam.0 as u16) {
                    VK_ESCAPE => break,
                    k @ (VK_RETURN | VK_SPACE) if msg.lParam.0 & (1 << 30) == 0 => d.key = Some(k),
                    VK_TAB => {
                        d.step(GetKeyState(VK_SHIFT.0 as i32) < 0);
                        let tip = d.tip(d.focus);
                        tips.focus(hwnd, Some(&d3d), tip);
                    }
                    VK_LEFT | VK_PRIOR => go = Some(d.index.saturating_sub(1)),
                    VK_RIGHT | VK_NEXT => go = Some(d.index + 1),
                    VK_UP => d.roll(-1.0),
                    VK_DOWN => d.roll(1.0),
                    VK_HOME => go = Some(0),
                    VK_END => go = Some(d.events.len()),
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                        changed = false;
                    }
                },
                WM_SYSKEYUP => d.key = None,
                WM_KEYUP if d.key.is_some_and(|k| k.0 as usize == msg.wParam.0) => {
                    d.key = None;
                    fired = Some(d.focus);
                }
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    changed = dlgwin::take_paint();
                }
            }
            match fired {
                Some(Hot::Close | Hot::Done) => break,
                Some(Hot::Prev) => go = Some(d.index.saturating_sub(1)),
                Some(Hot::Next) => go = Some(d.index + 1),
                None => {}
            }
            if let Some(i) = go.map(|i| i.min(d.events.len() - 1)).filter(|i| *i != d.index) {
                tips.dismiss(hwnd);
                d.select(i);
                d.fit(&mut frame);
                frame.grow(&mut d.gpu, d.h);
                // Am ersten und letzten Termin gibt es einen der Pfeile nicht mehr.
                if d.focus == Hot::Prev && i == 0 || d.focus == Hot::Next && i + 1 == d.events.len() {
                    d.focus = Hot::Done;
                }
            }
            if changed {
                d.render();
            }
        }
        let _ = ReleaseCapture();
    }
}

fn utc_now() -> [u16; 5] {
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemTime() };
    [n.wYear, n.wMonth, n.wDay, n.wHour, n.wMinute]
}

// ---------------------------------------------------------------------------
// Zeitzonen von Windows

/// Zeitzone nach Namen: Windows-Name („W. Europe Standard Time“) oder IANA („Europe/Vienna“).
enum Zone {
    Windows(Box<DYNAMIC_TIME_ZONE_INFORMATION>),
    Iana(Calendar),
    Unknown,
}

impl Zone {
    /// Alle Zeitzonen von Windows nach ihrem Namen.
    fn all() -> HashMap<String, Zone> {
        let next = |i| {
            let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
            (unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } == 0).then_some(z)
        };
        (0..).map_while(next)
            .map(|z| {
                let n = z.TimeZoneKeyName.iter().position(|c| *c == 0).unwrap_or(z.TimeZoneKeyName.len());
                (String::from_utf16_lossy(&z.TimeZoneKeyName[..n]).to_ascii_lowercase(), Zone::Windows(Box::new(z)))
            })
            .collect()
    }

    fn iana(id: &str) -> Zone {
        let iana = || {
            let c = Calendar::new()?;
            c.ChangeCalendarSystem(&HSTRING::from("GregorianCalendar"))?;
            c.ChangeClock(&HSTRING::from("24HourClock"))?;
            c.ChangeTimeZone(&HSTRING::from(id))?;
            windows::core::Result::Ok(c)
        };
        iana().map_or(Zone::Unknown, Zone::Iana)
    }

    fn to_utc(&self, [y, m, d, h, min]: [u16; 5]) -> Option<[u16; 5]> {
        match self {
            Zone::Windows(z) => {
                let local = SYSTEMTIME { wYear: y, wMonth: m, wDay: d, wHour: h, wMinute: min, ..Default::default() };
                let mut u = SYSTEMTIME::default();
                unsafe { TzSpecificLocalTimeToSystemTimeEx(Some(&**z), &local, &mut u).ok()? };
                Some([u.wYear, u.wMonth, u.wDay, u.wHour, u.wMinute])
            }
            Zone::Iana(c) => {
                let set = || {
                    // Zuerst Tag 1, damit kein Zwischenstand einen Tag hat, den es im Monat nicht gibt.
                    c.SetDay(1)?;
                    c.SetYear(y.into())?;
                    c.SetMonth(m.into())?;
                    c.SetDay(d.into())?;
                    c.SetHour(h.into())?;
                    c.SetMinute(min.into())?;
                    c.SetSecond(0)?;
                    c.SetNanosecond(0)?;
                    c.GetDateTime()
                };
                Some(eventqr::civil(set().ok()?.unix_secs().div_euclid(60)))
            }
            Zone::Unknown => None,
        }
    }
}

/// Ortszeit einer benannten Zeitzone in Weltzeit. Die Zonen bleiben gemerkt, die Suche in Windows dauert.
fn to_utc(id: &str, local: [u16; 5]) -> Option<[u16; 5]> {
    /// Windows kennt gut 140 Zeitzonen und rund 600 IANA-Namen; mehr Namen kommen nur aus präparierten Dateien.
    const MAX_ZONES: usize = 1000;
    thread_local!(static ZONES: RefCell<HashMap<String, Zone>> = RefCell::new(Zone::all()));
    let key = id.to_ascii_lowercase();
    ZONES.with_borrow_mut(|zones| {
        if !zones.contains_key(&key) {
            if zones.len() >= MAX_ZONES {
                return None;
            }
            zones.insert(key.clone(), Zone::iana(id));
        }
        zones[&key].to_utc(local)
    })
}

#[cfg(test)]
mod tests {
    use super::to_utc;

    #[test]
    fn zones_of_windows() {
        for id in ["W. Europe Standard Time", "Europe/Vienna"] {
            assert_eq!(to_utc(id, [2026, 7, 1, 10, 30]), Some([2026, 7, 1, 8, 30]), "{id}");
            assert_eq!(to_utc(id, [2026, 12, 31, 0, 30]), Some([2026, 12, 30, 23, 30]), "{id}");
        }
        assert_eq!(to_utc("America/New_York", [2026, 3, 9, 23, 0]), Some([2026, 3, 10, 3, 0]));
        assert_eq!(to_utc("Asia/Kolkata", [2024, 2, 29, 0, 0]), Some([2024, 2, 28, 18, 30]));
        assert_eq!(to_utc("Mond/Krater", [2026, 7, 1, 10, 30]), None);
    }
}
