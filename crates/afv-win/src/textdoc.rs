//! Text als Seiten: DirectWrite misst und zeichnet die Absätze aus `afv_core::text`
//! in eine WIC-Bitmap (CPU, im Dokument-Thread). So läuft Text durch dieselbe
//! Seitenpipeline wie PDF: grob zuerst, scharf beim Zoomen.

use std::collections::HashMap;

use afv_core::select::TextLayer;
use afv_core::text::{Colorizer, Font, INK, Para, RichText};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::core::{Interface, Result, w};

/// Rand um den Text in DIP.
const MARGIN: f32 = 40.0;
/// Seitenhöhe in DIP (Seiten sind nur Rendereinheiten, die Lücke zwischen ihnen ist schmal).
const PAGE_H: f32 = 1200.0;
/// Punkt je DIP (Seitengrößen gehen in Punkt an die Ansicht).
const PT: f32 = 0.75;
/// Satzbreite für Markdown in DIP.
const MD_WIDTH: f32 = 820.0;

struct Page {
    /// Absätze `first..last` mit ihrer y-Lage auf der Seite.
    first: usize,
    tops: Vec<f32>,
    height: f32,
}

pub struct TextDoc {
    paras: Vec<Para>,
    colors: Option<Colorizer>,
    wrap: bool,
    pages: Vec<Page>,
    /// Seitenbreite in DIP.
    width: f32,
    dw: IDWriteFactory,
    d2d: ID2D1Factory,
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

impl TextDoc {
    pub fn new(rich: RichText) -> Result<TextDoc> {
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let d2d: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let mut doc = TextDoc { paras: rich.paras, colors: rich.colors, wrap: rich.wrap, pages: Vec::new(), width: MD_WIDTH, dw, d2d };
        doc.paginate()?;
        Ok(doc)
    }

    fn format(&self, font: Font, size: f32) -> Result<IDWriteTextFormat> {
        let family = match font {
            Font::Mono => w!("Consolas"),
            Font::Sans => w!("Segoe UI"),
        };
        unsafe {
            let f = self.dw.CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("de-at"),
            )?;
            f.SetWordWrapping(if self.wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            Ok(f)
        }
    }

    /// Absatz als Layout mit allen Läufen; `brushes` liefert die Farbe je Lauf (nur beim Zeichnen).
    fn layout(
        &self,
        p: &Para,
        formats: &mut HashMap<(bool, u32), IDWriteTextFormat>,
        mut brush: Option<&mut dyn FnMut(u32) -> Option<windows::core::IUnknown>>,
    ) -> Result<IDWriteTextLayout> {
        let key = (p.font == Font::Mono, p.size.to_bits());
        let fmt = match formats.get(&key) {
            Some(f) => f.clone(),
            None => {
                let f = self.format(p.font, p.size)?;
                formats.insert(key, f.clone());
                f
            }
        };
        let text = utf16(&p.text);
        let max_w = (self.width - 2.0 * MARGIN - p.indent).max(40.0);
        let layout = unsafe { self.dw.CreateTextLayout(&text, &fmt, max_w, f32::MAX)? };
        // Byte-Grenzen in UTF-16-Positionen umrechnen.
        let mut map = Vec::with_capacity(p.text.len() + 1);
        let mut u = 0u32;
        for (i, c) in p.text.char_indices() {
            map.resize(i + 1, u);
            u += c.len_utf16() as u32;
        }
        map.resize(p.text.len() + 1, u);
        for s in &p.spans {
            let range = DWRITE_TEXT_RANGE { startPosition: map[s.start], length: map[s.end] - map[s.start] };
            unsafe {
                if s.bold {
                    layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range)?;
                }
                if s.italic {
                    layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range)?;
                }
                if s.mono && p.font != Font::Mono {
                    layout.SetFontFamilyName(w!("Consolas"), range)?;
                    layout.SetFontSize(p.size * 0.92, range)?;
                }
                if let Some(effect) = brush.as_mut().and_then(|b| b(s.color)) {
                    layout.SetDrawingEffect(&effect, range)?;
                }
            }
        }
        Ok(layout)
    }

    /// Absätze messen und auf Seiten verteilen.
    fn paginate(&mut self) -> Result<()> {
        let mut formats = HashMap::new();
        let heights: Vec<f32> = if self.wrap {
            self.paras
                .iter()
                .map(|p| {
                    if p.rule {
                        return Ok(p.space_before + 9.0);
                    }
                    let l = self.layout(p, &mut formats, None)?;
                    let mut m = DWRITE_TEXT_METRICS::default();
                    unsafe { l.GetMetrics(&mut m)? };
                    Ok(p.space_before + m.height)
                })
                .collect::<Result<_>>()?
        } else {
            // Code: gleiche Zeilenhöhe überall, Breite aus der längsten Zeile (Festbreitenschrift).
            let Some(first) = self.paras.first() else {
                self.pages.push(Page { first: 0, tops: Vec::new(), height: 2.0 * MARGIN });
                self.width = MD_WIDTH;
                return Ok(());
            };
            let probe = Para { text: "M".repeat(100), spans: Vec::new(), ..first.clone() };
            // Endliche Probebreite: DirectWrite rechnet mit der Breite weiter.
            self.width = 100_000.0;
            let l = self.layout(&probe, &mut formats, None)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            unsafe { l.GetMetrics(&mut m)? };
            let advance = m.width / 100.0;
            let cols = self.paras.iter().map(|p| p.text.chars().count()).max().unwrap_or(0);
            self.width = (cols as f32 * advance + 2.0 * MARGIN + 8.0).max(480.0);
            vec![m.height; self.paras.len()]
        };
        let mut page = Page { first: 0, tops: Vec::new(), height: 0.0 };
        let mut y = MARGIN;
        for (i, h) in heights.iter().enumerate() {
            if y + h > PAGE_H - MARGIN && !page.tops.is_empty() {
                page.height = PAGE_H.max(y + MARGIN);
                self.pages.push(std::mem::replace(&mut page, Page { first: i, tops: Vec::new(), height: 0.0 }));
                y = MARGIN;
            }
            page.tops.push(y);
            y += h;
        }
        page.height = (y + MARGIN).max(2.0 * MARGIN);
        self.pages.push(page);
        Ok(())
    }

    /// Seitengrößen in Punkt (1 DIP = 0,75 pt), wie bei PDF.
    pub fn sizes(&self) -> Vec<(f32, f32)> {
        self.pages.iter().map(|p| (self.width * PT, p.height * PT)).collect()
    }

    pub fn lines(&self) -> usize {
        self.paras.len()
    }

    /// Textebene einer Seite zum Markieren: Kasten je Zeichen in Punkt, nach jedem Absatz ein
    /// Zeilenwechsel ohne Lage. Nur auf Anfrage (Maus über der Seite), nicht beim Öffnen.
    pub fn text_layer(&self, page: usize) -> Result<TextLayer> {
        let mut out = TextLayer::default();
        let Some(pg) = self.pages.get(page) else { return Ok(out) };
        let mut formats = HashMap::new();
        for (k, p) in self.paras[pg.first..pg.first + pg.tops.len()].iter().enumerate() {
            if !p.rule {
                let layout = self.layout(p, &mut formats, None)?;
                let (x0, y0) = (MARGIN + p.indent, pg.tops[k] + p.space_before);
                let mut u = 0u32;
                for c in p.text.chars() {
                    let (mut x, mut y) = (0.0, 0.0);
                    let mut m = DWRITE_HIT_TEST_METRICS::default();
                    unsafe { layout.HitTestTextPosition(u, false, &mut x, &mut y, &mut m)? };
                    out.push(c, [(x0 + m.left) * PT, (y0 + m.top) * PT, m.width * PT, m.height * PT]);
                    u += c.len_utf16() as u32;
                }
            }
            out.push('\n', [0.0; 4]);
        }
        Ok(out)
    }

    /// Seite als BGRA (vormultipliziert) in `w`×`h` Pixeln.
    pub fn render(&mut self, wic: &IWICImagingFactory, page: usize, w: u32, h: u32) -> Result<Vec<u8>> {
        let Some(pg) = self.pages.get(page) else { return Err(windows::Win32::Foundation::E_INVALIDARG.into()) };
        // Syntaxfarben bis zum Ende dieser Seite nachholen.
        let upto = pg.first + pg.tops.len();
        if let Some(c) = &mut self.colors {
            c.color(&mut self.paras, upto);
        }
        let pg = &self.pages[page];
        let scale = w as f32 / self.width;
        unsafe {
            let bmp = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let rt = self.d2d.CreateWicBitmapRenderTarget(&bmp, &props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let color = |c: u32| D2D1_COLOR_F {
                r: ((c >> 16) & 0xFF) as f32 / 255.0,
                g: ((c >> 8) & 0xFF) as f32 / 255.0,
                b: (c & 0xFF) as f32 / 255.0,
                a: 1.0,
            };
            let ink = rt.CreateSolidColorBrush(&color(INK), None)?;
            let mut brushes: HashMap<u32, windows::core::IUnknown> = HashMap::new();
            let mut formats = HashMap::new();
            rt.BeginDraw();
            rt.Clear(Some(&color(0xFFFFFF)));
            rt.SetTransform(&windows_numerics::Matrix3x2 { m11: scale, m22: scale, ..Default::default() });
            let n = pg.tops.len();
            for (k, p) in self.paras[pg.first..pg.first + n].iter().enumerate() {
                let y = pg.tops[k] + p.space_before;
                let x = MARGIN + p.indent;
                if p.rule {
                    let fill = rt.CreateSolidColorBrush(&color(0xd0d7de), None)?;
                    let r = D2D_RECT_F { left: MARGIN, top: y + 4.0, right: self.width - MARGIN, bottom: y + 5.5 };
                    let _ = rt.FillRectangle(&r, &fill);
                    continue;
                }
                let mut make = |c: u32| -> Option<windows::core::IUnknown> {
                    if let Some(b) = brushes.get(&c) {
                        return Some(b.clone());
                    }
                    let b: windows::core::IUnknown = rt.CreateSolidColorBrush(&color(c), None).ok()?.cast().ok()?;
                    brushes.insert(c, b.clone());
                    Some(b)
                };
                let layout = self.layout(p, &mut formats, Some(&mut make))?;
                if let Some(bg) = p.fill {
                    let next = pg.tops.get(k + 1).copied().unwrap_or(pg.height - MARGIN);
                    let fill = rt.CreateSolidColorBrush(&color(bg), None)?;
                    let r = D2D_RECT_F { left: x - 8.0, top: pg.tops[k], right: self.width - MARGIN, bottom: next };
                    let _ = rt.FillRectangle(&r, &fill);
                }
                let _ = rt.DrawTextLayout(windows_numerics::Vector2 { x, y }, &layout, &ink, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            rt.EndDraw(None, None)?;
            let mut buf = vec![0u8; (w * h * 4) as usize];
            bmp.CopyPixels(std::ptr::null(), w * 4, &mut buf)?;
            Ok(buf)
        }
    }
}

/// Code gliedern (JSON, gepresstes XML einrücken): Einstellung im Menü, ohne Eintrag an.
pub const STRUCTURE_SETTING: &str = "CodeStructure";

/// Nur so viel lesen, wie angezeigt wird (große Logdateien nicht ganz in den Speicher).
pub fn read(path: &std::path::Path) -> std::result::Result<Vec<u8>, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(afv_core::text::MAX_BYTES as u64).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Text- oder Markdown-Datei lesen und aufbereiten.
pub fn load(path: &std::path::Path, markdown: bool) -> std::result::Result<TextDoc, String> {
    let bytes = read(path)?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("txt").to_ascii_lowercase();
    // Binärdaten mit Textendung (z. B. verschlüsselte .cfg-Sicherungen): Hexansicht statt Zeichensalat.
    let rich = if !markdown && afv_core::text::is_binary(&bytes) {
        let total = std::fs::metadata(path).map_or(bytes.len() as u64, |m| m.len());
        afv_core::text::hexdump(&bytes, total)
    } else {
        let text = afv_core::text::decode(&bytes);
        let calendar = matches!(ext.as_str(), "ics" | "ical" | "ifb").then(|| afv_core::ics::render(&text, crate::app::utc_to_local)).flatten();
        match calendar {
            Some(c) => c,
            None if markdown => afv_core::text::markdown(&text),
            None => afv_core::text::code(&text, &ext, crate::setup::setting_dword(STRUCTURE_SETTING) != Some(0)),
        }
    };
    TextDoc::new(rich).map_err(|e| e.message().to_string())
}
