//! Hintergrund-Dekodierung: Bild-Worker (WIC) und ein PDF-Thread (PDFium).
//!
//! Ergebnisse gehen über einen Kanal an den UI-Thread; ein `PostMessageW`
//! weckt dessen Nachrichtenschleife.

use afv_core::lang::t;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToUInt16, PropVariantToUInt32};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_INCACHEONLY, SIIGBF_THUMBNAILONLY};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{HSTRING, Interface, w};

/// Nachricht an das Fenster: „Ergebnisse liegen im Kanal“.
pub const WM_RESULTS: u32 = WM_APP + 1;

/// Kantenlänge einer Kachel bei großen Bildern.
pub const TILE: u32 = 2048;

pub type DocId = u64;

pub enum Output {
    /// Eingebettetes Vorschaubild (klein, sofort verfügbar).
    Thumb { doc: DocId, w: u32, h: u32, data: Vec<u8> },
    /// Bildgröße (nach EXIF-Drehung) ist bekannt.
    ImageInfo { doc: DocId, w: u32, h: u32 },
    /// Seitenweises Dokument geöffnet, Seitengrößen in Punkt.
    Opened { doc: DocId, sizes: Vec<(f32, f32)> },
    /// Pixel einer Seite: ganz (`region == None`) oder eine Kachel in Originalpixeln.
    Pixels { doc: DocId, page: usize, region: Option<[u32; 4]>, w: u32, h: u32, data: Vec<u8> },
    Failed { doc: DocId, error: String },
    /// Angaben für die Dateiinformationen (EXIF, PDF-Metadaten).
    Info { doc: DocId, lines: Vec<(String, String)> },
    /// Vorschaubild einer Datei für den Filmstreifen.
    FileThumb { path: PathBuf, w: u32, h: u32, data: Vec<u8> },
    /// Pixel zum Kopieren in die Zwischenablage (BGRA, oben zuerst).
    CopyPixels { doc: DocId, w: u32, h: u32, data: Vec<u8> },
    /// Ergebnis der PDF-Suche.
    Found { doc: DocId, hit: Option<afv_core::pdf::Hit> },
    /// Textebene einer Seite zum Markieren (leer: kein Text).
    Layer { doc: DocId, page: usize, layer: afv_core::select::TextLayer },
    /// Markierter Text zum Kopieren.
    CopyText { doc: DocId, text: String },
    /// Ordnerinhalt sortiert, für die Datei `anchor`.
    Folder { anchor: PathBuf, files: Vec<PathBuf>, sizes: std::collections::HashMap<PathBuf, u64> },
    /// 3D-Modell gelesen: je Ecke Position und Normale (6 × f32), normiert.
    Model { doc: DocId, verts: Vec<f32> },
    /// Inhalt hat sich geändert (Wellenform wächst): Seiten neu anfordern.
    Refresh { doc: DocId },
    /// Wiedergabe meldet etwas (Ende, erstes Bild, Fehler): neu zeichnen.
    Media { doc: DocId },
    /// Update geladen und geprüft: Release und neue Exe im entpackten Paket.
    UpdateReady(afv_core::update::Release, std::path::PathBuf),
    /// Windows-Eigenschaften der Datei (Dateiinformationen).
    Props { doc: DocId, props: Vec<crate::props::Prop> },
    Facts { doc: DocId, facts: crate::imgedit::Facts },
    /// Bereinigung aus der Statuszeile zurückgenommen: Ergebnis und Namen der Programme.
    Undone { outcome: crate::cleanup::Outcome, names: Vec<String> },
    /// PDF wird in Text umgewandelt: so weit ist es.
    Converting { page: usize, count: usize },
    /// Umwandeln fertig: die neue Datei neben `src`.
    Converted { src: PathBuf, res: Result<PathBuf, crate::convert::Failure> },
    /// Die angezeigte Datei hat sich von außen geändert; `turn` = Stand der Beobachtung.
    Changed { turn: u64, what: crate::watch::Change },
    /// Alle vorher angeforderten Seiten sind da (`DocJob::Ready`).
    Ready { doc: DocId },
    /// Hinweis; `popup`: als Fenster statt in der Statuszeile (Ergebnis von Strg+U).
    Notice { text: String, error: bool, popup: bool },
}

#[derive(Clone, Copy)]
struct Waker(isize);

impl Waker {
    fn wake(&self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.0 as _)), WM_RESULTS, WPARAM(0), LPARAM(0));
        }
    }
}

#[derive(Clone)]
pub struct Sink {
    tx: Sender<Output>,
    waker: Arc<Mutex<Waker>>,
}

impl Sink {
    pub fn new(tx: Sender<Output>) -> Sink {
        Sink { tx, waker: Arc::new(Mutex::new(Waker(0))) }
    }
    pub fn set_window(&self, hwnd: HWND) {
        *self.waker.lock().unwrap() = Waker(hwnd.0 as isize);
    }
    pub fn send(&self, out: Output) {
        if self.tx.send(out).is_ok() {
            let w = *self.waker.lock().unwrap();
            if w.0 != 0 {
                w.wake();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Gemeinsame Warteschlange mit Vorrang für das aktuelle Dokument.

struct Queue<J> {
    jobs: VecDeque<(DocId, J)>,
    current: DocId,
    stop: bool,
}

pub struct JobQueue<J> {
    inner: Mutex<Queue<J>>,
    cv: Condvar,
}

impl<J> JobQueue<J> {
    pub(crate) fn new() -> Self {
        JobQueue { inner: Mutex::new(Queue { jobs: VecDeque::new(), current: 0, stop: false }), cv: Condvar::new() }
    }

    pub fn push(&self, doc: DocId, job: J) {
        self.inner.lock().unwrap().jobs.push_back((doc, job));
        self.cv.notify_one();
    }

    /// Aufträge des aktuellen Dokuments werden zuerst bearbeitet.
    pub fn set_current(&self, doc: DocId) {
        self.inner.lock().unwrap().current = doc;
    }

    /// Entfernt Aufträge, die nicht mehr gebraucht werden.
    pub fn retain(&self, mut keep: impl FnMut(DocId, &J) -> bool) {
        self.inner.lock().unwrap().jobs.retain(|(d, j)| keep(*d, j));
    }

    pub fn stop(&self) {
        self.inner.lock().unwrap().stop = true;
        self.cv.notify_all();
    }

    pub(crate) fn pop(&self) -> Option<(DocId, J)> {
        let mut q = self.inner.lock().unwrap();
        loop {
            if q.stop {
                return None;
            }
            let cur = q.current;
            let pos = q.jobs.iter().position(|(d, _)| *d == cur).or(if q.jobs.is_empty() { None } else { Some(0) });
            if let Some(i) = pos {
                return q.jobs.remove(i);
            }
            q = self.cv.wait(q).unwrap();
        }
    }
}

// ---------------------------------------------------------------------------
// Bilder

pub enum ImageJob {
    /// Bildschirmgroße Fassung (bzw. ganzes Bild, wenn es klein genug ist).
    Preview { path: PathBuf, max_w: u32, max_h: u32 },
    /// Volle Auflösung in Kacheln.
    Tiles { path: PathBuf },
    /// Vorschaubild aus dem Shell-Cache (Filmstreifen).
    Thumb { path: PathBuf, size: u32 },
    /// Bild zum Kopieren (höchstens `max_px` Pixel).
    Copy { path: PathBuf, max_px: u64 },
    /// Texterkennung; `unit_w` = Bildbreite in Einheiten der Textebene.
    Ocr { path: PathBuf, unit_w: f32 },
}

pub fn start_image_workers(n: usize, sink: Sink) -> Arc<JobQueue<ImageJob>> {
    let q = Arc::new(JobQueue::new());
    let shell = Arc::new(OnceLock::new());
    for i in 0..n {
        let (q, sink, shell) = (q.clone(), sink.clone(), shell.clone());
        let _ = std::thread::Builder::new().name(format!("wic-{i}")).spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let factory: Option<IWICImagingFactory> =
                unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };
            while let Some((doc, job)) = q.pop() {
                let Some(f) = &factory else {
                    sink.send(Output::Failed { doc, error: t("WIC nicht verfügbar", "WIC not available").into() });
                    continue;
                };
                let res = match job {
                    ImageJob::Preview { path, max_w, max_h } => preview(f, &sink, doc, &path, max_w, max_h),
                    ImageJob::Tiles { path } => tiles(f, &sink, doc, &path),
                    ImageJob::Thumb { path, size } => {
                        // Bilder selbst verkleinern (der Shell-Cache liefert bei neuen Dateien oft nur das Symbol).
                        let own = (afv_core::formats::kind_of(&path) == Some(afv_core::formats::Kind::Image))
                            .then(|| wic_thumb(f, &path, size).ok())
                            .flatten();
                        match own {
                            Some((w, h, data)) => sink.send(Output::FileThumb { path, w, h, data }),
                            None => {
                                let _ = shell.get_or_init(|| start_shell_thumbs(sink.clone())).send((path, size));
                            }
                        }
                        Ok(())
                    }
                    ImageJob::Ocr { path, unit_w } => {
                        // Fehler: leere Textebene, das Bild bleibt mit Rahmen markierbar.
                        let (w, h, data) = wic_thumb(f, &path, crate::ocr::OCR_PX).unwrap_or_default();
                        crate::ocr::spawn(sink.clone(), doc, 0, w, h, data, unit_w);
                        Ok(())
                    }
                    ImageJob::Copy { path, max_px } => {
                        // Fehler nicht als Dokumentfehler melden: leere Pixel = „Kopieren fehlgeschlagen“.
                        if copy_image(f, &sink, doc, &path, max_px).is_err() {
                            sink.send(Output::CopyPixels { doc, w: 0, h: 0, data: Vec::new() });
                        }
                        Ok(())
                    }
                };
                if let Err(e) = res {
                    sink.send(Output::Failed { doc, error: e.message().to_string() });
                }
            }
        });
    }
    q
}

/// Geöffnetes Bild: Frame, EXIF-Drehung, Rohgröße.
struct Source {
    decode: IWICBitmapFrameDecode,
    container: windows::core::GUID,
    orient: WICBitmapTransformOptions,
    raw_w: u32,
    raw_h: u32,
    /// TIFF: Zeilen je Streifen bzw. Kachelhöhe; bestimmt, ob paralleles Dekodieren hilft.
    tiff_block_rows: Option<u32>,
}

impl Source {
    fn open(f: &IWICImagingFactory, path: &Path) -> windows::core::Result<Source> {
        unsafe {
            let dec = f.CreateDecoderFromFilename(
                &HSTRING::from(path.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            let container = dec.GetContainerFormat().unwrap_or_default();
            let decode = dec.GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            decode.GetSize(&mut w, &mut h)?;
            let reader = decode.GetMetadataQueryReader().ok();
            let orient = reader.as_ref().map(orientation).unwrap_or(WICBitmapTransformRotate0);
            let tiff_block_rows = (container == GUID_ContainerFormatTiff)
                .then(|| reader.as_ref().and_then(|r| meta_u32(r, w!("/ifd/{ushort=322}")).and(meta_u32(r, w!("/ifd/{ushort=323}"))).or_else(|| meta_u32(r, w!("/ifd/{ushort=278}")))))
                .flatten();
            Ok(Source { decode, container, orient, raw_w: w, raw_h: h, tiff_block_rows })
        }
    }

    fn swaps(&self) -> bool {
        (self.orient.0 & WICBitmapTransformRotate90.0) != 0
    }

    /// Größe nach Drehung.
    fn size(&self) -> (u32, u32) {
        if self.swaps() { (self.raw_h, self.raw_w) } else { (self.raw_w, self.raw_h) }
    }

    /// Zielgröße (gedreht) in Rohausrichtung.
    fn raw_target(&self, w: u32, h: u32) -> (u32, u32) {
        if self.swaps() { (h, w) } else { (w, h) }
    }

    /// Quelle `base` (Rohausrichtung, Größe `bw`×`bh`) auf Zielgröße bringen, drehen, als PBGRA.
    fn pipeline(&self, f: &IWICImagingFactory, base: IWICBitmapSource, bw: u32, bh: u32, w: u32, h: u32) -> windows::core::Result<IWICBitmapSource> {
        unsafe {
            let mut src = base;
            let (rw, rh) = self.raw_target(w, h);
            if (rw, rh) != (bw, bh) {
                let scaler = f.CreateBitmapScaler()?;
                // Fant: schnell und sauber beim Verkleinern; Vergrößern kommt hier nicht vor.
                scaler.Initialize(&src, rw, rh, WICBitmapInterpolationModeFant)?;
                src = scaler.cast()?;
            }
            rotate_convert(f, src, self.orient)
        }
    }

    /// JPEG & Co.: der Codec verkleinert schon beim Dekodieren (1/2, 1/4, 1/8).
    /// Liefert eine Quelle, die mindestens so groß wie das Ziel ist, oder `None`.
    fn reduced(&self, f: &IWICImagingFactory, rw: u32, rh: u32) -> Option<(IWICBitmapSource, u32, u32)> {
        unsafe {
            let t: IWICBitmapSourceTransform = self.decode.cast().ok()?;
            let mut best = None;
            for k in [1, 2] {
                let (mut cw, mut ch) = (rw * k, rh * k);
                t.GetClosestSize(&mut cw, &mut ch).ok()?;
                if cw >= rw && ch >= rh {
                    best = Some((cw, ch));
                    break;
                }
            }
            let (cw, ch) = best?;
            if cw >= self.raw_w {
                return None;
            }
            let mut fmt = self.decode.GetPixelFormat().ok()?;
            t.GetClosestPixelFormat(&mut fmt).ok()?;
            let bpp = f.CreateComponentInfo(&fmt).ok()?.cast::<IWICPixelFormatInfo>().ok()?.GetBitsPerPixel().ok()?;
            let stride = (cw * bpp).div_ceil(32) * 4;
            let mut buf = vec![0u8; stride as usize * ch as usize];
            t.CopyPixels(std::ptr::null(), cw, ch, &fmt, WICBitmapTransformRotate0, stride, &mut buf).ok()?;
            let bmp = f.CreateBitmapFromMemory(cw, ch, &fmt, stride, &buf).ok()?;
            Some((bmp.cast().ok()?, cw, ch))
        }
    }
}

/// Drehen (EXIF) und in PBGRA wandeln.
fn rotate_convert(f: &IWICImagingFactory, mut src: IWICBitmapSource, orient: WICBitmapTransformOptions) -> windows::core::Result<IWICBitmapSource> {
    unsafe {
        if orient != WICBitmapTransformRotate0 {
            let rot = f.CreateBitmapFlipRotator()?;
            rot.Initialize(&src, orient)?;
            src = rot.cast()?;
        }
        let conv = f.CreateFormatConverter()?;
        conv.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        conv.cast()
    }
}

fn source_size(src: &IWICBitmapSource) -> windows::core::Result<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    unsafe { src.GetSize(&mut w, &mut h)? };
    Ok((w, h))
}

pub(crate) fn copy(src: &IWICBitmapSource, rect: [u32; 4]) -> windows::core::Result<Vec<u8>> {
    let stride = rect[2] * 4;
    let mut buf = vec![0u8; stride as usize * rect[3] as usize];
    let r = WICRect { X: rect[0] as i32, Y: rect[1] as i32, Width: rect[2] as i32, Height: rect[3] as i32 };
    unsafe { src.CopyPixels(&r, stride, &mut buf)? };
    Ok(buf)
}

fn preview(f: &IWICImagingFactory, sink: &Sink, doc: DocId, path: &Path, max_w: u32, max_h: u32) -> windows::core::Result<()> {
    let s = Source::open(f, path)?;
    crate::timing::event("dek-offen");
    let (w, h) = s.size();
    sink.send(Output::ImageInfo { doc, w, h });
    let k = (max_w as f64 / w as f64).min(max_h as f64 / h as f64).min(1.0);
    let (pw, ph) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
    let big = (w as u64 * h as u64) > 4_000_000;

    // 1. Eingebettetes EXIF-Vorschaubild sofort zeigen (große Fotos).
    if big {
        if let Ok(t) = unsafe { s.decode.GetThumbnail() } {
            if let Ok(src) = rotate_convert(f, t, s.orient) {
                if let Ok((tw, th)) = source_size(&src) {
                    if let Ok(data) = copy(&src, [0, 0, tw, th]) {
                        sink.send(Output::Thumb { doc, w: tw, h: th, data });
                    }
                }
            }
        }
    }

    // 2. Bildschirmgroße Fassung.
    crate::timing::event("dek-vorschau");
    let (rw, rh) = s.raw_target(pw, ph);
    let data = if let Some((base, bw, bh)) = s.reduced(f, rw, rh) {
        copy(&s.pipeline(f, base, bw, bh, pw, ph)?, [0, 0, pw, ph])?
    } else if big
        && s.container == GUID_ContainerFormatTiff
        && (pw, ph) != (w, h)
        // Nur bei vielen Streifen/Kacheln; ein einziger LZW-Streifen müsste sonst mehrfach dekodiert werden.
        && s.tiff_block_rows.is_some_and(|r| r > 0 && r <= s.raw_h / 8)
    {
        parallel_bands(f, &s, path, rw, rh)?
    } else {
        let base: IWICBitmapSource = s.decode.cast()?;
        copy(&s.pipeline(f, base, s.raw_w, s.raw_h, pw, ph)?, [0, 0, pw, ph])?
    };
    crate::timing::event("dek-bild");
    sink.send(Output::Pixels { doc, page: 0, region: None, w: pw, h: ph, data });
    // EXIF für die Dateiinformationen erst danach: das Auslesen kostet bei TIFF spürbar Zeit.
    if let Ok(r) = unsafe { s.decode.GetMetadataQueryReader() } {
        sink.send(Output::Info { doc, lines: photo_info(&r) });
    }
    Ok(())
}

/// TIFF ist streifenweise gespeichert: mehrere Threads dekodieren und verkleinern je ein Band.
fn parallel_bands(f: &IWICImagingFactory, s: &Source, path: &Path, rw: u32, rh: u32) -> windows::core::Result<Vec<u8>> {
    let n = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 4) as u32;
    let stride = rw as usize * 4;
    let mut out = vec![0u8; stride * rh as usize];
    let (raw_w, raw_h) = (s.raw_w, s.raw_h);
    let rows_per = rh.div_ceil(n);
    let result: windows::core::Result<()> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        let mut rest: &mut [u8] = &mut out;
        for i in 0..n {
            let oy0 = i * rows_per;
            if oy0 >= rh {
                break;
            }
            let oy1 = (oy0 + rows_per).min(rh);
            let (chunk, tail) = std::mem::take(&mut rest).split_at_mut((oy1 - oy0) as usize * stride);
            rest = tail;
            handles.push(scope.spawn(move || -> windows::core::Result<()> {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                    let src = Source::open(&f, path)?;
                    // Quellzeilen, die genau auf die Zielzeilen oy0..oy1 fallen.
                    let sy0 = (oy0 as u64 * raw_h as u64 / rh as u64) as i32;
                    let sy1 = ((oy1 as u64 * raw_h as u64).div_ceil(rh as u64) as i32).min(raw_h as i32);
                    let clip = f.CreateBitmapClipper()?;
                    clip.Initialize(&src.decode, &WICRect { X: 0, Y: sy0, Width: raw_w as i32, Height: sy1 - sy0 })?;
                    let scaler = f.CreateBitmapScaler()?;
                    scaler.Initialize(&clip, rw, oy1 - oy0, WICBitmapInterpolationModeFant)?;
                    let conv = f.CreateFormatConverter()?;
                    conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
                    let r = WICRect { X: 0, Y: 0, Width: rw as i32, Height: (oy1 - oy0) as i32 };
                    conv.CopyPixels(&r, stride as u32, chunk)
                }
            }));
        }
        handles.into_iter().try_for_each(|h| h.join().unwrap_or(Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))))
    });
    result?;
    if s.orient == WICBitmapTransformRotate0 {
        return Ok(out);
    }
    // Gedrehte TIFFs (selten): Ergebnis noch drehen.
    unsafe {
        let bmp = f.CreateBitmapFromMemory(rw, rh, &GUID_WICPixelFormat32bppPBGRA, stride as u32, &out)?;
        let src = rotate_convert(f, bmp.cast()?, s.orient)?;
        let (w, h) = source_size(&src)?;
        copy(&src, [0, 0, w, h])
    }
}

fn tiles(f: &IWICImagingFactory, sink: &Sink, doc: DocId, path: &Path) -> windows::core::Result<()> {
    let s = Source::open(f, path)?;
    let (w, h) = s.size();
    let base: IWICBitmapSource = s.decode.cast()?;
    let src = s.pipeline(f, base, s.raw_w, s.raw_h, w, h)?;
    // Zeilenweise in Bändern lesen: Decoder wie JPEG arbeiten von oben nach unten.
    let mut y = 0;
    while y < h {
        let bh = TILE.min(h - y);
        let band = copy(&src, [0, y, w, bh])?;
        let mut x = 0;
        while x < w {
            let tw = TILE.min(w - x);
            let mut data = Vec::with_capacity((tw * bh * 4) as usize);
            for row in 0..bh as usize {
                let start = (row * w as usize + x as usize) * 4;
                data.extend_from_slice(&band[start..start + tw as usize * 4]);
            }
            sink.send(Output::Pixels { doc, page: 0, region: Some([x, y, tw, bh]), w: tw, h: bh, data });
            x += tw;
        }
        y += bh;
    }
    Ok(())
}

/// Bild für die Zwischenablage, höchstens `max_px` Pixel.
fn copy_image(f: &IWICImagingFactory, sink: &Sink, doc: DocId, path: &Path, max_px: u64) -> windows::core::Result<()> {
    let s = Source::open(f, path)?;
    let (w, h) = s.size();
    let k = ((max_px as f64) / (w as f64 * h as f64)).sqrt().min(1.0);
    let (cw, ch) = (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1));
    let base: IWICBitmapSource = s.decode.cast()?;
    let data = copy(&s.pipeline(f, base, s.raw_w, s.raw_h, cw, ch)?, [0, 0, cw, ch])?;
    sink.send(Output::CopyPixels { doc, w: cw, h: ch, data });
    Ok(())
}

/// Vorschaubild über WIC, längste Kante `size`, als PBGRA.
fn wic_thumb(f: &IWICImagingFactory, path: &Path, size: u32) -> windows::core::Result<(u32, u32, Vec<u8>)> {
    let s = Source::open(f, path)?;
    let (w, h) = s.size();
    let k = (size as f64 / w.max(h) as f64).min(1.0);
    let (tw, th) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
    let (rw, rh) = s.raw_target(tw, th);
    let (base, bw, bh) = match s.reduced(f, rw, rh) {
        Some(r) => r,
        None => (s.decode.cast()?, s.raw_w, s.raw_h),
    };
    let data = copy(&s.pipeline(f, base, bw, bh, tw, th)?, [0, 0, tw, th])?;
    Ok((tw, th, data))
}

/// Vorschaubilder der Shell (wie im Explorer) für den Filmstreifen, in einem eigenen Thread: Fragen
/// zwei Threads zugleich, liefert die Shell für einen davon oft ein leeres Bild, und ein hängendes
/// Vorschaubild (langsames Netzlaufwerk, großes Video) darf das Öffnen von Bildern nicht aufhalten.
/// Zuerst bekommt jede Datei ihr fertiges Vorschaubild oder das Symbol, danach entstehen die
/// fehlenden Vorschaubilder, die zuletzt gewünschten zuerst.
fn start_shell_thumbs(sink: Sink) -> Sender<(PathBuf, u32)> {
    let (tx, rx) = std::sync::mpsc::channel::<(PathBuf, u32)>();
    let _ = std::thread::Builder::new().name("shell-thumbs".into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let send = |path: &Path, size: u32, flags: i32| {
            let Some((w, h, data)) = shell_image(path, size, flags) else { return false };
            sink.send(Output::FileThumb { path: path.to_path_buf(), w, h, data });
            true
        };
        const THUMB: i32 = SIIGBF_BIGGERSIZEOK.0 | SIIGBF_THUMBNAILONLY.0;
        let mut open = Vec::new();
        loop {
            let next = if open.is_empty() { rx.recv().ok() } else { rx.try_recv().ok() };
            if let Some((path, size)) = next {
                if !send(&path, size, THUMB | SIIGBF_INCACHEONLY.0) {
                    send(&path, size, SIIGBF_ICONONLY.0);
                    open.push((path, size));
                }
            } else if let Some((path, size)) = open.pop() {
                send(&path, size, THUMB);
            } else {
                return;
            }
        }
    });
    tx
}

/// Bild der Shell für eine Datei als BGRA.
fn shell_image(path: &Path, size: u32, flags: i32) -> Option<(u32, u32, Vec<u8>)> {
    let f: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None) }.ok()?;
    let size = windows::Win32::Foundation::SIZE { cx: size as i32, cy: size as i32 };
    pixels(unsafe { f.GetImage(size, SIIGBF(flags)) }.ok()?)
}

/// Pixel eines Shell-Bilds als BGRA; None, wenn es leer ist. Gibt das Bild frei.
fn pixels(hbmp: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let mut bm = BITMAP::default();
        GetObjectW(HGDIOBJ(hbmp.0), size_of::<BITMAP>() as i32, Some((&mut bm as *mut BITMAP).cast()));
        let (w, h) = (bm.bmWidth.max(0) as u32, bm.bmHeight.unsigned_abs());
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut data = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, hbmp, 0, h, Some(data.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        if lines == 0 || data.iter().all(|&b| b == 0) {
            return None;
        }
        // Viele Shell-Bilder haben Alpha 0 obwohl deckend.
        if data.chunks_exact(4).all(|p| p[3] == 0) {
            data.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        Some((w, h, data))
    }
}

/// EXIF-Angaben über die WIC-Foto-Richtlinien (gleich für JPEG, TIFF, HEIC, RAW).
fn photo_info(r: &IWICMetadataQueryReader) -> Vec<(String, String)> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Com::StructuredStorage::{PropVariantToDouble, PropVariantToStringAlloc};
    let get = |name: &str, f: &dyn Fn(&PROPVARIANT) -> Option<String>| -> Option<String> {
        let mut pv = PROPVARIANT::default();
        unsafe {
            let v = if r.GetMetadataByName(&HSTRING::from(name), &mut pv).is_ok() { f(&pv) } else { None };
            let _ = PropVariantClear(&mut pv);
            v
        }
    };
    let text = |pv: &PROPVARIANT| unsafe {
        let p = PropVariantToStringAlloc(pv).ok()?;
        let s = String::from_utf16_lossy(p.as_wide()).trim().trim_end_matches('\0').to_string();
        CoTaskMemFree(Some(p.0 as *const _));
        (!s.is_empty()).then_some(s)
    };
    let num = |pv: &PROPVARIANT| unsafe { PropVariantToDouble(pv).ok() };
    let mut out = Vec::new();
    let make = get("System.Photo.CameraManufacturer", &text);
    let model = get("System.Photo.CameraModel", &text);
    let camera = match (make, model) {
        (Some(m), Some(md)) if md.starts_with(&m) => Some(md),
        (Some(m), Some(md)) => Some(format!("{m} {md}")),
        (a, b) => a.or(b),
    };
    if let Some(c) = camera {
        out.push((t("Kamera", "Camera").into(), c));
    }
    if let Some(l) = get("System.Photo.LensModel", &text) {
        out.push((t("Objektiv", "Lens").into(), l));
    }
    let exposure = get("System.Photo.ExposureTime", &|pv| {
        num(pv).filter(|v| *v > 0.0).map(|v| if v < 1.0 { format!("1/{:.0} s", 1.0 / v) } else { format!("{v:.1} s") })
    });
    let fnum = get("System.Photo.FNumber", &|pv| num(pv).filter(|v| *v > 0.0).map(|v| format!("f/{v:.1}")));
    let iso = get("System.Photo.ISOSpeed", &|pv| num(pv).filter(|v| *v > 0.0).map(|v| format!("ISO {v:.0}")));
    let focal = get("System.Photo.FocalLength", &|pv| num(pv).filter(|v| *v > 0.0).map(|v| format!("{v:.0} mm")));
    let exp: Vec<String> = [exposure, fnum, iso, focal].into_iter().flatten().collect();
    if !exp.is_empty() {
        out.push((t("Belichtung", "Exposure").into(), exp.join(" · ")));
    }
    out
}

fn meta_u32(reader: &IWICMetadataQueryReader, name: windows::core::PCWSTR) -> Option<u32> {
    let mut pv = PROPVARIANT::default();
    unsafe {
        let v = if reader.GetMetadataByName(name, &mut pv).is_ok() { PropVariantToUInt32(&pv).ok() } else { None };
        let _ = PropVariantClear(&mut pv);
        v
    }
}

/// EXIF-Ausrichtung (Tag 274) als WIC-Transformation.
pub(crate) fn orientation(reader: &IWICMetadataQueryReader) -> WICBitmapTransformOptions {
    let names = [w!("/app1/ifd/{ushort=274}"), w!("/ifd/{ushort=274}"), w!("System.Photo.Orientation")];
    for name in names {
        let mut pv = PROPVARIANT::default();
        let val = unsafe {
            let ok = reader.GetMetadataByName(name, &mut pv).is_ok();
            let v = if ok { PropVariantToUInt16(&pv).ok() } else { None };
            let _ = PropVariantClear(&mut pv);
            v
        };
        if let Some(v) = val {
            return match v {
                2 => WICBitmapTransformFlipHorizontal,
                3 => WICBitmapTransformRotate180,
                4 => WICBitmapTransformFlipVertical,
                5 => WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0),
                6 => WICBitmapTransformRotate90,
                7 => WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0),
                8 => WICBitmapTransformRotate270,
                _ => WICBitmapTransformRotate0,
            };
        }
    }
    WICBitmapTransformRotate0
}
