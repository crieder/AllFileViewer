//! Einblendungen über dem Dokument: Dateiinformationen, Filmstreifen, Suchfeld, Hinweise.

use afv_core::pdf::Hit;

use afv_core::formats::human_size;
use super::*;
use crate::actions;
use crate::gpu::{Font, hex};

/// Höhe des Filmstreifens bei 96 dpi.
const STRIP_H: f32 = 112.0;
const INFO_W: f32 = 340.0;
/// Mindesthöhe der Dateiinformationen neben einem flachen Bild.
const INFO_MIN_H: f32 = 560.0;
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

    /// Breite der Dokumentfläche (ohne Dateiinformationen).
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
        } else {
            self.info_end_edit(false);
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
            gpu.fill(r, SURFACE(), 0.96);
            gpu.outline(r, ACCENT(), 1.5 * u);
            let status = if s.status.is_empty() { String::new() } else { format!("   {}", s.status) };
            gpu.text_left(&format!("Suchen: {}▏{status}", s.text), rect(x + 10.0 * u, 24.0 * u, 344.0 * u, 24.0 * u), TEXT());
        }
        // Im Startfenster gibt es keine Statuszeile: Hinweise unten in der Mitte.
        if let (true, Some((msg, error))) = (self.start_screen(), &self.toast) {
            let r = rect(self.vw / 2.0 - 260.0 * u, self.vh - 64.0 * u, 520.0 * u, 36.0 * u);
            gpu.round(r, 6.0 * u, SURFACE(), 0.96);
            gpu.round_line(r, 6.0 * u, if *error { WARN() } else { LINE() }, 1.0, 1.0 * u);
            gpu.label(msg, r, TEXT(), 1.0, Font::new(13.0 * u).center());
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
        gpu.fill(r, ACCENT(), 1.0);
        gpu.text("Erweiterung im Microsoft Store", r, ON_ACCENT());
        self.store_btn = Some(b);
    }

    /// Dateiinformationen: rechts, so hoch wie das angezeigte Bild bzw. die Seite; bei flachen oder
    /// kleinen Bildern mindestens `INFO_MIN_H` (mittig zum Bild), damit genug Zeilen Platz haben.
    fn info_rect(&self) -> [f32; 4] {
        let (iw, vh) = (self.info_w(), self.view_h());
        let (mut y0, mut y1) = (0.0, vh);
        // Rasteransicht: volle Höhe (die Seite ist dort nur ein Vorschaubild).
        if let Some(v) = self.view.as_ref().filter(|v| v.page_count() > 0 && self.grid_mode().is_none()) {
            let r = v.page_rect(v.current_page());
            let (t, b) = (r.y.max(0.0), (r.y + r.h).min(vh));
            let min = (INFO_MIN_H * self.ui()).min(vh);
            if b - t >= min {
                (y0, y1) = (t, b);
            } else {
                let top = ((t + b) / 2.0 - min / 2.0).clamp(0.0, vh - min);
                (y0, y1) = (top, top + min);
            }
        }
        [self.vw - iw, y0, iw, y1 - y0]
    }

    /// Zeilen der Dateiinformationen: Name, Wert, was ein Klick darauf tut.
    fn info_rows(&mut self) -> Vec<(String, String, Option<InfoAct>)> {
        let mut rows: Vec<(String, String, Option<InfoAct>)> = Vec::new();
        let (sink, view_info) = (self.sink.clone(), self.view.as_ref().map(|v| (v.current_page(), v.page_count(), v.scale())));
        let Some(d) = self.current.and_then(|id| self.docs.iter_mut().find(|d| d.id == id)) else { return rows };
        let ext = d.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        // Bild in einem Format, das Windows auch schreiben kann.
        let img = d.kind == Kind::Image && crate::imgedit::editable(&d.path);
        let on = |yes: bool, act: InfoAct| yes.then_some(act);
        let name = d.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        rows.push(("Datei".into(), name, Some(InfoAct::Rename)));
        if !ext.is_empty() {
            rows.push(("Dateityp".into(), format!(".{ext}"), on(img, InfoAct::Convert)));
        }
        if let Some(dir) = d.path.parent() {
            rows.push(("Ordner".into(), dir.to_string_lossy().into_owned(), Some(InfoAct::Move)));
        }
        rows.push(("Größe".into(), human_size(d.file_size), on(img, InfoAct::Shrink)));
        if !d.modified.is_empty() {
            rows.push(("Geändert".into(), d.modified.clone(), None));
        }
        if let (Some((page, count, scale)), Some(sizes)) = (view_info, &d.sizes) {
            match d.kind {
                Kind::Image => rows.push(("Abmessungen".into(), format!("{} × {} px", sizes[0].0, sizes[0].1), on(img, InfoAct::Resize))),
                _ if count > 1 => rows.push(("Seiten".into(), format!("{} von {count}", page + 1), None)),
                _ => {}
            }
            rows.push(("Zoom".into(), format!("{:.0} %", scale * 100.0), None));
        }
        rows.extend(d.info.iter().map(|(k, v)| (k.clone(), v.clone(), None)));
        match &d.props {
            // Erst beim Öffnen der Dateiinformationen lesen (eigener Thread).
            None => {
                d.props = Some(Vec::new());
                crate::props::load(sink, d.id, d.path.clone());
            }
            Some(props) => {
                let depth = img && !crate::imgedit::depths(&ext).is_empty();
                for (i, p) in props.iter().enumerate() {
                    let (label, act) = match p.canon.as_str() {
                        "System.DateCreated" => (p.name.clone(), Some(InfoAct::Created)),
                        "System.FileAttributes" => {
                            rows.push((p.name.clone(), fileinfo::attr_text(d.attrs), Some(InfoAct::Attr)));
                            continue;
                        }
                        "System.Image.BitDepth" => ("Farbtiefe".into(), on(depth, InfoAct::Depth)),
                        "System.Image.HorizontalResolution" => ("Auflösung".into(), on(img && crate::imgedit::dpi_editable(&d.path), InfoAct::Dpi)),
                        _ => (p.name.clone(), p.writable.then_some(InfoAct::Prop(i))),
                    };
                    if !rows.iter().any(|r| r.0 == label) {
                        rows.push((label, p.value.clone(), act));
                    }
                }
            }
        }
        rows
    }

    fn draw_info(&mut self, gpu: &mut Gpu) {
        self.info_hits.clear();
        // Andere Datei angezeigt: offenes Eingabefeld speichern und schließen.
        if self.info_edit.as_ref().is_some_and(|e| Some(e.doc) != self.current) {
            self.info_end_edit(true);
        }
        if self.info_doc != self.current {
            self.info_doc = self.current;
            self.info_scroll = 0.0;
        }
        let rows = self.info_rows();
        let u = self.ui();
        let [x, y, w, h] = self.info_rect();
        let p = 16.0 * u;
        gpu.fill(rect(x, y, w, h), SURFACE(), 0.94);
        gpu.fill(rect(x, y, 1.0 * u, h), LINE(), 1.0);
        gpu.clip(rect(x, y, w, h));
        let inner = w - 2.0 * p;
        let (head, body) = (Font::new(12.0 * u), Font::new(13.0 * u).wrap());
        let mut cy = y + p - self.info_scroll;
        gpu.label("Dateiinformationen", rect(x + p, cy, inner, 20.0 * u), TEXT(), 1.0, Font::new(14.0 * u).bold());
        cy += 32.0 * u;
        for (k, v, idx) in &rows {
            gpu.label(k, rect(x + p, cy, inner, 18.0 * u), MUTED(), 1.0, head);
            cy += 18.0 * u;
            let vh = gpu.measure(v, body, inner - 20.0 * u).1.max(18.0 * u);
            let r = [x + p - 6.0 * u, cy - 2.0 * u, inner + 12.0 * u, vh + 4.0 * u];
            if let Some(i) = idx {
                let hot = self.info_hot == Some(*i);
                // Stift: Wert lässt sich eingeben; Pfeil: Menü oder Dialog.
                let icon = if i.edits() { "\u{E70F}" } else { "\u{E76C}" };
                if hot {
                    gpu.round(rect(r[0], r[1], r[2], r[3]), 4.0 * u, HOVER(), 1.0);
                }
                gpu.label(icon, rect(x + w - p - 14.0 * u, cy, 14.0 * u, 18.0 * u), if hot { ACCENT() } else { MUTED() }, if hot { 1.0 } else { 0.5 }, Font::new(11.0 * u).icons());
                self.info_hits.push((*i, r));
            }
            // Leeres Feld, das sich ausfüllen lässt (Titel, Markierungen …).
            let (shown, color) = if v.is_empty() { ("Hinzufügen …", MUTED()) } else { (v.as_str(), TEXT()) };
            gpu.label(shown, rect(x + p, cy, inner - 20.0 * u, vh + 2.0 * u), color, 1.0, body);
            cy += vh + 10.0 * u;
        }
        let total = cy + self.info_scroll - y + p;
        self.info_scroll = self.info_scroll.clamp(0.0, (total - h).max(0.0));
        gpu.unclip();
    }

    fn over_info(&self, x: f32, y: f32) -> bool {
        self.show_info && inside(&self.info_rect(), x, y)
    }

    /// Maus über den Dateiinformationen: neu zeichnen, wenn ein anderer Wert darunter liegt.
    pub(super) fn info_mouse(&mut self, x: f32, y: f32) {
        let hot = if self.over_info(x, y) { self.info_hits.iter().find(|(_, r)| inside(r, x, y)).map(|h| h.0) } else { None };
        if hot != self.info_hot {
            self.info_hot = hot;
            self.dirty = true;
        }
    }

    /// Mausrad über den Dateiinformationen: blättern. true = verbraucht.
    pub(super) fn info_wheel(&mut self, x: f32, y: f32, delta: f32) -> bool {
        if !self.over_info(x, y) {
            return false;
        }
        self.info_end_edit(true);
        self.info_scroll = (self.info_scroll - delta / 120.0 * 48.0 * self.ui()).max(0.0);
        self.dirty = true;
        true
    }

    /// Klick in die Dateiinformationen: änderbaren Wert bearbeiten. true = verbraucht.
    pub(super) fn info_click(&mut self, x: f32, y: f32) -> bool {
        if !self.over_info(x, y) {
            return false;
        }
        if let Some(&(act, r)) = self.info_hits.iter().find(|(_, r)| inside(r, x, y)) {
            if act.edits() {
                self.info_begin_edit(act, r);
            } else {
                self.info_run(act, r);
            }
        }
        true
    }

    /// Eingabefeld über den Wert legen (Enter speichert, Esc bricht ab).
    fn info_begin_edit(&mut self, act: InfoAct, r: [f32; 4]) {
        let Some(doc) = self.current else { return };
        // Mehrere Werte zeigt Windows mit „; “ getrennt, so werden sie auch eingegeben.
        let Some(text) = self.info_edit_text(act) else { return };
        // Beim Umbenennen nur den Namen ohne Endung markieren.
        let sel = match act {
            InfoAct::Rename => text.rfind('.').filter(|&i| i > 0).map(|i| text[..i].encode_utf16().count() as isize),
            _ => None,
        };
        let u = self.ui();
        if let Some((hwnd, font)) = edit_box(self.hwnd, &text, r, (13.0 * u) as i32, sel) {
            self.info_edit = Some(InfoEdit { hwnd, font, act, doc, start: text });
        }
    }

    /// Meldung des Eingabefelds; eine verspätete Meldung eines schon geschlossenen Felds zählt nicht.
    pub(super) fn info_edit_msg(&mut self, wp: WPARAM, lp: LPARAM) {
        if self.info_edit.as_ref().is_some_and(|e| e.hwnd.0 as isize == lp.0) {
            self.info_end_edit(wp.0 == 1);
        }
    }

    /// Eingabefeld schließen; `save`: Wert schreiben und neu lesen.
    pub(super) fn info_end_edit(&mut self, save: bool) {
        let Some(e) = self.info_edit.take() else { return };
        let text = window_text(e.hwnd);
        unsafe {
            let _ = DestroyWindow(e.hwnd);
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(e.font.into());
            let _ = SetFocus(Some(self.hwnd));
        }
        if !save {
            return;
        }
        if text == e.start || self.current != Some(e.doc) && !matches!(e.act, InfoAct::Prop(_)) {
            return;
        }
        let InfoAct::Prop(index) = e.act else {
            self.info_apply(e.act, &text);
            self.dirty = true;
            return;
        };
        let Some(d) = self.docs.iter_mut().find(|d| d.id == e.doc) else { return };
        let Some(p) = d.props.as_ref().and_then(|v| v.get(index)).cloned() else { return };
        let path = d.path.clone();
        match crate::props::write(&path, &p, &text) {
            Ok(()) => {
                d.props = None;
                self.toast(format!("{} gespeichert", p.name));
            }
            Err(err) => self.toast_error(format!("{} ließ sich nicht speichern: {err}", p.name)),
        }
        self.dirty = true;
    }

    fn draw_strip(&mut self, gpu: &mut Gpu) {
        self.strip_hits.clear();
        let (u, sh) = (self.ui(), self.strip_h());
        let y0 = self.strip_top();
        gpu.fill(rect(0.0, y0, self.vw, sh), SURFACE(), 1.0);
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
                Some(None) => gpu.fill(rect(cell[0], cell[1], cw, ch), BG(), 0.6),
                None => {
                    gpu.fill(rect(cell[0], cell[1], cw, ch), BG(), 0.6);
                    self.thumbs.insert(path.clone(), None);
                    self.images.push(THUMB_DOC, ImageJob::Thumb { path: path.clone(), size: (THUMB_PX as f32 * u) as u32 });
                }
            }
            if i == self.index {
                gpu.outline(rect(cell[0] - 2.0 * u, cell[1] - 2.0 * u, cw + 4.0 * u, ch + 4.0 * u), ACCENT(), 3.0 * u);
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

    /// Fensterknöpfe der eigenen Titelzeile (Startfenster): Minimieren, Maximieren, Schließen.
    fn draw_caption(&mut self, gpu: &mut Gpu) {
        if !crate::frame::on() {
            return;
        }
        let u = self.ui();
        let (bw, bh) = (crate::frame::BUTTON * u, crate::frame::CAPTION * u);
        let zoomed = unsafe { IsZoomed(self.hwnd).as_bool() };
        let icons = Font::new(10.0 * u).icons().center();
        for (i, (code, glyph)) in [(HTCLOSE, "\u{E8BB}"), (HTMAXBUTTON, if zoomed { "\u{E923}" } else { "\u{E922}" }), (HTMINBUTTON, "\u{E921}")].into_iter().enumerate() {
            let r = rect(self.vw - (i as f32 + 1.0) * bw, 0.0, bw, bh);
            let hot = crate::frame::hover() == code;
            if hot {
                if code == HTCLOSE {
                    gpu.fill(r, hex(0xc42b1c), 1.0);
                } else {
                    gpu.fill(r, EDGE(), 0.08);
                }
            }
            gpu.label(glyph, r, if hot && code == HTCLOSE { Rgb(1.0, 1.0, 1.0) } else { TEXT() }, 1.0, icons);
        }
    }

    /// Startfenster ohne Datei: großes Logo im Hintergrund, darüber die Karte mit den Knöpfen
    /// (Design 1.7.0): öffnen, zuletzt geöffnete Datei, Zwischenablage, Standard-App bzw. installieren.
    pub(super) fn draw_start(&mut self, gpu: &mut Gpu) {
        let (w, h, u) = (self.vw, self.vh, self.ui());
        // Design Fassung B: Blende groß, rechts angeschnitten (Durchmesser 1,63 × Höhe), Schleier von
        // links und zum Rand hin; die Karte liegt links.
        gpu.logo(w * 0.73, h * 0.55, 1.63 * h / 200.0, 0.8, false);
        let all = rect(0.0, 0.0, w, h);
        gpu.gradient(all, BG(), &[(0.0, 0.97), (0.32, 0.84), (0.6, 0.30), (1.0, 0.05)], None);
        gpu.gradient(all, BG(), &[(0.0, 0.0), (0.45, 0.0), (1.0, 0.70)], Some([0.73, 0.55, 0.70, 0.85]));
        let installed = *self.start_installed.get_or_insert_with(|| crate::update::installed() && crate::setup::is_registered());
        // Einmal prüfen: ein nicht erreichbares Netzlaufwerk darf nicht jedes Bild bremsen.
        let last = *self.start_last.get_or_insert_with(|| self.store.current().is_some_and(|c| c.path.exists()));
        let last_name = if last {
            self.store.current().and_then(|c| c.path.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default()
        } else {
            String::new()
        };
        // Für die Endung der zuletzt angesehenen Datei (sonst allgemein).
        let last_ext = if last { self.store.current().and_then(|c| c.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())) } else { None };
        let default_label = match last_ext {
            Some(ext) => format!("Als Standard-App für .{ext} festlegen …"),
            None => "Als Standard-App festlegen …".to_string(),
        };
        let setup = if installed {
            (StartAction::DefaultApps, "\u{E734}", default_label.as_str(), "Strg+D")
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
        gpu.round(card, 16.0 * u, SURFACE(), 0.92);
        gpu.round_line(card, 16.0 * u, EDGE(), 0.12, 1.0 * u);
        // Kopf: Symbol und Wortmarke „AllFile“ + „Viewer“, darunter die Version.
        let (px, mut py) = (cx + 28.0 * u, cy + 28.0 * u);
        gpu.logo(px + 24.0 * u, py + 26.0 * u, 48.0 * u / 240.0, 1.0, true);
        let mark = Font::new(26.0 * u).bold();
        let aw = gpu.advance("AllFile", mark, 0.0).0;
        gpu.label("AllFile", rect(px + 58.0 * u, py, aw + 2.0 * u, 52.0 * u), TEXT(), 1.0, mark);
        gpu.label("Viewer", rect(px + 58.0 * u + aw, py, cw, 52.0 * u), ACCENT(), 1.0, mark);
        py += 56.0 * u;
        let ver = format!("Version {}", afv_core::VERSION);
        gpu.label(&ver, rect(px + 2.0 * u, py, cw, 16.0 * u), MUTED(), 1.0, Font::new(12.0 * u));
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
                gpu.round(rr, 6.0 * u, ACCENT(), if hot { 0.88 } else { 1.0 });
            } else {
                gpu.round(rr, 6.0 * u, if hot { HOVER() } else { EDGE() }, if hot { 1.0 } else { 0.06 });
                gpu.round_line(rr, 6.0 * u, EDGE(), 0.08, 1.0 * u);
            }
            let ink = if primary { ON_ACCENT() } else { TEXT() };
            let soft = if primary { ON_ACCENT() } else { MUTED() };
            gpu.label(glyph, rect(px + 14.0 * u, py, 18.0 * u, bh), if primary { ON_ACCENT() } else { MUTED() }, 1.0, Font::new(16.0 * u).icons().center());
            let kw = if short.is_empty() { 0.0 } else { gpu.measure(short, key, 0.0).0 + 12.0 * u };
            let tx = px + 44.0 * u;
            let tw = (inner - 44.0 * u - kw - 12.0 * u).max(0.0);
            if act == StartAction::Last {
                // „Zuletzt:“ gedämpft, davor ein Punkt, dann der Dateiname halbfett.
                let pre = "Zuletzt:";
                let pw = gpu.measure(pre, label, 0.0).0;
                gpu.label(pre, rect(tx, py, pw + 2.0 * u, bh), MUTED(), 1.0, label);
                let dx = tx + pw + 6.0 * u;
                gpu.round(rect(dx, py + bh / 2.0 - 4.0 * u, 8.0 * u, 8.0 * u), 2.0 * u, hex(0xff9a3c), 1.0);
                gpu.label(&last_name, rect(dx + 16.0 * u, py, (tw - pw - 22.0 * u).max(0.0), bh), TEXT(), 1.0, label.bold());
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
        gpu.label("oder eine Datei ins Fenster ziehen", rect(cx, py, cw, 18.0 * u), MUTED(), 0.8, Font::new(12.0 * u).center());
        self.draw_caption(gpu);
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
            StartAction::DefaultApps => self.make_default(),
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
        gpu.fill(rect(r.x + q[0] * s, r.y + q[1] * s, q[2] * s, q[3] * s), ACCENT(), 0.35);
    }
}

/// Offenes Eingabefeld der Dateiinformationen.
pub(crate) struct InfoEdit {
    hwnd: HWND,
    font: windows::Win32::Graphics::Gdi::HFONT,
    act: InfoAct,
    doc: DocId,
    /// Startwert: unverändert = nichts tun.
    start: String,
}

/// Nachricht des Eingabefelds an das Hauptfenster: wParam 1 = speichern, 0 = abbrechen.
pub const WM_INFO_EDIT: u32 = WM_APP + 41;

/// Einzeiliges Eingabefeld (Windows-Steuerelement) über `r`, Text markiert, mit Fokus.
fn edit_box(parent: HWND, text: &str, r: [f32; 4], px: i32, sel: Option<isize>) -> Option<(HWND, windows::Win32::Graphics::Gdi::HFONT)> {
    use windows::Win32::Graphics::Gdi::{CreateFontW, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, FW_NORMAL};
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::core::w;
    unsafe {
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            &HSTRING::from(text),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0080), // ES_AUTOHSCROLL
            r[0] as i32,
            r[1] as i32,
            r[2] as i32,
            (r[3] as i32).max(px + 10),
            Some(parent),
            None,
            None,
            None,
        )
        .ok()?;
        let font = CreateFontW(-px, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        let _ = SetWindowSubclass(hwnd, Some(edit_proc), 1, 0);
        SendMessageW(hwnd, 0x00B1, Some(WPARAM(0)), Some(LPARAM(sel.unwrap_or(-1)))); // EM_SETSEL: alles oder bis `sel` markieren
        let _ = SetFocus(Some(hwnd));
        Some((hwnd, font))
    }
}

/// Farben des Eingabefelds (WM_CTLCOLOREDIT): heller Text auf dunklem Grund wie die Leiste.
pub(crate) fn edit_colors(hdc: WPARAM) -> LRESULT {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, HDC, SetBkColor, SetTextColor};
    // COLORREF ist 0x00BBGGRR: Grund wie die Hervorhebung (#2a2f4a bzw. #e6e8f2), Text wie TEXT.
    static BRUSHES: std::sync::OnceLock<[isize; 2]> = std::sync::OnceLock::new();
    let light = crate::gpu::theme::is_light();
    let (bg, ink) = if light { (0x00f2_e8e6, 0x0030_140d) } else { (0x004a_2f2a, 0x00ff_f1ee) };
    let brushes = BRUSHES.get_or_init(|| unsafe { [CreateSolidBrush(COLORREF(0x004a_2f2a)).0 as isize, CreateSolidBrush(COLORREF(0x00f2_e8e6)).0 as isize] });
    let dc = HDC(hdc.0 as *mut _);
    unsafe {
        SetTextColor(dc, COLORREF(ink));
        SetBkColor(dc, COLORREF(bg));
    }
    LRESULT(brushes[usize::from(light)])
}

/// Enter speichert, Esc bricht ab, Fokus weg speichert.
unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    use windows::Win32::UI::Shell::DefSubclassProc;
    let parent = unsafe { GetParent(hwnd) }.unwrap_or_default();
    match msg {
        WM_KEYDOWN if wp.0 as u16 == VK_RETURN.0 || wp.0 as u16 == VK_ESCAPE.0 => {
            let save = wp.0 as u16 == VK_RETURN.0;
            unsafe {
                let _ = PostMessageW(Some(parent), WM_INFO_EDIT, WPARAM(save as usize), LPARAM(hwnd.0 as isize));
            }
            return LRESULT(0);
        }
        // Enter und Esc nicht als Zeichen (sonst piept das Feld).
        WM_CHAR if wp.0 == 13 || wp.0 == 27 => return LRESULT(0),
        WM_KILLFOCUS => unsafe {
            let _ = PostMessageW(Some(parent), WM_INFO_EDIT, WPARAM(1), LPARAM(hwnd.0 as isize));
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

fn window_text(hwnd: HWND) -> String {
    let mut buf = vec![0u16; 4096];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}
