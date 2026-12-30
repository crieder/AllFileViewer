//! Statuszeile unten (GUI-Vorgabe 1.7.0): Blättern ‹ ›, Zähler, Meldungen bzw. Ruhetext (Seite, Zoom),
//! „Hilfe F1“ und „Menü“. Im Fenster immer da; im Vollbild über dem Bild, sobald die Maus in die
//! unteren 48 px kommt oder eine Meldung eintrifft. Im Startfenster gibt es keine.

use super::*;
use crate::cleanup::{Found, Saved};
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
    /// Kalenderdatei: Termin als QR-Code.
    EventQr,
    /// Knopf der Meldung (`Notice`).
    Notice,
}

/// Knöpfe bei Kalenderdateien von rechts nach links: Symbol und Beschriftung.
const CALENDAR: [(StatusBtn, &str, (&str, &str)); 2] =
    [(StatusBtn::Calendar, "\u{E787}", ("In Kalender übernehmen", "Add to calendar")), (StatusBtn::EventQr, "\u{ED14}", ("QR-Code", "QR code"))];

/// Was der Knopf einer Meldung tut.
pub(crate) enum NoticeAct {
    /// Fenster „Defekte Einträge bereinigen“ öffnen.
    Review(Found),
    /// Bereinigung zurücknehmen.
    Undo(Saved),
}

/// Zusatz zur Meldung in der Statuszeile: Knopf, kürzbarer Programmname und Kurztext bei wenig Platz.
pub(crate) struct Notice {
    pub act: NoticeAct,
    /// Name in der Meldung, der sich kürzen lässt.
    pub name: Option<String>,
    pub short: String,
    /// Sekunden bis zum Ausblenden; ruht unter der Maus und mit Fokus.
    pub left: u8,
    /// Der Hinweis war schon zu sehen (dann kommt er für dieses Programm nicht wieder).
    seen: bool,
    shield: Option<Bitmap>,
}

impl Notice {
    pub fn new(act: NoticeAct, name: Option<String>, short: impl Into<String>) -> Notice {
        Notice { act, name, short: short.into(), left: 30, seen: false, shield: None }
    }

    fn face(&self) -> (&'static str, &'static str) {
        match self.act {
            NoticeAct::Review(_) => ("\u{E7B3}", t("Ansehen …", "Review…")),
            NoticeAct::Undo(_) => ("\u{E7A7}", t("Rückgängig", "Undo")),
        }
    }

    fn needs_admin(&self) -> bool {
        matches!(&self.act, NoticeAct::Undo(s) if s.needs_admin())
    }
}

/// Aufteilung der Statuszeile, solange eine Meldung mit Knopf dasteht.
struct Fit {
    words: bool,
    zoom: bool,
    count: bool,
    msg: String,
}

#[derive(Default)]
pub(crate) struct Status {
    pub hits: Vec<(StatusBtn, [f32; 4])>,
    pub hover: Option<StatusBtn>,
    /// Fläche der Meldung; `short` = sie steht gekürzt da, der volle Satz kommt im Mouse-Over.
    pub msg: [f32; 4],
    pub short: bool,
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

    /// Breite der Knöpfe „Hilfe“ und „Menü“ samt Abständen.
    fn help_menu_w(gpu: &mut Gpu, u: f32, words: bool) -> f32 {
        if !words {
            return 2.0 * 32.0 * u;
        }
        let small = Font::new(12.0 * u);
        let w = gpu.measure(t("Menü", "Menu"), small, 0.0).0 + gpu.measure(t("Hilfe", "Help"), small, 0.0).0 + gpu.measure("F1", small.bold(), 0.0).0;
        w + 2.0 * 38.0 * u + 6.0 * u
    }

    fn has_zoom(&self) -> bool {
        self.view.is_some() && self.grid_mode().is_none() && self.vw >= 400.0 * self.ui()
    }

    /// Meldung mit Knopf bei wenig Platz: der Reihe nach Beschriftungen, Programmname, Zoomknöpfe und
    /// Zähler opfern, zuletzt den Satz. Der Knopf bleibt immer ganz.
    fn fit_notice(&mut self, gpu: &mut Gpu) -> Option<Fit> {
        let u = self.ui();
        let small = Font::new(12.0 * u);
        let (notice, (msg, _)) = (self.notice.as_ref()?, self.toast.as_ref()?);
        let button = gpu.measure(notice.face().1, small, 0.0).0 + 38.0 * u + if notice.needs_admin() { 22.0 * u } else { 0.0 };
        let count_w = if self.files.is_empty() { 8.0 * u } else { gpu.measure(&format!("{} / {}", self.index + 1, self.files.len()), small, 0.0).0 + 32.0 * u };
        let can_zoom = self.has_zoom();
        let calendar = |gpu: &mut Gpu, words: bool| match (self.is_calendar(), words) {
            (false, _) => 0.0,
            (true, false) => 64.0 * u,
            (true, true) => CALENDAR.iter().map(|b| gpu.measure(t(b.2.0, b.2.1), small, 0.0).0 + 38.0 * u).sum(),
        };
        // Pfeile links und Ränder: 4 + 56 + 4 + 8, Balken und Symbol vor dem Text: 20.
        let mut room = |words: bool, zoom: bool, count: bool| {
            let sides = Self::help_menu_w(gpu, u, words) + calendar(gpu, words) + button + if count { count_w } else { 8.0 * u } + if zoom && can_zoom { 64.0 * u } else { 0.0 };
            self.vw - sides - 92.0 * u
        };
        let steps = [(true, true, true), (false, true, true), (false, false, true), (false, false, false)].map(|(w, z, c)| (w, z, c, room(w, z, c)));
        let full = gpu.measure(msg, small, 0.0).0;
        for (i, &(words, zoom, count, w)) in steps.iter().enumerate() {
            if full <= w {
                return Some(Fit { words, zoom, count, msg: msg.clone() });
            }
            // Ab Stufe 2 mit gekürztem Namen, mindestens 8 Zeichen bleiben.
            let Some((name, (pre, post))) = notice.name.as_ref().filter(|_| i > 0).and_then(|n| Some((n, msg.split_once(n.as_str())?))) else { continue };
            let short = shorten_middle(name, |n| gpu.measure(&format!("{pre}{n}{post}"), small, 0.0).0 <= w);
            if short.chars().count() > 8 {
                return Some(Fit { words, zoom, count, msg: format!("{pre}{short}{post}") });
            }
        }
        // Kurztext; Zähler und Zoomknöpfe kommen zurück, wenn er daneben passt.
        let sw = gpu.measure(&notice.short, small, 0.0).0;
        let &(words, zoom, count, _) = steps[1..].iter().find(|s| sw <= s.3).unwrap_or(&steps[3]);
        Some(Fit { words, zoom, count, msg: notice.short.clone() })
    }

    pub(super) fn draw_status(&mut self, gpu: &mut Gpu) {
        self.status.hits.clear();
        self.status.short = false;
        if !self.status_visible() {
            return;
        }
        let u = self.ui();
        let fit = self.fit_notice(gpu);
        self.status.short = fit.as_ref().is_some_and(|f| self.toast.as_ref().is_some_and(|t| t.0 != f.msg));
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
        let words = fit.as_ref().map_or(self.vw >= 560.0 * u && !long, |f| f.words);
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
        // Kalenderdatei: „In Kalender übernehmen“ (öffnet das Standardprogramm, z. B. Outlook) und „QR-Code“.
        let calendar = self.is_calendar() && self.vw >= 400.0 * u;
        for (b, sign, word) in CALENDAR.into_iter().filter(|_| calendar) {
            let word = t(word.0, word.1);
            let tw = if words { gpu.measure(word, small, 0.0).0 } else { 0.0 };
            let w = 8.0 * u + 12.0 * u + if words { 6.0 * u + tw } else { 0.0 } + 8.0 * u;
            let r = [right - w, by, w, bh];
            let off = b == StatusBtn::EventQr && !self.no_event().is_empty();
            let (rr, hot, k) = (rect(r[0], r[1], r[2], r[3]), !off && self.status.hover == Some(b), if off { 0.0 } else { self.press.amount(&r) });
            gpu.round(rr, 4.0 * u, if hot { ACCENT() } else { HOVER() }, if off { 0.5 } else { 1.0 });
            if !off {
                gpu.press(rr, 4.0 * u, if hot { Face::Accent } else { Face::Neutral }, k, u);
            }
            let ink = if off { MUTED() } else if hot { accent_ink(k) } else { TEXT() };
            gpu.label(sign, rect(r[0] + 8.0 * u, by, 12.0 * u, bh), ink, 1.0, glyph);
            if words {
                gpu.label(word, rect(r[0] + 26.0 * u, by, tw + 2.0 * u, bh), ink, 1.0, small);
            }
            self.status.hits.push((b, r));
            right -= w + 4.0 * u;
        }
        if let Some(n) = &mut self.notice {
            let (icon, word) = n.face();
            let tw = gpu.measure(word, small, 0.0).0;
            let admin = n.needs_admin();
            let extra = if admin { 22.0 * u } else { 0.0 };
            let w = 34.0 * u + tw + extra;
            let r = [right - w, by, w, bh];
            let (rr, hot, k) = (rect(r[0], r[1], r[2], r[3]), self.status.hover == Some(StatusBtn::Notice), self.press.amount(&r));
            gpu.round(rr, 4.0 * u, if hot { ACCENT() } else { HOVER() }, 1.0);
            gpu.press(rr, 4.0 * u, if hot { Face::Accent } else { Face::Neutral }, k, u);
            let ink = if hot { accent_ink(k) } else { TEXT() };
            let mut bx = r[0] + 8.0 * u;
            if admin {
                if n.shield.is_none() {
                    n.shield = crate::dlgwin::shield(gpu, (16.0 * u).round() as i32);
                }
                if let Some(b) = &n.shield {
                    gpu.draw(b, rect(bx.round(), (by + 4.0 * u).round(), 16.0 * u, 16.0 * u), None, true);
                }
                bx += extra;
            }
            gpu.label(icon, rect(bx, by, 12.0 * u, bh), ink, 1.0, glyph);
            gpu.label(word, rect(bx + 18.0 * u, by, tw + 2.0 * u, bh), ink, 1.0, small);
            if self.focus == Some(Focus::Notice) {
                gpu.round_line(rr, 4.0 * u, if hot { TEXT() } else { ACCENT() }, 1.0, 2.0 * u);
            }
            self.status.hits.push((StatusBtn::Notice, r));
            right -= w + 4.0 * u;
            // Ab jetzt gilt das Programm als gemeldet.
            if let (NoticeAct::Review(f), false) = (&n.act, n.seen) {
                f.programs.iter().for_each(|p| super::clean::mark_told(&p.key));
            }
            n.seen = true;
        }
        // Zoom − und + (nur mit Ansicht, ab 400 px).
        if self.has_zoom() && fit.as_ref().is_none_or(|f| f.zoom) {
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
        let failed = self.cur().is_some_and(|d| d.error.is_some()).then(|| (t("Datei nicht darstellbar", "File cannot be displayed").to_string(), Sign::Warn));
        let idle = self.idle_text();
        // Zähler (unter 400 px weg) und Trenner, dieser nur, wenn dahinter etwas steht.
        let more = self.toast.is_some() || failed.is_some() || !idle.is_empty();
        if n > 0 && fit.as_ref().map_or(self.vw >= 400.0 * u, |f| f.count) {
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
        // Meldung bzw. Ruhetext.
        let w = (right - x - 8.0 * u).max(0.0);
        match self.toast.as_ref().or(failed.as_ref()) {
            Some((msg, sign)) => {
                let (mark, sign) = match sign {
                    Sign::Done => (ACCENT(), "\u{E73E}"),
                    Sign::Info => (ACCENT(), "\u{E946}"),
                    Sign::Warn => (WARN(), "\u{E7BA}"),
                };
                let tw = (w - 20.0 * u).max(0.0);
                let msg = fit.map_or_else(|| fit_path(gpu, msg, small, tw), |f| f.msg);
                self.status.msg = [x, y, 20.0 * u + gpu.measure(&msg, small, 0.0).0.min(tw), h];
                gpu.fill(rect(x - 12.0 * u, y + 1.0 * u, 3.0 * u, h - 1.0 * u), mark, 1.0);
                gpu.label(sign, rect(x, y, 12.0 * u, h), mark, 1.0, glyph);
                gpu.label(&msg, rect(x + 20.0 * u, y, tw, h), TEXT(), 1.0, small);
            }
            None => {
                gpu.label(&idle, rect(x, y, w, h), MUTED(), 1.0, small);
            }
        }
    }

    /// Wird eine Kalenderdatei angezeigt?
    pub(super) fn is_calendar(&self) -> bool {
        self.cur()
            .and_then(|d| d.path.extension())
            .is_some_and(|e| ["ics", "ical", "ifb"].iter().any(|c| e.eq_ignore_ascii_case(c)))
    }

    /// Kalenderdatei ohne Termin (nur Aufgaben, Notizen oder belegte Zeiten): der Grund, warum es keinen
    /// QR-Code gibt; sonst leer.
    pub(super) fn no_event(&self) -> &'static str {
        let Some(d) = self.cur().filter(|_| self.is_calendar()) else { return "" };
        let has = d.has_event.get().unwrap_or_else(|| {
            // Nicht lesbar: Den Fehler nennt erst der Knopf.
            let has = crate::eventdlg::read(&d.path).map_or(true, |text| afv_core::eventqr::has_event(&text));
            d.has_event.set(Some(has));
            has
        });
        if has { "" } else { t("Diese Datei enthält keinen Termin.", "This file contains no event.") }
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
            Some(StatusBtn::EventQr) => {
                if self.no_event().is_empty() {
                    self.event_qr();
                }
            }
            Some(StatusBtn::Notice) => self.notice_run(),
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
