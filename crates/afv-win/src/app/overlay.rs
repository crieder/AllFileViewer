//! Einblendungen über dem Dokument: Infoleiste, Filmstreifen, Suchfeld, Hinweise.

use afv_core::pdf::Hit;

use afv_core::formats::human_size;
use super::*;
use crate::actions;
use crate::gpu::{Font, hex};

/// Höhe des Filmstreifens bei 96 dpi.
const STRIP_H: f32 = 112.0;
const INFO_W: f32 = 340.0;
const THUMB_PX: u32 = 192;
/// So viele Vorschaubilder bleiben höchstens im Speicher.
const THUMB_KEEP: usize = 400;

impl App {
    /// Skalierung der Einblendungen (1 = 96 dpi); Maße unten sind bei 96 dpi angegeben.
    pub(super) fn ui(&self) -> f32 {
        self.dpi / 96.0
    }

    fn info_w(&self) -> f32 {
        INFO_W * self.ui()
    }

    fn strip_h(&self) -> f32 {
        STRIP_H * self.ui()
    }

    /// Breite der Dokumentfläche (ohne Infoleiste).
    pub(super) fn view_w(&self) -> f32 {
        if self.show_info { (self.vw - self.info_w()).max(1.0) } else { self.vw }
    }

    /// Höhe der Dokumentfläche (ohne Filmstreifen, Anhangleiste und Statuszeile).
    pub(super) fn view_h(&self) -> f32 {
        (self.strip_top() - self.mail_bar_h()).max(1.0)
    }

    /// Oberkante des Filmstreifens (ohne Filmstreifen: der Statuszeile).
    fn strip_top(&self) -> f32 {
        let strip = if self.show_strip { self.strip_h() } else { 0.0 };
        self.vh - self.status_h() - strip
    }

    /// Liegt der Punkt auf dem Filmstreifen?
    fn on_strip(&self, y: f32) -> bool {
        self.show_strip && y >= self.strip_top() && y < self.vh - self.status_h()
    }

    pub(super) fn draw_overlays(&mut self, gpu: &mut Gpu) {
        let u = self.ui();
        self.draw_store_button(gpu);
        if self.show_info {
            self.draw_info(gpu);
        }
        if self.show_strip {
            self.draw_strip(gpu);
        } else {
            self.strip_hits.clear();
        }
        self.draw_mail_bar(gpu);
        if let Some(s) = &self.search {
            let x = (self.vw - 380.0 * u - if self.show_info { self.info_w() } else { 0.0 }).max(8.0 * u);
            let r = rect(x, 16.0 * u, 364.0 * u, 36.0 * u);
            gpu.fill(r, SURFACE, 0.96);
            gpu.outline(r, ACCENT, 1.5 * u);
            let status = if s.status.is_empty() { String::new() } else { format!("   {}", s.status) };
            gpu.text_left(&format!("Suchen: {}▏{status}", s.text), rect(x + 10.0 * u, 24.0 * u, 344.0 * u, 24.0 * u), TEXT);
        }
        // Im Startfenster gibt es keine Statuszeile: Hinweise unten in der Mitte.
        if let (true, Some((msg, error))) = (self.start_screen(), &self.toast) {
            let r = rect(self.vw / 2.0 - 260.0 * u, self.vh - 64.0 * u, 520.0 * u, 36.0 * u);
            gpu.round(r, 6.0 * u, SURFACE, 0.96);
            gpu.round_line(r, 6.0 * u, if *error { WARN } else { LINE }, 1.0, 1.0 * u);
            gpu.label(msg, r, TEXT, 1.0, Font::new(13.0 * u).center());
        }
        self.draw_help(gpu);
        self.draw_status(gpu);
    }

    /// Fehlender Codec: neutraler Knopf zur Store-Seite, nur bei der ersten solchen Datei der Sitzung.
    fn draw_store_button(&mut self, gpu: &mut Gpu) {
        self.store_btn = None;
        let Some(d) = self.cur() else { return };
        if d.error.is_none() || self.view.is_some() || actions::store_link(&d.path).is_none() {
            return;
        }
        let path = d.path.clone();
        match &self.store_for {
            Some(p) if !shell::same_file(p, &path) => return,
            Some(_) => {}
            None => self.store_for = Some(path),
        }
        let u = self.ui();
        let b = [self.vw / 2.0 - 150.0 * u, self.view_h() / 2.0 + 70.0 * u, 300.0 * u, 38.0 * u];
        let r = rect(b[0], b[1], b[2], b[3]);
        gpu.fill(r, ACCENT, 1.0);
        gpu.text("Erweiterung im Microsoft Store", r, ON_ACCENT);
        self.store_btn = Some(b);
    }

    fn draw_info(&self, gpu: &mut Gpu) {
        let Some(d) = self.cur() else { return };
        let mut lines: Vec<(String, String)> = Vec::new();
        let name = d.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        lines.push(("Datei".into(), name));
        if let Some(dir) = d.path.parent() {
            lines.push(("Ordner".into(), dir.to_string_lossy().into_owned()));
        }
        lines.push(("Größe".into(), human_size(d.file_size)));
        if !d.modified.is_empty() {
            lines.push(("Geändert".into(), d.modified.clone()));
        }
        if let (Some(v), Some(sizes)) = (&self.view, &d.sizes) {
            match d.kind {
                Kind::Image => lines.push(("Abmessungen".into(), format!("{} × {} px", sizes[0].0, sizes[0].1))),
                _ if v.page_count() > 1 => lines.push(("Seiten".into(), format!("{} von {}", v.current_page() + 1, v.page_count()))),
                _ => {}
            }
            lines.push(("Zoom".into(), format!("{:.0} %", v.scale() * 100.0)));
        }
        lines.extend(d.info.iter().cloned());
        let text: String = lines.iter().map(|(k, v)| format!("{k}\n    {v}\n")).collect();
        let (iw, p) = (self.info_w(), 16.0 * self.ui());
        let x = self.vw - iw;
        gpu.fill(rect(x, 0.0, iw, self.view_h()), SURFACE, 0.94);
        gpu.text_left(&text, rect(x + p, p, iw - 2.0 * p, self.view_h() - 2.0 * p), TEXT);
    }

    fn draw_strip(&mut self, gpu: &mut Gpu) {
        self.strip_hits.clear();
        let (u, sh) = (self.ui(), self.strip_h());
        let y0 = self.strip_top();
        gpu.fill(rect(0.0, y0, self.vw, sh), SURFACE, 1.0);
        let n = self.files.len();
        if n == 0 {
            return;
        }
        let (gap, ch) = (8.0 * u, sh - 16.0 * u);
        let cw = ch * 1.25;
        let fit = ((self.vw - gap) / (cw + gap)).max(1.0) as usize;
        let count = fit.min(n);
        let first = self.index.saturating_sub(count / 2).min(n - count);
        let x0 = (self.vw - count as f32 * (cw + gap) + gap) / 2.0;
        for (k, i) in (first..first + count).enumerate() {
            let x = x0 + k as f32 * (cw + gap);
            let cell = [x, y0 + gap, cw, ch];
            self.strip_hits.push((i, cell));
            let path = &self.files[i];
            match self.thumbs.get(path) {
                Some(Some((bmp, w, h))) => {
                    let s = (cw / *w as f32).min(ch / *h as f32);
                    let (dw, dh) = (*w as f32 * s, *h as f32 * s);
                    gpu.draw(bmp, rect(x + (cw - dw) / 2.0, cell[1] + (ch - dh) / 2.0, dw, dh), None, true);
                }
                Some(None) => gpu.fill(rect(cell[0], cell[1], cw, ch), BG, 0.6),
                None => {
                    gpu.fill(rect(cell[0], cell[1], cw, ch), BG, 0.6);
                    self.thumbs.insert(path.clone(), None);
                    self.images.push(THUMB_DOC, ImageJob::Thumb { path: path.clone(), size: (THUMB_PX as f32 * u) as u32 });
                }
            }
            if i == self.index {
                gpu.outline(rect(cell[0] - 2.0 * u, cell[1] - 2.0 * u, cw + 4.0 * u, ch + 4.0 * u), ACCENT, 3.0 * u);
            }
        }
        if self.thumbs.len() > THUMB_KEEP {
            let lo = self.index.saturating_sub(THUMB_KEEP / 4);
            let near: Vec<PathBuf> = self.files.iter().skip(lo).take(THUMB_KEEP / 2).cloned().collect();
            self.thumbs.retain(|p, _| near.contains(p));
        }
    }

    /// Liegt der Punkt auf dem Store-Knopf oder dem Filmstreifen?
    pub(super) fn hit_overlay(&self, x: i32, y: i32) -> bool {
        let (x, y) = (x as f32, y as f32);
        self.store_btn.as_ref().is_some_and(|r| inside(r, x, y))
            || self.start_btns.iter().any(|(_, r)| inside(r, x, y))
            || self.on_strip(y)
            || self.on_status(y)
            || (y >= self.view_h() && y < self.view_h() + self.mail_bar_h())
    }

    /// Startfenster ohne Datei: großes Logo im Hintergrund, darüber die Karte mit den Knöpfen
    /// (Design 1.7.0): öffnen, zuletzt geöffnete Datei, Zwischenablage, Standard-App bzw. installieren.
    pub(super) fn draw_start(&mut self, gpu: &mut Gpu) {
        let (w, h, u) = (self.vw, self.vh, self.ui());
        // Design Fassung B: Blende groß, rechts angeschnitten (Durchmesser 1,63 × Höhe), Schleier von
        // links und zum Rand hin; die Karte liegt links.
        gpu.logo(w * 0.73, h * 0.55, 1.63 * h / 200.0, 0.8, BG, false);
        let all = rect(0.0, 0.0, w, h);
        gpu.gradient(all, BG, &[(0.0, 0.97), (0.32, 0.84), (0.6, 0.30), (1.0, 0.05)], None);
        gpu.gradient(all, BG, &[(0.0, 0.0), (0.45, 0.0), (1.0, 0.70)], Some([0.73, 0.55, 0.70, 0.85]));
        let installed = *self.start_installed.get_or_insert_with(|| crate::update::installed() && crate::setup::is_registered());
        // Einmal prüfen: ein nicht erreichbares Netzlaufwerk darf nicht jedes Bild bremsen.
        let last = *self.start_last.get_or_insert_with(|| self.store.current().is_some_and(|c| c.path.exists()));
        let last_name = if last {
            self.store.current().and_then(|c| c.path.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default()
        } else {
            String::new()
        };
        let setup = if installed {
            (StartAction::DefaultApps, "\u{E734}", "Als Standard-App festlegen …", "Strg+D")
        } else {
            (StartAction::Install, "\u{E896}", "Installieren (für diesen Benutzer)", "")
        };
        let buttons: Vec<(StartAction, &str, &str, &str)> = [
            Some((StartAction::Open, "\u{E8E5}", "Datei öffnen …", "Strg+O")),
            last.then_some((StartAction::Last, "\u{E81C}", "", "Strg+L")),
            crate::paste::available().then_some((StartAction::Paste, "\u{E77F}", "Aus der Zwischenablage", "Strg+V")),
            Some(setup),
        ]
        .into_iter()
        .flatten()
        .collect();
        // Karte: 480 px breit (schmale Fenster: Rand 16 px), Höhe aus dem Inhalt.
        let cw = (480.0 * u).min(w - 32.0 * u).max(200.0 * u);
        let bh = 44.0 * u;
        let ch = 28.0 * u + 56.0 * u + 22.0 * u + buttons.len() as f32 * (bh + 8.0 * u) + 18.0 * u + 18.0 * u + 22.0 * u;
        // Links 88 px; ist das Fenster dafür zu schmal, mittig.
        let left = if w >= cw + 176.0 * u { 88.0 * u } else { (w - cw) / 2.0 };
        let (cx, cy) = (left, ((h - ch) / 2.0).max(8.0 * u));
        let card = rect(cx, cy, cw, ch);
        // Weicher Schatten (0 30 80): gestufte, nach außen schwächer werdende Flächen statt Blur.
        for i in (1..=10).rev() {
            let e = i as f32 * 4.0 * u;
            gpu.round(rect(cx - e, cy + 18.0 * u - e, cw + 2.0 * e, ch + 2.0 * e), 16.0 * u + e, Rgb(0.0, 0.0, 0.0), 0.05);
        }
        gpu.round(card, 16.0 * u, SURFACE, 0.92);
        gpu.round_line(card, 16.0 * u, Rgb(1.0, 1.0, 1.0), 0.12, 1.0 * u);
        // Kopf: Symbol und Wortmarke „AllFile“ + „Viewer“, darunter die Version.
        let (px, mut py) = (cx + 28.0 * u, cy + 28.0 * u);
        gpu.logo(px + 24.0 * u, py + 26.0 * u, 48.0 * u / 240.0, 1.0, BG, true);
        let mark = Font::new(26.0 * u).bold();
        let aw = gpu.advance("AllFile", mark, 0.0).0;
        gpu.label("AllFile", rect(px + 58.0 * u, py, aw + 2.0 * u, 52.0 * u), TEXT, 1.0, mark);
        gpu.label("Viewer", rect(px + 58.0 * u + aw, py, cw, 52.0 * u), ACCENT, 1.0, mark);
        py += 56.0 * u;
        let ver = format!("Version {}", afv_core::VERSION);
        gpu.label(&ver, rect(px + 2.0 * u, py, cw, 16.0 * u), MUTED, 1.0, Font::new(12.0 * u));
        py += 22.0 * u;
        let inner = cw - 56.0 * u;
        let label = Font::new(14.0 * u);
        let key = Font::new(12.0 * u).right();
        for (i, (act, glyph, text, short)) in buttons.into_iter().enumerate() {
            py += 8.0 * u;
            let r = [px, py, inner, bh];
            let rr = rect(r[0], r[1], r[2], r[3]);
            let primary = i == 0;
            let hot = self.start_hover == Some(act);
            if primary {
                gpu.round(rr, 6.0 * u, ACCENT, if hot { 0.88 } else { 1.0 });
            } else {
                gpu.round(rr, 6.0 * u, if hot { HOVER } else { Rgb(1.0, 1.0, 1.0) }, if hot { 1.0 } else { 0.06 });
                gpu.round_line(rr, 6.0 * u, Rgb(1.0, 1.0, 1.0), 0.08, 1.0 * u);
            }
            let ink = if primary { ON_ACCENT } else { TEXT };
            let soft = if primary { ON_ACCENT } else { MUTED };
            gpu.label(glyph, rect(px + 14.0 * u, py, 18.0 * u, bh), if primary { ON_ACCENT } else { hex(0xc9ceea) }, 1.0, Font::new(16.0 * u).icons().center());
            let kw = if short.is_empty() { 0.0 } else { gpu.measure(short, key, 0.0).0 + 12.0 * u };
            let tx = px + 44.0 * u;
            let tw = (inner - 44.0 * u - kw - 12.0 * u).max(0.0);
            if act == StartAction::Last {
                // „Zuletzt:“ gedämpft, davor ein Punkt, dann der Dateiname halbfett.
                let pre = "Zuletzt:";
                let pw = gpu.measure(pre, label, 0.0).0;
                gpu.label(pre, rect(tx, py, pw + 2.0 * u, bh), MUTED, 1.0, label);
                let dx = tx + pw + 6.0 * u;
                gpu.round(rect(dx, py + bh / 2.0 - 4.0 * u, 8.0 * u, 8.0 * u), 2.0 * u, hex(0xff9a3c), 1.0);
                gpu.label(&last_name, rect(dx + 16.0 * u, py, (tw - pw - 22.0 * u).max(0.0), bh), TEXT, 1.0, label.bold());
            } else {
                gpu.label(text, rect(tx, py, tw, bh), ink, 1.0, if primary { label.bold() } else { label });
            }
            if !short.is_empty() {
                gpu.label(short, rect(px + inner - kw, py, kw - 12.0 * u, bh), soft, if primary { 0.7 } else { 1.0 }, key);
            }
            self.start_btns.push((act, r));
            py += bh;
        }
        py += 18.0 * u;
        gpu.label("oder eine Datei ins Fenster ziehen", rect(cx, py, cw, 18.0 * u), hex(0x7d86b8), 1.0, Font::new(12.0 * u).center());
    }

    /// Maus über dem Startfenster: Knopf hervorheben.
    pub(super) fn start_mouse(&mut self, x: f32, y: f32) {
        let hot = self.start_btns.iter().find(|(_, r)| inside(r, x, y)).map(|(a, _)| *a);
        if hot != self.start_hover {
            self.start_hover = hot;
            self.dirty = true;
        }
    }

    /// Klick: Store-Knopf oder Filmstreifen. true = verbraucht.
    pub(super) fn click(&mut self, x: i32, y: i32) -> bool {
        // Ein früher gedrückter, außerhalb losgelassener Startknopf gilt nicht mehr.
        self.start_pressed = None;
        let (x, y) = (x as f32, y as f32);
        let inside = |r: &[f32; 4]| inside(r, x, y);
        if self.store_btn.as_ref().is_some_and(inside) {
            self.open_store();
            return true;
        }
        if self.mail_click(x, y) {
            return true;
        }
        if !self.on_strip(y) && self.grid_click(x, y) {
            return true;
        }
        if let Some(&(act, _)) = self.start_btns.iter().find(|(_, r)| inside(r)) {
            self.start_pressed = Some(act);
            return true;
        }
        if let Some(&(i, _)) = self.strip_hits.iter().find(|(_, r)| inside(r)) {
            if i != self.index {
                self.index = i;
                let p = self.files[i].clone();
                self.open(p, None);
            }
            return true;
        }
        self.on_strip(y)
    }
}

impl App {
    /// Maustaste los: Knopf des Startfensters nur auslösen, wenn er auch gedrückt wurde.
    pub(super) fn release(&mut self, x: i32, y: i32) {
        let Some(act) = self.start_pressed.take() else { return };
        let (x, y) = (x as f32, y as f32);
        if !self.start_btns.iter().any(|(a, r)| *a == act && inside(r, x, y)) {
            return;
        }
        match act {
            StartAction::Open => self.pick_and_open(),
            StartAction::Last => self.open_last(),
            StartAction::Paste => self.paste(),
            StartAction::DefaultApps => crate::setup::open_default_apps(),
            StartAction::Install => self.install_self(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartAction {
    Open,
    Last,
    Paste,
    DefaultApps,
    Install,
}

fn inside(r: &[f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

/// Fundstelle der PDF-Suche markieren (nur ungedreht).
pub fn highlight(gpu: &Gpu, v: &View, hit: &Hit, k: f32) {
    if v.rotation() != 0 || !v.visible_pages(0).contains(&hit.page) {
        return;
    }
    let r = v.page_rect(hit.page);
    let s = v.scale() * k;
    for q in &hit.rects {
        gpu.fill(rect(r.x + q[0] * s, r.y + q[1] * s, q[2] * s, q[3] * s), ACCENT, 0.35);
    }
}
