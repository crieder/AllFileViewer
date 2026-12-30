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
    /// Bruchstücke ohne echtes Wort verwerfen (siehe `recognize`).
    strict: bool,
    done: Box<dyn FnOnce(TextLayer) + Send>,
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
    let done = Box::new(move |layer| sink.send(Output::Layer { doc, page, layer }));
    queue(Job { strict: true, done, w, h, bgra, unit_w });
}

/// Ausschnitt (Rahmen) erkennen; liefert den Text als `Output::CopyText` (leer = nichts erkannt).
pub fn spawn_copy(sink: Sink, doc: DocId, w: u32, h: u32, bgra: Vec<u8>) {
    let done = Box::new(move |l: TextLayer| sink.send(Output::CopyText { doc, text: l.text(0, usize::MAX).trim().to_string() }));
    queue(Job { strict: false, done, w, h, bgra, unit_w: w as f32 });
}

/// Text einer gerenderten Seite an `done` geben.
pub fn read(w: u32, h: u32, bgra: Vec<u8>, done: impl FnOnce(String) + Send + 'static) {
    let done = Box::new(move |l: TextLayer| done(l.text(0, usize::MAX)));
    queue(Job { strict: true, done, w, h, bgra, unit_w: w as f32 });
}

/// Hat Windows eine Texterkennung für die Sprachen des Benutzers?
pub fn available() -> bool {
    OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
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
                let layer = engine.as_ref().and_then(|e| recognize(e, j.w, j.h, &j.bgra, j.unit_w, j.strict).ok()).unwrap_or_default();
                (j.done)(layer);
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
            let chars: Vec<char> = word.Text()?.to_string_lossy().chars().collect();
            // Windows liefert nur den Kasten des Worts, oft um einige Pixel versetzt: an der Schrift
            // im Bild ausrichten und die Zeichen einzeln abgrenzen.
            let (g, edges) = glyphs(&px, w, h, [r.X, r.Y, r.Width, r.Height], &chars);
            let b = g.map(|v| v * k);
            // Wortabstand mit Lage, damit die Markierung zwischen den Wörtern durchgeht.
            if let Some(p) = prev {
                let gap = b[0] - (p[0] + p[2]);
                layer.push(' ', if gap > 0.0 { [p[0] + p[2], b[1].min(p[1]), gap, b[3].max(p[3])] } else { [0.0; 4] });
            }
            for (c, e) in chars.into_iter().zip(edges.windows(2)) {
                layer.push(c, [e[0] * k, b[1], (e[1] - e[0]) * k, b[3]]);
            }
            prev = Some(b);
        }
        layer.push('\n', [0.0; 4]);
    }
    Ok(layer)
}

/// Kasten eines Worts `[x, y, b, h]` an die Schrift im Bild anpassen; dazu die Grenzen seiner Zeichen
/// (eine mehr als Zeichen). Stehen die Zeichen frei, gelten die Lücken im Bild, sonst übliche Breiten.
fn glyphs(px: &[u8], w: u32, h: u32, r: [f32; 4], chars: &[char]) -> ([f32; 4], Vec<f32>) {
    let mut cell = r;
    let runs = ink_runs(px, w, h, r);
    if let (Some(first), Some(last)) = (runs.first(), runs.last()) {
        cell[0] = first.0 as f32;
        cell[2] = (last.1 - first.0) as f32;
    }
    let mut edges = vec![cell[0]];
    if runs.len() == chars.len() {
        edges.extend(runs.windows(2).map(|p| (p[0].1 + p[1].0) as f32 / 2.0));
        edges.push(cell[0] + cell[2]);
    } else {
        let width = |c: &char| match c {
            'i' | 'l' | 'j' | 'I' | '|' | '!' | '.' | ',' | ':' | ';' | '\'' => 0.5,
            't' | 'f' | 'r' | '(' | ')' | '[' | ']' | '-' | '/' => 0.65,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 1.55,
            c if c.is_uppercase() => 1.25,
            _ => 1.0,
        };
        let total: f32 = chars.iter().map(width).sum();
        let mut x = 0.0;
        for c in chars {
            x += width(c);
            edges.push(cell[0] + cell[2] * x / total);
        }
    }
    (cell, edges)
}

/// Spalten mit Schrift als zusammenhängende Stücke (Anfang, Ende) im Kasten `r` und knapp daneben.
/// Schrift ist die seltenere der beiden Helligkeiten; ohne klaren Kontrast leer.
fn ink_runs(px: &[u8], w: u32, h: u32, r: [f32; 4]) -> Vec<(u32, u32)> {
    let m = r[3] * 0.15;
    let clamp = |v: f32, max: u32| v.clamp(0.0, max as f32) as u32;
    let (x0, x1) = (clamp(r[0] - m, w), clamp((r[0] + r[2] + m).ceil(), w));
    let (y0, y1) = (clamp(r[1], h), clamp((r[1] + r[3]).ceil(), h));
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }
    // Helligkeit des Ausschnitts, zeilenweise.
    let luma: Vec<u32> = (y0..y1)
        .flat_map(|y| px[((y * w + x0) * 4) as usize..((y * w + x1) * 4) as usize].chunks_exact(4))
        .map(|p| (p[0] as u32 + 2 * p[1] as u32 + p[2] as u32) / 4)
        .collect();
    let (lo, hi) = luma.iter().fold((255, 0), |(lo, hi), &l| (lo.min(l), hi.max(l)));
    if hi - lo < 60 {
        return Vec::new();
    }
    let mid = (lo + hi) / 2;
    let ink_dark = luma.iter().filter(|&&l| l < mid).count() * 2 <= luma.len();
    let row = (x1 - x0) as usize;
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for x in (x0..x1).filter(|&x| luma.iter().skip((x - x0) as usize).step_by(row).any(|&l| (l < mid) == ink_dark)) {
        match runs.last_mut() {
            Some(l) if l.1 == x => l.1 = x + 1,
            _ => runs.push((x, x + 1)),
        }
    }
    // Stücke ganz neben dem Kasten gehören zum Nachbarwort.
    runs.retain(|l| l.1 as f32 > r[0] && (l.0 as f32) < r[0] + r[2]);
    runs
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
    use super::{double, glyphs, plausible, shrink};

    #[test]
    fn rejects_photo_noise() {
        let v = |s: &[&str]| s.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert!(!plausible(&v(&["(4/1/0"])));
        assert!(!plausible(&v(&["4711"])));
        assert!(plausible(&v(&["Rechnung", "4711"])));
        assert!(plausible(&v(&["1410/4", "2026"])));
    }

    /// Weißes Bild 40 × 10 mit schwarzen Balken (Anfang, Ende) in der unteren Hälfte als Zeichen.
    fn bars(bars: &[(u32, u32)]) -> Vec<u8> {
        (0..400u32).flat_map(|i| [if i / 40 > 4 && bars.iter().any(|b| (b.0..b.1).contains(&(i % 40))) { 0 } else { 255 }; 4]).collect()
    }

    #[test]
    fn glyph_edges_follow_ink() {
        // Kasten um 2 Pixel nach rechts versetzt: das letzte Zeichen ragte hinaus.
        let px = bars(&[(4, 6), (10, 18), (22, 24)]);
        let (cell, edges) = glyphs(&px, 40, 10, [6.0 - 0.5, 0.0, 17.5, 10.0], &['i', 'm', 'l']);
        assert_eq!(cell, [4.0, 0.0, 20.0, 10.0]);
        assert_eq!(edges, vec![4.0, 8.0, 20.0, 24.0]);
        // Verbundene Zeichen: Breite nach Art der Buchstaben, außen genau an der Schrift.
        let (_, edges) = glyphs(&bars(&[(4, 24)]), 40, 10, [4.0, 0.0, 20.0, 10.0], &['l', 'm']);
        assert_eq!((edges[0], edges[2]), (4.0, 24.0));
        assert!(edges[1] < 12.0);
        // Kein Kontrast: der Kasten von Windows bleibt.
        assert_eq!(glyphs(&bars(&[]), 40, 10, [4.0, 0.0, 20.0, 10.0], &['a']).1, vec![4.0, 24.0]);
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
