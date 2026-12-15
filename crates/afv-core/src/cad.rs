//! DWG und DXF über acadrust: Modellbereich als Linienzüge und Texte, gezeichnet über SVG (resvg).
//! Linien bleiben bei jedem Zoom eine Bildschirmlinie breit, weil die Strichbreite je Rendergröße
//! neu berechnet wird.

use std::fmt::Write;
use std::path::Path;

use acadrust::entities::TextHorizontalAlignment as HAlign;
use acadrust::{CadDocument, Color, DwgReadOptions, DwgReader, DxfReader, DxfReaderConfiguration, EntityType, Vector3};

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
    /// Gefüllte Flächen (SOLID, Volltonschraffur) je Farbe, gerade/ungerade gefüllt.
    fills: Vec<(u32, Vec<Vec<(f64, f64)>>)>,
    /// Alle Punkte für die Ausdehnung (ohne Ausreißer, siehe `bounds`).
    xs: Vec<f64>,
    ys: Vec<f64>,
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
            fills: Vec::new(),
            xs: Vec::new(),
            ys: Vec::new(),
            texts: Vec::new(),
            min: (f64::MAX, f64::MAX),
            max: (f64::MIN, f64::MIN),
            points: 0,
            version: version_name(&format!("{:?}", doc.version)),
            layers: doc.layers.iter().count(),
        };
        for e in doc.model_space_entities() {
            c.entity(doc, e, 0);
        }
        if c.xs.is_empty() {
            return Err("Die Zeichnung enthält im Modellbereich nichts Darstellbares".into());
        }
        (c.min, c.max) = bounds(&c.xs, &c.ys);
        c.xs = Vec::new();
        c.ys = Vec::new();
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
            EntityType::Hatch(h) if h.is_solid => {
                let Some(color) = Cad::color(doc, e) else { return };
                let mirror = h.normal.z < 0.0;
                let rings: Vec<Vec<(f64, f64)>> = h
                    .paths
                    .iter()
                    .map(|p| boundary(p).into_iter().map(|(x, y)| (if mirror { -x } else { x }, y)).collect::<Vec<_>>())
                    .filter(|r| r.len() > 2)
                    .collect();
                self.fill(color, rings);
            }
            EntityType::Solid(so) => {
                let Some(color) = Cad::color(doc, e) else { return };
                let m = if so.normal.z < 0.0 { -1.0 } else { 1.0 };
                // Ecken 1, 2, 4, 3 ergeben das Viereck (DXF-Reihenfolge).
                let ring = [so.first_corner, so.second_corner, so.fourth_corner, so.third_corner].iter().map(|v| (v.x * m, v.y)).collect();
                self.fill(color, vec![ring]);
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

    fn fill(&mut self, color: u32, rings: Vec<Vec<(f64, f64)>>) {
        if rings.is_empty() || rings.iter().flatten().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
            return;
        }
        for &(x, y) in rings.iter().flatten() {
            self.include(x, y);
        }
        self.points += rings.iter().map(Vec::len).sum::<usize>();
        match self.fills.iter_mut().find(|(c, _)| *c == color) {
            Some((_, list)) => list.extend(rings),
            None => self.fills.push((color, rings)),
        }
    }

    fn include(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() && x.abs() < 1e15 && y.abs() < 1e15 {
            self.xs.push(x);
            self.ys.push(y);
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
        for (color, list) in &self.fills {
            let _ = write!(s, r##"<path fill="#{color:06x}" fill-rule="evenodd" stroke="none" d=""##);
            for pts in list {
                for (k, (x, y)) in pts.iter().enumerate() {
                    let _ = write!(s, "{}{x} {y}", if k == 0 { 'M' } else { 'L' });
                }
                s.push('Z');
            }
            s.push_str(r#""/>"#);
        }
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

/// Ausdehnung ohne vereinzelte Ausreißer: Fern liegende Einzelpunkte (vergessene Objekte weit
/// außerhalb) würden die Zeichnung sonst winzig machen. Maßgeblich ist das Fenster um 1.–99. Perzentil,
/// um ein Viertel seiner Größe erweitert; darin liegende Punkte bestimmen den Rahmen. Dazu 2 % Rand.
fn bounds(xs: &[f64], ys: &[f64]) -> ((f64, f64), (f64, f64)) {
    let window = |v: &[f64]| -> (f64, f64) {
        let mut v = v.to_vec();
        let n = v.len();
        if n < 200 {
            return (f64::MIN, f64::MAX);
        }
        let lo = *v.select_nth_unstable_by(n / 100, f64::total_cmp).1;
        let hi = *v.select_nth_unstable_by(n - 1 - n / 100, f64::total_cmp).1;
        let r = (hi - lo).max(1e-9) * 0.25;
        (lo - r, hi + r)
    };
    let (wx, wy) = (window(xs), window(ys));
    let (mut min, mut max) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for (&x, &y) in xs.iter().zip(ys) {
        if x >= wx.0 && x <= wx.1 && y >= wy.0 && y <= wy.1 {
            min = (min.0.min(x), min.1.min(y));
            max = (max.0.max(x), max.1.max(y));
        }
    }
    let m = ((max.0 - min.0).max(max.1 - min.1) * 0.02).max(1e-9);
    ((min.0 - m, min.1 - m), (max.0 + m, max.1 + m))
}

/// Rand einer Schraffur als Punktfolge. Bögen im Uhrzeigersinn sind mit verneinten Winkeln
/// gespeichert (DXF-Konvention); Splines werden über ihre Kontrollpunkte angenähert.
fn boundary(p: &acadrust::entities::BoundaryPath) -> Vec<(f64, f64)> {
    use acadrust::entities::BoundaryEdge as E;
    let mut out: Vec<(f64, f64)> = Vec::new();
    let arc = |out: &mut Vec<(f64, f64)>, a0: f64, a1: f64, ccw: bool, at: &dyn Fn(f64) -> (f64, f64)| {
        let (a0, a1) = if ccw { (a0, a1) } else { (-a0, -a1) };
        let mut sweep = if ccw { a1 - a0 } else { a0 - a1 };
        sweep = sweep.rem_euclid(std::f64::consts::TAU);
        if sweep < 1e-9 {
            sweep = std::f64::consts::TAU;
        }
        let n = ((sweep / (std::f64::consts::PI / 36.0)).ceil() as usize).clamp(2, 144);
        let dir = if ccw { 1.0 } else { -1.0 };
        out.extend((0..=n).map(|k| at(a0 + dir * sweep * k as f64 / n as f64)));
    };
    for e in &p.edges {
        match e {
            E::Line(l) => out.extend([(l.start.x, l.start.y), (l.end.x, l.end.y)]),
            E::CircularArc(c) => {
                let (cx, cy, r) = (c.center.x, c.center.y, c.radius);
                arc(&mut out, c.start_angle, c.end_angle, c.counter_clockwise, &|t| (cx + r * t.cos(), cy + r * t.sin()));
            }
            E::EllipticArc(el) => {
                let (cx, cy) = (el.center.x, el.center.y);
                let (mx, my) = (el.major_axis_endpoint.x, el.major_axis_endpoint.y);
                let k = el.minor_axis_ratio;
                arc(&mut out, el.start_angle, el.end_angle, el.counter_clockwise, &|t| {
                    (cx + mx * t.cos() - my * k * t.sin(), cy + my * t.cos() + mx * k * t.sin())
                });
            }
            E::Spline(sp) => out.extend(sp.control_points.iter().map(|v| (v.x, v.y))),
            E::Polyline(pl) => {
                let v = &pl.vertices;
                let segs = if pl.is_closed { v.len() } else { v.len().saturating_sub(1) };
                for i in 0..segs {
                    let (a, b) = (v[i], v[(i + 1) % v.len()]);
                    bulge(&mut out, (a.x, a.y), (b.x, b.y), a.z);
                }
            }
        }
    }
    out
}

/// Polyliniensegment mit Wölbung (bulge = tan(Öffnungswinkel / 4)) als Punktfolge, ohne Endpunkt
/// bei gerader Strecke außer dem Start.
fn bulge(out: &mut Vec<(f64, f64)>, a: (f64, f64), b: (f64, f64), bulge: f64) {
    if bulge.abs() < 1e-9 {
        out.extend([a, b]);
        return;
    }
    let theta = 4.0 * bulge.atan();
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let chord = (dx * dx + dy * dy).sqrt();
    if chord < 1e-12 {
        return;
    }
    let r = chord / (2.0 * (theta / 2.0).sin());
    // Mittelpunkt: von der Sehnenmitte senkrecht um r·cos(θ/2) versetzt.
    let h = r * (theta / 2.0).cos();
    let (mx, my) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let (cx, cy) = (mx - h * dy / chord, my + h * dx / chord);
    let a0 = (a.1 - cy).atan2(a.0 - cx);
    let n = ((theta.abs() / (std::f64::consts::PI / 36.0)).ceil() as usize).clamp(2, 144);
    let rr = r.abs();
    out.extend((0..=n).map(|k| {
        let t = a0 + theta * k as f64 / n as f64;
        (cx + rr * t.cos(), cy + rr * t.sin())
    }));
}

/// „AC1032“ → „2018 (AC1032)“: Die interne Kennung allein sagt Anwendern wenig.
fn version_name(code: &str) -> String {
    let year = match code {
        "AC1006" => "R10",
        "AC1009" => "R12",
        "AC1012" => "R13",
        "AC1014" => "R14",
        "AC1015" => "2000",
        "AC1018" => "2004",
        "AC1021" => "2007",
        "AC1024" => "2010",
        "AC1027" => "2013",
        "AC1032" => "2018",
        _ => return code.to_string(),
    };
    format!("{year} ({code})")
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
    fn bulge_half_circle() {
        let mut v = Vec::new();
        bulge(&mut v, (0.0, 0.0), (2.0, 0.0), 1.0);
        // Halbkreis gegen den Uhrzeigersinn von (0,0) nach (2,0): Scheitel bei (1,-1).
        let low = v.iter().map(|p| p.1).fold(f64::MAX, f64::min);
        assert!((low + 1.0).abs() < 1e-3, "{low}");
        assert!((v.last().unwrap().0 - 2.0).abs() < 1e-9 && v.last().unwrap().1.abs() < 1e-9);
    }

    #[test]
    fn outliers_ignored() {
        let mut xs: Vec<f64> = (0..1000).map(|i| (i % 100) as f64).collect();
        let mut ys: Vec<f64> = (0..1000).map(|i| (i / 10) as f64).collect();
        xs.push(1e7);
        ys.push(1e7);
        let (min, max) = bounds(&xs, &ys);
        assert!(max.0 < 110.0 && max.1 < 110.0 && min.0 > -10.0, "{min:?} {max:?}");
    }

    #[test]
    fn plain_text() {
        assert_eq!(plain("%%c20"), "Ø20");
        assert_eq!(plain("abc"), "abc");
        assert_eq!(version_name("AC1032"), "2018 (AC1032)");
    }
}
