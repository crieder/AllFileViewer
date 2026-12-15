//! DWG und DXF über acadrust: Modellbereich als Linienzüge und Texte, gezeichnet über SVG (resvg).
//! Linien bleiben bei jedem Zoom eine Bildschirmlinie breit, weil die Strichbreite je Rendergröße
//! neu berechnet wird.

use std::fmt::Write;
use std::path::Path;

use acadrust::entities::TextHorizontalAlignment as HAlign;
use acadrust::{CadDocument, Color, DwgReadOptions, DwgReader, DxfReader, DxfReaderConfiguration, Entity, EntityType, Vector3};

use crate::svg::Svg;

/// Tiefe verschachtelter Blöcke, danach wird nicht weiter aufgelöst (Schutz vor Zyklen).
const MAX_DEPTH: u32 = 16;
/// Größte Zahl an Linienpunkten; sehr große Zeichnungen werden nicht endlos aufgebläht.
const MAX_POINTS: usize = 4_000_000;
/// Seitenbreite in Pixeln bei 100 %.
const PAGE_PX: f64 = 1600.0;

struct Text {
    at: (f64, f64),
    height: f64,
    /// Grad, gegen den Uhrzeigersinn.
    rotation: f64,
    anchor: &'static str,
    value: String,
    color: u32,
}

pub struct Cad {
    /// Linienzüge je Farbe (0xRRGGBB): Liste von Punktfolgen.
    paths: Vec<(u32, Vec<Vec<(f64, f64)>>)>,
    texts: Vec<Text>,
    min: (f64, f64),
    max: (f64, f64),
    points: usize,
    pub version: String,
    pub layers: usize,
}

impl Cad {
    pub fn open(path: &Path) -> Result<Cad, String> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let doc = if ext == "dxf" {
            let cfg = DxfReaderConfiguration { failsafe: true, ..Default::default() };
            DxfReader::from_file(path).and_then(|r| r.with_configuration(cfg).read())
        } else {
            let opt = DwgReadOptions::failsafe().without_roundtrip_data();
            DwgReader::from_file_with_options(path, opt).and_then(|mut r| r.read())
        }
        .map_err(|e| format!("Zeichnung nicht lesbar: {e}"))?;
        Cad::from_doc(&doc)
    }

    fn from_doc(doc: &CadDocument) -> Result<Cad, String> {
        let mut c = Cad {
            paths: Vec::new(),
            texts: Vec::new(),
            min: (f64::MAX, f64::MAX),
            max: (f64::MIN, f64::MIN),
            points: 0,
            version: format!("{:?}", doc.version),
            layers: doc.layers.iter().count(),
        };
        for e in doc.model_space_entities() {
            c.entity(doc, e, 0);
        }
        if c.min.0 > c.max.0 {
            return Err("Die Zeichnung enthält im Modellbereich nichts Darstellbares".into());
        }
        // Rand von 2 %, damit Linien am Rand nicht angeschnitten werden.
        let m = ((c.max.0 - c.min.0).max(c.max.1 - c.min.1) * 0.02).max(1e-9);
        c.min = (c.min.0 - m, c.min.1 - m);
        c.max = (c.max.0 + m, c.max.1 + m);
        Ok(c)
    }

    /// Farbe einer Entität: eigene, sonst die des Layers. Ausgeblendete Layer liefern None.
    fn color(doc: &CadDocument, e: &EntityType) -> Option<u32> {
        let common = e.common();
        let layer = doc.layers.get(&common.layer);
        if layer.is_some_and(|l| l.is_off() || l.is_frozen()) || common.invisible {
            return None;
        }
        let rgb = match common.color {
            Color::ByLayer | Color::ByBlock => layer.and_then(|l| l.color.rgb()),
            c => c.rgb(),
        };
        let (r, g, b) = rgb.unwrap_or((0, 0, 0));
        // Weiß (ACI 7) auf weißem Grund als Schwarz, sehr helle Farben etwas dunkler.
        let v = (r as u32) << 16 | (g as u32) << 8 | b as u32;
        Some(if v == 0xffffff { 0 } else if (r as u32 + g as u32 + b as u32) > 690 { 0x808080 } else { v })
    }

    fn entity(&mut self, doc: &CadDocument, e: &EntityType, depth: u32) {
        if depth > MAX_DEPTH || self.points > MAX_POINTS {
            return;
        }
        match e {
            EntityType::Insert(i) => {
                if Cad::color(doc, e).is_none() && depth == 0 {
                    return;
                }
                for sub in i.explode_from_document(doc) {
                    self.entity(doc, &sub, depth + 1);
                }
                for a in &i.attributes {
                    if let Some(color) = Cad::color(doc, e) {
                        let at = if a.horizontal_alignment == acadrust::entities::HorizontalAlignment::Left { a.insertion_point } else { a.alignment_point };
                        self.text(at, a.height, a.rotation, "start", &a.value, color);
                    }
                }
            }
            EntityType::Dimension(d) => {
                let Some(color) = Cad::color(doc, e) else { return };
                let block: Vec<&EntityType> = doc.entities_in_block(&d.base().block_name).collect();
                if block.is_empty() {
                    for sub in e.flatten() {
                        self.primitive(&sub, color);
                    }
                } else {
                    for sub in block {
                        self.entity(doc, sub, depth + 1);
                    }
                }
            }
            EntityType::AttributeDefinition(_) | EntityType::Viewport(_) | EntityType::Ray(_) | EntityType::XLine(_) => {}
            _ => {
                let Some(color) = Cad::color(doc, e) else { return };
                match e {
                    EntityType::Line(_) | EntityType::Arc(_) | EntityType::Text(_) | EntityType::Point(_) => self.primitive(e, color),
                    _ => {
                        for sub in e.flatten() {
                            // Ellipsen werden erst zu Splines, die noch einmal zerlegt werden.
                            match sub {
                                EntityType::Spline(_) => sub.flatten().iter().for_each(|s| self.primitive(s, color)),
                                _ => self.primitive(&sub, color),
                            }
                        }
                    }
                }
            }
        }
    }

    /// Linie, Bogen, Punkt oder Text in die Listen übernehmen.
    fn primitive(&mut self, e: &EntityType, color: u32) {
        match e {
            EntityType::Line(l) => self.poly(color, vec![(l.start.x, l.start.y), (l.end.x, l.end.y)]),
            EntityType::Arc(a) => {
                let mut span = a.end_angle - a.start_angle;
                while span <= 0.0 {
                    span += std::f64::consts::TAU;
                }
                let n = ((span / (std::f64::consts::PI / 36.0)).ceil() as usize).clamp(2, 144);
                let pts = (0..=n)
                    .map(|k| a.point_at_angle_wcs(a.start_angle + span * k as f64 / n as f64))
                    .map(|p| (p.x, p.y))
                    .collect();
                self.poly(color, pts);
            }
            EntityType::Point(p) => self.include(p.location.x, p.location.y),
            EntityType::Text(t) => {
                let (at, anchor) = match t.horizontal_alignment {
                    HAlign::Left => (t.insertion_point, "start"),
                    HAlign::Right => (t.alignment_point.unwrap_or(t.insertion_point), "end"),
                    _ => (t.alignment_point.unwrap_or(t.insertion_point), "middle"),
                };
                let at = if t.normal.z < 0.0 { Vector3::new(-at.x, at.y, at.z) } else { at };
                self.text(at, t.height, t.rotation, anchor, &t.value, color);
            }
            _ => {}
        }
    }

    fn text(&mut self, at: Vector3, height: f64, rotation: f64, anchor: &'static str, value: &str, color: u32) {
        let value = plain(value);
        if value.trim().is_empty() || !(height > 0.0) {
            return;
        }
        self.include(at.x, at.y);
        self.include(at.x, at.y + height);
        self.texts.push(Text { at: (at.x, at.y), height, rotation: rotation.to_degrees(), anchor, value, color });
    }

    fn poly(&mut self, color: u32, pts: Vec<(f64, f64)>) {
        if pts.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
            return;
        }
        for &(x, y) in &pts {
            self.include(x, y);
        }
        self.points += pts.len();
        match self.paths.iter_mut().find(|(c, _)| *c == color) {
            Some((_, list)) => list.push(pts),
            None => self.paths.push((color, vec![pts])),
        }
    }

    fn include(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() && x.abs() < 1e15 && y.abs() < 1e15 {
            self.min = (self.min.0.min(x), self.min.1.min(y));
            self.max = (self.max.0.max(x), self.max.1.max(y));
        }
    }

    /// Seitengröße in Pixeln bei 100 %: 1600 px auf der längeren Seite.
    pub fn size(&self) -> (f32, f32) {
        let (w, h) = (self.max.0 - self.min.0, self.max.1 - self.min.1);
        let s = PAGE_PX / w.max(h);
        ((w * s).max(1.0) as f32, (h * s).max(1.0) as f32)
    }

    /// SVG für die Zielgröße: Strichbreite = ein Bildschirmpixel.
    fn svg(&self, w: u32) -> String {
        let (dw, dh) = (self.max.0 - self.min.0, self.max.1 - self.min.1);
        let (pw, ph) = self.size();
        let stroke = dw / w.max(1) as f64;
        let mut s = String::with_capacity(self.points * 24 + 512);
        let _ = write!(
            s,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{pw}" height="{ph}" viewBox="0 0 {dw} {dh}"><g transform="matrix(1 0 0 -1 {} {})" fill="none" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round">"#,
            -self.min.0,
            self.max.1
        );
        for (color, list) in &self.paths {
            let _ = write!(s, r##"<path stroke="#{color:06x}" d=""##);
            for pts in list {
                for (k, (x, y)) in pts.iter().enumerate() {
                    let _ = write!(s, "{}{x} {y}", if k == 0 { 'M' } else { 'L' });
                }
            }
            s.push_str(r#""/>"#);
        }
        for t in &self.texts {
            let _ = write!(
                s,
                r##"<text transform="translate({} {}) rotate({}) scale(1 -1)" font-family="Arial" font-size="{}" text-anchor="{}" fill="#{:06x}">"##,
                t.at.0,
                t.at.1,
                t.rotation,
                t.height / 0.72,
                t.anchor,
                t.color
            );
            escape(&mut s, &t.value);
            s.push_str("</text>");
        }
        s.push_str("</g></svg>");
        s
    }

    /// BGRA (vormultipliziert) auf weißem Grund.
    pub fn render(&self, w: u32, h: u32) -> Result<Vec<u8>, String> {
        Svg::from_data(self.svg(w).as_bytes(), None)?.render(w, h)
    }
}

/// MTEXT-Steuerzeichen (nach dem Zerlegen bleiben sie im Text) und %%-Codes entfernen.
fn plain(s: &str) -> String {
    let s = s.replace("%%c", "Ø").replace("%%C", "Ø").replace("%%d", "°").replace("%%D", "°").replace("%%p", "±").replace("%%P", "±");
    if !s.contains('\\') && !s.contains('{') {
        return s;
    }
    acadrust::entities::mtext_format::parse_mtext(&s, true).to_plain_text()
}

fn escape(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DXF: &str = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n30\n0\n11\n100\n21\n50\n31\n0\n0\nCIRCLE\n8\n0\n10\n50\n20\n25\n30\n0\n40\n10\n0\nTEXT\n8\n0\n10\n5\n20\n5\n30\n0\n40\n2.5\n1\nA<B\n0\nENDSEC\n0\nEOF\n";

    fn open_dxf(s: &str) -> Cad {
        let dir = std::env::temp_dir().join(format!("afv-cad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.dxf");
        std::fs::write(&p, s).unwrap();
        let c = Cad::open(&p);
        let _ = std::fs::remove_dir_all(&dir);
        c.unwrap()
    }

    #[test]
    fn dxf_lines_circle_text() {
        let c = open_dxf(DXF);
        assert_eq!(c.texts.len(), 1);
        assert_eq!(c.texts[0].value, "A<B");
        let n: usize = c.paths.iter().map(|(_, l)| l.len()).sum();
        assert!(n >= 2, "Linie und Kreis erwartet, {n} Züge");
        let (w, h) = c.size();
        assert!((w - 1600.0).abs() < 1.0 && h > 300.0 && h < 1600.0, "{w} × {h}");
        let svg = c.svg(800);
        assert!(svg.contains("A&lt;B"));
        let px = c.render(400, (400.0 * h / w) as u32).unwrap();
        // Irgendetwas ist nicht weiß.
        assert!(px.chunks_exact(4).any(|p| p[0] < 128));
    }

    #[test]
    fn empty_drawing_is_error() {
        let dir = std::env::temp_dir().join(format!("afv-cad-e-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("leer.dxf");
        std::fs::write(&p, "0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n").unwrap();
        assert!(Cad::open(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_text() {
        assert_eq!(plain("%%c20"), "Ø20");
        assert_eq!(plain("abc"), "abc");
    }
}
