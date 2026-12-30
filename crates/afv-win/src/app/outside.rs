//! Umwandeln der angezeigten Datei und Änderungen von außen: neu laden ohne Aufblitzen, Umbenennen,
//! Leiste „nicht mehr vorhanden“.

use super::press::inside;
use super::*;
use crate::convert::{self, Extract, Failure, How};
use crate::gpu::Font;
use crate::menu::{Anchor, Item};
use crate::watch::Change;
use crate::{actions, imgedit};

/// Erst wenn das Umwandeln länger dauert, erscheint die Meldung dazu.
pub(super) const TIMER_CONVERT: usize = 8;
const CONVERT_QUIET: u32 = 300;
/// Mehrere Änderungen in dieser Zeit ergeben einen Hinweis.
const TOLD_FOR: Duration = Duration::from_secs(10);
const BAR_H: f32 = 36.0;

/// Laufendes Umwandeln.
pub(super) struct Converting {
    src: PathBuf,
    /// Die Meldung ist schon zu sehen.
    told: bool,
    /// Texterkennung läuft: danach nicht noch einmal anbieten.
    ocr: bool,
    /// Seite und Seitenzahl.
    at: Option<(usize, usize)>,
}

/// Neue Fassung der angezeigten Datei, lädt im Hintergrund.
#[derive(Clone, Copy)]
pub(super) struct Reload {
    pub old: DocId,
    pub new: DocId,
}

impl App {
    // -----------------------------------------------------------------------
    // Umwandeln

    /// Menü mit den Dateitypen: der eigene angehakt, rechts, was verloren geht.
    pub(super) fn convert_menu(&mut self, path: &Path, at: Anchor, keyboard: bool) {
        let Some((kind, alpha)) = self.cur().map(|d| (d.kind, d.facts.alpha)) else { return };
        let ext = crate::shell::ext(path);
        let targets = convert::targets(kind, &ext);
        let own = imgedit::FORMATS.iter().find(|f| kind == Kind::Image && imgedit::container(f.1) == imgedit::container(&ext));
        let own = own.map_or_else(|| ext.to_uppercase(), |f| f.0.to_string());
        let mut items = vec![Item::new(targets.len() + 1, format!("{own} (.{ext})"), "").checked(true).enabled(false)];
        items.extend(targets.iter().enumerate().map(|(i, c)| {
            let note = if c.how == How::Image { convert::image_note(c.ext, alpha) } else { t(c.note.0, c.note.1) };
            Item::new(i + 1, format!("{} (.{})", c.name, c.ext), note)
        }));
        let Some(&target) = self.popup(items, at, keyboard).and_then(|i| targets.get(i - 1)) else { return };
        if self.converting.is_some() {
            return self.toast(t("Es wird noch eine Datei umgewandelt.", "Another file is still being converted."));
        }
        self.convert_begin(path, false);
        if target.how == How::Pdf {
            self.extract(path, false);
        } else {
            convert::start(self.sink.clone(), path.to_path_buf(), target);
        }
    }

    fn convert_begin(&mut self, path: &Path, ocr: bool) {
        self.converting = Some(Converting { src: path.to_path_buf(), told: false, ocr, at: None });
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CONVERT, CONVERT_QUIET, None);
        }
    }

    /// Text eines PDF sammeln, unter eigener Kennung: Blättern in der Datei stört das nicht.
    fn extract(&mut self, path: &Path, ocr: bool) {
        let id = self.next_id;
        self.next_id += 1;
        self.pdf.push(id, DocJob::Extract(Box::new(Extract::new(path.to_path_buf(), ocr))));
    }

    pub(super) fn convert_tick(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CONVERT);
        }
        if let Some(c) = &mut self.converting {
            c.told = true;
            self.convert_status();
        }
    }

    pub(super) fn convert_progress(&mut self, page: usize, count: usize) {
        if let Some(c) = &mut self.converting {
            c.at = Some((page, count));
            if c.told {
                self.convert_status();
            }
        }
    }

    fn convert_status(&mut self) {
        let Some(c) = &self.converting else { return };
        let msg = match c.at {
            Some((page, count)) if count > 1 => tr!("Wird umgewandelt … Seite {page} von {count}", "Converting… page {page} of {count}"),
            _ => t("Wird umgewandelt …", "Converting…").into(),
        };
        self.show_toast(msg, Sign::Done, 60_000);
    }

    pub(super) fn converted(&mut self, src: PathBuf, res: Result<PathBuf, Failure>) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CONVERT);
        }
        let Some(c) = self.converting.take_if(|c| c.src == src) else { return };
        if c.told {
            self.toast_expired();
        }
        match res {
            Ok(dst) => {
                // Neben das Original in die Liste, falls dessen Ordner noch angezeigt wird.
                if let Some(i) = self.files.iter().position(|f| shell::same_file(f, &src)) {
                    self.files.insert(i + 1, dst.clone());
                    self.index += usize::from(i < self.index);
                    self.update_title();
                }
                let name = crate::shell::name(&dst);
                self.toast(tr!("Als „{name}“ gespeichert. Das Original bleibt.", "Saved as “{name}”. The original is kept."));
            }
            Err(Failure::NoText) if c.ocr => self.toast_error(t("Kein Text gefunden.", "No text found.")),
            Err(Failure::NoText) => {
                let main = t("In diesem PDF steckt kein Text, die Seiten sind Bilder.", "This PDF contains no text, its pages are images.");
                let action = crate::ocr::available().then(|| t("Text erkennen", "Recognize text"));
                self.press_settle();
                if actions::ask_or(self.hwnd, main, "", action, t("Schließen", "Close"), true) {
                    self.convert_begin(&src, true);
                    self.extract(&src, true);
                }
            }
            Err(Failure::Error(e)) => self.toast_error(tr!("Umwandeln fehlgeschlagen: {e}", "Converting failed: {e}")),
        }
    }

    // -----------------------------------------------------------------------
    // Änderungen von außen

    /// Angezeigte Datei in ihrem jetzigen Stand beobachten; auch nach eigenen Änderungen aufrufen.
    pub(super) fn watch_current(&mut self) {
        self.watch.set(self.cur_path());
    }

    pub(super) fn changed_outside(&mut self, turn: u64, what: Change) {
        if !self.watch.is_now(turn) {
            return;
        }
        // Sie nennt sonst noch den alten Grund für gesperrte Knöpfe.
        self.tips.dismiss(self.hwnd);
        let Some(d) = self.cur_mut() else { return };
        match what {
            Change::Missing => {
                d.missing = true;
            }
            Change::Back => {
                d.missing = false;
                d.props_stale = true;
            }
            Change::Saved => self.reload(),
            Change::Renamed(new) => self.renamed_outside(new),
        }
        self.dirty = true;
    }

    fn renamed_outside(&mut self, new: PathBuf) {
        let Some(old) = self.cur_path() else { return };
        let name = crate::shell::name(&new);
        let msg = tr!("Umbenannt in „{name}“", "Renamed to “{name}”");
        if kind_of(&new) != kind_of(&old) {
            return self.show_changed(&old, new, msg);
        }
        if let Some(d) = self.cur_mut() {
            d.path = new.clone();
            d.props_stale = true;
        }
        if let Some(f) = self.files.iter_mut().find(|f| shell::same_file(f, &old)) {
            *f = new.clone();
        }
        // Lädt gerade eine neue Fassung, dann unter dem neuen Namen noch einmal.
        if self.reloading.is_some() {
            self.reload();
        }
        if let Some(b) = self.thumbs.remove(&old) {
            self.thumbs.insert(new, b);
        }
        self.edit_outdated();
        self.update_title();
        self.save_state(true);
        self.watch_current();
        self.toast(msg);
    }

    /// Neu gelesene Eigenschaften: Die offene Eingabe bleibt bei ihrer Eigenschaft.
    pub(super) fn edit_follow(&mut self, doc: DocId, props: &[crate::props::Prop]) {
        let Some(e) = self.info_edit.as_mut().filter(|e| e.doc == doc) else { return };
        if let Some(i) = e.prop.as_ref().and_then(|p| props.iter().position(|n| n.key == p.key)) {
            e.act = InfoAct::Prop(i);
        }
    }

    /// Offene Eingabe behalten und darunter sagen, dass die Datei sich geändert hat.
    fn edit_outdated(&mut self) {
        if let Some(e) = &mut self.info_edit {
            e.outdated = true;
        }
    }

    /// Noch ladende Fassung verwerfen.
    pub(super) fn drop_reload(&mut self) {
        if let Some(r) = self.reloading.take() {
            self.drop_docs(&[r.new]);
        }
    }

    /// Neue Fassung im Hintergrund laden; die alte bleibt stehen, bis die Seite fertig ist.
    fn reload(&mut self) {
        let Some((old, path)) = self.cur().map(|d| (d.id, d.path.clone())) else { return };
        self.drop_reload();
        let new = self.load_doc(&path);
        self.reloading = Some(Reload { old, new });
        // Vorschauen von Office-Dateien kommen von Windows, Pixel gibt es dort nicht.
        if self.docs.iter().any(|d| d.id == new && (matches!(d.kind, Kind::Preview | Kind::Mail) || d.mail.is_some())) {
            self.reload_done();
        }
    }

    /// Seitengrößen der neuen Fassung sind da: dieselbe Seite in derselben Größe anfordern.
    pub(super) fn reload_opened(&mut self, doc: DocId) -> bool {
        if self.reloading.is_none_or(|r| r.new != doc) {
            return false;
        }
        let max = self.max_px();
        let zoom = self.view.as_ref().map(|v| (v.current_page(), v.frac(), v.zoom));
        let (vw, vh) = (self.view_w(), self.view_h());
        let Some(d) = self.docs.iter_mut().find(|d| d.id == doc) else { return false };
        let Some(sizes) = d.sizes.clone().filter(|s| !s.is_empty()) else { return false };
        let last = sizes.len() - 1;
        let mut v = View::new(sizes, d.kind.upscales() && !matches!(d.kind, Kind::Text | Kind::Markdown), vw, vh);
        if let Some((page, frac, zoom)) = zoom {
            v.goto(page.min(last), frac, zoom);
        }
        let pages = v.visible_pages(0);
        let wanted = pages.clone().map(|p| (p, page_px(&v, p, max))).map(|(p, (w, h))| (p, w, h)).collect();
        request_paged(d, &self.pdf, wanted, pages);
        self.pdf.push(doc, DocJob::Ready);
        true
    }

    /// Ist die neue Fassung so weit, dass sie die alte ersetzen kann? Nach jedem Ergebnis dazu aufrufen.
    pub(super) fn reload_check(&mut self) {
        let Some(r) = self.reloading else { return };
        let Some(d) = self.docs.iter().find(|d| d.id == r.new) else { return self.reloading = None };
        // Noch nicht lesbar: der alte Inhalt bleibt, die nächste Änderung löst einen neuen Versuch aus.
        if d.error.is_some() {
            self.drop_reload();
        } else if d.preview_ready || d.model.is_some() {
            // Seitenweise Dokumente melden sich mit `Output::Ready`.
            self.reload_done();
        }
    }

    /// Alte gegen neue Fassung tauschen; Seite, Zoom, Rollposition und Drehung bleiben.
    pub(super) fn reload_done(&mut self) {
        let Some(r) = self.reloading.take() else { return };
        let Some(i) = self.docs.iter().position(|d| d.id == r.old) else { return };
        let mut old = self.docs.remove(i);
        self.drop_docs(&[r.old]);
        let turned = self.view.as_ref().map_or(0, |v| v.rotation());
        self.restore = self.view.as_ref().map(|v| Position { path: old.path.clone(), page: v.current_page() as u32, frac: v.frac(), zoom: v.zoom });
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == r.new) {
            // Bis die neuen Eigenschaften gelesen sind, bleiben die alten Zeilen stehen.
            (d.props, d.props_stale, d.attrs, d.pose) = (old.props.take(), true, old.attrs, old.pose);
        }
        self.current = Some(r.new);
        self.images.set_current(r.new);
        self.pdf.set_current(r.new);
        self.view = None;
        self.sel = Default::default();
        if let Some(s) = &mut self.search {
            s.hit = None;
        }
        self.make_view();
        if let Some(v) = self.view.as_mut().filter(|_| turned != 0) {
            v.rotate(turned as i32);
        }
        self.info_doc = self.info_doc.map(|_| r.new);
        if let Some(e) = &mut self.info_edit {
            e.doc = r.new;
        }
        self.edit_outdated();
        self.thumbs.remove(&old.path);
        self.dirty = true;
        if self.updated_at.is_none_or(|t| t.elapsed() >= TOLD_FOR) {
            self.updated_at = Some(Instant::now());
            self.toast(t("Datei wurde aktualisiert", "File was updated"));
        }
    }

    /// Höhe der Leiste „nicht mehr vorhanden“, 0 = keine.
    pub(super) fn missing_bar_h(&self) -> f32 {
        if self.missing_hidden || !self.cur().is_some_and(|d| d.missing) { 0.0 } else { BAR_H * self.ui() }
    }

    /// Leiste über dem Dokument, wenn die Datei verschwunden ist.
    pub(super) fn draw_missing(&mut self, gpu: &mut Gpu) {
        self.missing_close = None;
        let (u, w, h) = (self.ui(), self.view_w(), self.missing_bar_h());
        if h == 0.0 {
            return;
        }
        gpu.fill(rect(0.0, 0.0, w, h), SURFACE(), 1.0);
        gpu.fill(rect(0.0, h - u, w, u), LINE(), 1.0);
        gpu.label("\u{E7BA}", rect(12.0 * u, 0.0, 16.0 * u, h), WARN(), 1.0, Font::new(14.0 * u).icons().center());
        let msg = t("Die Datei ist an diesem Ort nicht mehr vorhanden.", "The file no longer exists at this location.");
        gpu.label(msg, rect(36.0 * u, 0.0, (w - 80.0 * u).max(0.0), h), TEXT(), 1.0, Font::new(13.0 * u));
        let b = [w - 34.0 * u, 4.0 * u, 28.0 * u, 28.0 * u];
        let r = rect(b[0], b[1], b[2], b[3]);
        gpu.press(r, 4.0 * u, Face::Neutral, self.press.amount(&b), u);
        gpu.label("\u{E711}", r, TEXT(), 1.0, Font::new(12.0 * u).icons().center());
        self.missing_close = Some(b);
    }

    pub(super) fn missing_click(&mut self, x: f32, y: f32) -> bool {
        let hit = self.missing_close.as_ref().is_some_and(|r| inside(r, x, y));
        if hit {
            self.missing_hidden = true;
            self.dirty = true;
        }
        hit
    }
}
