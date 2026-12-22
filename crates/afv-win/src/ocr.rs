//! Texterkennung (OCR) wie im Snipping Tool, mit der Texterkennung von Windows
//! (`Windows.Media.Ocr`, Sprachen des Benutzerprofils, keine Zusatzbibliothek).
//!
//! Läuft erst, wenn die Maus über einem Bild oder einer Seite ohne Text steht, in einem eigenen
//! Thread: Öffnen und Anzeigen werden dadurch nicht langsamer. Das Ergebnis ist eine Textebene
//! wie bei PDF-Text, Markieren und Kopieren funktionieren also gleich.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

use afv_core::select::TextLayer;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

use crate::decode::{DocId, Output, Sink};

/// Längste Kante der Pixel für die Erkennung (Grenze von Windows, falls nicht anders gemeldet).
pub const OCR_PX: u32 = 2600;

struct Job {
    sink: Sink,
    doc: DocId,
    /// Seite für die Textebene; `None` = Ausschnitt erkennen und den Text kopieren.
    page: Option<usize>,
    w: u32,
    h: u32,
    bgra: Vec<u8>,
    unit_w: f32,
}

/// Erkennung im Hintergrund; liefert `Output::Layer` (leer, wenn nichts erkannt wurde oder
/// Windows keine Texterkennung für die Sprache hat). `unit_w`: Seitenbreite in den Einheiten der
/// Textebene. Ein einziger Thread arbeitet die Aufträge nacheinander ab (Speicher und CPU bleiben
/// begrenzt, auch wenn die Maus über viele Seiten fährt); er entsteht erst beim ersten Auftrag.
pub fn spawn(sink: Sink, doc: DocId, page: usize, w: u32, h: u32, bgra: Vec<u8>, unit_w: f32) {
    queue(Job { sink, doc, page: Some(page), w, h, bgra, unit_w });
}

/// Ausschnitt (Rahmen) erkennen; liefert den Text als `Output::CopyText` (leer = nichts erkannt).
pub fn spawn_copy(sink: Sink, doc: DocId, w: u32, h: u32, bgra: Vec<u8>) {
    queue(Job { sink, doc, page: None, w, h, bgra, unit_w: w as f32 });
}

fn queue(job: Job) {
    static QUEUE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let q = QUEUE.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let _ = std::thread::Builder::new().name("ocr".into()).spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let engine = OcrEngine::TryCreateFromUserProfileLanguages().ok();
            for j in rx {
                let strict = j.page.is_some();
                let layer = engine.as_ref().and_then(|e| recognize(e, j.w, j.h, &j.bgra, j.unit_w, strict).ok()).unwrap_or_default();
                match j.page {
                    Some(page) => j.sink.send(Output::Layer { doc: j.doc, page, layer }),
                    None => j.sink.send(Output::CopyText { doc: j.doc, text: layer.text(0, usize::MAX).trim().to_string() }),
                }
            }
        });
        Mutex::new(tx)
    });
    if let Ok(tx) = q.lock() {
        let _ = tx.send(job);
    }
}

/// `strict`: Bruchstücke ohne echtes Wort verwerfen (ganze Fotos); ein gezogener Rahmen zeigt
/// dagegen gewollt auf Text und nimmt auch kurze Wörter.
fn recognize(engine: &OcrEngine, w: u32, h: u32, bgra: &[u8], unit_w: f32, strict: bool) -> windows::core::Result<TextLayer> {
    let max = OcrEngine::MaxImageDimension().unwrap_or(OCR_PX).max(1);
    let (w, h, px) = shrink(w, h, bgra, max);
    // Kleine Bilder (Bildschirmausschnitte) größer: kleine Schrift wird sonst schlecht erkannt.
    let (w, h, px) = if w.max(h) < 1200 && w.max(h) * 2 <= max { double(w, h, &px) } else { (w, h, px) };
    let (w, h, px) = if w.max(h) < 600 && w.max(h) * 2 <= max { double(w, h, &px) } else { (w, h, px) };
    let writer = DataWriter::new()?;
    writer.WriteBytes(&px)?;
    let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        w as i32,
        h as i32,
        BitmapAlphaMode::Premultiplied,
    )?;
    let result = engine.RecognizeAsync(&bmp)?.join()?;
    let k = unit_w / w as f32;
    let mut layer = TextLayer::default();
    // Fotos ohne Schrift liefern oft Bruchstücke wie „(4/1/0“: ohne ein echtes Wort gilt das als kein Text.
    let mut words = Vec::new();
    for line in result.Lines()? {
        for word in line.Words()? {
            words.push(word.Text()?.to_string_lossy());
        }
    }
    if strict && !plausible(&words) || !strict && !words.iter().any(|w| w.chars().filter(|c| c.is_alphanumeric()).count() >= 2) {
        return Ok(layer);
    }
    for line in result.Lines()? {
        let mut prev: Option<[f32; 4]> = None;
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            let b = [r.X * k, r.Y * k, r.Width * k, r.Height * k];
            // Wortabstand mit Lage, damit die Markierung zwischen den Wörtern durchgeht.
            if let Some(p) = prev {
                let gap = b[0] - (p[0] + p[2]);
                layer.push(' ', if gap > 0.0 { [p[0] + p[2], b[1].min(p[1]), gap, b[3].max(p[3])] } else { [0.0; 4] });
            }
            let chars: Vec<char> = word.Text()?.to_string_lossy().chars().collect();
            let cw = b[2] / chars.len().max(1) as f32;
            for (i, c) in chars.into_iter().enumerate() {
                layer.push(c, [b[0] + cw * i as f32, b[1], cw, b[3]]);
            }
            prev = Some(b);
        }
        layer.push('\n', [0.0; 4]);
    }
    Ok(layer)
}

/// Erkannter Text ist glaubhaft, wenn mindestens ein Wort drei Buchstaben in Folge hat oder es
/// mehrere Zahlen mit mindestens drei Ziffern gibt (Rechnungen, Tabellen).
fn plausible(words: &[String]) -> bool {
    let run = |w: &str, f: fn(char) -> bool| {
        let (mut best, mut cur) = (0, 0);
        for c in w.chars() {
            cur = if f(c) { cur + 1 } else { 0 };
            best = cur.max(best);
        }
        best
    };
    words.iter().any(|w| run(w, char::is_alphabetic) >= 3) || words.iter().filter(|w| run(w, |c| c.is_ascii_digit()) >= 3).count() >= 2
}

/// Pixel verdoppeln (jede Kante × 2).
fn double(w: u32, h: u32, px: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut out = Vec::with_capacity(px.len() * 4);
    for row in px.chunks_exact(w as usize * 4) {
        let mut wide = Vec::with_capacity(row.len() * 2);
        for p in row.chunks_exact(4) {
            wide.extend_from_slice(p);
            wide.extend_from_slice(p);
        }
        out.extend_from_slice(&wide);
        out.extend_from_slice(&wide);
    }
    (w * 2, h * 2, out)
}

/// Auf höchstens `max` Pixel längste Kante verkleinern (Mittel über ganzzahlige Blöcke).
fn shrink(w: u32, h: u32, px: &[u8], max: u32) -> (u32, u32, Vec<u8>) {
    let f = w.max(h).div_ceil(max).max(1);
    if f == 1 {
        return (w, h, px.to_vec());
    }
    let (nw, nh) = ((w / f).max(1), (h / f).max(1));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            for dy in 0..f {
                let row = ((y * f + dy) * w + x * f) as usize * 4;
                for dx in 0..f as usize {
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += px[row + dx * 4 + c] as u32;
                    }
                }
            }
            out.extend(sum.map(|s| (s / (f * f)) as u8));
        }
    }
    (nw, nh, out)
}

#[cfg(test)]
mod tests {
    use super::{double, plausible, shrink};

    #[test]
    fn rejects_photo_noise() {
        let v = |s: &[&str]| s.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert!(!plausible(&v(&["(4/1/0"])));
        assert!(!plausible(&v(&["4711"])));
        assert!(plausible(&v(&["Rechnung", "4711"])));
        assert!(plausible(&v(&["1410/4", "2026"])));
    }

    #[test]
    fn double_repeats_pixels() {
        let (w, h, out) = double(1, 1, &[1, 2, 3, 4]);
        assert_eq!((w, h), (2, 2));
        assert_eq!(out, [1, 2, 3, 4].repeat(4));
    }

    #[test]
    fn shrink_averages_blocks() {
        // 4×2 Pixel, Faktor 2 → 2×1; Kanal 0 mittelt 0,2,8,10 bzw. 4,6,12,14.
        let px: Vec<u8> = (0..8u8).flat_map(|i| [i * 2, 0, 0, 255]).collect();
        let (w, h, out) = shrink(4, 2, &px, 2);
        assert_eq!((w, h), (2, 1));
        assert_eq!(out, vec![5, 0, 0, 255, 9, 0, 0, 255]);
    }
}
