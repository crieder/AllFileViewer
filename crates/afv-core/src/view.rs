//! Layout und Navigation: Seiten untereinander, Zoom, Scrollen, Blättern.
//!
//! Alle Größen der Seiten sind in „Dokument-Einheiten“: Pixel bei 100 % Zoom.
//! Die Ansicht merkt sich, welcher Dokumentpunkt in der Mitte des Fensters liegt,
//! und den Maßstab (Bildschirm-Pixel pro Dokument-Einheit).

use crate::state::Zoom;

/// Abstand zwischen zwei Seiten in Dokument-Einheiten.
const GAP: f32 = 16.0;
/// Anteil der Fensterhöhe, um den Bild auf/ab scrollt, wenn die Seite nicht passt.
const PAGE_STEP: f32 = 0.9;
pub const MIN_SCALE: f32 = 0.02;
pub const MAX_SCALE: f32 = 64.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Bewegung ausgeführt.
    Moved,
    /// Schon am Anfang bzw. Ende des Dokuments.
    AtEdge,
}

#[derive(Clone, Debug)]
pub struct View {
    /// Seitengrößen ohne Drehung.
    raw: Vec<(f32, f32)>,
    /// Drehung in Vierteldrehungen im Uhrzeigersinn (0..3).
    rotation: u8,
    /// Seitengrößen nach Drehung (Layout).
    sizes: Vec<(f32, f32)>,
    tops: Vec<f32>,
    width: f32,
    height: f32,
    /// Darf beim Einpassen über 100 % vergrößert werden (PDF ja, Bild nein).
    upscale: bool,
    pub zoom: Zoom,
    scale: f32,
    /// Ansichtsmitte in Dokument-Koordinaten (Ziel, falls animiert).
    cx: f32,
    cy: f32,
    /// Angezeigte Mitte; läuft bei Animation dem Ziel hinterher.
    shown_cx: f32,
    shown_cy: f32,
    vw: f32,
    vh: f32,
}

impl View {
    pub fn new(sizes: Vec<(f32, f32)>, upscale: bool, vw: f32, vh: f32) -> View {
        let raw = if sizes.is_empty() { vec![(1.0, 1.0)] } else { sizes };
        let mut v = View {
            raw,
            rotation: 0,
            height: 0.0,
            width: 0.0,
            tops: Vec::new(),
            sizes: Vec::new(),
            upscale,
            zoom: Zoom::Fit,
            scale: 1.0,
            cx: 0.0,
            cy: 0.0,
            shown_cx: 0.0,
            shown_cy: 0.0,
            vw: vw.max(1.0),
            vh: vh.max(1.0),
        };
        v.layout();
        v.goto(0, 0.0, Zoom::Fit);
        v
    }

    fn layout(&mut self) {
        let odd = self.rotation % 2 == 1;
        self.sizes = self.raw.iter().map(|&(w, h)| if odd { (h, w) } else { (w, h) }).collect();
        self.tops.clear();
        let mut y = 0.0;
        self.width = 0.0;
        for &(w, h) in &self.sizes {
            self.tops.push(y);
            y += h + GAP;
            self.width = self.width.max(w);
        }
        self.height = y - GAP;
    }

    pub fn rotation(&self) -> u8 {
        self.rotation
    }

    /// Dreht alle Seiten um `quarter` Vierteldrehungen (positiv = im Uhrzeigersinn).
    pub fn rotate(&mut self, quarter: i32) {
        let page = self.current_page();
        let frac = self.frac();
        self.rotation = (self.rotation as i32 + quarter).rem_euclid(4) as u8;
        self.layout();
        self.goto(page, frac, self.zoom);
    }

    /// Seitengröße ohne Drehung (für das Rendern).
    pub fn raw_page_size(&self, page: usize) -> (f32, f32) {
        self.raw[page]
    }

    pub fn page_count(&self) -> usize {
        self.sizes.len()
    }

    pub fn page_size(&self, page: usize) -> (f32, f32) {
        self.sizes[page]
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn viewport(&self) -> (f32, f32) {
        (self.vw, self.vh)
    }

    /// Maßstab für einen Zoom-Modus, bezogen auf eine Seite.
    fn scale_for(&self, zoom: Zoom, page: usize) -> f32 {
        let (w, h) = self.sizes[page];
        let s = match zoom {
            Zoom::Fit => (self.vw / w).min(self.vh / h),
            Zoom::FitWidth => self.vw / self.width,
            Zoom::Scale(s) => return s.clamp(MIN_SCALE, MAX_SCALE),
        };
        let s = if self.upscale { s } else { s.min(1.0) };
        s.clamp(MIN_SCALE, MAX_SCALE)
    }

    /// Seite unter der Ansichtsmitte.
    pub fn current_page(&self) -> usize {
        self.page_at(self.cy)
    }

    fn page_at(&self, y: f32) -> usize {
        // tops ist aufsteigend sortiert.
        match self.tops.binary_search_by(|t| t.total_cmp(&(y + GAP / 2.0))) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
        .min(self.sizes.len() - 1)
    }

    /// Lage der Ansichtsmitte innerhalb der aktuellen Seite (0..1).
    pub fn frac(&self) -> f32 {
        let p = self.current_page();
        ((self.cy - self.tops[p]) / self.sizes[p].1).clamp(0.0, 1.0)
    }

    /// Springt zu Seite und Lage, setzt den Zoom-Modus (ohne Animation).
    pub fn goto(&mut self, page: usize, frac: f32, zoom: Zoom) {
        let page = page.min(self.sizes.len() - 1);
        self.zoom = zoom;
        self.scale = self.scale_for(zoom, page);
        self.cx = self.width / 2.0;
        self.cy = if matches!(zoom, Zoom::Fit) {
            self.tops[page] + self.sizes[page].1 / 2.0
        } else {
            self.tops[page] + frac.clamp(0.0, 1.0) * self.sizes[page].1
        };
        self.clamp();
        self.snap();
    }

    /// Fenstergröße geändert. Einpass-Modi rechnen den Maßstab neu.
    pub fn resize(&mut self, vw: f32, vh: f32) {
        let page = self.current_page();
        let frac = self.frac();
        self.vw = vw.max(1.0);
        self.vh = vh.max(1.0);
        if matches!(self.zoom, Zoom::Scale(_)) {
            self.clamp();
            self.snap();
        } else {
            self.goto(page, frac, self.zoom);
        }
    }

    /// Zoom-Modus setzen (Einpassen, Breite, 100 %).
    pub fn set_zoom(&mut self, zoom: Zoom) {
        let page = self.current_page();
        let frac = self.frac();
        self.goto(page, frac, zoom);
    }

    /// Zoom um einen Faktor; der Punkt unter (sx, sy) bleibt stehen.
    pub fn zoom_at(&mut self, factor: f32, sx: f32, sy: f32) {
        let new = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        if new == self.scale {
            return;
        }
        let (dx, dy) = (sx - self.vw / 2.0, sy - self.vh / 2.0);
        let (px, py) = (self.shown_cx + dx / self.scale, self.shown_cy + dy / self.scale);
        self.scale = new;
        self.zoom = Zoom::Scale(new);
        self.cx = px - dx / new;
        self.cy = py - dy / new;
        self.clamp();
        self.snap();
    }

    /// Verschiebt das Ziel um Bildschirm-Pixel (animiert, wenn `animate`).
    pub fn scroll_by(&mut self, dx: f32, dy: f32, animate: bool) -> Edge {
        let before = (self.cx, self.cy);
        self.cx += dx / self.scale;
        self.cy += dy / self.scale;
        self.clamp();
        if !animate {
            self.snap();
        }
        if (self.cx, self.cy) == before { Edge::AtEdge } else { Edge::Moved }
    }

    /// Bild ab / Leertaste: bei eingepasster Seite zur nächsten Seite, sonst um ein Fenster.
    pub fn page_down(&mut self) -> Edge {
        self.page_step(true)
    }

    /// Bild auf / Umschalt+Leertaste.
    pub fn page_up(&mut self) -> Edge {
        self.page_step(false)
    }

    fn page_step(&mut self, down: bool) -> Edge {
        if matches!(self.zoom, Zoom::Fit) {
            let p = self.current_page();
            let next = if down { p + 1 } else { p.wrapping_sub(1) };
            if next >= self.sizes.len() {
                return Edge::AtEdge;
            }
            self.scale = self.scale_for(Zoom::Fit, next);
            self.cy = self.tops[next] + self.sizes[next].1 / 2.0;
            self.clamp();
            Edge::Moved
        } else {
            let step = self.vh * PAGE_STEP;
            self.scroll_by(0.0, if down { step } else { -step }, true)
        }
    }

    pub fn home(&mut self) {
        self.goto(0, 0.0, self.zoom);
    }

    pub fn end(&mut self) {
        let last = self.sizes.len() - 1;
        self.goto(last, 1.0, self.zoom);
    }

    /// Hält das Ziel im gültigen Bereich; zu kleiner Inhalt wird zentriert.
    fn clamp(&mut self) {
        let half_w = self.vw / 2.0 / self.scale;
        let half_h = self.vh / 2.0 / self.scale;
        self.cx = clamp_axis(self.cx, half_w, self.width);
        self.cy = clamp_axis(self.cy, half_h, self.height);
    }

    fn snap(&mut self) {
        self.shown_cx = self.cx;
        self.shown_cy = self.cy;
    }

    /// Ein Animationsschritt; `dt` in Sekunden. Gibt true zurück, solange noch Bewegung ist.
    pub fn animate(&mut self, dt: f32) -> bool {
        let k = 1.0 - (-dt / 0.045).exp();
        self.shown_cx += (self.cx - self.shown_cx) * k;
        self.shown_cy += (self.cy - self.shown_cy) * k;
        let close = ((self.cx - self.shown_cx) * self.scale).abs() < 0.5
            && ((self.cy - self.shown_cy) * self.scale).abs() < 0.5;
        if close {
            self.snap();
        }
        !close
    }

    pub fn is_animating(&self) -> bool {
        self.cx != self.shown_cx || self.cy != self.shown_cy
    }

    /// Bildschirm-Rechteck einer Seite (angezeigte, nicht Ziel-Position).
    pub fn page_rect(&self, page: usize) -> Rect {
        let (w, h) = self.sizes[page];
        let x0 = (self.width - w) / 2.0;
        let s = self.scale;
        Rect {
            x: (x0 - self.shown_cx) * s + self.vw / 2.0,
            y: (self.tops[page] - self.shown_cy) * s + self.vh / 2.0,
            w: w * s,
            h: h * s,
        }
    }

    /// Sichtbare Seiten (angezeigte Position), plus `extra` Seiten davor und danach.
    pub fn visible_pages(&self, extra: usize) -> std::ops::Range<usize> {
        let half = self.vh / 2.0 / self.scale;
        let first = self.page_at(self.shown_cy - half);
        let last = self.page_at(self.shown_cy + half);
        first.saturating_sub(extra)..(last + 1 + extra).min(self.sizes.len())
    }
}

fn clamp_axis(c: f32, half: f32, len: f32) -> f32 {
    if len <= 2.0 * half { len / 2.0 } else { c.clamp(half, len - half) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf3() -> View {
        View::new(vec![(600.0, 800.0); 3], true, 1000.0, 800.0)
    }

    #[test]
    fn fit_centers_first_page() {
        let v = pdf3();
        assert_eq!(v.scale(), 1.0);
        assert_eq!(v.current_page(), 0);
        let r = v.page_rect(0);
        assert_eq!((r.x, r.y, r.w, r.h), (200.0, 0.0, 600.0, 800.0));
    }

    #[test]
    fn image_not_upscaled() {
        let v = View::new(vec![(100.0, 50.0)], false, 1000.0, 800.0);
        assert_eq!(v.scale(), 1.0);
        let big = View::new(vec![(4000.0, 2000.0)], false, 1000.0, 800.0);
        assert_eq!(big.scale(), 0.25);
    }

    #[test]
    fn paging_in_fit_mode() {
        let mut v = pdf3();
        assert_eq!(v.page_down(), Edge::Moved);
        assert_eq!(v.page_down(), Edge::Moved);
        while v.animate(0.016) {}
        assert_eq!(v.current_page(), 2);
        assert_eq!(v.page_down(), Edge::AtEdge);
        assert_eq!(v.page_up(), Edge::Moved);
        while v.animate(0.016) {}
        assert_eq!(v.current_page(), 1);
    }

    #[test]
    fn scrolling_in_width_mode_reaches_end() {
        let mut v = pdf3();
        v.set_zoom(Zoom::FitWidth);
        let mut n = 0;
        while v.page_down() == Edge::Moved {
            n += 1;
            assert!(n < 100);
        }
        while v.animate(0.016) {}
        assert_eq!(v.current_page(), 2);
        v.home();
        assert_eq!(v.current_page(), 0);
    }

    #[test]
    fn zoom_keeps_point_under_cursor() {
        let mut v = View::new(vec![(4000.0, 4000.0)], false, 1000.0, 1000.0);
        v.zoom_at(4.0, 0.0, 0.0); // 0.25 -> 1.0 an der linken oberen Ecke
        let r = v.page_rect(0);
        assert_eq!((r.x, r.y), (0.0, 0.0));
        assert_eq!(v.zoom, Zoom::Scale(1.0));
    }

    #[test]
    fn rotation_swaps_layout() {
        let mut v = View::new(vec![(4000.0, 2000.0)], false, 1000.0, 1000.0);
        assert_eq!(v.scale(), 0.25);
        v.rotate(1);
        assert_eq!(v.rotation(), 1);
        assert_eq!(v.page_size(0), (2000.0, 4000.0));
        assert_eq!(v.raw_page_size(0), (4000.0, 2000.0));
        v.rotate(-2);
        assert_eq!(v.rotation(), 3);
    }

    #[test]
    fn restore_position() {
        let mut v = pdf3();
        v.goto(2, 0.5, Zoom::Scale(2.0));
        assert_eq!(v.current_page(), 2);
        assert!((v.frac() - 0.5).abs() < 1e-4);
        let vis = v.visible_pages(0);
        assert_eq!(vis, 2..3);
    }
}
