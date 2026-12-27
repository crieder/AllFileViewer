//! Mehrfachansicht (Tasten 2, 3, 4, 6, 8, 9; 4 × 4 über das Kontextmenü): mehrseitige Dokumente zeigen so viele Seiten
//! gleichzeitig, einseitige Dokumente und Fotos stattdessen die nächsten Dateien vom gleichen Typ.
//! Blättern geht jeweils um eine ganze Ansicht weiter; Taste 1 oder ESC zeigt wieder eine Seite.

use afv_core::grid;
use afv_core::view::Rect;

use super::*;

/// Abstand zwischen den Zellen bei 96 dpi.
const GAP: f32 = 8.0;
/// Höhe der Namenszeile unter einer Datei bei 96 dpi.
const NAME_H: f32 = 22.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum GridMode {
    /// Seiten des aktuellen Dokuments.
    Pages,
    /// Aktuelle und folgende Dateien vom gleichen Typ.
    Files,
}

/// Klickfläche: Seite bzw. Datei (Index in `files`).
#[derive(Clone, Copy)]
pub(super) enum Cell {
    Page(usize),
    File(usize),
}

impl App {
    pub(super) fn grid_n(&self) -> usize {
        self.grid.map_or(1, |(c, r)| c * r)
    }

    /// Art der Mehrfachansicht für das aktuelle Dokument; `None` = Einzelansicht.
    pub(super) fn grid_mode(&self) -> Option<GridMode> {
        self.grid?;
        let d = self.cur()?;
        if !d.kind.can_grid() || d.error.is_some() {
            return None;
        }
        match &d.sizes {
            Some(s) if s.len() > 1 => self.view.as_ref().map(|_| GridMode::Pages),
            Some(_) => Some(GridMode::Files),
            None if d.kind == Kind::Image => Some(GridMode::Files),
            None => None,
        }
    }

    /// Tasten 1–9 (ohne Umschalt/Alt): Raster wählen; 1 zurück zur Einzelansicht.
    pub(super) fn set_grid(&mut self, key: u32) {
        let new = grid::layout(key);
        if new.is_some() && !self.cur().is_some_and(|d| d.kind.can_grid()) {
            self.toast(t("Die Rasteransicht gibt es für Dokumente und Fotos.", "Grid view is available for documents and photos."));
            return;
        }
        if new == self.grid {
            return;
        }
        self.grid = new;
        self.grid_hits.clear();
        self.preload();
        self.dirty = true;
    }

    /// Zellen für die aktuelle Fläche; das Raster richtet sich nach Bildschirm und Seitenformat.
    fn cells(&self) -> Vec<Rect> {
        let base = self.grid.unwrap_or((1, 1));
        let (vw, vh, gap) = (self.view_w(), self.view_h(), GAP * self.ui());
        // Seitenverhältnis des aktuellen Dokuments (erste sichtbare Seite), sonst Kleinbild 3:2.
        let page = self.view.as_ref().map(|v| v.current_page()).unwrap_or(0);
        let aspect = self.cur().and_then(|d| d.sizes.as_ref()?.get(page).or(d.sizes.as_ref()?.first()).map(|&(w, h)| w / h.max(1.0))).unwrap_or(1.5);
        let (c, r) = grid::adapt(base, vw, vh, aspect, gap);
        grid::cells(c, r, vw, vh, gap)
    }

    /// Zelle einer Datei: unten Platz für den Namen.
    fn file_cell(&self, c: Rect) -> Rect {
        Rect { h: (c.h - NAME_H * self.ui()).max(1.0), ..c }
    }

    /// Ab `from` die nächsten `n` Dateien vom Typ der aktuellen (Indizes in `files`).
    pub(super) fn grid_files_from(&self, from: usize, n: usize) -> Vec<usize> {
        let Some(g) = self.cur().map(|d| d.kind.group()) else { return Vec::new() };
        self.files
            .iter()
            .enumerate()
            .skip(from)
            .filter(|(_, p)| kind_of(p).is_some_and(|k| k.group() == g))
            .take(n)
            .map(|(i, _)| i)
            .collect()
    }

    /// Alle Dateien vom Typ der aktuellen.
    fn group_files(&self) -> Vec<usize> {
        self.grid_files_from(0, usize::MAX)
    }

    /// Tasten in der Mehrfachansicht. true = verbraucht.
    pub(super) fn grid_key(&mut self, vk: VIRTUAL_KEY, shift: bool) -> bool {
        let Some(mode) = self.grid_mode() else { return false };
        let forward = match vk {
            VK_SPACE => !shift,
            VK_NEXT | VK_RIGHT | VK_DOWN => true,
            VK_PRIOR | VK_LEFT | VK_UP => false,
            VK_HOME | VK_END => {
                self.grid_edge(mode, vk == VK_END);
                return true;
            }
            VK_ESCAPE => {
                self.set_grid(1);
                return true;
            }
            _ => return false,
        };
        self.grid_step(mode, forward);
        true
    }

    /// Mausrad: eine Raste blättert eine Ansicht weiter.
    pub(super) fn grid_wheel(&mut self, delta: f32) {
        let Some(mode) = self.grid_mode() else { return };
        self.grid_wheel_acc += delta;
        if self.grid_wheel_acc.abs() >= 120.0 {
            let forward = self.grid_wheel_acc < 0.0;
            self.grid_wheel_acc = 0.0;
            self.grid_step(mode, forward);
        }
    }

    fn grid_step(&mut self, mode: GridMode, forward: bool) {
        let n = self.grid_n();
        match mode {
            GridMode::Pages => {
                let Some(v) = self.view.as_mut() else { return };
                match grid::step(v.current_page(), n, v.page_count(), forward) {
                    Some(p) => {
                        v.goto(p, 0.0, Zoom::Fit);
                        self.view_changed();
                    }
                    // Am Ende bzw. Anfang: nächste bzw. vorige Datei, wie in der Einzelansicht.
                    None => self.step_file(if forward { 1 } else { -1 }),
                }
            }
            GridMode::Files => {
                let target = if forward {
                    self.grid_files_from(self.index, n + 1).get(n).copied()
                } else {
                    let before: Vec<usize> = self.group_files().into_iter().filter(|&i| i < self.index).collect();
                    before.get(before.len().saturating_sub(n)).copied()
                };
                if let Some(i) = target {
                    self.open_index(i);
                }
            }
        }
    }

    /// Pos1 / Ende: erste bzw. letzte Ansicht.
    fn grid_edge(&mut self, mode: GridMode, end: bool) {
        let n = self.grid_n();
        match mode {
            GridMode::Pages => self.with_view(|v| {
                let p = if end { grid::last_first(n, v.page_count()) } else { 0 };
                v.goto(p, 0.0, Zoom::Fit);
            }),
            GridMode::Files => {
                let all = self.group_files();
                let at = if end { grid::last_first(n, all.len()) } else { 0 };
                if let Some(&i) = all.get(at).filter(|&&i| i != self.index) {
                    self.open_index(i);
                }
            }
        }
    }

    fn open_index(&mut self, i: usize) {
        self.index = i;
        let p = self.files[i].clone();
        self.open(p, None);
    }

    /// Zeiger bewegt bzw. verlassen: Rahmen um die Kachel darunter nachführen.
    pub(super) fn grid_hover_at(&mut self, at: Option<(f32, f32)>) {
        let cell_of = |s: &Self, at: Option<(f32, f32)>| at.and_then(|(x, y)| s.grid_hits.iter().position(|(_, r)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h));
        let before = cell_of(self, self.grid_hover);
        if at.is_some() && self.grid_hover.is_none() {
            // Einmal je Eintritt anmelden, damit WM_MOUSELEAVE den Rahmen wieder entfernt.
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
        }
        self.grid_hover = at;
        if self.grid_mode().is_some() && cell_of(self, at) != before {
            self.dirty = true;
        }
    }

    /// Klick auf eine Zelle: diese Seite bzw. Datei einzeln zeigen. true = verbraucht.
    pub(super) fn grid_click(&mut self, x: f32, y: f32) -> bool {
        if self.grid_mode().is_none() {
            return false;
        }
        let Some(&(cell, _)) = self.grid_hits.iter().find(|(_, r)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h) else {
            return false;
        };
        self.grid = None;
        self.grid_hits.clear();
        self.grid_click_at = Some(Instant::now());
        match cell {
            Cell::Page(p) => self.with_view(|v| v.goto(p, 0.0, Zoom::Fit)),
            Cell::File(i) if i != self.index => self.open_index(i),
            Cell::File(_) => {}
        }
        self.preload();
        self.dirty = true;
        true
    }

    /// Dateien der aktuellen und der nächsten Ansicht (zuerst, zum Anzeigen) sowie der vorigen
    /// (zum Zurückblättern), zum Vorladen.
    pub(super) fn grid_preload(&self) -> Vec<PathBuf> {
        if self.grid_mode() != Some(GridMode::Files) {
            return Vec::new();
        }
        let n = self.grid_n();
        let before: Vec<usize> = self.group_files().into_iter().filter(|&i| i < self.index).collect();
        let back = &before[before.len().saturating_sub(n)..];
        self.grid_files_from(self.index, 2 * n).into_iter().chain(back.iter().copied()).map(|i| self.files[i].clone()).collect()
    }

    /// Seiten bzw. erste Seiten in Zellengröße anfordern.
    pub(super) fn request_grid(&mut self, mode: GridMode) {
        let cells = self.cells();
        let max = self.max_px();
        let n = self.grid_n();
        match mode {
            GridMode::Pages => {
                let (Some(id), Some(v)) = (self.current, self.view.as_ref()) else { return };
                let first = v.current_page();
                let keep = first.saturating_sub(n)..(first + 2 * n).min(v.page_count());
                let Some(d) = self.docs.iter().find(|d| d.id == id) else { return };
                let up = d.kind.is_vector();
                // Diese und die nächste Ansicht.
                let wanted: Vec<(usize, u32, u32)> = (first..keep.end)
                    .map(|p| {
                        let (w, h) = cell_px(v.raw_page_size(p), cells[(p - first) % n], up, max);
                        (p, w, h)
                    })
                    .collect();
                let Some(d) = self.docs.iter_mut().find(|d| d.id == id) else { return };
                request_paged(d, &self.pdf, wanted, keep);
            }
            GridMode::Files => {
                let paths = self.grid_preload();
                for (k, path) in paths.iter().enumerate() {
                    let cell = self.file_cell(cells[k % n]);
                    let Some(d) = self.docs.iter_mut().find(|d| shell::same_file(&d.path, path)) else { continue };
                    let Some(&size) = d.sizes.as_ref().and_then(|s| s.first()) else { continue };
                    // Einseitige Dokumente: erste Seite einmal in Zellengröße (Fotos laden ohnehin).
                    if d.kind.is_paged() && d.pages.is_empty() && d.want.is_empty() {
                        let (w, h) = cell_px(size, cell, d.kind.is_vector(), max);
                        d.want.insert(0, w);
                        self.pdf.push(d.id, DocJob::Render { page: 0, w, h });
                    }
                }
            }
        }
    }

    /// Mehrfachansicht zeichnen; liefert (etwas zu sehen, alles scharf).
    pub(super) fn draw_grid(&mut self, gpu: &mut Gpu, mode: GridMode) -> (bool, bool) {
        let cells = self.cells();
        let u = self.ui();
        let mut hits = Vec::new();
        let (mut any, mut all) = (false, true);
        match mode {
            GridMode::Pages => {
                let (Some(d), Some(v)) = (self.cur(), self.view.as_ref()) else { return (false, false) };
                let first = v.current_page();
                let count = v.page_count();
                let last = (first + cells.len()).min(count);
                for (p, cell) in (first..last).zip(&cells) {
                    let (w, h) = v.raw_page_size(p);
                    let r = grid::fit(w, h, *cell, d.kind.is_vector());
                    let dest = rect(r.x, r.y, r.w, r.h);
                    match d.pages.get(&p) {
                        Some(b) => {
                            gpu.draw(&b.bmp, dest, None, true);
                            any = true;
                            all &= d.want.get(&p).is_none_or(|w| b.w * 4 > *w);
                        }
                        None => {
                            gpu.fill(dest, PAPER_PENDING, 1.0);
                            all = false;
                        }
                    }
                    hits.push((Cell::Page(p), *cell));
                }
                let label = if last - first > 1 { format!("{}–{} / {count}", first + 1, last) } else { format!("{} / {count}", first + 1) };
                let (vw, vh) = (self.view_w(), self.view_h());
                let box_r = rect(vw / 2.0 - 70.0 * u, vh - 44.0 * u, 140.0 * u, 28.0 * u);
                gpu.fill(box_r, SURFACE(), 0.85);
                gpu.text(&label, box_r, TEXT());
            }
            GridMode::Files => {
                let list: Vec<(Option<usize>, PathBuf)> = if self.files.is_empty() {
                    self.cur_path().map(|p| (None, p)).into_iter().collect()
                } else {
                    self.grid_files_from(self.index, cells.len()).into_iter().map(|i| (Some(i), self.files[i].clone())).collect()
                };
                for ((i, path), cell) in list.iter().zip(&cells) {
                    let area = self.file_cell(*cell);
                    let d = self.docs.iter().find(|d| shell::same_file(&d.path, path));
                    match d.map(|d| (d, d.pages.get(&0))) {
                        Some((d, Some(b))) => {
                            // Größe in Pixeln bei 100 %; fehlt sie noch, die des Vorschaubilds.
                            let (w, h) = d.sizes.as_ref().and_then(|s| s.first().copied()).unwrap_or_else(|| {
                                let s = unsafe { b.bmp.GetSize() };
                                (s.width, s.height)
                            });
                            let r = grid::fit(w, h, area, d.kind.is_vector());
                            gpu.draw(&b.bmp, rect(r.x, r.y, r.w, r.h), None, true);
                            any = true;
                            all &= d.kind != Kind::Image || d.preview_ready;
                        }
                        Some((d, None)) if d.error.is_some() => {
                            gpu.fill(rect(area.x, area.y, area.w, area.h), SURFACE(), 0.6);
                            gpu.text(t("Nicht lesbar", "Not readable"), rect(area.x, area.y, area.w, area.h), TEXT());
                        }
                        _ => all = false,
                    }
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let nr = rect(cell.x, cell.y + cell.h - NAME_H * u, cell.w, NAME_H * u);
                    let ink = if *i == Some(self.index) || i.is_none() { ACCENT() } else { TEXT() };
                    gpu.text(&name, nr, ink);
                    if let Some(i) = i {
                        hits.push((Cell::File(*i), *cell));
                    }
                }
            }
        }
        // Dezenter Rahmen um die Kachel unter dem Zeiger: ein Klick zeigt sie einzeln.
        if let Some((x, y)) = self.grid_hover {
            if let Some((_, r)) = hits.iter().find(|(_, r)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h) {
                let k = self.press.amount(&[r.x, r.y, r.w, r.h]);
                gpu.fill(rect(r.x, r.y, r.w, r.h), PRESS(), 0.45 * k);
                gpu.outline(rect(r.x + 0.5 * u, r.y + 0.5 * u, r.w - u, r.h - u), mix(ACCENT(), ACCENT_PRESS(), k), u * (1.0 + k));
            }
        }
        self.grid_hits = hits;
        (any, all && any)
    }
}

/// Pixelgröße einer Seite, eingepasst in die Zelle und begrenzt auf `max`.
fn cell_px((w, h): (f32, f32), cell: Rect, upscale: bool, max: u32) -> (u32, u32) {
    let r = grid::fit(w, h, cell, upscale);
    let k = (max as f32 / r.w.max(r.h)).min(1.0);
    (((r.w * k).round() as u32).max(1), ((r.h * k).round() as u32).max(1))
}
