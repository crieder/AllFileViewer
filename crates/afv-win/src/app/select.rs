//! Markieren und Kopieren nach dem Vorbild der Vorschau am Mac: Ziehen über Text markiert ihn
//! (auch über Seiten), Doppelklick ein Wort, Dreifachklick den Absatz, Umschalt+Klick erweitert.
//! Weit neben Text, in Bildern und mit Strg zieht man einen Rahmen; Strg+C kopiert Text bzw. den Ausschnitt.
//!
//! Die Textebene einer Seite kommt erst, wenn die Maus über der Seite steht: Öffnen und
//! Anzeigen bleiben so schnell wie ohne Markieren. Bilder und PDF-Seiten ohne Text (Scans)
//! bekommen sie dann von der Texterkennung (siehe `ocr`).

use std::collections::{HashMap, HashSet};

use afv_core::select::{Pos, TextLayer, append_page, clipboard_text};

use windows::core::PCWSTR;

use super::*;
use crate::actions;

pub(super) enum Sel {
    /// Text von `anchor` (Klickstelle) bis `focus` (Maus).
    Text { anchor: Pos, focus: Pos },
    /// Rahmen auf einer Seite, Ecken als Anteil der Seite (0..1).
    Rect { page: usize, a: (f32, f32), b: (f32, f32) },
}

/// Was Ziehen mit der linken (bzw. mittleren) Maustaste tut.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Drag {
    Text,
    Rect,
    Pan,
}

#[derive(Default)]
pub(super) struct Selection {
    doc: Option<DocId>,
    sel: Option<Sel>,
    /// Strg+Win+T wartet auf die Textebene (Texterkennung) dieser Seite.
    extract: Option<usize>,
    /// Textebenen je Seite; `None` = angefordert, noch nicht da.
    layers: HashMap<usize, Option<TextLayer>>,
    pub drag: Option<Drag>,
    /// Maus seit dem Drücken bewegt (ein bloßer Klick hebt die Markierung auf).
    pub moved: bool,
    /// Letzte Klickstelle im Text: Umschalt+Klick markiert von dort aus.
    caret: Option<Pos>,
    /// Rahmen, der nur entstand, weil die Textebene (Texterkennung) noch fehlte: wird zur
    /// Textmarkierung, sobald sie da ist.
    waiting: bool,
    /// Zeit und Ort des letzten Doppelklicks (für den Dreifachklick).
    dbl: Option<(Instant, i32, i32)>,
    /// Ausschnitt (Anteile der Seite) für die nächsten Kopier-Pixel.
    crop: Option<[f32; 4]>,
    /// Seiten, für die die Texterkennung schon angefordert ist.
    ocr: HashSet<usize>,
    /// Die nächsten Kopier-Pixel (Rahmen) gehen an die Texterkennung statt in die Zwischenablage.
    ocr_copy: bool,
}

/// Höchstens so viele Seiten werden fürs Kopieren erst noch erkannt (Strg+A in einem langen Scan).
const OCR_COPY_PAGES: usize = 20;

/// Formate mit Textebene.
fn has_text(k: Kind) -> bool {
    matches!(k, Kind::Pdf | Kind::Text | Kind::Markdown | Kind::Archive)
}

/// Bilder: Text nur über die Texterkennung.
fn ocr_only(k: Kind) -> bool {
    matches!(k, Kind::Image | Kind::Jxl)
}

/// Formate, in denen Text markiert werden kann (direkt oder erkannt).
pub(super) fn texty(k: Kind) -> bool {
    has_text(k) || ocr_only(k)
}

/// Formate, in denen ein Rahmen kopiert werden kann.
fn has_rect(k: Kind) -> bool {
    !matches!(k, Kind::Preview | Kind::Mail | Kind::Model | Kind::Audio | Kind::Video)
}

/// Ausschnitt `f` (Anteile) aus BGRA-Pixeln `w`×`h`.
fn crop_px(w: u32, h: u32, data: &[u8], f: [f32; 4]) -> (u32, u32, Vec<u8>) {
    let x0 = ((f[0] * w as f32).floor() as u32).min(w.saturating_sub(1));
    let y0 = ((f[1] * h as f32).floor() as u32).min(h.saturating_sub(1));
    let cw = ((f[2] * w as f32).round() as u32).clamp(1, w - x0);
    let ch = ((f[3] * h as f32).round() as u32).clamp(1, h - y0);
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for y in y0..y0 + ch {
        let s = ((y * w + x0) * 4) as usize;
        out.extend_from_slice(&data[s..s + (cw * 4) as usize]);
    }
    (cw, ch, out)
}

impl Sel {
    /// Rahmen als `[x, y, b, h]` in Anteilen der Seite.
    fn frac(a: (f32, f32), b: (f32, f32)) -> [f32; 4] {
        [a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs()]
    }
}

impl App {
    /// Markierung gehört zum aktuellen Dokument; sonst verwerfen.
    fn sel_sync(&mut self) {
        if self.sel.doc != self.current {
            self.sel = Selection { doc: self.current, ..Default::default() };
        }
    }

    pub(super) fn sel_clear(&mut self) -> bool {
        let had = self.sel.sel.take().is_some();
        self.dirty |= had;
        had
    }

    /// Seite unter dem Bildschirmpunkt und der Punkt als Anteil der Seite. `clamp`: auch
    /// neben den Seiten (nächste sichtbare Seite, Anteil auf 0..1 begrenzt).
    fn page_at(&self, x: f32, y: f32, clamp: bool) -> Option<(usize, f32, f32)> {
        let v = self.view.as_ref()?;
        if v.rotation() != 0 || self.grid_mode().is_some() || y >= self.view_h() && !clamp {
            return None;
        }
        let mut best: Option<(f32, usize)> = None;
        for p in v.visible_pages(0) {
            let r = v.page_rect(p);
            let dy = (r.y - y).max(y - r.y - r.h).max(0.0);
            let dx = (r.x - x).max(x - r.x - r.w).max(0.0);
            let d = dy * 1000.0 + dx;
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, p));
            }
        }
        let (d, p) = best?;
        if d > 0.0 && !clamp {
            return None;
        }
        let r = v.page_rect(p);
        let (fx, fy) = ((x - r.x) / r.w, (y - r.y) / r.h);
        Some((p, fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0)))
    }

    /// Seitengröße in Einheiten der Textebene: Punkt, bei WIC-Bildern Pixel.
    fn units(&self, page: usize) -> Option<(f32, f32)> {
        let d = self.cur()?;
        d.pts.get(page).copied().or_else(|| d.sizes.as_ref().and_then(|s| s.get(page).or(s.first()).copied()))
    }

    /// Anteil der Seite → Punkt (Einheit der Textebene).
    fn to_pt(&self, page: usize, fx: f32, fy: f32) -> Option<(f32, f32)> {
        let (w, h) = self.units(page)?;
        Some((fx * w, fy * h))
    }

    /// Textebene einer Seite; fehlt sie, wird sie angefordert.
    fn layer(&mut self, page: usize) -> Option<&TextLayer> {
        let id = self.current?;
        if !self.sel.layers.contains_key(&page) {
            self.sel.layers.insert(page, None);
            if self.cur().is_some_and(|d| ocr_only(d.kind)) {
                self.request_ocr(page);
            } else {
                self.pdf.push(id, DocJob::Layer { page });
            }
            return None;
        }
        self.sel.layers.get(&page)?.as_ref()
    }

    /// Texterkennung einer Seite (einmal je Seite und Dokument).
    fn request_ocr(&mut self, page: usize) {
        // Größe noch unbekannt (gerade erst geöffnet): bei der nächsten Mausbewegung erneut.
        let Some((uw, uh)) = self.units(page) else {
            self.sel.layers.remove(&page);
            return;
        };
        let Some(d) = self.cur() else { return };
        let (id, path, kind) = (d.id, d.path.clone(), d.kind);
        if !self.sel.ocr.insert(page) {
            return;
        }
        if kind == Kind::Image {
            self.images.push(id, ImageJob::Ocr { path, unit_w: uw });
        } else {
            let s = crate::ocr::OCR_PX as f32 / uw.max(uh).max(1.0);
            let (w, h) = (((uw * s) as u32).max(1), ((uh * s) as u32).max(1));
            self.pdf.push(id, DocJob::Ocr { page, w, h, unit_w: uw });
        }
    }

    pub(super) fn layer_ready(&mut self, doc: DocId, page: usize, layer: TextLayer) {
        if self.sel.doc == Some(doc) && Some(doc) == self.current {
            // PDF-Seite ohne Text (Scan): Texterkennung; bis dahin bleibt die Ebene ausstehend.
            if layer.is_empty() && self.cur().is_some_and(|d| d.kind == Kind::Pdf) && !self.sel.ocr.contains(&page) {
                self.request_ocr(page);
                return;
            }
            self.sel.layers.insert(page, Some(layer));
            self.rect_to_text(page);
            self.dirty |= self.sel.sel.is_some();
            if self.sel.extract == Some(page) && self.view.as_ref().is_some_and(|v| v.current_page() == page) {
                self.extract_text();
            }
        }
    }

    /// Beim Ziehen fehlte die Textebene noch: den vorläufigen Rahmen in eine Textmarkierung umwandeln.
    fn rect_to_text(&mut self, page: usize) {
        if !self.sel.waiting {
            return;
        }
        let Some(Sel::Rect { page: p, a, b }) = self.sel.sel else { return };
        if p != page {
            return;
        }
        self.sel.waiting = false;
        let (Some(from), Some(to)) = (self.to_pt(page, a.0, a.1), self.to_pt(page, b.0, b.1)) else { return };
        let Some(l) = self.layer(page).filter(|l| l.near(from.0, from.1)) else { return };
        let (anchor, focus) = (Pos { page, idx: l.caret(from.0, from.1) }, Pos { page, idx: l.caret(to.0, to.1) });
        self.sel.sel = Some(Sel::Text { anchor, focus });
        self.sel.caret = Some(anchor);
        if self.sel.drag == Some(Drag::Rect) {
            self.sel.drag = Some(Drag::Text);
        }
        self.dirty = true;
    }

    /// Strg+Win+T (Textextraktor): den ganzen Text kopieren; in Bildern und Scans nach der
    /// Texterkennung, auf die er wartet.
    pub(super) fn extract_text(&mut self) {
        self.sel_sync();
        self.sel.extract = None;
        let Some(kind) = self.cur().map(|d| d.kind) else { return };
        // Rahmen gezogen: nur den Ausschnitt erkennen (in voller Auflösung) und gleich kopieren.
        if let Some(Sel::Rect { page, a, b }) = self.sel.sel {
            let f = Sel::frac(a, b);
            if has_rect(kind) && f[2] > 0.002 && f[3] > 0.002 {
                self.sel.crop = Some(f);
                self.copy_page(page, Some(f), true);
                return self.toast(t("Texterkennung läuft …", "Recognizing text…"));
            }
        }
        // Text markiert: genau diesen kopieren.
        if matches!(self.sel.sel, Some(Sel::Text { anchor, focus }) if anchor != focus) {
            self.copy_selection();
            return;
        }
        let Some(page) = self.view.as_ref().map(|v| v.current_page()) else { return };
        if !texty(kind) {
            return self.toast_info(t("Hier gibt es keinen Text zum Erkennen.", "There is no text to recognize here."));
        }
        if self.layer(page).is_none() {
            // Seitengröße noch unbekannt (Ebene nicht angefordert): nicht warten.
            if !self.sel.layers.contains_key(&page) {
                return self.toast(t("Die Seite lädt noch, bitte gleich noch einmal.", "The page is still loading, please try again in a moment."));
            }
            self.sel.extract = Some(page);
            return self.toast(t("Texterkennung läuft …", "Recognizing text…"));
        }
        self.select_all();
        if !matches!(self.sel.sel, Some(Sel::Text { .. })) || !self.copy_selection() {
            self.sel.sel = None;
            self.toast_info(t("Kein Text gefunden.", "No text found."));
        } else {
            self.ocr_hint();
        }
    }

    /// Gehören die gerade gelieferten Kopier-Pixel der Texterkennung eines Rahmens?
    pub(super) fn set_ocr_copy(&mut self, on: bool) {
        self.sel.ocr_copy = on;
    }

    pub(super) fn take_ocr_copy(&mut self) -> bool {
        std::mem::take(&mut self.sel.ocr_copy)
    }

    /// Mausbewegung ohne gedrückte Taste: Textebene der Seite darunter vorab holen.
    pub(super) fn sel_hover(&mut self, x: f32, y: f32) {
        self.sel_sync();
        if !self.cur().is_some_and(|d| texty(d.kind)) {
            return;
        }
        if let Some((page, _, _)) = self.page_at(x, y, false) {
            let _ = self.layer(page);
        }
    }

    /// Mauszeiger: I-Balken über Text, Fadenkreuz für den Rahmen (in Bildern).
    pub(super) fn sel_cursor(&mut self, x: f32, y: f32) -> Option<PCWSTR> {
        self.sel_sync();
        match self.sel.drag {
            Some(Drag::Text) => return Some(IDC_IBEAM),
            Some(Drag::Rect) => return Some(IDC_CROSS),
            Some(Drag::Pan) => return None,
            None => {}
        }
        if self.hit_overlay(x as i32, y as i32) || self.model_pose().is_some() {
            return None;
        }
        let kind = self.cur()?.kind;
        let (page, fx, fy) = self.page_at(x, y, false)?;
        // Seiten ohne (erkannten) Text bekommen das Fadenkreuz.
        let mut textless = !texty(kind);
        if !textless {
            let (px, py) = self.to_pt(page, fx, fy)?;
            match self.layer(page) {
                Some(_) if key_down(VK_CONTROL) => return Some(IDC_CROSS),
                Some(l) if l.index_at(px, py).is_some() || kind == Kind::Pdf && l.near(px, py) || matches!(kind, Kind::Text | Kind::Markdown) && !l.is_empty() => {
                    return Some(IDC_IBEAM);
                }
                Some(l) => textless = l.is_empty(),
                None => {}
            }
        }
        (textless && has_rect(kind) && !self.pans(kind, false)).then_some(IDC_CROSS)
    }

    /// Ziehen verschiebt statt zu markieren: vergrößertes Foto (ohne Umschalt).
    fn pans(&self, kind: Kind, shift: bool) -> bool {
        if shift || kind.is_vector() || has_text(kind) && kind != Kind::Archive {
            return false;
        }
        self.view.as_ref().is_some_and(|v| {
            let r = v.page_rect(v.current_page());
            r.w > self.view_w() + 1.0 || r.h > self.view_h() + 1.0
        })
    }

    /// Linke Maustaste gedrückt (nicht auf einem Knopf): was das Ziehen tun wird.
    /// `ctrl`: immer ein Rahmen, auch über Text.
    pub(super) fn sel_down(&mut self, x: i32, y: i32, shift: bool, ctrl: bool) -> Drag {
        self.sel_sync();
        self.sel.moved = false;
        self.sel.waiting = false;
        let dbl_ms = unsafe { GetDoubleClickTime() } as u128;
        let triple = self.sel.dbl.take().is_some_and(|(t, dx, dy)| t.elapsed().as_millis() < dbl_ms && (dx - x).abs() < 5 && (dy - y).abs() < 5);
        let Some(kind) = self.cur().map(|d| d.kind) else { return Drag::Pan };
        if self.model_pose().is_some() {
            return Drag::Pan;
        }
        let Some((page, fx, fy)) = self.page_at(x as f32, y as f32, false) else { return Drag::Pan };
        let framed = ctrl && has_rect(kind);
        if texty(kind) && !framed {
            let pt = self.to_pt(page, fx, fy);
            let extend = match &self.sel.sel {
                _ if !shift => None,
                Some(Sel::Text { anchor, .. }) => Some(*anchor),
                // In Fotos zieht Umschalt einen Rahmen.
                _ => self.sel.caret.filter(|_| !ocr_only(kind)),
            };
            // Text- und Markdown-Seiten markieren auch vom Rand aus Text (wie im Editor), im PDF
            // in der Nähe von Text; weiter weg zieht man dort einen Rahmen.
            let textual = matches!(kind, Kind::Text | Kind::Markdown);
            // Kopien aus der Textebene, damit danach die Markierung gesetzt werden kann.
            let found = match (pt, self.layer(page)) {
                (Some((px, py)), Some(l)) => {
                    let at = if triple { l.index_near(px, py) } else { l.index_at(px, py) };
                    Some((at, l.caret(px, py), at.map(|i| l.paragraph(i, textual)), !l.is_empty() && (textual || kind == Kind::Pdf && l.near(px, py))))
                }
                _ => None,
            };
            self.sel.waiting = found.is_none() && kind == Kind::Pdf;
            if let Some((at, caret, block, near)) = found {
                let sel = match (extend, triple, block, at) {
                    (Some(anchor), ..) => Some((anchor, caret)),
                    (None, true, Some((a, e)), _) => Some((Pos { page, idx: a }, e)),
                    (None, false, _, Some(_)) => Some((Pos { page, idx: caret }, caret)),
                    (None, false, _, None) if near => Some((Pos { page, idx: caret }, caret)),
                    _ => None,
                };
                if let Some((anchor, idx)) = sel {
                    self.sel.sel = Some(Sel::Text { anchor, focus: Pos { page, idx } });
                    self.sel.caret = Some(anchor);
                    self.sel.moved = triple || extend.is_some();
                    self.dirty = true;
                    return Drag::Text;
                }
            }
        }
        if framed || has_rect(kind) && !self.pans(kind, shift) {
            self.sel.sel = Some(Sel::Rect { page, a: (fx, fy), b: (fx, fy) });
            return Drag::Rect;
        }
        Drag::Pan
    }

    /// Doppelklick: Wort unter der Maus markieren. false = kein Text dort.
    pub(super) fn sel_word(&mut self, x: i32, y: i32) -> bool {
        self.sel_sync();
        if !self.cur().is_some_and(|d| texty(d.kind)) {
            return false;
        }
        let Some((page, fx, fy)) = self.page_at(x as f32, y as f32, false) else { return false };
        let Some((px, py)) = self.to_pt(page, fx, fy) else { return false };
        let Some(l) = self.layer(page) else { return false };
        let Some(i) = l.index_near(px, py) else { return false };
        let (a, e) = l.word(i);
        self.sel.sel = Some(Sel::Text { anchor: Pos { page, idx: a }, focus: Pos { page, idx: e } });
        self.sel.dbl = Some((Instant::now(), x, y));
        self.dirty = true;
        true
    }

    /// Ziehen mit Markierung: Ende nachführen, am Fensterrand weiterrollen.
    pub(super) fn sel_move(&mut self, x: i32, y: i32) {
        let Some(drag) = self.sel.drag.filter(|d| *d != Drag::Pan) else { return };
        self.sel.moved = true;
        let (xf, yf, vh) = (x as f32, y as f32, self.view_h());
        let over = if yf < 0.0 { yf } else if yf > vh { yf - vh } else { 0.0 };
        if over != 0.0 {
            if let Some(v) = self.view.as_mut() {
                v.scroll_by(0.0, over, false);
            }
            self.view_changed();
        }
        match drag {
            Drag::Text => {
                let Some((page, fx, fy)) = self.page_at(xf, yf.clamp(0.0, vh - 1.0), true) else { return };
                let Some((px, py)) = self.to_pt(page, fx, fy) else { return };
                let Some(idx) = self.layer(page).map(|l| l.caret(px, py)) else { return };
                if let Some(Sel::Text { focus, .. }) = &mut self.sel.sel {
                    *focus = Pos { page, idx };
                }
            }
            _ => {
                let Some(Sel::Rect { page, .. }) = self.sel.sel else { return };
                let Some(r) = self.view.as_ref().map(|v| v.page_rect(page)) else { return };
                let f = (((xf - r.x) / r.w).clamp(0.0, 1.0), ((yf - r.y) / r.h).clamp(0.0, 1.0));
                if let Some(Sel::Rect { b, .. }) = &mut self.sel.sel {
                    *b = f;
                }
            }
        }
        self.dirty = true;
    }

    /// Maustaste los: ein bloßer Klick (oder ein Rahmen unter 3 Pixeln) hebt die Markierung auf;
    /// Verschieben behält sie.
    pub(super) fn sel_up(&mut self) {
        let Some(drag) = self.sel.drag.take() else { return };
        let empty = match &self.sel.sel {
            Some(Sel::Text { anchor, focus }) => anchor == focus,
            Some(Sel::Rect { page, a, b }) => self.view.as_ref().is_none_or(|v| {
                let r = v.page_rect(*page);
                ((a.0 - b.0) * r.w).abs() < 3.0 || ((a.1 - b.1) * r.h).abs() < 3.0
            }),
            None => false,
        };
        if empty || drag == Drag::Pan && !self.sel.moved {
            self.sel_clear();
        }
    }

    /// Strg+A: aller Text, ohne Textebene die ganze Seite als Rahmen.
    pub(super) fn select_all(&mut self) {
        self.sel_sync();
        let Some(d) = self.cur() else { return };
        let (kind, last) = (d.kind, d.pts.len().saturating_sub(1));
        let Some(page) = self.view.as_ref().filter(|v| v.rotation() == 0).map(|v| v.current_page()) else { return };
        let empty = self.layer(page).map(|l| l.is_empty());
        // Bilder erst, wenn die Erkennung Text gefunden hat; sonst die ganze Seite als Rahmen.
        if has_text(kind) && empty != Some(true) || ocr_only(kind) && empty == Some(false) {
            self.sel.sel = Some(Sel::Text { anchor: Pos::default(), focus: Pos { page: last, idx: usize::MAX } });
        } else if has_rect(kind) {
            self.sel.sel = Some(Sel::Rect { page, a: (0.0, 0.0), b: (1.0, 1.0) });
        }
        self.dirty = true;
    }

    /// Strg+C mit Markierung: Text bzw. Ausschnitt kopieren. false = keine Markierung.
    pub(super) fn copy_selection(&mut self) -> bool {
        self.sel_sync();
        let Some(id) = self.current else { return false };
        match self.sel.sel {
            Some(Sel::Text { anchor, focus }) if anchor != focus => {
                let (from, to) = (anchor.min(focus), anchor.max(focus));
                // Sind alle Ebenen da, kopiert die App selbst (auch erkannten Text); läuft auf einer
                // Seite noch die Texterkennung, erst danach (höchstens `OCR_COPY_PAGES` Seiten, sonst
                // nur der eingebettete Text); sonst liest der Dokument-Thread.
                let pages = from.page..=to.page;
                let local = pages.clone().all(|p| matches!(self.sel.layers.get(&p), Some(Some(_))));
                let ocr = pages.clone().any(|p| self.sel.ocr.contains(&p)) || self.cur().is_some_and(|d| ocr_only(d.kind));
                if !local && ocr && to.page - from.page < OCR_COPY_PAGES {
                    for p in pages {
                        let _ = self.layer(p);
                    }
                    self.toast(t("Texterkennung läuft – gleich noch einmal Strg+C.", "Recognizing text – press Ctrl+C again in a moment."));
                } else if local {
                    let mut text = String::new();
                    for p in pages {
                        let Some(Some(l)) = self.sel.layers.get(&p) else { continue };
                        let a = if p == from.page { from.idx } else { 0 };
                        let e = if p == to.page { to.idx } else { usize::MAX };
                        append_page(&mut text, &l.text(a, e));
                    }
                    self.copy_text_ready(id, text);
                } else {
                    self.pdf.push(id, DocJob::CopyText { from, to });
                }
                true
            }
            Some(Sel::Rect { page, a, b }) => {
                let f = Sel::frac(a, b);
                if f[2] <= 0.002 || f[3] <= 0.002 {
                    return false;
                }
                self.sel.crop = Some(f);
                self.copy_page(page, Some(f), false);
                true
            }
            _ => false,
        }
    }

    pub(super) fn copy_text_ready(&mut self, doc: DocId, text: String) {
        if Some(doc) != self.current {
            return;
        }
        if text.trim().is_empty() {
            self.toast_info(t("Kein Text in der Markierung", "No text in the selection"));
        } else {
            actions::copy_text(self.hwnd, &clipboard_text(&text));
            self.copied(t("Text kopiert", "Text copied"));
        }
    }

    /// Kopier-Pixel auf den markierten Ausschnitt zuschneiden.
    pub(super) fn crop_copy(&mut self, w: u32, h: u32, data: Vec<u8>) -> (u32, u32, Vec<u8>, bool) {
        match self.sel.crop.take() {
            Some(f) if !data.is_empty() => {
                let (w, h, d) = crop_px(w, h, &data, f);
                (w, h, d, true)
            }
            _ => (w, h, data, false),
        }
    }

    /// Markierung zeichnen; liefert Seiten, deren Textebene noch fehlt.
    pub(super) fn draw_selection(&self, gpu: &mut Gpu, v: &View) -> Vec<usize> {
        let mut missing = Vec::new();
        if v.rotation() != 0 || self.sel.doc != self.current {
            return missing;
        }
        let Some(d) = self.cur() else { return missing };
        match &self.sel.sel {
            Some(Sel::Text { anchor, focus }) => {
                let (from, to) = ((*anchor).min(*focus), (*anchor).max(*focus));
                for p in v.visible_pages(0) {
                    if p < from.page || p > to.page {
                        continue;
                    }
                    let Some(l) = self.sel.layers.get(&p) else {
                        missing.push(p);
                        continue;
                    };
                    let (Some(l), Some((pw, _))) = (l, self.units(p)) else { continue };
                    let a = if p == from.page { from.idx } else { 0 };
                    let e = if p == to.page { to.idx } else { usize::MAX };
                    let r = v.page_rect(p);
                    let s = r.w / pw;
                    for q in l.rects(a, e) {
                        gpu.fill(rect(r.x + q[0] * s, r.y + q[1] * s, q[2] * s, q[3] * s), ACCENT(), 0.35);
                    }
                }
            }
            Some(Sel::Rect { page, a, b }) => {
                let f = Sel::frac(*a, *b);
                let r = v.page_rect(*page);
                let q = rect(r.x + f[0] * r.w, r.y + f[1] * r.h, f[2] * r.w, f[3] * r.h);
                gpu.fill(q, ACCENT(), 0.15);
                gpu.outline(q, ACCENT(), 1.5);
                // Rasterbilder: Größe des Ausschnitts in Pixeln, wie in der Vorschau.
                if !d.kind.is_vector() && f[2] > 0.0 {
                    let (pw, ph) = match d.pts.get(*page) {
                        Some(&(w, h)) => (w / 0.75, h / 0.75),
                        None => d.sizes.as_ref().and_then(|s| s.first().copied()).unwrap_or((0.0, 0.0)),
                    };
                    let label = format!("{} × {} px", (f[2] * pw).round(), (f[3] * ph).round());
                    let u = self.ui();
                    let (lw, lh) = (110.0 * u, 22.0 * u);
                    let (lx, ly) = (q.right - lw, (q.bottom + 4.0 * u).min(self.view_h() - lh));
                    gpu.fill(rect(lx, ly, lw, lh), SURFACE(), 0.9);
                    gpu.text(&label, rect(lx, ly, lw, lh), TEXT());
                }
            }
            None => {}
        }
        missing
    }

    /// Fehlende Textebenen der sichtbaren markierten Seiten anfordern.
    pub(super) fn request_layers(&mut self, pages: Vec<usize>) {
        for p in pages {
            let _ = self.layer(p);
        }
    }
}
