//! Fenster „Defekte Einträge bereinigen“ und „Bereinigung rückgängig machen“, in der Optik von „Update
//! bereit“. Es bleibt offen, solange Windows nach Administratorrechten fragt, und schließt mit dem Ergebnis.
//! Kopf und Knöpfe stehen fest, dazwischen rollt der Inhalt.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use afv_core::lang::t;
use afv_core::tr;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::cleanup::{self, Found, Outcome, Program, Reason, Saved, Scope};
use crate::dlgwin::{self, FOOT, Frame, HEAD, Look, SIDE, W};
use crate::gpu::theme::*;
use crate::gpu::{Bitmap, Font, Gpu, rect};
use crate::tip::{Target, Tip, Tips};

/// Hinweiszeile über den Knöpfen (zwei Zeilen Text).
const NOTE: f32 = 48.0;
/// Feld eines Dateityps und Zeilenabstand; mehr als `CHIP_ROWS` Zeilen rollen.
const CHIP_H: f32 = 24.0;
const CHIP_STEP: f32 = 30.0;
const CHIP_ROWS: usize = 4;
/// Dasselbe für die Dateitypen zum Verknüpfen.
const PICK_H: f32 = 28.0;
const PICK_STEP: f32 = 36.0;
const TIMER_WORK: usize = 1;
/// Nach dem Verknüpfen: Hat der Benutzer in den Einstellungen von Windows gewählt?
const TIMER_LINK: usize = 2;

/// Anzeigename eines Programms.
pub fn shown(name: Option<&str>) -> String {
    match name {
        Some(n) if !n.is_empty() => n.into(),
        _ => t("Unbekanntes Programm", "Unknown app").into(),
    }
}

/// Ein Programm im Fenster.
struct Line {
    name: String,
    /// Kennung, wie Windows sie führt; leer = unbekannt.
    id: String,
    /// Grund; beim Rückgängigmachen das Datum.
    reason: String,
    /// Dateityp und ob der defekte Eintrag dort das Standardprogramm ist.
    exts: Vec<(String, bool)>,
    checked: bool,
    open: bool,
    /// Bildlauf der Dateitypen und seine größte Weite.
    scroll: f32,
    max: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Check(usize),
    Arrow(usize),
    /// Dateitypen, die rollen.
    Chips(usize),
    /// Kästchen „mit AllroundFileViewer öffnen“ und ein Dateityp darunter.
    Link,
    Ext(usize),
    /// Liste der Dateitypen auf- und zuklappen, „Alle“ und „Keine“.
    List,
    All,
    None,
    Cancel,
    Go,
}

/// Ein betroffener Dateityp, der sich mit dem Viewer verknüpfen lässt.
struct Ext {
    /// Endung ohne Punkt.
    name: String,
    on: bool,
    /// Windows öffnet ihn schon mit dem Viewer.
    ours: bool,
    /// Windows führt solche Dateien aus: nie selbst eintragen.
    locked: bool,
    /// Funktionierendes Standardprogramm.
    app: Option<String>,
    /// Der Viewer ließ sich nicht eintragen.
    failed: bool,
    /// Zeile in der Liste.
    row: usize,
}

impl Ext {
    fn free(&self) -> bool {
        !self.ours && !self.locked
    }

    /// „.png · Fotos“, lange Programmnamen gekürzt.
    fn label(&self) -> String {
        match &self.app {
            Some(a) if a.chars().count() > 16 => format!(".{} · {}…", self.name, a.chars().take(15).collect::<String>().trim_end()),
            Some(a) => format!(".{} · {a}", self.name),
            None => format!(".{}", self.name),
        }
    }
}

/// Ergebnis und die Dateitypen, die sich nicht verknüpfen ließen.
type Done = (Outcome, Vec<String>);

enum Work {
    Clean(Found),
    Undo(Saved),
}

struct Dlg {
    gpu: Gpu,
    u: f32,
    work: Work,
    lines: Vec<Line>,
    shield: Option<Bitmap>,
    /// Klickflächen im Inhalt (Fensterkoordinaten), beim Zeichnen gesetzt.
    hits: Vec<(Hot, D2D_RECT_F)>,
    /// Namen der Programme (Zeile, Fläche).
    names: Vec<(usize, D2D_RECT_F)>,
    h: f32,
    content: f32,
    scroll: f32,
    hot: Option<Hot>,
    focus: Hot,
    down: Option<Hot>,
    key: Option<VIRTUAL_KEY>,
    canceled: bool,
    approved: Arc<AtomicBool>,
    running: Option<JoinHandle<Done>>,
    /// Verknüpfen gewünscht; die Dateitypen aller Programme und der gewählte für die Pfeiltasten.
    link: bool,
    exts: Vec<Ext>,
    at: usize,
    /// Liste aufgeklappt, ihr Bildlauf und dessen größte Weite.
    listed: bool,
    pick_scroll: f32,
    pick_max: f32,
    /// Bereinigt und verknüpft: Das Fenster zeigt je Dateityp den Stand.
    done: Option<Outcome>,
}

/// Haken-Zeilen: entfernt, bleibt, gesichert.
fn promises() -> [&'static str; 3] {
    [
        t("Entfernt werden nur die defekten Einträge in Windows.", "Only the broken entries in Windows are removed."),
        t("Deine Dateien und alle funktionierenden Einträge bleiben.", "Your files and all working entries are kept."),
        t("Vorher werden die Einträge gesichert, Du kannst sie wiederherstellen.", "The entries are backed up first, you can restore them."),
    ]
}

impl Dlg {
    fn cleaning(&self) -> bool {
        matches!(self.work, Work::Clean(_))
    }

    /// Gewählte Programme.
    fn chosen(&self) -> Vec<Program> {
        match &self.work {
            Work::Clean(f) => f.programs.iter().zip(&self.lines).filter(|(_, l)| l.checked).map(|(p, _)| p.clone()).collect(),
            Work::Undo(_) => Vec::new(),
        }
    }

    /// Dateitypen, die verknüpft werden sollen; auch die von Programmen ohne Haken.
    fn wanted(&self) -> Vec<usize> {
        (0..self.exts.len()).filter(|&i| self.linkable() && self.link && self.exts[i].on && self.exts[i].free()).collect()
    }

    /// Kein Programm angehakt, aber Dateitypen zum Verknüpfen: Entfernt wird nichts.
    fn only_link(&self) -> bool {
        self.lines.iter().all(|l| !l.checked) && !self.wanted().is_empty()
    }

    /// Im Ergebnis: Dateitypen, bei denen der Benutzer noch selbst wählen muss.
    fn open_exts(&self) -> usize {
        self.exts.iter().filter(|e| e.on && !e.ours && !e.failed).count()
    }

    /// Ergebnis beim Schließen; wurde nur verknüpft, gibt es nichts zu melden.
    fn result(&mut self) -> Option<Outcome> {
        self.done.take().filter(|_| self.lines.iter().any(|l| l.checked))
    }

    /// Stand neu auslesen; true = etwas ist anders.
    fn refresh(&mut self) -> bool {
        let mut changed = false;
        for e in self.exts.iter_mut().filter(|e| e.on && !e.ours) {
            e.ours = crate::setup::opens_with_us(&e.name);
            changed |= e.ours;
        }
        changed
    }

    fn needs_admin(&self) -> bool {
        if self.done.is_some() {
            return false;
        }
        match &self.work {
            Work::Clean(_) => self.chosen().iter().any(|p| p.has(Scope::Machine)),
            Work::Undo(s) => s.needs_admin(),
        }
    }

    fn can_go(&self) -> bool {
        self.running.is_none() && (self.done.is_some() || self.lines.iter().any(|l| l.checked) || !self.wanted().is_empty())
    }

    /// Text der Hinweiszeile; true = Warnung.
    fn note(&self) -> (String, bool) {
        if self.done.is_some() {
            return Default::default();
        }
        if self.running.is_some() {
            let wait = self.needs_admin() && !self.approved.load(Ordering::Relaxed);
            let busy = if self.only_link() { t("Wird verknüpft …", "Linking…") } else if self.cleaning() { t("Wird bereinigt …", "Cleaning up…") } else { t("Wird wiederhergestellt …", "Restoring…") };
            return (if wait { t("Wartet auf Windows …", "Waiting for Windows…") } else { busy }.into(), false);
        }
        if self.canceled {
            return (t("Abgebrochen, es wurde nichts geändert.", "Canceled, nothing was changed.").into(), true);
        }
        if self.needs_admin() {
            let s = t(
                "Gilt für alle Benutzer. Windows fragt gleich nach Administratorrechten und nennt AllroundFileViewer dabei „Unbekannter Herausgeber“.",
                "Applies to all users. Windows will ask for administrator rights and show AllroundFileViewer as “Unknown publisher”.",
            );
            return (s.into(), false);
        }
        if matches!(&self.work, Work::Clean(f) if f.rest) && !self.only_link() {
            let s = t(
                "Bereinigt nur Deine eigenen Einträge. Was für alle Benutzer gilt, kann ein Administrator an seinem Konto bereinigen.",
                "Cleans up only your own entries. An administrator can clean up those for all users in their own account.",
            );
            return (s.into(), false);
        }
        (String::new(), false)
    }

    /// Oberkante der Fußleiste. Ihr Platz für Hinweise bleibt gleich hoch, damit die Knöpfe nicht springen.
    fn foot_top(&self) -> f32 {
        let note = match &self.work {
            _ if self.done.is_some() => false,
            Work::Clean(f) => f.rest || f.programs.iter().any(|p| p.has(Scope::Machine)),
            Work::Undo(s) => s.needs_admin(),
        };
        self.h - (FOOT + if note { NOTE } else { 0.0 }) * self.u
    }

    fn view(&self) -> f32 {
        self.foot_top() - HEAD * self.u
    }

    /// Knöpfe der Fußleiste; ist alles verknüpft, bleibt nur „Fertig“.
    fn buttons(&mut self) -> Vec<(Hot, D2D_RECT_F, &'static str)> {
        let u = self.u;
        let finish = t("Fertig", "Done");
        let (go, cancel) = match &self.done {
            Some(_) if self.open_exts() == 0 => (finish, None),
            Some(_) => (t("Einstellungen öffnen", "Open settings"), Some(finish)),
            None if !self.cleaning() => (t("Wiederherstellen", "Restore"), Some(t("Abbrechen", "Cancel"))),
            None if self.wanted().is_empty() => (t("Bereinigen", "Clean up"), Some(t("Abbrechen", "Cancel"))),
            None if self.only_link() => (t("Verknüpfen", "Link"), Some(t("Abbrechen", "Cancel"))),
            None => (t("Bereinigen und verknüpfen", "Clean up and link"), Some(t("Abbrechen", "Cancel"))),
        };
        let icon = if self.shield.is_some() && self.needs_admin() { 24.0 * u } else { 0.0 };
        let gw = dlgwin::button_w(&mut self.gpu, u, go, true) + icon;
        let (x, y) = ((W - SIDE) * u - gw, self.h - (FOOT - 16.0) * u);
        let mut out = Vec::with_capacity(2);
        if let Some(c) = cancel {
            let cw = dlgwin::button_w(&mut self.gpu, u, c, false);
            out.push((Hot::Cancel, rect(x - 8.0 * u - cw, y, cw, 32.0 * u), c));
        }
        out.push((Hot::Go, rect(x, y, gw, 32.0 * u), go));
        out
    }

    fn hit(&mut self, x: f32, y: f32) -> Option<Hot> {
        let inside = |r: &D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let (cx, cy, cs) = dlgwin::close_rect(W, self.u);
        if inside(&rect(cx, cy, cs, cs)) {
            return Some(Hot::Close);
        }
        if let Some(b) = self.buttons().iter().find(|b| inside(&b.1)) {
            return Some(b.0);
        }
        let (top, bottom) = (HEAD * self.u, self.foot_top());
        self.hits.iter().find(|(_, r)| y >= top && y < bottom && inside(r)).map(|h| h.0)
    }

    /// Mouse-Over-Information unter dem Punkt.
    fn tip_at(&mut self, x: f32, y: f32) -> Option<Target> {
        let hit = self.hit(x, y);
        if hit == Some(Hot::Go) {
            return self.go_tip();
        }
        if let Some(Hot::Ext(i)) = hit {
            return self.ext_tip(i);
        }
        let (top, bottom) = (HEAD * self.u, self.foot_top());
        let inside = |r: &D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let &(i, r) = self.names.iter().find(|(_, r)| y >= top && y < bottom && inside(r))?;
        let l = &self.lines[i];
        (!l.id.is_empty()).then(|| ([r.left, r.top, r.right - r.left, r.bottom - r.top], Tip::new(l.name.as_str(), l.id.as_str())))
    }

    /// Mouse-Over an einem Dateityp zum Verknüpfen.
    fn ext_tip(&self, i: usize) -> Option<Target> {
        let r = self.hits.iter().find(|x| x.0 == Hot::Ext(i))?.1;
        let e = &self.exts[i];
        let text = match &e.app {
            _ if e.locked => t("Windows lässt das bei diesem Dateityp nicht zu.", "Windows does not allow this for this file type.").to_string(),
            _ if e.ours => t("Ist schon mit AllroundFileViewer verknüpft.", "Already linked to AllroundFileViewer.").to_string(),
            Some(app) => tr!("Öffnet sich zurzeit mit „{app}“.", "Currently opens with “{app}”."),
            None => return None,
        };
        Some(([r.left, r.top, r.right - r.left, r.bottom - r.top], Tip::new(format!(".{}", e.name), text)))
    }

    /// Grund, warum „Bereinigen“ gesperrt ist.
    fn go_tip(&mut self) -> Option<Target> {
        if self.running.is_some() || self.done.is_some() || self.can_go() {
            return None;
        }
        let why = if self.linkable() { t("Wähle ein Programm oder einen Dateityp.", "Select an app or a file type.") } else { t("Hake mindestens ein Programm an.", "Select at least one app.") };
        let (_, r, text) = self.buttons().pop()?;
        Some(([r.left, r.top, r.right - r.left, r.bottom - r.top], Tip::new(text, why).above()))
    }

    /// Reihenfolge für die Tabulatortaste.
    fn stops(&self) -> Vec<Hot> {
        let mut v = Vec::new();
        if self.done.is_some() {
            if self.open_exts() > 0 {
                v.push(Hot::Cancel);
            }
            v.push(Hot::Go);
            return v;
        }
        for (i, l) in self.lines.iter().enumerate() {
            if self.lines.len() > 1 {
                if self.cleaning() {
                    v.push(Hot::Check(i));
                }
                v.push(Hot::Arrow(i));
            }
            if l.open && l.max > 0.0 {
                v.push(Hot::Chips(i));
            }
        }
        if self.linkable() {
            v.push(Hot::Link);
            if self.link {
                v.extend([Hot::List, Hot::All, Hot::None]);
                if self.listed {
                    v.push(Hot::Ext(self.at));
                }
            }
        }
        v.push(Hot::Cancel);
        // Auch gesperrt erreichbar: Dann nennt er den Grund.
        v.push(Hot::Go);
        v
    }

    /// Gibt es etwas zu verknüpfen?
    fn linkable(&self) -> bool {
        self.done.is_none() && self.cleaning() && self.exts.iter().any(Ext::free)
    }

    /// Cursortasten in den Dateitypen zum Verknüpfen.
    fn step_ext(&mut self, back: bool) {
        self.at = if back { self.at.saturating_sub(1) } else { (self.at + 1).min(self.exts.len() - 1) };
        self.focus = Hot::Ext(self.at);
        let (top, view) = (self.exts[self.at].row as f32 * PICK_STEP * self.u, (CHIP_ROWS - 1) as f32 * PICK_STEP * self.u);
        self.pick_scroll = self.pick_scroll.clamp((top - view).max(0.0), top);
        self.reveal();
    }

    fn step(&mut self, back: bool) {
        let v = self.stops();
        let at = v.iter().position(|h| *h == self.focus).unwrap_or(0);
        self.focus = v[(at + if back { v.len() - 1 } else { 1 }) % v.len()];
        self.reveal();
    }

    fn reveal(&mut self) {
        // Das gewählte Element in den sichtbaren Teil rollen.
        if let Some(&(_, r)) = self.hits.iter().find(|h| h.0 == self.focus) {
            let (top, bottom, pad) = (HEAD * self.u, self.foot_top(), 8.0 * self.u);
            let d = if r.top < top + pad { r.top - top - pad } else { (r.bottom - bottom + pad).max(0.0) };
            self.scroll_by(d);
        }
    }

    fn scroll_by(&mut self, d: f32) {
        self.scroll = (self.scroll + d).clamp(0.0, (self.content - self.view()).max(0.0));
    }

    /// Dateitypen unter `at` rollen; sind sie am Ende oder ist dort etwas anderes, den ganzen Inhalt.
    fn roll(&mut self, at: Option<Hot>, d: f32) {
        if let Some(Hot::Ext(_)) = at {
            let new = (self.pick_scroll + d).clamp(0.0, self.pick_max);
            if new != self.pick_scroll {
                self.pick_scroll = new;
                return;
            }
        }
        if let Some(Hot::Chips(i)) = at {
            let l = &mut self.lines[i];
            let new = (l.scroll + d).clamp(0.0, l.max);
            if new != l.scroll {
                l.scroll = new;
                return;
            }
        }
        self.scroll_by(d);
    }

    /// Kästchen und Dateitypen zum Verknüpfen; liefert die Unterkante.
    fn link_body(&mut self, y0: f32, draw: bool) -> f32 {
        let (u, left, width, busy) = (self.u, SIDE * self.u, (W - 2.0 * SIDE) * self.u, self.running.is_some());
        let (x, w) = (left + 28.0 * u, width - 28.0 * u);
        let (hot, focus) = (self.hot, self.focus);
        let g = &mut self.gpu;
        let small = Font::new(12.0 * u);
        if draw {
            g.fill(rect(left, y0, width, u), LINE(), 1.0);
        }
        let mut y = y0 + 14.0 * u;
        let r = rect(left, y + 2.0 * u, 16.0 * u, 16.0 * u);
        let note = t("Gilt nur für Dein Windows-Konto und bleibt beim Rückgängigmachen.", "Applies only to your Windows account and stays when you undo the cleanup.");
        let nh = g.measure(note, small.wrap(), w).1;
        if draw {
            check_box(g, u, r, self.link, hot == Some(Hot::Link));
            g.label(t("Dateitypen mit AllroundFileViewer öffnen", "Open file types with AllroundFileViewer"), rect(x, y, w, 20.0 * u), TEXT(), 1.0, Font::new(14.0 * u).bold());
            g.label(note, rect(x, y + 21.0 * u, w, nh + u), MUTED(), 1.0, small.wrap());
            if focus == Hot::Link {
                dlgwin::focus_ring(g, u, r);
            }
        }
        if !busy {
            self.hits.push((Hot::Link, rect(left - 4.0 * u, y - 2.0 * u, width + 4.0 * u, 24.0 * u + nh)));
        }
        y += 21.0 * u + nh;
        if !self.link {
            return y;
        }
        // Anzahl mit Pfeil, rechts „Alle“ und „Keine“; die Liste ist anfangs zugeklappt.
        y += 8.0 * u;
        let free = self.exts.iter().filter(|e| e.free());
        let (all, n) = (free.clone().count(), free.filter(|e| e.on).count());
        let count = tr!("{n} von {all} ausgewählt", "{n} of {all} selected");
        let list = rect(x - 4.0 * u, y, 26.0 * u + g.measure(&count, Font::new(13.0 * u), 0.0).0, 24.0 * u);
        let mut buttons = vec![(Hot::List, list, "")];
        let mut bx = left + width;
        for (h, text) in [(Hot::None, t("Keine", "None")), (Hot::All, t("Alle", "All"))] {
            let bw = g.measure(text, small, 0.0).0 + 20.0 * u;
            bx -= bw;
            buttons.push((h, rect(bx, y, bw, 24.0 * u), text));
            bx -= 8.0 * u;
        }
        for (h, r, text) in buttons {
            if draw {
                let over = hot == Some(h) && !busy;
                if h == Hot::List {
                    if over {
                        g.round(r, 4.0 * u, HOVER(), 1.0);
                    }
                    g.label(if self.listed { "\u{E70E}" } else { "\u{E70D}" }, rect(r.left + 4.0 * u, y, 14.0 * u, 24.0 * u), MUTED(), 1.0, Font::new(11.0 * u).icons().center());
                    g.label(&count, rect(r.left + 24.0 * u, y, r.right - r.left, 24.0 * u), TEXT(), 1.0, Font::new(13.0 * u));
                } else {
                    g.round(r, 4.0 * u, if over { LINE() } else { HOVER() }, 1.0);
                    g.label(text, r, TEXT(), 1.0, small.center());
                }
                if focus == h {
                    dlgwin::focus_ring(g, u, r);
                }
            }
            if !busy {
                self.hits.push((h, r));
            }
        }
        y += 24.0 * u;
        if self.listed { self.picks(x, y + 10.0 * u, w, draw) } else { y }
    }

    /// Dateitypen zum Verknüpfen als anklickbare Felder; liefert die Unterkante.
    fn picks(&mut self, x: f32, y: f32, w: f32, draw: bool) -> f32 {
        let (u, g) = (self.u, &mut self.gpu);
        let (font, glyph) = (Font::new(12.0 * u), Font::new(10.0 * u).icons().center());
        let (mut cx, mut row, mut cells) = (0.0, 0usize, Vec::with_capacity(self.exts.len()));
        for e in &mut self.exts {
            let label = e.label();
            let cw = g.measure(&label, font, 0.0).0 + 34.0 * u;
            if cx > 0.0 && cx + cw > w - 8.0 * u {
                (cx, row) = (0.0, row + 1);
            }
            e.row = row;
            cells.push((label, cx, cw));
            cx += cw + 8.0 * u;
        }
        let vh = ((row + 1).min(CHIP_ROWS) as f32 * PICK_STEP - (PICK_STEP - PICK_H)) * u;
        self.pick_max = (row + 1).saturating_sub(CHIP_ROWS) as f32 * PICK_STEP * u;
        self.pick_scroll = self.pick_scroll.min(self.pick_max);
        // Etwas Rand für den Fokusrahmen; über dem Inhalt liegt das Kopfband.
        let top = if draw { (y - 4.0 * u).max(HEAD * u) } else { y - 4.0 * u };
        let bottom = (y + vh + 4.0 * u).max(top);
        if draw {
            g.clip(rect(x - 5.0 * u, top, w + 5.0 * u, bottom - top));
        }
        for (i, (label, cx, cw)) in cells.iter().enumerate() {
            let e = &self.exts[i];
            let r = rect(x + cx, y + e.row as f32 * PICK_STEP * u - self.pick_scroll, *cw, PICK_H * u);
            if r.bottom <= top || r.top >= bottom {
                continue;
            }
            if draw {
                let on = e.on && e.free();
                if on || e.free() && self.hot == Some(Hot::Ext(i)) {
                    g.round(r, 4.0 * u, HOVER(), if on { 1.0 } else { 0.6 });
                }
                g.round_line(r, 4.0 * u, if e.free() { MUTED() } else { LINE() }, 1.0, u);
                let sign = if e.locked { "\u{E72E}" } else if on || e.ours { "\u{E73E}" } else { "\u{E710}" };
                g.label(sign, rect(r.left + 7.0 * u, r.top, 14.0 * u, PICK_H * u), if on { ACCENT() } else { MUTED() }, 1.0, glyph);
                g.label(label, rect(r.left + 25.0 * u, r.top, cw - 25.0 * u, PICK_H * u), if on { TEXT() } else { MUTED() }, 1.0, font);
                if self.focus == Hot::Ext(i) {
                    dlgwin::focus_ring(g, u, r);
                }
            }
            if self.running.is_none() {
                let t = r.top.max(top);
                self.hits.push((Hot::Ext(i), rect(r.left, t, *cw, r.bottom.min(bottom) - t)));
            }
        }
        if draw {
            g.unclip();
            if self.pick_max > 0.0 {
                let thumb = (vh * vh / (vh + self.pick_max)).max(16.0 * u);
                g.round(rect(x + w - 4.0 * u, y + (vh - thumb) * self.pick_scroll / self.pick_max, 4.0 * u, thumb), 2.0 * u, LINE(), 1.0);
            }
        }
        y + vh
    }

    /// Stand nach dem Verknüpfen: was verknüpft ist, was noch fehlt und was dafür zu tun ist.
    fn result_body(&mut self, y0: f32, draw: bool) -> f32 {
        let (u, left, width) = (self.u, SIDE * self.u, (W - 2.0 * SIDE) * self.u);
        self.hits.clear();
        self.names.clear();
        let g = &mut self.gpu;
        let font = Font::new(12.0 * u);
        let mut y = y0;
        let state = |e: &Ext| if e.ours { 0 } else if e.failed { 2 } else { 1 };
        for (k, sign, head) in [
            (0, "\u{E73E}", t("Verknüpft", "Linked")),
            (1, "\u{E823}", t("In Windows bestätigen", "Confirm in Windows")),
            (2, "\u{E7BA}", t("Nicht möglich", "Not possible")),
        ] {
            let mut list = self.exts.iter().filter(|e| e.on && state(e) == k).peekable();
            if list.peek().is_none() {
                continue;
            }
            if y > y0 {
                y += 18.0 * u;
            }
            if draw {
                g.label(sign, rect(left, y, 16.0 * u, 20.0 * u), if k == 2 { WARN() } else { TEXT() }, 1.0, Font::new(14.0 * u).icons());
                g.label(head, rect(left + 22.0 * u, y, width - 22.0 * u, 20.0 * u), TEXT(), 1.0, Font::new(14.0 * u).bold());
            }
            y += 28.0 * u;
            let (mut cx, mut count) = (0.0, 0);
            for e in list {
                count += 1;
                let name = format!(".{}", e.name);
                let cw = g.measure(&name, font, 0.0).0 + 16.0 * u;
                if cx > 0.0 && cx + cw > width {
                    (cx, y) = (0.0, y + CHIP_STEP * u);
                }
                if draw {
                    let r = rect(left + cx, y, cw, CHIP_H * u);
                    g.round(r, 4.0 * u, HOVER(), 1.0);
                    g.label(&name, r, TEXT(), 1.0, font.center());
                }
                cx += cw + 6.0 * u;
            }
            y += CHIP_H * u;
            if k == 1 {
                let s = if crate::setup::has_always_button() && count == 1 {
                    t(
                        "Hier musst Du selbst wählen: Klicke in den Einstellungen auf diesen Dateityp und wähle „AllroundFileViewer“.",
                        "Windows wants you to choose here: in Settings, click this file type and choose “AllroundFileViewer”.",
                    )
                } else if crate::setup::has_always_button() {
                    t(
                        "Hier musst Du selbst wählen: Klicke in den Einstellungen auf jeden dieser Dateitypen und wähle „AllroundFileViewer“.",
                        "Windows wants you to choose here: in Settings, click each of these file types and choose “AllroundFileViewer”.",
                    )
                } else {
                    t(
                        "Hier musst Du selbst wählen: Öffne in den Einstellungen „Standard-Apps nach Dateityp auswählen“ und wähle bei diesen Dateitypen „AllroundFileViewer“.",
                        "Windows wants you to choose here: in Settings, open “Choose default apps by file type” and choose “AllroundFileViewer” for these file types.",
                    )
                };
                let font = Font::new(13.0 * u).wrap();
                let h = g.measure(s, font, width).1;
                y += 12.0 * u;
                if draw {
                    g.label(s, rect(left, y, width, h + u), MUTED(), 1.0, font);
                }
                y += h;
            }
        }
        y
    }

    /// Satz unter dem Titel nach dem Verknüpfen.
    fn result_sub(&self) -> String {
        let all = self.exts.iter().filter(|e| e.on).count();
        match self.exts.iter().filter(|e| e.on && e.ours).count() {
            1 if all == 1 => t("Der Dateityp ist verknüpft.", "The file type is linked.").into(),
            0 if all == 1 => t("Der Dateityp ist noch nicht verknüpft.", "The file type is not linked yet.").into(),
            0 => t("Noch kein Dateityp ist verknüpft.", "No file type is linked yet.").into(),
            n if n == all => t("Alle Dateitypen sind verknüpft.", "All file types are linked.").into(),
            1 => tr!("1 von {all} Dateitypen ist verknüpft.", "1 of {all} file types is linked."),
            n => tr!("{n} von {all} Dateitypen sind verknüpft.", "{n} of {all} file types are linked."),
        }
    }

    /// Inhalt ab `y0` messen oder zeichnen; liefert die Unterkante.
    fn body(&mut self, y0: f32, draw: bool) -> f32 {
        if self.done.is_some() {
            return self.result_body(y0, draw);
        }
        let y = self.programs(y0, draw);
        let (u, left, width) = (self.u, SIDE * self.u, (W - 2.0 * SIDE) * self.u);
        let mut y = y;
        if self.linkable() {
            y = self.link_body(y + if self.lines.len() > 1 { 2.0 } else { 16.0 } * u, draw) + if self.lines.len() > 1 { 14.0 * u } else { 0.0 };
        }
        if !self.cleaning() {
            if self.exts.iter().any(|e| e.ours) {
                // Den zurückgeholten Eintrag hält Windows für ein neues Programm und lässt dann einmal wählen.
                let s = t(
                    "Verknüpfungen mit AllroundFileViewer bleiben. Windows kann beim nächsten Öffnen einmal nachfragen.",
                    "File types linked to AllroundFileViewer stay linked. Windows may ask once the next time you open one.",
                );
                let font = Font::new(13.0 * u).wrap();
                let h = self.gpu.measure(s, font, width).1;
                y += 12.0 * u;
                if draw {
                    self.gpu.label(s, rect(left, y, width, h + u), MUTED(), 1.0, font);
                }
                y += h;
            }
            return y;
        }
        if self.only_link() {
            return y;
        }
        let g = &mut self.gpu;
        y += if self.lines.len() > 1 { 2.0 } else { 16.0 } * u;
        if draw {
            g.fill(rect(left, y, width, u), LINE(), 1.0);
        }
        y += 14.0 * u;
        for s in promises() {
            let font = Font::new(13.0 * u).wrap();
            let sh = g.measure(s, font, width - 24.0 * u).1.max(18.0 * u);
            if draw {
                g.label("\u{E73E}", rect(left, y, 16.0 * u, 18.0 * u), ACCENT(), 1.0, Font::new(12.0 * u).icons());
                g.label(s, rect(left + 24.0 * u, y, width - 24.0 * u, sh + u), TEXT(), 1.0, font);
            }
            y += sh + 6.0 * u;
        }
        y - 6.0 * u
    }

    /// Programme mit ihren defekten Dateitypen; liefert die Unterkante.
    fn programs(&mut self, y0: f32, draw: bool) -> f32 {
        let link = self.link && self.linkable();
        let (u, many) = (self.u, self.lines.len() > 1);
        let (cleaning, busy, hot, focus) = (self.cleaning(), self.running.is_some(), self.hot, self.focus);
        let (left, width) = (SIDE * u, (W - 2.0 * SIDE) * u);
        let g = &mut self.gpu;
        self.hits.clear();
        self.names.clear();
        let mut y = y0;
        let ring = |g: &Gpu, h: Hot, r: D2D_RECT_F| {
            if draw && focus == h {
                dlgwin::focus_ring(g, u, r);
            }
        };
        for (i, l) in self.lines.iter_mut().enumerate() {
            let indent = if many && cleaning { 28.0 * u } else { 0.0 };
            let (x, w) = (left + indent, width - indent);
            if many {
                if cleaning {
                    let r = rect(left, y + 2.0 * u, 16.0 * u, 16.0 * u);
                    if draw {
                        check_box(g, u, r, l.checked, hot == Some(Hot::Check(i)));
                        ring(g, Hot::Check(i), r);
                    }
                    if !busy {
                        self.hits.push((Hot::Check(i), rect(left - 4.0 * u, y - 2.0 * u, width - 36.0 * u, 42.0 * u)));
                    }
                }
                let r = rect(left + width - 28.0 * u, y, 28.0 * u, 28.0 * u);
                if draw {
                    if hot == Some(Hot::Arrow(i)) {
                        g.round(r, 4.0 * u, HOVER(), 1.0);
                    }
                    g.label(if l.open { "\u{E70E}" } else { "\u{E70D}" }, r, MUTED(), 1.0, Font::new(11.0 * u).icons().center());
                    ring(g, Hot::Arrow(i), r);
                }
                self.hits.push((Hot::Arrow(i), r));
            }
            let text_w = if many { w - 36.0 * u } else { w };
            self.names.push((i, rect(x, y, text_w, 20.0 * u)));
            if draw {
                g.label(&l.name, rect(x, y, text_w, 20.0 * u), TEXT(), 1.0, Font::new(14.0 * u).bold());
            }
            y += 22.0 * u;
            let small = Font::new(13.0 * u).wrap();
            // Bei mehreren Programmen steht die Anzahl hinter dem Grund, zugeklappt sieht man sie so auch.
            let reason = if many { format!("{} ({})", l.reason, l.exts.len()) } else { l.reason.clone() };
            let rh = g.measure(&reason, small, text_w).1;
            if draw {
                g.label(&reason, rect(x, y, text_w, rh + u), MUTED(), 1.0, small);
            }
            y += rh;
            if l.open {
                y += 14.0 * u;
                let head = match l.exts.len() {
                    1 => t("Betroffener Dateityp", "Affected file type").to_string(),
                    n => tr!("Betroffene Dateitypen ({n})", "Affected file types ({n})"),
                };
                if draw {
                    g.label(&head, rect(x, y, w, 16.0 * u), MUTED(), 1.0, Font::new(12.0 * u).bold());
                }
                y += 22.0 * u;
                // Felder umbrechen.
                let font = Font::new(12.0 * u);
                let (mut cx, mut row, mut chips) = (0.0, 0usize, Vec::with_capacity(l.exts.len()));
                for (e, d) in &l.exts {
                    let cw = g.measure(e, font, 0.0).0 + 16.0 * u;
                    if cx > 0.0 && cx + cw > w - 12.0 * u {
                        (cx, row) = (0.0, row + 1);
                    }
                    chips.push((e, *d, cx, row, cw));
                    cx += cw + 6.0 * u;
                }
                let rows = row + 1;
                let vh = rows.min(CHIP_ROWS) as f32 * CHIP_STEP * u - (CHIP_STEP - CHIP_H) * u;
                l.max = rows.saturating_sub(CHIP_ROWS) as f32 * CHIP_STEP * u;
                l.scroll = l.scroll.min(l.max);
                let area = rect(x - u, y - u, w + 2.0 * u, vh + 2.0 * u);
                if draw {
                    let all = rect(0.0, HEAD * u, W * u, self.h);
                    g.clip(rect(area.left, area.top.max(all.top), area.right - area.left, (area.bottom - area.top.max(all.top)).max(0.0)));
                    for (e, default, cx, row, cw) in chips {
                        let r = rect(x + cx, y + row as f32 * CHIP_STEP * u - l.scroll, cw, CHIP_H * u);
                        g.round(r, 4.0 * u, HOVER(), 1.0);
                        if default {
                            g.round_line(r, 4.0 * u, ACCENT(), 1.0, 1.5 * u);
                        }
                        g.label(e, r, TEXT(), 1.0, font.center());
                    }
                    g.unclip();
                    if l.max > 0.0 {
                        let thumb = (vh * vh / (vh + l.max)).max(16.0 * u);
                        g.round(rect(x + w - 4.0 * u, y + (vh - thumb) * l.scroll / l.max, 4.0 * u, thumb), 2.0 * u, LINE(), 1.0);
                    }
                    ring(g, Hot::Chips(i), area);
                }
                if l.max > 0.0 {
                    self.hits.push((Hot::Chips(i), area));
                }
                y += vh;
                if l.exts.iter().any(|e| e.1) {
                    // Mit dem Verknüpfen stimmt der Satz zum anderen Programm nicht mehr.
                    let s = if link {
                        t("Umrandet: Hier ist der defekte Eintrag auch das Standardprogramm.", "Outlined: the broken entry is also the default app here.")
                    } else {
                        t(
                            "Umrandet: Hier ist der defekte Eintrag auch das Standardprogramm. Danach wählst Du beim Öffnen ein anderes Programm.",
                            "Outlined: the broken entry is also the default app here. Afterwards, choose another app when you open such a file.",
                        )
                    };
                    y += 10.0 * u;
                    let small = Font::new(12.0 * u).wrap();
                    let sh = g.measure(s, small, w).1;
                    if draw {
                        g.label(s, rect(x, y, w, sh + u), MUTED(), 1.0, small);
                    }
                    y += sh;
                }
            }
            y += if many { 14.0 * u } else { 0.0 };
        }
        y
    }

    /// Höhe des Inhalts samt Rändern.
    fn measure(&mut self) {
        self.content = self.body(0.0, false) + 40.0 * self.u;
        self.scroll_by(0.0);
    }

    /// Fensterhöhe nach dem Inhalt, höchstens der Arbeitsbereich; darüber rollt die Mitte.
    fn fit(&mut self, frame: &Frame) {
        self.measure();
        self.h = 0.0;
        let fixed = HEAD * self.u - self.foot_top();
        let wa = frame.work_area();
        self.h = (fixed + self.content).min((wa.bottom - wa.top) as f32).ceil();
        self.scroll_by(0.0);
    }

    fn held(&self, h: Hot) -> f32 {
        let mouse = self.down == Some(h) && self.hot == Some(h);
        if mouse || self.key.is_some() && self.focus == h { 1.0 } else { 0.0 }
    }

    fn render(&mut self) {
        self.measure();
        let (u, h, ww) = (self.u, self.h, W * self.u);
        let (top, view, foot) = (HEAD * u, self.view(), self.foot_top());
        self.gpu.begin(BG());
        self.gpu.clip(rect(0.0, top, ww, view));
        let y0 = top + 20.0 * u - self.scroll;
        self.body(y0, true);
        self.gpu.unclip();
        let close = self.held(Hot::Close);
        let state;
        let (title, sub) = if self.done.is_some() {
            state = self.result_sub();
            (t("Dateitypen verknüpfen", "Link file types"), state.as_str())
        } else if self.cleaning() {
            (t("Defekte Einträge bereinigen", "Clean up broken entries"), t("Am Programm selbst ändert sich nichts.", "The app itself is not changed."))
        } else {
            (
                t("Bereinigung rückgängig machen", "Undo cleanup"),
                t("Die Einträge kommen zurück, wie sie waren, samt Fehlern.", "The entries return as they were, including their errors."),
            )
        };
        let (note, warn) = self.note();
        let (admin, can_go, busy) = (self.needs_admin(), self.can_go(), self.running.is_some());
        let buttons: Vec<_> = self.buttons().into_iter().map(|(b, r, s)| (b, r, s, self.held(b))).collect();
        let (max, scroll, hot, focus) = ((self.content - view).max(0.0), self.scroll, self.hot, self.focus);
        let g = &mut self.gpu;
        dlgwin::draw_head(g, W, u, title, sub, hot == Some(Hot::Close) && !busy, close);
        if max > 0.0 {
            let thumb = (view * view / self.content).max(24.0 * u);
            g.round(rect(ww - 10.0 * u, top + (view - thumb) * scroll / max, 4.0 * u, thumb), 2.0 * u, LINE(), 1.0);
        }
        dlgwin::draw_foot(g, W, u, foot, h);
        if !note.is_empty() {
            // Ohne den reservierten Platz (keine Administratorrechte nötig) steht der Hinweis links neben den Knöpfen.
            let beside = foot + FOOT * u > h - 1.0;
            let (nx, ny) = (SIDE * u, foot + if beside { 0.0 } else { 14.0 * u });
            let nw = if beside { buttons[0].1.left - nx - 12.0 * u } else { ww - 2.0 * SIDE * u };
            let font = Font::new(12.0 * u).wrap();
            let ix = if warn { 20.0 * u } else { 0.0 };
            let nh = g.measure(&note, font, nw - ix).1;
            let ny = if beside { foot + (FOOT * u - nh) / 2.0 } else { ny };
            if warn {
                g.label("\u{E7BA}", rect(nx, ny, 14.0 * u, 16.0 * u), WARN(), 1.0, Font::new(13.0 * u).icons());
            }
            g.label(&note, rect(nx + ix, ny, nw - ix, nh + u), if warn { TEXT() } else { MUTED() }, 1.0, font);
        }
        for (b, r, s, held) in buttons {
            let main = b == Hot::Go;
            let off = busy || main && !can_go;
            let look = Look { main, hot: hot == Some(b), held: if off { 0.0 } else { held }, focus: focus == b && !busy, off };
            dlgwin::draw_button(g, u, r, s, look, self.shield.as_ref().filter(|_| main && admin));
        }
        g.outline(rect(0.5, 0.5, ww - 1.0, h - 1.0), LINE(), 1.0);
        let _ = g.end();
    }

    /// Bereinigen bzw. Wiederherstellen in einem eigenen Thread, damit das Fenster weiter zeichnet.
    fn start(&mut self, hwnd: HWND) {
        self.canceled = false;
        self.approved.store(false, Ordering::Relaxed);
        let (approved, hwnd) = (self.approved.clone(), hwnd.0 as isize);
        self.running = match &self.work {
            Work::Clean(_) => {
                let programs = self.chosen();
                let link: Vec<String> = self.wanted().iter().map(|&i| self.exts[i].name.clone()).collect();
                std::thread::Builder::new().spawn(move || {
                    cleanup::with_com(|| {
                        let outcome = if programs.is_empty() { Outcome::Nothing } else { cleanup::run(HWND(hwnd as _), &programs, &approved) };
                        // Erst danach: Der defekte Eintrag stünde sonst noch als Standard da. Verknüpft wird nur
                        // für den Benutzer, nie im Teil mit Administratorrechten.
                        let go = matches!(outcome, Outcome::Cleaned { .. } | Outcome::Nothing);
                        (outcome, link.into_iter().filter(|e| go && !crate::setup::link(e)).collect())
                    })
                })
            }
            Work::Undo(s) => {
                let saved = s.clone();
                std::thread::Builder::new().spawn(move || (cleanup::with_com(|| cleanup::undo(HWND(hwnd as _), &saved, &approved)), Vec::new()))
            }
        }
        .ok();
    }

    /// Element ausgelöst. Some = Fenster schließen.
    fn act(&mut self, hwnd: HWND, h: Hot) -> Option<()> {
        match h {
            _ if self.running.is_some() => {}
            Hot::Close | Hot::Cancel => return Some(()),
            Hot::Go if self.done.is_some() => {
                if self.open_exts() == 0 {
                    return Some(());
                }
                crate::setup::open_default_apps();
            }
            Hot::Link => self.link ^= true,
            Hot::List => self.listed ^= true,
            Hot::All | Hot::None => self.exts.iter_mut().filter(|e| e.free()).for_each(|e| e.on = h == Hot::All),
            Hot::Ext(i) => {
                self.at = i;
                if self.exts[i].free() {
                    self.exts[i].on ^= true;
                }
            }
            Hot::Check(i) => self.lines[i].checked ^= true,
            Hot::Arrow(i) => self.lines[i].open ^= true,
            Hot::Chips(_) => {}
            Hot::Go => {
                if self.can_go() {
                    self.start(hwnd);
                }
            }
        }
        None
    }
}

/// Kästchen mit oder ohne Haken.
fn check_box(g: &mut Gpu, u: f32, r: D2D_RECT_F, on: bool, hot: bool) {
    if on {
        g.round(r, 3.0 * u, ACCENT(), 1.0);
        g.label("\u{E73E}", r, ON_ACCENT(), 1.0, Font::new(11.0 * u).icons().center());
    } else {
        g.round(r, 3.0 * u, if hot { HOVER() } else { BG() }, 1.0);
        g.round_line(r, 3.0 * u, MUTED(), 1.0, u);
    }
}

/// Dateitypen aller Zeilen mit ihrem Stand in Windows.
fn all_exts(lines: &[Line]) -> Vec<Ext> {
    // Ob der defekte Eintrag dort das Standardprogramm ist: Dann gibt es kein funktionierendes.
    let mut names = std::collections::BTreeMap::new();
    for (e, broken) in lines.iter().flat_map(|l| &l.exts) {
        *names.entry(&e[1..]).or_insert(false) |= *broken;
    }
    let new = |(n, broken): (&str, bool)| {
        let (ours, locked) = (crate::setup::opens_with_us(n), crate::setup::is_dangerous(n));
        let app = if ours || locked || broken { None } else { crate::setup::default_app(n) };
        Ext { name: n.into(), on: !ours && !locked && app.is_none(), ours, locked, app, failed: false, row: 0 }
    };
    names.into_iter().map(new).collect()
}

/// Zeilen für die Bereinigung.
fn clean_lines(f: &Found) -> Vec<Line> {
    let one = f.programs.len() == 1;
    f.programs
        .iter()
        .map(|p| {
            let exts: Vec<(String, bool)> = p.exts().iter().map(|e| (e.to_string(), p.entries.iter().any(|x| x.ext == *e && x.default))).collect();
            let reason = match (p.reason, exts.len()) {
                (Reason::NoFile, _) => t("Die Programmdatei ist nicht mehr vorhanden.", "The program file no longer exists."),
                (_, 1) => t("Windows weiß nicht, wie es das Programm für diesen Dateityp starten soll.", "Windows does not know how to start the app for this file type."),
                _ => t("Windows weiß nicht, wie es das Programm für diese Dateitypen starten soll.", "Windows does not know how to start the app for these file types."),
            };
            Line { name: shown(p.name.as_deref()), id: p.entries.first().map(|e| e.id.clone()).unwrap_or_default(), reason: reason.into(), exts, checked: true, open: one, scroll: 0.0, max: 0.0 }
        })
        .collect()
}

/// Fenster vor dem Bereinigen. None = nichts ausgelöst; sonst das Ergebnis und die Namen der gewählten Programme.
pub fn clean(owner: HWND, found: Found) -> Option<(Outcome, Vec<String>)> {
    let lines = clean_lines(&found);
    run(owner, Work::Clean(found), lines)
}

/// Fenster vor dem Wiederherstellen.
pub fn undo(owner: HWND, saved: Saved) -> Option<(Outcome, Vec<String>)> {
    let one = saved.programs.len() == 1;
    let lines = saved
        .programs
        .iter()
        .map(|(name, exts)| Line {
            name: shown(Some(name)),
            id: String::new(),
            reason: tr!("Bereinigt am {}", "Cleaned up on {}", date(&saved.date)),
            exts: exts.iter().map(|e| (e.clone(), false)).collect(),
            checked: true,
            open: one,
            scroll: 0.0,
            max: 0.0,
        })
        .collect();
    run(owner, Work::Undo(saved), lines)
}

/// „2026-12-29 23:05“ im Format der Windows-Region; anderes bleibt, wie es ist.
fn date(s: &str) -> String {
    crate::app::parse_local(s).map_or_else(|| s.into(), crate::app::local_time)
}

fn run(owner: HWND, work: Work, lines: Vec<Line>) -> Option<(Outcome, Vec<String>)> {
    let (frame, gpu) = Frame::new(owner)?;
    let (hwnd, u) = (frame.hwnd, frame.u);
    let exts = all_exts(&lines);
    let mut d = Dlg {
        gpu,
        u,
        work,
        lines,
        shield: None,
        hits: Vec::new(),
        names: Vec::new(),
        h: 0.0,
        content: 0.0,
        scroll: 0.0,
        hot: None,
        focus: Hot::Cancel,
        down: None,
        key: None,
        canceled: false,
        approved: Default::default(),
        running: None,
        link: false,
        at: exts.iter().position(Ext::free).unwrap_or(0),
        exts,
        listed: false,
        pick_scroll: 0.0,
        pick_max: 0.0,
        done: None,
    };
    if d.needs_admin() {
        d.shield = dlgwin::shield(&d.gpu, (16.0 * u).round() as i32);
    }
    d.fit(&frame);
    frame.show(&mut d.gpu, d.h);
    let outcome = unsafe {
        d.render();
        let mut msg = MSG::default();
        let mut tips = Tips::default();
        let d3d = d.gpu.d3d.clone();
        let outcome = loop {
            if dlgwin::take_closed() && d.running.is_none() {
                break d.result();
            }
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                PostQuitMessage(msg.wParam.0 as i32);
                break None;
            }
            let mine = msg.hwnd == hwnd;
            let (mx, my) = ((msg.lParam.0 & 0xffff) as i16 as f32, ((msg.lParam.0 >> 16) & 0xffff) as i16 as f32);
            if tips.message(hwnd, &d3d, &msg, || d.tip_at(mx, my)) {
                continue;
            }
            let mut changed = true;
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
                WM_MOUSEWHEEL => {
                    let by = -(((msg.wParam.0 >> 16) & 0xffff) as i16 as f32) / 120.0 * 48.0 * u;
                    // Über den Dateitypen rollen zuerst diese.
                    d.roll(d.hot, by);
                }
                WM_KEYDOWN => match VIRTUAL_KEY(msg.wParam.0 as u16) {
                    VK_ESCAPE | VK_RETURN | VK_SPACE if msg.lParam.0 & (1 << 30) != 0 || d.running.is_some() => changed = false,
                    VK_ESCAPE => break d.result(),
                    k @ (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) if matches!(d.focus, Hot::Ext(_)) => {
                        d.step_ext(k == VK_LEFT || k == VK_UP);
                        // Erst zeichnen: Danach steht fest, wo der Dateityp liegt.
                        d.render();
                        let tip = d.ext_tip(d.at);
                        tips.focus(hwnd, Some(&d3d), tip);
                    }
                    // Am Kästchen schaltet nur die Leertaste.
                    VK_RETURN if matches!(d.focus, Hot::Check(_) | Hot::Link | Hot::Ext(_)) => changed = false,
                    k @ (VK_RETURN | VK_SPACE) => d.key = Some(k),
                    VK_TAB if d.key.is_none() && d.running.is_none() => {
                        d.step(GetKeyState(VK_SHIFT.0 as i32) < 0);
                        let why = match d.focus {
                            Hot::Go => d.go_tip(),
                            Hot::Ext(i) => d.ext_tip(i),
                            _ => None,
                        };
                        tips.focus(hwnd, Some(&d3d), why);
                    }
                    k @ (VK_UP | VK_DOWN) => {
                        let by = if k == VK_UP { -CHIP_STEP } else { CHIP_STEP } * u;
                        d.roll(Some(d.focus), by);
                    }
                    VK_PRIOR => d.scroll_by(-d.view()),
                    VK_NEXT => d.scroll_by(d.view()),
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
                WM_TIMER if mine && msg.wParam.0 == TIMER_WORK => {
                    if d.running.as_ref().is_some_and(|r| r.is_finished()) {
                        let _ = KillTimer(Some(hwnd), TIMER_WORK);
                        let (outcome, failed) = d.running.take().and_then(|r| r.join().ok()).unwrap_or((Outcome::Failed, Vec::new()));
                        let link = d.wanted();
                        if outcome != Outcome::Canceled && (link.is_empty() || outcome == Outcome::Failed) {
                            break Some(outcome);
                        }
                        if outcome != Outcome::Canceled {
                            // Gezeigt wird, was Windows wirklich tut, nicht was versucht wurde.
                            d.exts.iter_mut().enumerate().for_each(|(i, e)| (e.on, e.failed) = (link.contains(&i), failed.contains(&e.name)));
                            d.refresh();
                            (d.done, d.scroll, d.focus) = (Some(outcome), 0.0, Hot::Go);
                            d.fit(&frame);
                            frame.grow(&mut d.gpu, d.h);
                            SetTimer(Some(hwnd), TIMER_LINK, 1000, None);
                            let _ = SetForegroundWindow(hwnd);
                            d.render();
                            continue;
                        }
                        d.canceled = true;
                        d.focus = Hot::Go;
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
                WM_TIMER if mine && msg.wParam.0 == TIMER_LINK => {
                    changed = d.refresh();
                    if changed {
                        d.fit(&frame);
                        frame.grow(&mut d.gpu, d.h);
                    }
                    if d.open_exts() == 0 {
                        let _ = KillTimer(Some(hwnd), TIMER_LINK);
                        d.focus = Hot::Go;
                    }
                }
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    changed = dlgwin::take_paint();
                }
            }
            if let Some(h) = fired {
                if d.act(hwnd, h).is_some() {
                    break d.result();
                }
                if !matches!(h, Hot::Chips(_)) {
                    d.fit(&frame);
                    frame.grow(&mut d.gpu, d.h);
                }
                if d.running.is_some() {
                    SetTimer(Some(hwnd), TIMER_WORK, 100, None);
                }
            }
            if changed {
                d.render();
            }
        };
        let _ = ReleaseCapture();
        outcome
    }?;
    let names = d.lines.iter().filter(|l| l.checked).map(|l| l.name.clone()).collect();
    Some((outcome, names))
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        let d = super::date("2026-12-29 23:05");
        assert!(d != "2026-12-29 23:05" && d.contains("26") && d.contains("05"), "{d}");
        assert_eq!(super::date("irgendwann"), "irgendwann");
    }
}
