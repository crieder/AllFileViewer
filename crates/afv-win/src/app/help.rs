//! Hilfe (F1) als eigene Seite im Fenster (GUI-Vorgabe 1.7.0): Kopf mit Logo, Tabs „Tasten · Maus ·
//! Über“, Karten mit Tastenkappen. Das Dokument darunter bleibt geladen. F1, Esc oder ✕ schließen.

use super::*;
use crate::gpu::{Font, hex};

use afv_core::keys::{Group, KEYS, MOUSE, cap};

const TABS: [(&str, &str); 3] = [("Tasten", "Keys"), ("Maus", "Mouse"), ("Über", "About")];
const HEAD_H: f32 = 72.0;
const TABS_H: f32 = 40.0;
const ROW_H: f32 = 32.0;
const KEY_COL: f32 = 168.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelpHit {
    Close,
    Tab(usize),
    Update,
    License,
    Hints,
    Notices,
    Legal,
    Email,
}

#[derive(Default)]
pub(crate) struct Help {
    tab: usize,
    scroll: f32,
    /// Größte Scrollweite (beim Zeichnen ermittelt).
    max: f32,
    /// Sichtbare Höhe des Inhalts.
    page: f32,
    hits: Vec<(HelpHit, [f32; 4])>,
    hover: Option<HelpHit>,
    license: bool,
    legal: bool,
}

impl Help {
    /// Fläche des Knopfs unter dem Punkt.
    pub(super) fn button_at(&self, x: f32, y: f32) -> Option<[f32; 4]> {
        self.hits.iter().map(|h| h.1).find(|r| press::inside(r, x, y))
    }

    /// Mouse-Over-Information des Knopfs unter dem Punkt (Reiter erklären sich selbst).
    pub(super) fn tip_at(&self, x: f32, y: f32) -> Option<([f32; 4], crate::tip::Tip)> {
        use crate::tip::Tip;
        let &(h, r) = self.hits.iter().find(|h| press::inside(&h.1, x, y))?;
        let tip = match h {
            HelpHit::Tab(_) => return None,
            HelpHit::Close => Tip::new(t("Schließen", "Close"), t("Zurück zum Dokument.", "Back to the document.")).key("Esc"),
            HelpHit::Update => Tip::new(t("Nach Updates suchen", "Check for updates"), t("Sucht jetzt nach einer neuen Version.", "Checks for a new version now.")).key(afv_core::keys::UPDATE),
            HelpHit::License => Tip::new(t("Lizenz", "License"), t("Zeigt die Lizenz des Programms.", "Shows the license of this app.")),
            HelpHit::Hints => Tip::new(t("Hinweise", "Notes"), t("Öffnet die Hinweise zum Programm.", "Opens the notes about this app.")),
            HelpHit::Notices => Tip::new(t("Fremde Bestandteile", "Third-party components"), t("Öffnet die Lizenzen der verwendeten Bibliotheken.", "Opens the licenses of the libraries used.")),
            HelpHit::Legal => Tip::new(t("Impressum", "Legal notice"), t("Zeigt, wer das Programm herausgibt.", "Shows who publishes this app.")),
            HelpHit::Email => Tip::new("E-Mail", t("Öffnet eine neue Nachricht in Deinem E-Mail-Programm.", "Opens a new message in your email app.")),
        };
        Some((r, tip))
    }
}

impl App {
    pub(super) fn toggle_help(&mut self) {
        self.help = if self.help.is_some() { None } else { Some(Help::default()) };
        self.dirty = true;
    }

    pub(super) fn draw_help(&mut self, gpu: &mut Gpu) {
        let Some(mut h) = self.help.take() else { return };
        h.hits.clear();
        let u = self.ui();
        let (w, bottom) = (self.vw, self.vh - self.status_h());
        gpu.fill(rect(0.0, 0.0, w, bottom), BG(), 1.0);
        gpu.clip(rect(0.0, 0.0, w, bottom));
        // Wasserzeichen: Blende 700 px, Mitte 140 px rechts außerhalb und 120 px über dem Inhalt.
        gpu.logo(w + 140.0 * u, (HEAD_H + TABS_H - 120.0) * u, 3.5 * u, 0.10, false);
        let pad = if w < 700.0 * u { 24.0 } else { 32.0 } * u;
        let col = (w - 2.0 * pad).min(960.0 * u);
        let x0 = (w - col) / 2.0;
        // Kopf: Symbol, Name, Version, ✕.
        gpu.logo(x0 + 16.0 * u, HEAD_H * u / 2.0, 32.0 * u / 240.0, 1.0, true);
        gpu.label(afv_core::PRODUCT_NAME, rect(x0 + 46.0 * u, 14.0 * u, col - 100.0 * u, 26.0 * u), TEXT(), 1.0, Font::new(22.0 * u).bold());
        let ver = format!("Version {}", afv_core::VERSION);
        gpu.label(&ver, rect(x0 + 46.0 * u, 40.0 * u, col - 100.0 * u, 16.0 * u), MUTED(), 1.0, Font::new(12.0 * u));
        let close = [x0 + col - 32.0 * u, 20.0 * u, 32.0 * u, 32.0 * u];
        let hot = h.hover == Some(HelpHit::Close);
        gpu.round(rect(close[0], close[1], close[2], close[3]), 4.0 * u, if hot { LINE() } else { HOVER() }, 1.0);
        gpu.press(rect(close[0], close[1], close[2], close[3]), 4.0 * u, Face::Plain, self.press.amount(&close), u);
        gpu.label("\u{E8BB}", rect(close[0], close[1], close[2], close[3]), TEXT(), 1.0, Font::new(12.0 * u).icons().center());
        h.hits.push((HelpHit::Close, close));
        // Tabs.
        let ty = HEAD_H * u;
        let mut tx = x0;
        for (i, (de, en)) in TABS.into_iter().enumerate() {
            let name = t(de, en);
            let on = i == h.tab;
            let f = if on { Font::new(14.0 * u).bold() } else { Font::new(14.0 * u) };
            let tw = gpu.measure(name, f, 0.0).0;
            let tab = [tx, ty, tw, TABS_H * u];
            gpu.press(rect(tx - 6.0 * u, ty + 2.0 * u, tw + 12.0 * u, TABS_H * u - 11.0 * u), 4.0 * u, Face::Plain, self.press.amount(&tab), u);
            gpu.label(name, rect(tx, ty, tw + 2.0 * u, TABS_H * u - 9.0 * u), if on { TEXT() } else { MUTED() }, 1.0, f);
            if on {
                gpu.fill(rect(tx, ty + TABS_H * u - 2.0 * u, tw, 2.0 * u), ACCENT(), 1.0);
            }
            h.hits.push((HelpHit::Tab(i), tab));
            tx += tw + 24.0 * u;
        }
        gpu.fill(rect(x0, ty + TABS_H * u - 1.0 * u, col, 1.0 * u), HOVER(), 1.0);
        // Inhalt, rollbar unter den Tabs.
        let top = ty + TABS_H * u;
        h.page = (bottom - top).max(0.0);
        gpu.unclip();
        gpu.clip(rect(0.0, top, w, h.page));
        let y0 = top + 20.0 * u - h.scroll;
        let end = match h.tab {
            0 => draw_cards(gpu, KEYS, x0, y0, col, u),
            1 => draw_cards(gpu, MOUSE, x0, y0, col, u),
            _ => self.draw_about(gpu, &mut h, x0, y0, col, top, bottom),
        };
        h.max = (end + 24.0 * u - y0 - h.page).max(0.0);
        h.scroll = h.scroll.clamp(0.0, h.max);
        gpu.unclip();
        self.help = Some(h);
    }

    /// Tab „Über“: Version, Updates, Lizenz, Impressum und Datenschutz. Gibt die Unterkante zurück.
    #[allow(clippy::too_many_arguments)]
    fn draw_about(&self, gpu: &mut Gpu, h: &mut Help, x: f32, y: f32, w: f32, top: f32, bottom: f32) -> f32 {
        let u = self.ui();
        let inner = w - 32.0 * u;
        let body = Font::new(13.0 * u).wrap();
        let installed = crate::update::installed();
        let upd = if installed {
            t("Updates kommen von selbst: Gibt es eine neue Version, lädt AllroundFileViewer sie im Hintergrund und fragt beim Beenden, ob sie installiert werden soll.", "Updates arrive on their own: when there is a new version, AllroundFileViewer downloads it in the background and asks on exit whether to install it.")
        } else {
            t("Windows Portable aktualisiert sich nicht automatisch. Im Startfenster lässt sich AllroundFileViewer für diesen Benutzer installieren.", "Windows Portable does not update automatically. You can install AllroundFileViewer for this user from the start window.")
        };
        // Höhe vorab: Kopfzeile, Updatetext, Knopf, Links, aufgeklappte Texte.
        let upd_h = gpu.measure(upd, body, inner).1;
        let mut extra: Vec<(String, String)> = Vec::new();
        if h.license {
            extra.push((t("MIT-Lizenz", "MIT License").into(), crate::about::license()));
        }
        if h.legal {
            extra.extend(crate::about::sections());
        }
        // Der Link steht im Impressum in der Zeile „E-Mail:“ (Platzhalter EMAIL_LINK).
        let link = crate::about::EMAIL_LINK;
        let shown = |s: &str| s.replace(link, crate::about::email_text());
        let extra_h: f32 = extra.iter().map(|(_, t)| 28.0 * u + gpu.measure(&shown(t), body, inner).1 + 12.0 * u).sum();
        // Links, bei schmalem Fenster umgebrochen: (Ziel, Text, x, Zeile, Breite).
        let small = Font::new(13.0 * u);
        let mut links = Vec::new();
        let (mut lx2, mut row) = (0.0, 0.0);
        for (hit, text) in [
            (HelpHit::License, if h.license { t("Lizenztext ausblenden", "Hide license text") } else { t("Lizenztext anzeigen (MIT)", "Show license text (MIT)") }),
            (HelpHit::Hints, t("Hinweise", "Notices")),
            (HelpHit::Notices, t("Lizenzen Dritter", "Third-party licenses")),
            (HelpHit::Legal, if h.legal { t("Impressum und Datenschutz ausblenden", "Hide legal notice and privacy") } else { t("Impressum und Datenschutz", "Legal notice and privacy") }),
        ] {
            let tw = gpu.measure(text, small, 0.0).0;
            if lx2 + tw > inner && lx2 > 0.0 {
                (lx2, row) = (0.0, row + 1.0);
            }
            links.push((hit, text, lx2, row, tw));
            lx2 += tw + 24.0 * u;
        }
        let links_h = (row + 1.0) * 32.0 * u;
        // Der Knopf „Nach Updates suchen“ nur in der installierten Fassung.
        let btn_h = if installed { 48.0 * u } else { 0.0 };
        let card_h = 16.0 * u + 24.0 * u + 8.0 * u + upd_h + 12.0 * u + btn_h + links_h + extra_h + 16.0 * u;
        gpu.round(rect(x, y, w, card_h), 8.0 * u, ACCENT(), 0.9);
        gpu.round(rect(x, y + 2.0 * u, w, card_h - 2.0 * u), 8.0 * u, SURFACE(), 1.0);
        let (lx, mut cy) = (x + 16.0 * u, y + 16.0 * u);
        gpu.label("Updates", rect(lx, cy, inner, 24.0 * u), TEXT(), 1.0, Font::new(14.0 * u).bold());
        cy += 32.0 * u;
        gpu.label(upd, rect(lx, cy, inner, upd_h + 4.0 * u), TEXT(), 1.0, body);
        cy += upd_h + 12.0 * u;
        // Knopf „Nach Updates suchen“ mit Kappe Strg U.
        if installed {
            let label = t("Nach Updates suchen", "Check for updates");
            let lw = gpu.measure(label, small, 0.0).0;
            let bw = lw + 24.0 * u + caps_width(gpu, &[&["Strg", "U"]], u) + 12.0 * u;
            let b = [lx, cy, bw, 32.0 * u];
            let hot = h.hover == Some(HelpHit::Update);
            gpu.round(rect(b[0], b[1], b[2], b[3]), 6.0 * u, if hot { LINE() } else { HOVER() }, 1.0);
            gpu.press(rect(b[0], b[1], b[2], b[3]), 6.0 * u, Face::Neutral, self.press.amount(&b), u);
            gpu.label(label, rect(lx + 12.0 * u, cy, bw, 32.0 * u), TEXT(), 1.0, small);
            draw_caps(gpu, &[&["Strg", "U"]], lx + 12.0 * u + lw + 12.0 * u, cy, 32.0 * u, u);
            push_visible(&mut h.hits, HelpHit::Update, b, top, bottom);
        }
        cy += btn_h;
        for (hit, text, dx, row, tw) in links {
            let (lx2, ly) = (lx + dx, cy + row * 32.0 * u);
            let k = self.press.amount(&[lx2, ly, tw, 24.0 * u]);
            gpu.press(rect(lx2 - 4.0 * u, ly, tw + 8.0 * u, 24.0 * u), 4.0 * u, Face::Plain, k, u);
            gpu.label(text, rect(lx2, ly, tw + 2.0 * u, 24.0 * u), ACCENT(), 1.0, small);
            if h.hover == Some(hit) {
                gpu.fill(rect(lx2, ly + 19.0 * u, tw, 1.0 * u), ACCENT(), 1.0);
            }
            push_visible(&mut h.hits, hit, [lx2, ly, tw, 24.0 * u], top, bottom);
        }
        cy += links_h;
        for (head, text) in &extra {
            gpu.label(head, rect(lx, cy, inner, 24.0 * u), TEXT(), 1.0, Font::new(14.0 * u).bold());
            cy += 28.0 * u;
            let th = gpu.measure(&shown(text), body, inner).1;
            match text.split_once(link) {
                // Text bis „E-Mail: “, dahinter der Link, danach der Rest der Zeilen.
                Some((before, after)) => {
                    let (lines, last) = before.rsplit_once('\n').unwrap_or(("", before));
                    let top_h = if lines.is_empty() { 0.0 } else { gpu.measure(lines, body, inner).1 };
                    gpu.label(before, rect(lx, cy, inner, th + 4.0 * u), MUTED(), 1.0, body);
                    let lw = gpu.advance(last, Font::new(13.0 * u), 0.0).0;
                    let tw = gpu.measure(crate::about::email_text(), small, 0.0).0;
                    // Aufgerundete Zeilenhöhe von `measure`: der Link steht auf der Grundlinie seiner Zeile.
                    let (ex, ey) = (lx + lw, cy + top_h - 2.0 * u);
                    let k = self.press.amount(&[ex, ey, tw, 20.0 * u]);
                    gpu.press(rect(ex - 4.0 * u, ey, tw + 8.0 * u, 20.0 * u), 4.0 * u, Face::Plain, k, u);
                    gpu.label(crate::about::email_text(), rect(ex, ey, tw + 2.0 * u, 20.0 * u), ACCENT(), 1.0, small);
                    if h.hover == Some(HelpHit::Email) {
                        gpu.fill(rect(ex, ey + 17.0 * u, tw, 1.0 * u), ACCENT(), 1.0);
                    }
                    push_visible(&mut h.hits, HelpHit::Email, [ex, ey, tw, 20.0 * u], top, bottom);
                    let rest = after.trim_start_matches('\n');
                    if !rest.is_empty() {
                        let lines_h = gpu.measure(&shown(before), body, inner).1;
                        gpu.label(rest, rect(lx, cy + lines_h, inner, th), MUTED(), 1.0, body);
                    }
                }
                None => gpu.label(text, rect(lx, cy, inner, th + 4.0 * u), MUTED(), 1.0, body),
            }
            cy += th + 12.0 * u;
        }
        y + card_h
    }

    /// Taste bei offener Hilfe; alle Tasten außer F11, Alt+F4 und Alt+Leertaste bleiben hier.
    pub(super) fn help_key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        if vk == VK_F11 || key_down(VK_MENU) && matches!(vk, VK_F4 | VK_SPACE) {
            return false;
        }
        let u = self.ui();
        let Some(h) = self.help.as_mut() else { return false };
        match vk {
            VK_F1 | VK_ESCAPE => {
                self.help = None;
            }
            VK_TAB if ctrl => {
                h.tab = (h.tab + if shift { TABS.len() - 1 } else { 1 }) % TABS.len();
                h.scroll = 0.0;
            }
            VK_DOWN => h.scroll += 48.0 * u,
            VK_UP => h.scroll -= 48.0 * u,
            VK_NEXT | VK_SPACE => h.scroll += h.page * 0.9,
            VK_PRIOR => h.scroll -= h.page * 0.9,
            VK_HOME => h.scroll = 0.0,
            VK_END => h.scroll = h.max,
            _ => {}
        }
        if let Some(h) = self.help.as_mut() {
            h.scroll = h.scroll.clamp(0.0, h.max);
        }
        self.dirty = true;
        true
    }

    /// Mausrad bei offener Hilfe. true = verbraucht.
    pub(super) fn help_wheel(&mut self, delta: f32) -> bool {
        let u = self.ui();
        let Some(h) = self.help.as_mut() else { return false };
        h.scroll = (h.scroll - delta / 120.0 * 64.0 * u).clamp(0.0, h.max);
        self.dirty = true;
        true
    }

    fn help_hit(&self, x: f32, y: f32) -> Option<HelpHit> {
        let h = self.help.as_ref()?;
        h.hits.iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(b, _)| *b)
    }

    pub(super) fn help_mouse(&mut self, x: f32, y: f32) {
        let hit = self.help_hit(x, y);
        if let Some(h) = self.help.as_mut() {
            if h.hover != hit {
                h.hover = hit;
                self.dirty = true;
            }
        }
    }

    /// Klick bei offener Hilfe. true = verbraucht (alles außer der Statuszeile).
    pub(super) fn help_click(&mut self, x: f32, y: f32) -> bool {
        if self.help.is_none() || self.on_status(y) {
            return false;
        }
        let Some(hit) = self.help_hit(x, y) else { return true };
        match hit {
            HelpHit::Close => self.help = None,
            HelpHit::Tab(i) => {
                if let Some(h) = self.help.as_mut() {
                    h.tab = i;
                    h.scroll = 0.0;
                }
            }
            HelpHit::Update => self.start_update(),
            HelpHit::License => {
                if let Some(h) = self.help.as_mut() {
                    h.license = !h.license;
                }
            }
            HelpHit::Legal => {
                if let Some(h) = self.help.as_mut() {
                    h.legal = !h.legal;
                }
            }
            HelpHit::Hints => {
                self.help = None;
                self.open_notices("NOTICE.txt");
            }
            HelpHit::Notices => {
                self.help = None;
                self.open_notices("THIRD-PARTY-NOTICES.txt");
            }
            HelpHit::Email => {
                crate::actions::copy_text(self.hwnd, crate::about::EMAIL);
                self.toast(t("Adresse kopiert", "Address copied"));
            }
        }
        self.dirty = true;
        true
    }
}

/// Klickfläche nur, wenn sie im sichtbaren Bereich liegt.
fn push_visible(hits: &mut Vec<(HelpHit, [f32; 4])>, hit: HelpHit, r: [f32; 4], top: f32, bottom: f32) {
    if r[1] + r[3] > top && r[1] < bottom {
        hits.push((hit, r));
    }
}

/// Höhe des Textes einer Zeile in einer Karte der Breite `w` (umgebrochen).
fn desc_height(gpu: &mut Gpu, desc: &str, w: f32, keys: f32, u: f32) -> f32 {
    gpu.measure(desc, Font::new(13.0 * u).wrap(), (w - 32.0 * u - keys).max(1.0)).1
}

/// Breite der Tastenspalte einer Zeile; sind ihre Tasten breiter, beginnt der Text weiter rechts.
fn key_col(gpu: &mut Gpu, alts: &[&[&'static str]], u: f32) -> f32 {
    (caps_width(gpu, alts, u) + 12.0 * u).max(KEY_COL * u)
}

/// Zeilenhöhe: eine Textzeile hat `ROW_H`, umgebrochene Texte bekommen mehr.
fn row_height(text_h: f32, u: f32) -> f32 {
    if text_h > 24.0 * u { text_h + 12.0 * u } else { ROW_H * u }
}

fn card_height(gpu: &mut Gpu, g: &Group, w: f32, u: f32) -> f32 {
    let mut row = |(alts, de, en, _): &afv_core::keys::Row| {
        let keys = key_col(gpu, alts, u);
        row_height(desc_height(gpu, t(de, en), w, keys, u), u)
    };
    (16.0 + 20.0 + 12.0 + 8.0) * u + g.rows.iter().map(&mut row).sum::<f32>()
}

/// Karten zwei- oder einspaltig; gibt die Unterkante zurück.
fn draw_cards(gpu: &mut Gpu, groups: &[Group], x0: f32, y0: f32, col: f32, u: f32) -> f32 {
    let two = col >= 900.0 * u;
    let gap = 16.0 * u;
    let cw = if two { (col - gap) / 2.0 } else { col };
    let mut y = y0;
    for pair in groups.chunks(if two { 2 } else { 1 }) {
        let h = pair.iter().map(|g| card_height(gpu, g, cw, u)).fold(0.0, f32::max);
        for (k, g) in pair.iter().enumerate() {
            draw_card(gpu, g, x0 + k as f32 * (cw + gap), y, cw, h, u);
        }
        y += h + gap;
    }
    y - gap
}

fn draw_card(gpu: &mut Gpu, g: &Group, x: f32, y: f32, w: f32, h: f32, u: f32) {
    // Farbige Oberkante: Karte in der Gruppenfarbe, darüber die Fläche 2 px tiefer.
    gpu.round(rect(x, y, w, h), 8.0 * u, hex(g.color), 0.9);
    gpu.round(rect(x, y + 2.0 * u, w, h - 2.0 * u), 8.0 * u, SURFACE(), 1.0);
    gpu.round(rect(x + 16.0 * u, y + 22.0 * u, 8.0 * u, 8.0 * u), 2.0 * u, hex(g.color), 1.0);
    gpu.label(t(g.title.0, g.title.1), rect(x + 32.0 * u, y + 16.0 * u, w - 48.0 * u, 20.0 * u), TEXT(), 1.0, Font::new(14.0 * u).bold());
    let text = Font::new(13.0 * u);
    let mut ry = y + (16.0 + 20.0 + 12.0) * u;
    for (alts, de, en, new) in g.rows {
        let desc = t(de, en);
        let keys = key_col(gpu, alts, u);
        let th = desc_height(gpu, desc, w, keys, u);
        let rh = row_height(th, u);
        draw_caps(gpu, alts, x + 16.0 * u, ry, rh, u);
        let tx = x + 16.0 * u + keys;
        let tw_max = (w - 32.0 * u - keys).max(0.0);
        if rh > ROW_H * u {
            gpu.label(desc, rect(tx, ry + 6.0 * u, tw_max, th + 4.0 * u), TEXT(), 1.0, text.wrap());
        } else {
            gpu.label(desc, rect(tx, ry, tw_max, rh), TEXT(), 1.0, text);
        }
        if *new {
            let tw = gpu.measure(desc, text, 0.0).0;
            let badge = Font::new(10.0 * u).bold().center();
            let bw = gpu.measure(t("NEU", "NEW"), badge, 0.0).0 + 10.0 * u;
            let bx = tx + tw + 8.0 * u;
            if bx + bw < tx + tw_max {
                gpu.round(rect(bx, ry + 8.0 * u, bw, 16.0 * u), 3.0 * u, ACCENT(), 1.0);
                gpu.label(t("NEU", "NEW"), rect(bx, ry + 8.0 * u, bw, 16.0 * u), ON_ACCENT(), 1.0, badge);
            }
        }
        ry += rh;
    }
}

fn cap_font(u: f32) -> Font {
    Font::new(12.0 * u).bold().center()
}

/// Breite der Kappen einer Zeile.
fn caps_width(gpu: &mut Gpu, alts: &[&[&'static str]], u: f32) -> f32 {
    caps(gpu, alts, 0.0, None, u)
}

/// Tastenkappen (Grund HOVER(), Rahmen LINE()) nebeneinander, senkrecht mittig in der Zeile ab `x`.
fn draw_caps(gpu: &mut Gpu, alts: &[&[&'static str]], x: f32, y: f32, row_h: f32, u: f32) {
    caps(gpu, alts, x, Some((y, row_h)), u);
}

/// Kappen ab `x` messen, mit Zeile (Oberkante, Höhe) auch zeichnen; liefert die rechte Kante.
fn caps(gpu: &mut Gpu, alts: &[&[&'static str]], x: f32, row: Option<(f32, f32)>, u: f32) -> f32 {
    let (ch, small) = (22.0 * u, Font::new(12.0 * u));
    let mut cx = x;
    for (i, combo) in alts.iter().enumerate() {
        if i > 0 {
            // Neben einer Kombination mehr Abstand, sonst liest sich beides wie eine einzige.
            cx += if combo.len() > 1 || alts[i - 1].len() > 1 { 12.0 } else { 6.0 } * u;
        }
        for (j, k) in combo.iter().enumerate() {
            if j > 0 {
                cx += 4.0 * u;
            }
            let word = *combo == afv_core::keys::OR;
            let k = cap(k);
            let cw = if word { gpu.measure(k, small, 0.0).0 } else { (gpu.measure(k, cap_font(u), 0.0).0 + 12.0 * u).max(24.0 * u) };
            match row {
                Some((y, h)) if word => gpu.label(k, rect(cx, y, cw + 2.0 * u, h), MUTED(), 1.0, small),
                Some((y, h)) => {
                    let r = rect(cx, y + (h - ch) / 2.0, cw, ch);
                    gpu.round(r, 4.0 * u, HOVER(), 1.0);
                    gpu.round_line(r, 4.0 * u, LINE(), 1.0, 1.0 * u);
                    gpu.label(k, r, TEXT(), 1.0, cap_font(u));
                }
                None => {}
            }
            cx += cw;
        }
    }
    cx
}
