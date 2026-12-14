//! Dateisymbole für zugeordnete Typen: ein Blatt mit Eselsohr in der Farbe der Typgruppe, darauf
//! die Endung („PDF“). Gezeichnet bei der Installation (Direct2D auf WIC-Bitmaps) und als ICO mit
//! PNG-Bildern in mehreren Größen abgelegt. Bilder und Videos behalten im Explorer ihre
//! Miniaturansicht; das Symbol erscheint dort nur in kleinen Ansichten.

use std::path::Path;

use afv_core::formats::{Group, kind_of};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, STREAM_SEEK_SET};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::w;
use windows_numerics::Vector2;

/// Größen im ICO (Explorer-Ansichten bei 100–200 % Skalierung).
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 96, 256];

/// Füllung und Eselsohr je Typgruppe (0xRRGGBB). Die Schrift ist
/// immer Navy; auf allen Füllungen mindestens 6:1 Kontrast.
fn colors(g: Group) -> (u32, u32) {
    match g {
        Group::Photo => (0xff9a3c, 0xffc794),
        Group::Vector => (0xffd23f, 0xffe695),
        Group::Pdf => (0xff6f91, 0xffb0c2),
        Group::Text => (0x22c3e6, 0x85def1),
        Group::Markdown => (0x3ddc84, 0x94ecbb),
        Group::Archive => (0xc69cf4, 0xe0c9f9),
        Group::Office => (0x9a86ff, 0xc7bcff),
        Group::Video => (0xf266c8, 0xf8abe1),
        Group::Audio => (0x5b9dff, 0xa5c9ff),
        Group::Model => (0xa8e05a, 0xcfeea4),
    }
}

/// Schrift, Zeile bei 16 px und Kontur (--afv-on-accent).
const NAVY: u32 = 0x0d1430;

fn d2d(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let c = |s: u32| ((rgb >> s) & 0xff) as f32 / 255.0;
    D2D1_COLOR_F { r: c(16), g: c(8), b: c(0), a }
}

fn err(e: windows::core::Error) -> String {
    e.message().to_string()
}

struct Painter {
    factory: ID2D1Factory,
    wic: IWICImagingFactory,
    dw: IDWriteFactory,
    /// „Segoe UI Variable Display“, wenn installiert (Windows 11), sonst „Segoe UI“.
    font: windows::core::HSTRING,
}

impl Painter {
    fn new() -> Result<Painter, String> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).map_err(err)?;
            let variable = windows::core::HSTRING::from("Segoe UI Variable Display");
            let mut fonts = None;
            let (mut index, mut exists) = (0u32, windows::core::BOOL(0));
            let has = dw.GetSystemFontCollection(&mut fonts, false).is_ok()
                && fonts.is_some_and(|f| f.FindFamilyName(&variable, &mut index, &mut exists).is_ok() && exists.as_bool());
            Ok(Painter {
                factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).map_err(err)?,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(err)?,
                dw,
                font: if has { variable } else { windows::core::HSTRING::from("Segoe UI") },
            })
        }
    }

    /// Endung als Textlayout, um `mid` zentriert, Grundlinie auf ganzem Pixel; Rückgabe: Layout und
    /// y des Layout-Ursprungs. None: zu klein (unter 24 px, oder bei 24–31 px passen die höchstens
    /// drei Zeichen in Fett mit 7 px Versalhöhe nicht ins Blatt).
    fn label(&self, label: &str, size: u32, width: f32, mid: f32) -> Result<Option<(IDWriteTextLayout, f32)>, String> {
        // Versalhöhe von Segoe UI: 0,70 em.
        const CAP: f32 = 0.70;
        if size < 24 {
            return Ok(None);
        }
        let small = size < 32;
        let label: String = if small { label.chars().take(3).collect() } else { label.to_string() };
        let text: Vec<u16> = label.encode_utf16().collect();
        let room = width * 0.88;
        let (weight, mut pt) = if small { (DWRITE_FONT_WEIGHT_BOLD, 7.0 / CAP) } else { (DWRITE_FONT_WEIGHT_SEMI_BOLD, size as f32 * 0.30) };
        unsafe {
            loop {
                let fmt = self
                    .dw
                    .CreateTextFormat(&self.font, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, pt, w!("de-at"))
                    .map_err(err)?;
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let l = self.dw.CreateTextLayout(&text, &fmt, width, size as f32).map_err(err)?;
                let mut m = DWRITE_TEXT_METRICS::default();
                l.GetMetrics(&mut m).map_err(err)?;
                if m.width > room && small {
                    return Ok(None);
                }
                if m.width <= room || pt <= 5.0 {
                    let _ = l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                    let mut line = [DWRITE_LINE_METRICS::default()];
                    let mut n = 0;
                    l.GetLineMetrics(Some(&mut line), &mut n).map_err(err)?;
                    // Versalien um `mid` zentriert, Grundlinie auf ganzem Pixel.
                    let base = (mid + pt * CAP / 2.0).round();
                    return Ok(Some((l, base - line[0].baseline)));
                }
                pt = (pt * room / m.width).floor().max(5.0).min(pt - 0.5);
            }
        }
    }

    /// Ein Symbol in einer Größe, als PNG.
    fn png(&self, label: &str, (fill, fold_color): (u32, u32), size: u32) -> Result<Vec<u8>, String> {
        unsafe {
            let bmp = self.wic.CreateBitmap(size, size, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).map_err(err)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let rt = self.factory.CreateWicBitmapRenderTarget(&bmp, &props).map_err(err)?;
            let s = size as f32;
            // Blatt auf ganze Pixel; bei kleinen Größen breiter, damit die Farbe trägt.
            let px = |v: f32| v.round();
            let (x0, x1) = if size < 32 { (px(s * 0.12), px(s * 0.88)) } else { (px(s * 0.16), px(s * 0.84)) };
            let (y0, y1) = (px(s * 0.04), px(s * 0.96));
            let f = px((x1 - x0) * 0.32);
            // Ecken rund (8 % der Kante, mindestens 1 px), das Eselsohr bleibt eckig.
            let r = (s * 0.08).max(1.0);
            let v = |x: f32, y: f32| Vector2 { x, y };
            let arc = |x: f32, y: f32| D2D1_ARC_SEGMENT {
                point: v(x, y),
                size: D2D_SIZE_F { width: r, height: r },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            };
            let page = self.factory.CreatePathGeometry().map_err(err)?;
            let sink = page.Open().map_err(err)?;
            sink.BeginFigure(v(x0 + r, y0), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&[v(x1 - f, y0), v(x1, y0 + f), v(x1, y1 - r)]);
            sink.AddArc(&arc(x1 - r, y1));
            sink.AddLine(v(x0 + r, y1));
            sink.AddArc(&arc(x0, y1 - r));
            sink.AddLine(v(x0, y0 + r));
            sink.AddArc(&arc(x0 + r, y0));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().map_err(err)?;
            let fold = self.factory.CreatePathGeometry().map_err(err)?;
            let sink = fold.Open().map_err(err)?;
            sink.BeginFigure(v(x1 - f, y0), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&[v(x1 - f, y0 + f), v(x1, y0 + f)]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().map_err(err)?;

            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F::default()));
            let brush = rt.CreateSolidColorBrush(&d2d(fill, 1.0), None).map_err(err)?;
            rt.FillGeometry(&page, &brush, None);
            brush.SetColor(&d2d(fold_color, 1.0));
            rt.FillGeometry(&fold, &brush, None);
            // Ab 48 px eine feine Kontur, damit helle Blätter auf weißem Grund nicht verschwimmen.
            if size >= 48 {
                brush.SetColor(&d2d(NAVY, 0.25));
                rt.DrawGeometry(&page, &brush, 1.0, None);
            }
            brush.SetColor(&d2d(NAVY, 1.0));
            // Unteres Drittel des Blatts.
            let mid = y1 - (y1 - y0) * 0.30;
            if let Some((layout, baseline)) = self.label(label, size, x1 - x0, mid)? {
                rt.DrawTextLayout(v(x0, baseline), &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            } else {
                // Zu klein für lesbare Schrift: eine kräftige Zeile.
                let w = px((x1 - x0) * 0.6);
                let x = px(x0 + ((x1 - x0) - w) / 2.0);
                rt.FillRectangle(&D2D_RECT_F { left: x, top: px(mid) - 1.0, right: x + w, bottom: px(mid) + 1.0 }, &brush);
            }
            rt.EndDraw(None, None).map_err(err)?;

            let stream = SHCreateMemStream(None).ok_or("Speicherstrom")?;
            let enc = self.wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(err)?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(err)?;
            let mut frame = None;
            enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).map_err(err)?;
            let frame = frame.ok_or("PNG-Bild")?;
            frame.Initialize(None).map_err(err)?;
            frame.WriteSource(&bmp, std::ptr::null()).map_err(err)?;
            frame.Commit().map_err(err)?;
            enc.Commit().map_err(err)?;
            let mut end = 0u64;
            stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_END, Some(&mut end)).map_err(err)?;
            stream.Seek(0, STREAM_SEEK_SET, None).map_err(err)?;
            let mut out = vec![0u8; end as usize];
            let mut read = 0u32;
            stream.Read(out.as_mut_ptr().cast(), end as u32, Some(&mut read)).ok().map_err(err)?;
            out.truncate(read as usize);
            Ok(out)
        }
    }

    /// ICO-Datei mit PNG-Bildern in allen Größen.
    fn ico(&self, ext: &str) -> Result<Vec<u8>, String> {
        let group = kind_of(Path::new(&format!("a.{ext}"))).ok_or("unbekannte Endung")?.group();
        let label = ext.to_ascii_uppercase();
        let images: Vec<Vec<u8>> = SIZES.iter().map(|&s| self.png(&label, colors(group), s)).collect::<Result<_, _>>()?;
        let mut out = Vec::new();
        out.extend_from_slice(&[0, 0, 1, 0]);
        out.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * SIZES.len() as u32;
        for (&s, img) in SIZES.iter().zip(&images) {
            let dim = if s >= 256 { 0 } else { s as u8 };
            out.extend_from_slice(&[dim, dim, 0, 0]);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&32u16.to_le_bytes());
            out.extend_from_slice(&(img.len() as u32).to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += img.len() as u32;
        }
        images.iter().for_each(|i| out.extend_from_slice(i));
        Ok(out)
    }
}

/// Symbole für alle Endungen in `dir` schreiben.
pub fn write_all(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let p = Painter::new()?;
    for ext in afv_core::formats::all_extensions() {
        std::fs::write(dir.join(format!("{ext}.ico")), p.ico(ext)?).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Symbol für eine Endung schreiben.
pub fn write_one(dir: &Path, ext: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{ext}.ico")), Painter::new()?.ico(ext)?).map_err(|e| e.to_string())
}
