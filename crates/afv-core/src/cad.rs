//! DWG und DXF über acadrust, gezeichnet über SVG (resvg). Seite 1 ist der Modellbereich, danach
//! folgt je Layout (Papierbereich) eine Seite; Ansichtsfenster zeigen darin den Modellbereich.
//! Linien bleiben bei jedem Zoom eine Bildschirmlinie breit, weil die Strichbreite je Rendergröße
//! neu berechnet wird. Linientypen werden in Striche zerlegt, Volltonschraffuren gefüllt,
//! Musterschraffuren als Linien gezeichnet, Rasterbilder über ihre Datei eingebunden.

use crate::lang::t;
use crate::tr;
use std::collections::HashMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use acadrust::entities::TextHorizontalAlignment as HAlign;
use acadrust::objects::ObjectType;
use acadrust::{CadDocument, Color, DwgReadOptions, DwgReader, DxfReader, DxfReaderConfiguration, EntityType, Vector3};

use crate::svg::Svg;

/// Tiefe verschachtelter Blöcke, danach wird nicht weiter aufgelöst (Schutz vor Zyklen).
const MAX_DEPTH: u32 = 16;
/// Größte Zahl an Linienpunkten je Seite; sehr große Zeichnungen werden nicht endlos aufgebläht.
const MAX_POINTS: usize = 4_000_000;
/// Längere Seite in Pixeln bei 100 %.
const PAGE_PX: f64 = 1600.0;
/// Strichmuster, deren Länge unter diesem Anteil der Seitendiagonale liegt, bleiben durchgezogen
/// (sie wären ohnehin nicht zu sehen und kosteten nur Punkte).
const MIN_PATTERN: f64 = 1.0 / 20_000.0;

type P = (f64, f64);

struct Text {
    at: P,
    height: f64,
    /// Grad, gegen den Uhrzeigersinn.
    rotation: f64,
    anchor: &'static str,
    value: String,
    color: u32,
}

/// Rasterbild: Datei und Abbildung Pixel → Zeichnung (SVG-Matrix a b c d e f).
struct Image {
    href: String,
    w: f64,
    h: f64,
    m: [f64; 6],
}

/// Ansichtsfenster im Papierbereich: zeigt den Modellbereich ausschnittweise.
struct Viewport {
    center: P,
    w: f64,
    h: f64,
    view_center: P,
    scale: f64,
    twist: f64,
}

/// Inhalt einer Seite (Modell oder Layout).
#[derive(Default)]
struct Geo {
    /// Linienzüge je Farbe (0xRRGGBB).
    paths: Vec<(u32, Vec<Vec<P>>)>,
    /// Linienzüge mit Strichmuster: Farbe, Muster (Index in `Cad::patterns`), Punkte.
    dashed: Vec<(u32, usize, Vec<P>)>,
    /// Gefüllte Flächen (SOLID, Volltonschraffur) je Farbe, gerade/ungerade gefüllt.
    fills: Vec<(u32, Vec<Vec<P>>)>,
    texts: Vec<Text>,
    images: Vec<Image>,
    viewports: Vec<Viewport>,
    /// Mögliche Kennungen des Papierbereichsfensters dieses Layouts.
    paper: Vec<acadrust::Handle>,
    /// Alle Punkte für die Ausdehnung (ohne Ausreißer, siehe `bounds`), danach geleert.
    xs: Vec<f64>,
    ys: Vec<f64>,
    points: usize,
}

struct Page {
    name: String,
    geo: Geo,
    min: P,
    max: P,
}

pub struct Cad {
    pages: Vec<Page>,
    pub version: String,
    pub layers: usize,
}

/// Zustand beim Einlesen: Dokument, Ordner der Datei (Bildpfade), Strichmuster.
struct Reader<'a> {
    doc: &'a CadDocument,
    dir: Option<PathBuf>,
    patterns: Vec<Vec<f64>>,
    pattern_ids: HashMap<(String, u64), Option<usize>>,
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
        .map_err(|e| tr!("Zeichnung nicht lesbar: {e}", "Drawing not readable: {e}"))?;
        Cad::from_doc(&doc, path.parent())
    }

    fn from_doc(doc: &CadDocument, dir: Option<&Path>) -> Result<Cad, String> {
        let mut r = Reader { doc, dir: dir.map(Path::to_path_buf), patterns: Vec::new(), pattern_ids: HashMap::new() };
        let mut pages = Vec::new();
        let mut model = Geo::default();
        for e in doc.model_space_entities() {
            r.entity(&mut model, e, 0);
        }
        pages.push((t("Modell", "Model").to_string(), model));
        // Layouts nach Reiter-Reihenfolge; „Model“ ist der Modellbereich selbst.
        let mut layouts: Vec<_> = doc
            .objects
            .values()
            .filter_map(|o| match o {
                ObjectType::Layout(l) if !l.name.eq_ignore_ascii_case("model") => Some(l),
                _ => None,
            })
            .collect();
        layouts.sort_by_key(|l| l.tab_order);
        for l in layouts {
            let Some(block) = doc.block_records.iter().find(|b| b.handle == l.block_record) else { continue };
            let mut g = Geo { paper: l.viewports.first().copied().into_iter().chain([l.viewport]).collect(), ..Geo::default() };
            for e in doc.entities_in_block(&block.name) {
                r.entity(&mut g, e, 0);
            }
            pages.push((l.name.clone(), g));
        }
        let mut pages: Vec<Page> = pages
            .into_iter()
            // Nie eingerichtete Layouts (nur das Papierfenster) und Seiten ohne Sichtbares entfallen.
            .filter(|(_, g)| !g.xs.is_empty() && g.drawable())
            .map(|(name, mut geo)| {
                let (min, max) = bounds(&geo.xs, &geo.ys);
                geo.xs = Vec::new();
                geo.ys = Vec::new();
                let diag = (max.0 - min.0).hypot(max.1 - min.1);
                geo.apply_dashes(&r.patterns, diag * MIN_PATTERN);
                Page { name, geo, min, max }
            })
            .collect();
        // Ansichtsfenster, die neben die Modellzeichnung schauen (nie eingerichtete Layouts), entfallen,
        // und mit ihnen Layouts, auf denen dann nichts mehr zu sehen ist.
        let model = (pages.first().filter(|p| p.name == t("Modell", "Model"))).map(|p| (p.min, p.max));
        for p in pages.iter_mut().skip(1) {
            p.geo.viewports.retain(|v| {
                let r = v.w.hypot(v.h) / 2.0 / v.scale;
                model.is_some_and(|(min, max)| v.view_center.0 + r > min.0 && v.view_center.0 - r < max.0 && v.view_center.1 + r > min.1 && v.view_center.1 - r < max.1)
            });
        }
        pages.retain(|p| p.geo.drawable());
        if pages.is_empty() {
            return Err(t("Die Zeichnung enthält nichts Darstellbares", "The drawing contains nothing that can be displayed").into());
        }
        Ok(Cad { pages, version: version_name(&format!("{:?}", doc.version)), layers: doc.layers.iter().count() })
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Seitennamen: „Modell“, dann die Layouts.
    pub fn page_names(&self) -> Vec<&str> {
        self.pages.iter().map(|p| p.name.as_str()).collect()
    }

    /// Seitengröße in Pixeln bei 100 %: 1600 px auf der längeren Seite.
    pub fn size(&self, page: usize) -> (f32, f32) {
        let p = &self.pages[page.min(self.pages.len() - 1)];
        let (w, h) = (p.max.0 - p.min.0, p.max.1 - p.min.1);
        let s = PAGE_PX / w.max(h);
        ((w * s).max(1.0) as f32, (h * s).max(1.0) as f32)
    }

    /// SVG einer Seite für die Zielbreite: Strichbreite = ein Bildschirmpixel.
    pub fn svg(&self, page: usize, w: u32) -> String {
        let p = &self.pages[page.min(self.pages.len() - 1)];
        let (dw, dh) = (p.max.0 - p.min.0, p.max.1 - p.min.1);
        let (pw, ph) = self.size(page);
        let stroke = dw / w.max(1) as f64;
        let model = &self.pages[0];
        let uses_model = page > 0 && !p.geo.viewports.is_empty() && model.name == t("Modell", "Model");
        let mut s = String::with_capacity(p.geo.points * 24 + if uses_model { model.geo.points * 24 } else { 0 } + 512);
        let _ = write!(s, r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{pw}" height="{ph}" viewBox="0 0 {dw} {dh}">"#);
        if uses_model {
            s.push_str(r#"<defs><g id="m">"#);
            model.geo.svg(&mut s);
            s.push_str("</g>");
            for (i, v) in p.geo.viewports.iter().enumerate() {
                let _ = write!(s, r#"<clipPath id="c{i}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath>"#, v.center.0 - v.w / 2.0, v.center.1 - v.h / 2.0, v.w, v.h);
            }
            s.push_str("</defs>");
        }
        let _ = write!(
            s,
            r#"<g transform="matrix(1 0 0 -1 {} {})" fill="none" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round">"#,
            -p.min.0,
            p.max.1
        );
        if uses_model {
            for (i, v) in p.geo.viewports.iter().enumerate() {
                let _ = write!(
                    s,
                    r##"<g clip-path="url(#c{i})"><use xlink:href="#m" stroke-width="{}" transform="translate({} {}) scale({}) rotate({}) translate({} {})"/></g>"##,
                    stroke / v.scale,
                    v.center.0,
                    v.center.1,
                    v.scale,
                    -v.twist.to_degrees(),
                    -v.view_center.0,
                    -v.view_center.1
                );
            }
        }
        p.geo.svg(&mut s);
        s.push_str("</g></svg>");
        s
    }

    /// BGRA (vormultipliziert) auf weißem Grund.
    pub fn render(&self, page: usize, w: u32, h: u32) -> Result<Vec<u8>, String> {
        Svg::from_data(self.svg(page, w).as_bytes(), None)?.render(w, h)
    }
}

impl Geo {
    fn drawable(&self) -> bool {
        !(self.paths.is_empty() && self.dashed.is_empty() && self.fills.is_empty() && self.texts.is_empty() && self.images.is_empty() && self.viewports.is_empty())
    }

    fn include(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() && x.abs() < 1e15 && y.abs() < 1e15 {
            self.xs.push(x);
            self.ys.push(y);
        }
    }

    fn poly(&mut self, color: u32, pattern: Option<usize>, pts: Vec<P>) {
        if pts.len() < 2 || pts.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
            return;
        }
        for &(x, y) in &pts {
            self.include(x, y);
        }
        self.points += pts.len();
        match pattern {
            Some(i) => self.dashed.push((color, i, pts)),
            None => self.solid(color, pts),
        }
    }

    fn solid(&mut self, color: u32, pts: Vec<P>) {
        match self.paths.iter_mut().find(|(c, _)| *c == color) {
            Some((_, list)) => list.push(pts),
            None => self.paths.push((color, vec![pts])),
        }
    }

    fn fill(&mut self, color: u32, rings: Vec<Vec<P>>) {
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

    /// Strichmuster in einzelne Striche zerlegen; zu feine Muster bleiben durchgezogen.
    fn apply_dashes(&mut self, patterns: &[Vec<f64>], min_len: f64) {
        for (color, i, pts) in std::mem::take(&mut self.dashed) {
            let pat = &patterns[i];
            let len: f64 = pat.iter().map(|d| d.abs()).sum();
            if len < min_len || self.points > MAX_POINTS {
                self.solid(color, pts);
                continue;
            }
            for d in dash(&pts, pat) {
                self.points += d.len();
                self.solid(color, d);
            }
        }
    }

    fn svg(&self, s: &mut String) {
        let path = |s: &mut String, list: &[Vec<P>], close: bool| {
            for pts in list {
                for (k, (x, y)) in pts.iter().enumerate() {
                    let _ = write!(s, "{}{x} {y}", if k == 0 { 'M' } else { 'L' });
                }
                if close {
                    s.push('Z');
                }
            }
        };
        for (color, list) in &self.fills {
            let _ = write!(s, r##"<path fill="#{color:06x}" fill-rule="evenodd" stroke="none" d=""##);
            path(s, list, true);
            s.push_str(r#""/>"#);
        }
        for im in &self.images {
            let [a, b, c, d, e, f] = im.m;
            let _ = write!(s, r#"<image xlink:href=""#);
            escape(s, &im.href);
            let _ = write!(s, r#"" width="{}" height="{}" preserveAspectRatio="none" transform="matrix({a} {b} {c} {d} {e} {f})"/>"#, im.w, im.h);
        }
        for (color, list) in &self.paths {
            let _ = write!(s, r##"<path stroke="#{color:06x}" d=""##);
            path(s, list, false);
            s.push_str(r#""/>"#);
        }
        for t in &self.texts {
            let _ = write!(
                s,
                r##"<text transform="translate({} {}) rotate({}) scale(1 -1)" font-family="Arial" font-size="{}" text-anchor="{}" fill="#{:06x}" stroke="none">"##,
                t.at.0,
                t.at.1,
                t.rotation,
                t.height / 0.72,
                t.anchor,
                t.color
            );
            escape(s, &t.value);
            s.push_str("</text>");
        }
    }
}

impl Reader<'_> {
    /// Farbe und Strichmuster einer Entität. Ausgeblendete und gefrorene Layer liefern None.
    fn style(&mut self, e: &EntityType) -> Option<(u32, Option<usize>)> {
        let common = e.common();
        let layer = self.doc.layers.get(&common.layer);
        if layer.is_some_and(|l| l.is_off() || l.is_frozen()) || common.invisible {
            return None;
        }
        let rgb = match common.color {
            Color::ByLayer | Color::ByBlock => layer.and_then(|l| l.color.rgb()),
            c => c.rgb(),
        };
        let (r, g, b) = rgb.unwrap_or((0, 0, 0));
        // Weiß (ACI 7) auf weißem Grund als Schwarz, sehr helle Farben grau.
        let v = (r as u32) << 16 | (g as u32) << 8 | b as u32;
        let color = if v == 0xffffff { 0 } else if (r as u32 + g as u32 + b as u32) > 690 { 0x808080 } else { v };
        let name = if common.linetype.eq_ignore_ascii_case("bylayer") || common.linetype.is_empty() {
            layer.map(|l| l.line_type.as_str()).unwrap_or("")
        } else {
            common.linetype.as_str()
        };
        let scale = self.doc.header.linetype_scale * if common.linetype_scale > 0.0 { common.linetype_scale } else { 1.0 };
        Some((color, self.pattern(name, scale)))
    }

    /// Strichmuster eines Linientyps (Längen in Zeichnungseinheiten: + Strich, − Lücke, 0 Punkt).
    fn pattern(&mut self, name: &str, scale: f64) -> Option<usize> {
        if name.is_empty() || ["continuous", "byblock", "bylayer"].iter().any(|n| name.eq_ignore_ascii_case(n)) || !(scale > 0.0) {
            return None;
        }
        let key = (name.to_ascii_lowercase(), scale.to_bits());
        if let Some(id) = self.pattern_ids.get(&key) {
            return *id;
        }
        let pat: Vec<f64> = self.doc.line_types.get(name).map(|t| t.elements.iter().map(|e| e.length * scale).collect()).unwrap_or_default();
        let id = (pat.iter().any(|d| *d < 0.0) && pat.iter().all(|d| d.is_finite())).then(|| {
            self.patterns.push(pat);
            self.patterns.len() - 1
        });
        self.pattern_ids.insert(key, id);
        id
    }

    fn entity(&mut self, g: &mut Geo, e: &EntityType, depth: u32) {
        if depth > MAX_DEPTH || g.points > MAX_POINTS {
            return;
        }
        let doc = self.doc;
        match e {
            EntityType::Insert(i) => {
                // Auf ausgeblendetem Layer verschwindet der ganze Block; tiefer verschachtelte Blöcke
                // zeigen ihre Inhalte nach deren eigenen Layern.
                let style = self.style(e);
                if style.is_none() && depth == 0 {
                    return;
                }
                for sub in i.explode_from_document(doc) {
                    self.entity(g, &sub, depth + 1);
                }
                for a in i.attributes.iter().filter(|_| style.is_some()) {
                    let color = style.map_or(0, |s| s.0);
                    let at = if a.horizontal_alignment == acadrust::entities::HorizontalAlignment::Left { a.insertion_point } else { a.alignment_point };
                    text(g, at, a.height, a.rotation, "start", &a.value, color);
                }
            }
            EntityType::Dimension(d) => {
                let Some(st) = self.style(e) else { return };
                let block: Vec<&EntityType> = doc.entities_in_block(&d.base().block_name).collect();
                if block.is_empty() {
                    for sub in e.flatten() {
                        primitive(g, &sub, st);
                    }
                } else {
                    for sub in block {
                        self.entity(g, sub, depth + 1);
                    }
                }
            }
            EntityType::Hatch(h) if h.is_solid => {
                let Some((color, _)) = self.style(e) else { return };
                let mirror = h.normal.z < 0.0;
                let rings: Vec<Vec<P>> = h
                    .paths
                    .iter()
                    .map(|p| boundary(p).into_iter().map(|(x, y)| (if mirror { -x } else { x }, y)).collect::<Vec<_>>())
                    .filter(|r| r.len() > 2)
                    .collect();
                g.fill(color, rings);
            }
            EntityType::Solid(so) => {
                let Some((color, _)) = self.style(e) else { return };
                let m = if so.normal.z < 0.0 { -1.0 } else { 1.0 };
                // Ecken 1, 2, 4, 3 ergeben das Viereck (DXF-Reihenfolge).
                let ring = [so.first_corner, so.second_corner, so.fourth_corner, so.third_corner].iter().map(|v| (v.x * m, v.y)).collect();
                g.fill(color, vec![ring]);
            }
            EntityType::Viewport(v) => {
                // Das Fenster des Papierbereichs selbst (Nummer 1, bei DWG das erste der Layout-Liste, sonst das
                // zuletzt aktive) zeigt nicht den Modellbereich.
                if v.id == 1 || g.paper.contains(&e.common().handle) || v.status.is_off || !(v.width > 0.0 && v.height > 0.0 && v.view_height > 0.0) || self.style(e).is_none() {
                    return;
                }
                let (cx, cy, w, h) = (v.center.x, v.center.y, v.width, v.height);
                g.include(cx - w / 2.0, cy - h / 2.0);
                g.include(cx + w / 2.0, cy + h / 2.0);
                // Nur Draufsichten; die Mitte zählt relativ zum Zielpunkt der Ansicht.
                let d = v.view_direction;
                if d.x.abs() > 1e-6 || d.y.abs() > 1e-6 {
                    return;
                }
                let view_center = (v.view_center.x + v.view_target.x, v.view_center.y + v.view_target.y);
                g.viewports.push(Viewport { center: (cx, cy), w, h, view_center, scale: h / v.view_height, twist: v.twist_angle });
            }
            EntityType::RasterImage(im) => {
                let Some((color, _)) = self.style(e) else { return };
                let (o, u, vv, w, h) = (im.insertion_point, im.u_vector, im.v_vector, im.size.x, im.size.y);
                let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(i, j)| (o.x + u.x * i + vv.x * j, o.y + u.y * i + vv.y * j));
                let file = if im.file_path.is_empty() {
                    im.definition_handle.and_then(|hd| match doc.objects.get(&hd) {
                        Some(ObjectType::ImageDefinition(d)) => Some(d.file_name.clone()),
                        _ => None,
                    })
                } else {
                    Some(im.file_path.clone())
                };
                match file.and_then(|f| self.find_image(&f)).filter(|_| w > 0.0 && h > 0.0) {
                    // Pixel (i, j) von oben links; in der Zeichnung liegt der Ursprung unten links.
                    Some(href) => {
                        for c in corners {
                            g.include(c.0, c.1);
                        }
                        g.images.push(Image { href, w, h, m: [u.x, u.y, -vv.x, -vv.y, o.x + vv.x * h, o.y + vv.y * h] });
                    }
                    // Bilddatei fehlt: nur der Rahmen.
                    None => g.poly(color, None, corners.iter().chain(&corners[..1]).copied().collect()),
                }
            }
            EntityType::AttributeDefinition(_) | EntityType::Ray(_) | EntityType::XLine(_) => {}
            _ => {
                let Some(st) = self.style(e) else { return };
                match e {
                    EntityType::Line(_) | EntityType::Arc(_) | EntityType::Text(_) | EntityType::Point(_) => primitive(g, e, st),
                    // Musterschraffur: Musterlinien innerhalb des Randes; zu dichte Muster nur als Rand.
                    EntityType::Hatch(h) => {
                        let mirror = h.normal.z < 0.0;
                        let rings: Vec<Vec<P>> = h.paths.iter().map(boundary).filter(|r| r.len() > 2).collect();
                        match hatch_lines(&rings, &h.pattern.lines) {
                            Some(lines) => lines.into_iter().for_each(|(a, b)| {
                                let m = |p: P| if mirror { (-p.0, p.1) } else { p };
                                g.poly(st.0, None, vec![m(a), m(b)]);
                            }),
                            None => e.flatten().iter().for_each(|s| primitive(g, s, (st.0, None))),
                        }
                    }
                    _ => {
                        for sub in e.flatten() {
                            // Ellipsen werden erst zu Splines, die noch einmal zerlegt werden.
                            match sub {
                                EntityType::Spline(_) => sub.flatten().iter().for_each(|s| primitive(g, s, st)),
                                _ => primitive(g, &sub, st),
                            }
                        }
                    }
                }
            }
        }
    }

    /// Bilddatei suchen: gespeicherter Pfad, sonst derselbe Name neben der Zeichnung.
    /// Nur Formate, die resvg einbinden kann.
    fn find_image(&self, file: &str) -> Option<String> {
        let p = Path::new(file);
        let ext = p.extension()?.to_str()?.to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
            return None;
        }
        let cands = [Some(p.to_path_buf()), self.dir.as_ref().map(|d| d.join(p)), self.dir.as_ref().zip(p.file_name()).map(|(d, n)| d.join(n))];
        cands.into_iter().flatten().find(|c| c.is_file()).map(|c| c.to_string_lossy().into_owned())
    }
}

/// Linie, Bogen, Punkt oder Text übernehmen.
fn primitive(g: &mut Geo, e: &EntityType, (color, pattern): (u32, Option<usize>)) {
    match e {
        EntityType::Line(l) => g.poly(color, pattern, vec![(l.start.x, l.start.y), (l.end.x, l.end.y)]),
        EntityType::Arc(a) => {
            let mut span = a.end_angle - a.start_angle;
            while span <= 0.0 {
                span += std::f64::consts::TAU;
            }
            let n = ((span / (std::f64::consts::PI / 36.0)).ceil() as usize).clamp(2, 144);
            let pts = (0..=n).map(|k| a.point_at_angle_wcs(a.start_angle + span * k as f64 / n as f64)).map(|p| (p.x, p.y)).collect();
            g.poly(color, pattern, pts);
        }
        EntityType::Point(p) => g.include(p.location.x, p.location.y),
        EntityType::Text(t) => {
            let (at, anchor) = match t.horizontal_alignment {
                HAlign::Left => (t.insertion_point, "start"),
                HAlign::Right => (t.alignment_point.unwrap_or(t.insertion_point), "end"),
                _ => (t.alignment_point.unwrap_or(t.insertion_point), "middle"),
            };
            let at = if t.normal.z < 0.0 { Vector3::new(-at.x, at.y, at.z) } else { at };
            text(g, at, t.height, t.rotation, anchor, &t.value, color);
        }
        _ => {}
    }
}

fn text(g: &mut Geo, at: Vector3, height: f64, rotation: f64, anchor: &'static str, value: &str, color: u32) {
    let value = plain(value);
    if value.trim().is_empty() || !(height > 0.0) {
        return;
    }
    g.include(at.x, at.y);
    g.include(at.x, at.y + height);
    g.texts.push(Text { at: (at.x, at.y), height, rotation: rotation.to_degrees(), anchor, value, color });
}

/// Musterlinien einer Schraffur, beschnitten auf die Ränder (gerade/ungerade). Jede Musterlinie ist
/// eine Schar paralleler Linien durch `base_point + k · offset`, gestrichelt nach `dash_lengths`.
/// None, wenn das Muster leer ist oder zu dicht wäre (mehr als `MAX_HATCH` Striche).
fn hatch_lines(rings: &[Vec<P>], pattern: &[acadrust::entities::HatchPatternLine]) -> Option<Vec<(P, P)>> {
    const MAX_HATCH: usize = 100_000;
    let pts = rings.iter().flatten();
    let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for &(x, y) in pts {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y));
    }
    if pattern.is_empty() || !(hi.0 >= lo.0) {
        return None;
    }
    let corners = [lo, (hi.0, lo.1), hi, (lo.0, hi.1)];
    let mut out = Vec::new();
    for pl in pattern {
        let (d, n) = ((pl.angle.cos(), pl.angle.sin()), (-pl.angle.sin(), pl.angle.cos()));
        let b = (pl.base_point.x, pl.base_point.y);
        let (o, step) = ((pl.offset.x, pl.offset.y), n.0 * pl.offset.x + n.1 * pl.offset.y);
        if !(step.abs() > 1e-12) {
            return None;
        }
        let s: Vec<f64> = corners.iter().map(|c| (n.0 * (c.0 - b.0) + n.1 * (c.1 - b.1)) / step).collect();
        let (k0, k1) = (s.iter().copied().fold(f64::MAX, f64::min).floor() as i64, s.iter().copied().fold(f64::MIN, f64::max).ceil() as i64);
        // Rechenaufwand begrenzen: jede Linie wird mit jeder Randkante geschnitten.
        let edges: usize = rings.iter().map(Vec::len).sum();
        if (k1 - k0) as usize > MAX_HATCH || (k1 - k0) as usize * edges > 20_000_000 {
            return None;
        }
        let period: f64 = pl.dash_lengths.iter().map(|x| x.abs()).sum();
        for k in k0..=k1 {
            let org = (b.0 + o.0 * k as f64, b.1 + o.1 * k as f64);
            // Schnittpunkte der Geraden org + t·d mit allen Randkanten.
            let mut ts: Vec<f64> = Vec::new();
            for r in rings {
                for (i, &p) in r.iter().enumerate() {
                    let q = r[(i + 1) % r.len()];
                    let (sp, sq) = (n.0 * (p.0 - org.0) + n.1 * (p.1 - org.1), n.0 * (q.0 - org.0) + n.1 * (q.1 - org.1));
                    if (sp > 0.0) != (sq > 0.0) {
                        let x = (p.0 + (q.0 - p.0) * sp / (sp - sq), p.1 + (q.1 - p.1) * sp / (sp - sq));
                        ts.push(d.0 * (x.0 - org.0) + d.1 * (x.1 - org.1));
                    }
                }
            }
            ts.sort_by(f64::total_cmp);
            let at = |t: f64| (org.0 + d.0 * t, org.1 + d.1 * t);
            for w in ts.chunks_exact(2) {
                let (a, z) = (w[0], w[1]);
                if !(period > 1e-12) || pl.dash_lengths.iter().all(|x| *x >= 0.0) {
                    out.push((at(a), at(z)));
                } else {
                    // Striche im Takt des Musters, Phase ab dem Ursprung der Linie.
                    let mut t = (a / period).floor() * period;
                    'dash: loop {
                        for &len in &pl.dash_lengths {
                            let e = t + len.abs().max(if len == 0.0 { period * 0.002 } else { 0.0 });
                            if len >= 0.0 && e > a && t < z {
                                out.push((at(t.max(a)), at(e.min(z))));
                            }
                            t = e;
                            if t >= z {
                                break 'dash;
                            }
                        }
                    }
                }
                if out.len() > MAX_HATCH {
                    return None;
                }
            }
        }
    }
    Some(out)
}

/// Linienzug nach Strichmuster zerlegen (+ Strich, − Lücke, 0 Punkt). Das Muster beginnt an jedem
/// Linienzug neu, wie in AutoCAD ohne fortlaufende Erzeugung.
fn dash(pts: &[P], pat: &[f64]) -> Vec<Vec<P>> {
    let total: f64 = pat.iter().map(|d| d.abs()).sum();
    let dot = total * 0.002;
    let mut out: Vec<Vec<P>> = Vec::new();
    let (mut k, mut left) = (0usize, pat[0].abs().max(if pat[0] == 0.0 { dot } else { 0.0 }));
    let mut on = pat[0] >= 0.0;
    let mut cur: Vec<P> = if on { vec![pts[0]] } else { Vec::new() };
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let seg = (b.0 - a.0).hypot(b.1 - a.1);
        let mut pos = 0.0;
        while seg - pos > left {
            pos += left;
            let t = pos / seg;
            let q = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            if on {
                cur.push(q);
                out.push(std::mem::take(&mut cur));
            } else {
                cur = vec![q];
            }
            k = (k + 1) % pat.len();
            on = pat[k] >= 0.0;
            left = if pat[k] == 0.0 { dot } else { pat[k].abs() };
            if out.len() > 200_000 {
                return vec![pts.to_vec()];
            }
        }
        left -= seg - pos;
        if on {
            cur.push(b);
        }
    }
    if on && cur.len() > 1 {
        out.push(cur);
    }
    out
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
        let g = &c.pages[0].geo;
        assert_eq!(c.page_names(), ["Modell"]);
        assert_eq!(g.texts.len(), 1);
        assert_eq!(g.texts[0].value, "A<B");
        let n: usize = g.paths.iter().map(|(_, l)| l.len()).sum();
        assert!(n >= 2, "Linie und Kreis erwartet, {n} Züge");
        let (w, h) = c.size(0);
        assert!((w - 1600.0).abs() < 1.0 && h > 300.0 && h < 1600.0, "{w} × {h}");
        let svg = c.svg(0, 800);
        assert!(svg.contains("A&lt;B"));
        let px = c.render(0, 400, (400.0 * h / w) as u32).unwrap();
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
    fn layout_viewport_shows_model() {
        let mut model = Geo::default();
        model.solid(0, vec![(1000.0, 1000.0), (2000.0, 2000.0)]);
        model.solid(0, vec![(1000.0, 2000.0), (2000.0, 1000.0)]);
        let mut paper = Geo::default();
        paper.viewports.push(Viewport { center: (50.0, 50.0), w: 80.0, h: 80.0, view_center: (1500.0, 1500.0), scale: 80.0 / 1000.0, twist: 0.0 });
        let page = |name: &str, geo, min, max| Page { name: name.into(), geo, min, max };
        let c = Cad { pages: vec![page("Modell", model, (1000.0, 1000.0), (2000.0, 2000.0)), page("A", paper, (0.0, 0.0), (100.0, 100.0))], version: String::new(), layers: 0 };
        let px = c.render(1, 200, 200).unwrap();
        let ink = px.chunks_exact(4).filter(|p| p[0] < 128).count();
        assert!(ink > 100, "Ansichtsfenster leer: {ink} Pixel\n{}", c.svg(1, 200));
    }

    #[test]
    fn hatch_pattern_clipped() {
        use acadrust::entities::HatchPatternLine;
        use acadrust::Vector2;
        // Quadrat 0..10, waagrechte Linien im Abstand 1, durchgezogen: 9 bis 11 Linien, alle innen.
        let sq = vec![vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]];
        let line = HatchPatternLine { angle: 0.0, base_point: Vector2::new(0.0, 0.5), offset: Vector2::new(0.0, 1.0), dash_lengths: vec![] };
        let l = hatch_lines(&sq, std::slice::from_ref(&line)).unwrap();
        assert_eq!(l.len(), 10);
        assert!(l.iter().all(|(a, b)| a.0.abs() < 1e-9 && (b.0 - 10.0).abs() < 1e-9));
        // Gestrichelt 2 / Lücke 1: je Linie 4 Striche (0–2, 3–5, 6–8, 9–10).
        let dashed = HatchPatternLine { dash_lengths: vec![2.0, -1.0], ..line };
        assert_eq!(hatch_lines(&sq, &[dashed]).unwrap().len(), 40);
    }

    #[test]
    fn raster_image_drawn() {
        // 1 × 1 Pixel rot, als Bild über die ganze Seite gestreckt.
        const PNG: [u8; 69] = [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0, 3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130];
        let dir = std::env::temp_dir().join(format!("afv-cad-i-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rot.png"), PNG).unwrap();
        let r = Reader { doc: &CadDocument::new(), dir: Some(dir.clone()), patterns: Vec::new(), pattern_ids: HashMap::new() };
        let href = r.find_image("C:/gibt/es/nicht/rot.png").expect("Bild neben der Zeichnung");
        let mut g = Geo::default();
        // 1 Pixel = 10 Einheiten, Ursprung unten links bei (0, 0).
        g.images.push(Image { href, w: 1.0, h: 1.0, m: [10.0, 0.0, 0.0, -10.0, 0.0, 10.0] });
        let c = Cad { pages: vec![Page { name: "Modell".into(), geo: g, min: (0.0, 0.0), max: (10.0, 10.0) }], version: String::new(), layers: 0 };
        let px = c.render(0, 50, 50).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        // BGRA: Mitte rot.
        let m = &px[(25 * 50 + 25) * 4..][..4];
        assert!(m[2] > 200 && m[0] < 50 && m[1] < 50, "{m:?}");
    }

    #[test]
    fn dashes() {
        // 10 lang, Muster 2 Strich / 1 Lücke: Striche 0–2, 3–5, 6–8, 9–10.
        let d = dash(&[(0.0, 0.0), (10.0, 0.0)], &[2.0, -1.0]);
        assert_eq!(d.len(), 4);
        assert!((d[1][0].0 - 3.0).abs() < 1e-9 && (d[1][1].0 - 5.0).abs() < 1e-9);
        assert!((d[3][1].0 - 10.0).abs() < 1e-9);
        // Über eine Ecke hinweg bleibt der Strich ein Linienzug.
        let d = dash(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)], &[3.0, -1.0]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].len(), 3);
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
