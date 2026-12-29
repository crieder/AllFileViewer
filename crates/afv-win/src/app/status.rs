//! Statuszeile unten (GUI-Vorgabe 1.7.0): Blättern ‹ ›, Zähler, Meldungen bzw. Ruhetext (Seite, Zoom),
//! „Hilfe F1“ und „Menü“. Im Fenster immer da; im Vollbild über dem Bild, sobald die Maus in die
//! unteren 48 px kommt oder eine Meldung eintrifft. Im Startfenster gibt es keine.

use super::*;
use crate::gpu::Font;

const STATUS_H: f32 = 28.0;
/// Vollbild: so nah am unteren Rand blendet die Maus die Zeile ein.
const REVEAL_H: f32 = 48.0;
/// Vollbild: so lange bleibt die Zeile, nachdem Maus und Meldung weg sind.
const HIDE_AFTER: u32 = 1500;
pub const TIMER_STATUS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusBtn {
    Prev,
    Next,
    Help,
    Menu,
    ZoomOut,
    ZoomIn,
    /// Kalenderdatei: in den Kalender übernehmen (Standardprogramm der Endung).
    Calendar,
}

#[derive(Default)]
pub(crate) struct Status {
    pub hits: Vec<(StatusBtn, [f32; 4])>,
    pub hover: Option<StatusBtn>,
    /// Vollbild: Maus im unteren Bereich.
    pub peek: bool,
    /// Vollbild: Zeile noch sichtbar (bis der Timer sie ausblendet).
    pub shown: bool,
}

impl App {
    /// Startfenster (noch keine Datei geöffnet).
    pub(super) fn start_screen(&self) -> bool {
        self.current.is_none() && self.files.is_empty() && self.next_id == 1
    }

    /// Vollbild oder mit N ausgeblendet: die Zeile liegt über dem Bild und erscheint nur bei Bedarf.
    pub(super) fn status_auto(&self) -> bool {
        self.fullscreen.is_some() || !self.show_nav
    }

    /// Höhe, die die Statuszeile vom Dokument abzieht (im Vollbild liegt sie darüber).
    pub(super) fn status_h(&self) -> f32 {
        if self.status_auto() || self.start_screen() { 0.0 } else { STATUS_H * self.ui() }
    }

    fn status_visible(&self) -> bool {
        !self.start_screen() && (!self.status_auto() || self.status.shown || self.status.peek || self.toast.is_some())
    }

    /// Oberkante der Statuszeile (auch im Vollbild, wenn sie eingeblendet ist).
    fn status_top(&self) -> f32 {
        self.vh - STATUS_H * self.ui()
    }

    pub(super) fn draw_status(&mut self, gpu: &mut Gpu) {
        self.status.hits.clear();
        if !self.status_visible() {
            return;
        }
        let u = self.ui();
        let (y, h) = (self.status_top(), STATUS_H * u);
        gpu.fill(rect(0.0, y, self.vw, h), SURFACE(), 1.0);
        gpu.fill(rect(0.0, y, self.vw, 1.0 * u), LINE(), 1.0);
        let (bh, by) = (24.0 * u, y + 2.0 * u);
        let small = Font::new(12.0 * u);
        let glyph = Font::new(12.0 * u).icons().center();
        let press = self.press;
        let btn = |gpu: &mut Gpu, hover: bool, r: [f32; 4]| {
            let rr = rect(r[0], r[1], r[2], r[3]);
            if hover {
                gpu.round(rr, 4.0 * u, HOVER(), 1.0);
            }
            gpu.press(rr, 4.0 * u, Face::Plain, press.amount(&r), u);
        };
        // ‹ ›: an Anfang und Ende des Ordners blass.
        let n = self.files.len();
        let mut x = 4.0 * u;
        for (b, g, on) in [(StatusBtn::Prev, "\u{E76B}", self.index > 0), (StatusBtn::Next, "\u{E76C}", self.index + 1 < n)] {
            let r = [x, by, 28.0 * u, bh];
            btn(gpu, on && self.status.hover == Some(b), r);
            gpu.label(g, rect(r[0], r[1], r[2], r[3]), TEXT(), if on { 1.0 } else { 0.4 }, glyph);
            if on {
                self.status.hits.push((b, r));
            }
            x += 28.0 * u;
        }
        // Rechts: Menü, davor Hilfe (unter 560 px nur die Symbole, ebenso solange eine lange Meldung den Platz braucht).
        let long = self.toast.as_ref().is_some_and(|(msg, _)| gpu.measure(msg, small, 0.0).0 > self.vw - 440.0 * u);
        let words = self.vw >= 560.0 * u && !long;
        let mut right = self.vw - 4.0 * u;
        for (b, g, word, key) in [(StatusBtn::Menu, "\u{E700}", t("Menü", "Menu"), ""), (StatusBtn::Help, "\u{E897}", t("Hilfe", "Help"), "F1")] {
            let tw = if words { gpu.measure(word, small, 0.0).0 } else { 0.0 };
            let kw = if words && !key.is_empty() { gpu.measure(key, small.bold(), 0.0).0 + 6.0 * u } else { 0.0 };
            let w = 8.0 * u + 12.0 * u + if words { 6.0 * u + tw } else { 0.0 } + kw + 8.0 * u;
            let r = [right - w, by, w, bh];
            btn(gpu, self.status.hover == Some(b), r);
            let mut gx = r[0] + 8.0 * u;
            gpu.label(g, rect(gx, by, 12.0 * u, bh), TEXT(), 1.0, glyph);
            gx += 18.0 * u;
            if words {
                gpu.label(word, rect(gx, by, tw + 2.0 * u, bh), TEXT(), 1.0, small);
                if !key.is_empty() {
                    gpu.label(key, rect(gx + tw + 6.0 * u, by, kw, bh), MUTED(), 1.0, small.bold());
                }
            }
            self.status.hits.push((b, r));
            right -= w + 4.0 * u;
        }
        // Kalenderdatei: „In Kalender übernehmen“ (öffnet das Standardprogramm, z. B. Outlook).
        if self.is_calendar() && self.vw >= 400.0 * u {
            let word = t("In Kalender übernehmen", "Add to calendar");
            let tw = if words { gpu.measure(word, small, 0.0).0 } else { 0.0 };
            let w = 8.0 * u + 12.0 * u + if words { 6.0 * u + tw } else { 0.0 } + 8.0 * u;
            let r = [right - w, by, w, bh];
            let (rr, hot, k) = (rect(r[0], r[1], r[2], r[3]), self.status.hover == Some(StatusBtn::Calendar), self.press.amount(&r));
            gpu.round(rr, 4.0 * u, if hot { ACCENT() } else { HOVER() }, 1.0);
            gpu.press(rr, 4.0 * u, if hot { Face::Accent } else { Face::Neutral }, k, u);
            let ink = if hot { accent_ink(k) } else { TEXT() };
            gpu.label("\u{E787}", rect(r[0] + 8.0 * u, by, 12.0 * u, bh), ink, 1.0, glyph);
            if words {
                gpu.label(word, rect(r[0] + 26.0 * u, by, tw + 2.0 * u, bh), ink, 1.0, small);
            }
            self.status.hits.push((StatusBtn::Calendar, r));
            right -= w + 4.0 * u;
        }
        // Zoom − und + (nur mit Ansicht, ab 400 px).
        if self.view.is_some() && self.grid_mode().is_none() && self.vw >= 400.0 * u {
            right -= 4.0 * u;
            for (b, g) in [(StatusBtn::ZoomIn, "\u{E710}"), (StatusBtn::ZoomOut, "\u{E738}")] {
                let r = [right - 28.0 * u, by, 28.0 * u, bh];
                btn(gpu, self.status.hover == Some(b), r);
                gpu.label(g, rect(r[0], r[1], r[2], r[3]), TEXT(), 1.0, glyph);
                self.status.hits.push((b, r));
                right -= 28.0 * u;
            }
            right -= 4.0 * u;
        }
        // Datei nicht darstellbar: als Fehler stehen lassen, solange sie gezeigt wird.
        let failed = self.cur().is_some_and(|d| d.error.is_some()).then(|| (t("Datei nicht darstellbar", "File cannot be displayed").to_string(), true));
        let idle = self.idle_text();
        // Zähler (unter 400 px weg) und Trenner, dieser nur, wenn dahinter etwas steht.
        let more = self.toast.is_some() || failed.is_some() || matches!(self.status.hover, Some(StatusBtn::Prev | StatusBtn::Next | StatusBtn::ZoomIn | StatusBtn::ZoomOut)) || !idle.is_empty();
        if n > 0 && self.vw >= 400.0 * u {
            let count = format!("{} / {n}", self.index + 1);
            let cw = gpu.measure(&count, small, 0.0).0;
            x += 8.0 * u;
            gpu.label(&count, rect(x, y, cw + 2.0 * u, h), MUTED(), 1.0, small);
            x += cw + 12.0 * u;
            if more {
                gpu.fill(rect(x, y + 7.0 * u, 1.0 * u, 14.0 * u), HOVER(), 1.0);
            }
            x += 12.0 * u;
        } else {
            x += 8.0 * u;
        }
        // Meldung bzw. Ruhetext; über ‹ › dessen Bedeutung.
        let w = (right - x - 8.0 * u).max(0.0);
        let hint = match self.status.hover {
            Some(StatusBtn::Prev) => Some(t("Vorige Datei (←)", "Previous file (←)")),
            Some(StatusBtn::Next) => Some(t("Nächste Datei (→)", "Next file (→)")),
            Some(StatusBtn::ZoomIn) => Some(t("Vergrößern (+)", "Zoom in (+)")),
            Some(StatusBtn::ZoomOut) => Some(t("Verkleinern (−)", "Zoom out (−)")),
            Some(StatusBtn::Calendar) => Some(t("Mit dem Kalenderprogramm öffnen (Enter)", "Open in the calendar app (Enter)")),
            _ => None,
        };
        match (self.toast.as_ref().or(failed.as_ref()), hint) {
            (_, Some(t)) => gpu.label(t, rect(x, y, w, h), MUTED(), 1.0, small),
            (Some((msg, error)), _) => {
                let (mark, sign) = if *error { (WARN(), "\u{E7BA}") } else { (ACCENT(), "\u{E73E}") };
                let tw = (w - 20.0 * u).max(0.0);
                let msg = fit_path(gpu, msg, small, tw);
                gpu.fill(rect(x - 12.0 * u, y + 1.0 * u, 3.0 * u, h - 1.0 * u), mark, 1.0);
                gpu.label(sign, rect(x, y, 12.0 * u, h), mark, 1.0, glyph);
                gpu.label(&msg, rect(x + 20.0 * u, y, tw, h), TEXT(), 1.0, small);
            }
            (None, None) => {
                gpu.label(&idle, rect(x, y, w, h), MUTED(), 1.0, small);
            }
        }
    }

    /// Wird eine Kalenderdatei angezeigt?
    fn is_calendar(&self) -> bool {
        self.cur()
            .and_then(|d| d.path.extension())
            .is_some_and(|e| ["ics", "ical", "ifb"].iter().any(|c| e.eq_ignore_ascii_case(c)))
    }

    /// Ruhetext: Seite und Zoom.
    fn idle_text(&self) -> String {
        if self.grid_mode().is_some() {
            return t("Rasteransicht · 1 zurück zu einer Seite", "Grid view · 1 back to a single page").into();
        }
        let Some(v) = &self.view else { return String::new() };
        let zoom = format!("{:.0} %", v.scale() * 100.0);
        if v.page_count() > 1 { tr!("Seite {} von {} · {zoom}", "Page {} of {} · {zoom}", v.current_page() + 1, v.page_count()) } else { zoom }
    }

    fn status_hit(&self, x: f32, y: f32) -> Option<StatusBtn> {
        self.status.hits.iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(b, _)| *b)
    }

    /// Liegt der Punkt auf der Statuszeile?
    pub(super) fn on_status(&self, y: f32) -> bool {
        self.status_visible() && y >= self.status_top()
    }

    /// Maus bewegt: Hover der Knöpfe, im Vollbild ein- und ausblenden.
    pub(super) fn status_mouse(&mut self, x: f32, y: f32) {
        let hover = if self.on_status(y) { self.status_hit(x, y) } else { None };
        if hover != self.status.hover {
            self.status.hover = hover;
            self.dirty = true;
        }
        if self.status_auto() {
            let peek = y >= self.vh - REVEAL_H * self.ui();
            if peek != self.status.peek {
                self.status.peek = peek;
                if peek {
                    self.status.shown = true;
                    self.dirty = true;
                } else {
                    self.status_hide_later();
                }
            }
        }
    }

    /// Maus hat das Fenster verlassen.
    pub(super) fn status_leave(&mut self) {
        if self.status.hover.take().is_some() {
            self.dirty = true;
        }
        if self.status.peek {
            self.status.peek = false;
            self.status_hide_later();
        }
    }

    /// Vollbild: Zeile nach kurzer Zeit ausblenden, wenn weder Maus noch Meldung sie halten.
    pub(super) fn status_hide_later(&mut self) {
        if self.status_auto() {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_STATUS, HIDE_AFTER, None);
            }
        }
    }

    pub(super) fn status_timer(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_STATUS);
        }
        if !self.status.peek && self.toast.is_none() && self.status.shown {
            self.status.shown = false;
            self.dirty = true;
        }
    }

    /// Klick (losgelassen) auf die Statuszeile. true = verbraucht (auch neben den Knöpfen).
    pub(super) fn status_click(&mut self, x: f32, y: f32) -> bool {
        if !self.on_status(y) {
            return false;
        }
        match self.status_hit(x, y) {
            Some(StatusBtn::Prev) => self.step_file(-1),
            Some(StatusBtn::Next) => self.step_file(1),
            Some(StatusBtn::Help) => self.toggle_help(),
            Some(StatusBtn::ZoomIn) => self.zoom_center(1.25),
            Some(StatusBtn::ZoomOut) => self.zoom_center(0.8),
            Some(StatusBtn::Calendar) => self.edit(),
            Some(StatusBtn::Menu) => {
                if let Some((_, r)) = self.status.hits.iter().find(|(b, _)| *b == StatusBtn::Menu) {
                    let mut pt = POINT { x: (r[0] + r[2]) as i32, y: r[1] as i32 };
                    unsafe {
                        let _ = ClientToScreen(self.hwnd, &mut pt);
                    }
                    self.show_menu(crate::menu::Anchor::Above { right: pt.x, bottom: pt.y }, false);
                }
            }
            None => {}
        }
        true
    }
}

/// Meldung auf die Breite `w` bringen: ein Pfad darin wird in der Mitte gekürzt
/// („C:\…\Ordner\Datei.pdf“), damit der Dateiname sichtbar bleibt.
fn fit_path(gpu: &mut Gpu, msg: &str, f: Font, w: f32) -> String {
    if gpu.measure(msg, f, 0.0).0 <= w {
        return msg.to_string();
    }
    let start = msg.char_indices().map(|(i, _)| i).find(|&i| msg[i..].starts_with("\\\\") || msg.get(i + 1..i + 3) == Some(":\\"));
    let Some(start) = start else {
        // Ohne Pfad: den Namen in Anführungszeichen kürzen, damit der Grund dahinter lesbar bleibt.
        let (Some(a), Some(b)) = (msg.find(['„', '“']), msg.rfind(['“', '”'])) else { return msg.to_string() };
        let a = a + '„'.len_utf8();
        if a >= b {
            return msg.to_string();
        }
        let (pre, name, post) = (&msg[..a], &msg[a..b], &msg[b..]);
        return format!("{pre}{}{post}", shorten_middle(name, |n| gpu.measure(&format!("{pre}{n}{post}"), f, 0.0).0 <= w));
    };
    let (pre, path) = msg.split_at(start);
    let parts: Vec<&str> = path.split('\\').collect();
    if parts.len() < 3 {
        return msg.to_string();
    }
    let mut short = msg.to_string();
    for k in 1..parts.len() - 1 {
        short = format!("{pre}{}\\…\\{}", parts[0], parts[k + 1..].join("\\"));
        if gpu.measure(&short, f, 0.0).0 <= w {
            break;
        }
    }
    short
}
