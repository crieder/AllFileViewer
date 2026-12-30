//! Dokument-Thread: alle seitenweisen Formate (PDF, SVG, JPEG XL, ZIP/CBZ, Text, Markdown,
//! Video als erstes Bild, Audio als Wellenform, CAD-Zeichnungen); 3D-Modelle werden hier nur gelesen.
//!
//! Jedes Dokument liefert Seitengrößen in Punkt und rendert eine Seite in beliebiger
//! Pixelgröße. So teilen sich alle Formate Vorladen, „grob, dann scharf“ und Zoom.

use afv_core::lang::t;
use afv_core::tr;
use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use afv_core::archive::{Archive, image_size};
use afv_core::cad::Cad;
use afv_core::formats::Kind;
use afv_core::jxl::Jxl;
use afv_core::pdf::{Document, Pdfium};
use afv_core::select::{Pos, TextLayer};
use afv_core::svg::Svg;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::Interface;

use crate::decode::{DocId, JobQueue, Output, Sink, copy, orientation};
use crate::media::{self, Audio};
use crate::textdoc::{self, TextDoc};

pub enum DocJob {
    Open { path: PathBuf, kind: Kind },
    Render { page: usize, w: u32, h: u32 },
    Copy { page: usize, w: u32, h: u32 },
    Find { query: String, page: usize, index: i32, forward: bool },
    /// Textebene einer Seite (Markieren).
    Layer { page: usize },
    /// Text von `from` bis `to` (auch über Seiten) für die Zwischenablage.
    CopyText { from: Pos, to: Pos },
    /// Texterkennung einer Seite ohne Text (Scan), gerendert mit `w`×`h`; `unit_w` = Seitenbreite in Punkt.
    Ocr { page: usize, w: u32, h: u32, unit_w: f32 },
    /// Text aller Seiten eines PDF sammeln, in kurzen Schritten.
    Extract(Box<crate::convert::Extract>),
    /// Meldet `Output::Ready`, wenn alles davor erledigt ist.
    Ready,
    Close,
}

/// So lange sammelt ein Schritt von `DocJob::Extract`, danach kommen andere Aufträge dran.
const EXTRACT_STEP: std::time::Duration = std::time::Duration::from_millis(30);

/// Rasterbild im Speicher (JPEG XL), als WIC-Bitmap zum Verkleinern.
struct Raster {
    jxl: Jxl,
    full: OnceCell<Option<IWICBitmap>>,
}

enum Paged<'a> {
    Pdf(Document<'a>),
    Svg(Svg),
    Jxl(Raster),
    /// ZIP mit Bildern als Seiten.
    Archive(Archive),
    Text(TextDoc),
    /// Erstes Videobild, eingebettetes CAD-Vorschaubild.
    Frame(IWICBitmap),
    /// DWG/DXF, als Vektor bei jeder Größe neu gezeichnet.
    Cad(Cad),
    Audio(Audio),
}

impl Paged<'_> {
    fn needs_wic(&self) -> bool {
        !matches!(self, Paged::Pdf(_) | Paged::Svg(_) | Paged::Audio(_) | Paged::Cad(_))
    }

    /// Text zum Markieren: PDF und Text/Markdown (auch die Inhaltsliste eines ZIP), sonst leer.
    fn text_layer(&self, page: usize) -> TextLayer {
        match self {
            Paged::Pdf(d) => d.text_layer(page),
            Paged::Text(t) => t.text_layer(page).unwrap_or_default(),
            _ => TextLayer::default(),
        }
    }

    fn page_count(&self) -> usize {
        match self {
            Paged::Pdf(d) => d.sizes.len(),
            Paged::Text(t) => t.sizes().len(),
            _ => 1,
        }
    }
}

/// Seitengröße der Wellenform in Pixeln (bei 100 %).
const WAVE_PX: (u32, u32) = (1600, 400);

/// Punkt je Pixel bei 96 dpi: Rasterseiten erscheinen bei 100 % in Originalgröße.
const PT_PER_PX: f32 = 0.75;

type Res<T> = Result<T, String>;

fn err(e: windows::core::Error) -> String {
    e.message().to_string()
}

pub fn start_doc_thread(dll_dir: PathBuf, sink: Sink) -> Arc<JobQueue<DocJob>> {
    let q = Arc::new(JobQueue::new());
    let qq = q.clone();
    let _ = std::thread::Builder::new().name("dokumente".into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        // WIC erst anlegen, wenn ein Format es braucht: beim Start gehört WIC den Bild-Threads.
        let wic_cell: OnceCell<Option<IWICImagingFactory>> = OnceCell::new();
        let wic = |need: bool| {
            need.then(|| wic_cell.get_or_init(|| unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }).as_ref())
                .flatten()
        };
        // PDFium erst laden, wenn das erste PDF kommt; die Dokumente leihen sich die Bibliothek.
        let pdfium: OnceCell<Result<Pdfium, String>> = OnceCell::new();
        let mut docs: Vec<(DocId, Paged<'_>)> = Vec::new();
        while let Some((doc, job)) = qq.pop() {
            let find = |docs: &Vec<(DocId, Paged<'_>)>| docs.iter().position(|(id, _)| *id == doc);
            match job {
                DocJob::Open { path, kind: Kind::Model } => match if afv_core::mesh::needs_helper(&path) { crate::cadhelper::load(&path) } else { afv_core::mesh::load(&path) } {
                    Ok(m) => {
                        let [x, y, z] = m.size;
                        let lines = vec![
                            (t("Dreiecke", "Triangles").to_string(), m.triangles.to_string()),
                            (t("Größe", "Size").into(), afv_core::lang::decimal(tr!("{x:.1} × {y:.1} × {z:.1} (Einheit der Datei, meist mm)", "{x:.1} × {y:.1} × {z:.1} (file units, usually mm)"))),
                        ];
                        sink.send(Output::Info { doc, lines });
                        sink.send(Output::Model { doc, verts: m.verts });
                    }
                    Err(e) => sink.send(Output::Failed { doc, error: e }),
                },
                DocJob::Open { path, kind } => match open(&path, kind, doc, &sink, &pdfium, &dll_dir, wic(!matches!(kind, Kind::Pdf | Kind::Svg | Kind::Audio))) {
                    Ok((p, sizes, info)) => {
                        sink.send(Output::Opened { doc, sizes });
                        // Audio schickt seine Angaben selbst, sobald die Datei gelesen ist.
                        if !info.is_empty() {
                            sink.send(Output::Info { doc, lines: info });
                        }
                        docs.push((doc, p));
                    }
                    Err(e) => sink.send(Output::Failed { doc, error: e }),
                },
                DocJob::Render { page, w, h } => {
                    let Some(i) = find(&docs) else { continue };
                    let f = wic(docs[i].1.needs_wic());
                    match render(&mut docs[i].1, page, w, h, f) {
                        Ok((w, h, data)) => sink.send(Output::Pixels { doc, page, region: None, w, h, data }),
                        Err(e) => sink.send(Output::Failed { doc, error: e }),
                    }
                }
                DocJob::Copy { page, w, h } => {
                    let Some(i) = find(&docs) else { continue };
                    let f = wic(docs[i].1.needs_wic());
                    let out = render(&mut docs[i].1, page, w, h, f).unwrap_or_default();
                    sink.send(Output::CopyPixels { doc, w: out.0, h: out.1, data: out.2 });
                }
                DocJob::Find { query, page, index, forward } => {
                    let Some(i) = find(&docs) else { continue };
                    if let Paged::Pdf(d) = &docs[i].1 {
                        sink.send(Output::Found { doc, hit: d.find(&query, page, index, forward) });
                    }
                }
                DocJob::Layer { page } => {
                    let Some(i) = find(&docs) else { continue };
                    sink.send(Output::Layer { doc, page, layer: docs[i].1.text_layer(page) });
                }
                DocJob::Ocr { page, w, h, unit_w } => {
                    let Some(i) = find(&docs) else { continue };
                    let f = wic(docs[i].1.needs_wic());
                    let (w, h, data) = render(&mut docs[i].1, page, w, h, f).unwrap_or_default();
                    crate::ocr::spawn(sink.clone(), doc, page, w, h, data, unit_w);
                }
                DocJob::CopyText { from, to } => {
                    let Some(i) = find(&docs) else { continue };
                    let n = docs[i].1.page_count();
                    let mut text = String::new();
                    for page in from.page..=to.page.min(n.saturating_sub(1)) {
                        let l = docs[i].1.text_layer(page);
                        let a = if page == from.page { from.idx } else { 0 };
                        let e = if page == to.page { to.idx } else { usize::MAX };
                        afv_core::select::append_page(&mut text, &l.text(a, e));
                    }
                    sink.send(Output::CopyText { doc, text });
                }
                DocJob::Extract(mut x) => {
                    if find(&docs).is_none() {
                        match open(&x.path, Kind::Pdf, doc, &sink, &pdfium, &dll_dir, None) {
                            Ok((p, ..)) => docs.push((doc, p)),
                            Err(e) => {
                                sink.send(Output::Converted { src: x.path, res: Err(crate::convert::Failure::Error(e)) });
                                continue;
                            }
                        }
                    }
                    let Some(i) = find(&docs) else { continue };
                    let count = docs[i].1.page_count();
                    let start = std::time::Instant::now();
                    let mut scan = None;
                    while x.page < count && start.elapsed() < EXTRACT_STEP {
                        let text = docs[i].1.text_layer(x.page).text(0, usize::MAX);
                        if x.ocr && text.trim().is_empty() {
                            let (pw, ph) = if let Paged::Pdf(d) = &docs[i].1 { d.sizes[x.page] } else { (1.0, 1.0) };
                            let k = crate::ocr::OCR_PX as f32 / pw.max(ph).max(1.0);
                            scan = render(&mut docs[i].1, x.page, ((pw * k) as u32).max(1), ((ph * k) as u32).max(1), None).ok();
                            if scan.is_some() {
                                break;
                            }
                        }
                        x.add(&text);
                    }
                    if x.page >= count {
                        docs.remove(i);
                        x.finish(&sink);
                        continue;
                    }
                    sink.send(Output::Converting { page: x.page + 1, count });
                    match scan {
                        // Die Erkennung läuft in ihrem Thread, danach geht es hier weiter.
                        Some((w, h, data)) => {
                            let q = qq.clone();
                            crate::ocr::read(w, h, data, move |text| {
                                x.add(&text);
                                q.push(doc, DocJob::Extract(x));
                            });
                        }
                        None => qq.push(doc, DocJob::Extract(x)),
                    }
                }
                DocJob::Ready => sink.send(Output::Ready { doc }),
                DocJob::Close => docs.retain(|(id, _)| *id != doc),
            }
        }
    });
    q
}

type Opened<'a> = (Paged<'a>, Vec<(f32, f32)>, Vec<(String, String)>);

fn open<'a>(
    path: &Path,
    kind: Kind,
    doc: DocId,
    sink: &Sink,
    pdfium: &'a OnceCell<Result<Pdfium, String>>,
    dll_dir: &Path,
    wic: Option<&IWICImagingFactory>,
) -> Res<Opened<'a>> {
    let px = |w: u32, h: u32| (w as f32 * PT_PER_PX, h as f32 * PT_PER_PX);
    Ok(match kind {
        Kind::Pdf => {
            let lib = pdfium.get_or_init(|| Pdfium::load(dll_dir)).as_ref().map_err(|e| e.clone())?;
            let d = lib.open(path)?;
            let mut info = Vec::new();
            for (tag, label) in [("Title", t("Titel", "Title")), ("Author", t("Autor", "Author")), ("Creator", t("Erstellt mit", "Created with")), ("Producer", t("PDF erzeugt mit", "PDF producer"))] {
                if let Some(v) = d.meta(tag) {
                    info.push((label.to_string(), v));
                }
            }
            let sizes = d.sizes.clone();
            (Paged::Pdf(d), sizes, info)
        }
        Kind::Svg => {
            let s = Svg::open(path)?;
            let (w, h) = s.size();
            let info = vec![(t("Größe", "Size").into(), tr!("{w:.0} × {h:.0} px (Vektor)", "{w:.0} × {h:.0} px (vector)"))];
            (Paged::Svg(s), vec![(w * PT_PER_PX, h * PT_PER_PX)], info)
        }
        Kind::Jxl => {
            let j = Jxl::open(path)?;
            let (w, h) = j.size();
            let info = vec![(t("Größe", "Size").into(), format!("{w} × {h} px"))];
            (Paged::Jxl(Raster { jxl: j, full: OnceCell::new() }), vec![px(w, h)], info)
        }
        Kind::Archive => {
            let mut a = Archive::open(path)?;
            if a.pages.is_empty() {
                // Kein Bild darin: Inhaltsliste als Text.
                let t = TextDoc::new(afv_core::text::listing(&a.entries())).map_err(err)?;
                let sizes = t.sizes();
                let info = vec![(afv_core::lang::t("Einträge", "Entries").into(), t.lines().saturating_sub(1).to_string())];
                return Ok((Paged::Text(t), sizes, info));
            }
            let f = wic.ok_or(t("WIC nicht verfügbar", "WIC not available"))?;
            let mut dims = Vec::with_capacity(a.pages.len());
            for p in 0..a.pages.len() {
                let head = a.read(p, 64 << 10).unwrap_or_default();
                let d = image_size(&head).or_else(|| {
                    // Unbekannter Kopf: ganz lesen und WIC fragen.
                    let all = a.read(p, usize::MAX).ok()?;
                    if a.pages[p].1.to_ascii_lowercase().ends_with(".jxl") {
                        // Nur den Kopf lesen, nicht das ganze Bild dekodieren.
                        return Jxl::from_bytes(&all).ok().map(|j| j.size());
                    }
                    decode_bytes(f, &all, &a.pages[p].1).ok().and_then(|s| source_dims(&s).ok())
                });
                dims.push(d.unwrap_or((800, 1200)));
            }
            let sizes = dims.iter().map(|&(w, h)| px(w, h)).collect();
            let info = vec![(t("Bilder", "Images").into(), a.pages.len().to_string())];
            (Paged::Archive(a), sizes, info)
        }
        Kind::Text | Kind::Markdown => {
            let t = textdoc::load(path, kind == Kind::Markdown)?;
            let sizes = t.sizes();
            let info = vec![(afv_core::lang::t("Zeilen", "Lines").into(), t.lines().to_string())];
            (Paged::Text(t), sizes, info)
        }
        Kind::Video => {
            let f = wic.ok_or(t("WIC nicht verfügbar", "WIC not available"))?;
            let (w, h, data, info) = media::first_frame(path)?;
            let bmp = unsafe { f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, &data).map_err(err)? };
            (Paged::Frame(bmp), vec![px(w, h)], info)
        }
        Kind::Cad => {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            // DWG/DXF zeichnen; scheitert das, bleibt das eingebettete Vorschaubild.
            let drawn = if matches!(ext.as_str(), "dwg" | "dxf") { Some(Cad::open(path)) } else { None };
            match drawn {
                Some(Ok(c)) => {
                    let sizes = (0..c.page_count()).map(|p| c.size(p)).map(|(w, h)| (w * PT_PER_PX, h * PT_PER_PX)).collect();
                    let mut info = vec![("Format".into(), format!("{} {}", ext.to_uppercase(), c.version)), ("Layer".into(), c.layers.to_string())];
                    if c.page_count() > 1 {
                        // Seite 1 ist der Modellbereich, dann je Layout eine Seite (Bild ↓ blättert).
                        info.push(("Layouts".into(), c.page_names().join(", ")));
                    }
                    (Paged::Cad(c), sizes, info)
                }
                drawn => {
                    let f = wic.ok_or(t("WIC nicht verfügbar", "WIC not available"))?;
                    let data = std::fs::read(path).map_err(|e| e.to_string())?;
                    let Some(img) = afv_core::thumb::extract(&ext, &data) else {
                        return Err(match drawn {
                            Some(Err(e)) => e,
                            _ => t("Kein Vorschaubild in der Datei", "No preview image in the file").into(),
                        });
                    };
                    let src = decode_bytes(f, &img, "vorschau")?;
                    // Eigene Kopie der Pixel, damit `img` gehen darf.
                    let bmp = unsafe { f.CreateBitmapFromSource(&src, WICBitmapCacheOnLoad).map_err(err)? };
                    let (w, h) = source_dims(&bmp.cast().map_err(err)?).map_err(err)?;
                    (Paged::Frame(bmp), vec![px(w, h)], vec![(t("Ansicht", "View").into(), t("Vorschaubild", "Preview image").into())])
                }
            }
        }
        Kind::Audio => {
            let a = Audio::start(path, doc, sink.clone())?;
            (Paged::Audio(a), vec![px(WAVE_PX.0, WAVE_PX.1)], Vec::new())
        }
        Kind::Image | Kind::Preview | Kind::Mail | Kind::Model => return Err(t("Kein seitenweises Format", "Not a paged format").into()),
    })
}

/// Seite rendern; Rasterseiten höchstens in Originalgröße (Vergrößern macht die GPU).
fn render(p: &mut Paged<'_>, page: usize, w: u32, h: u32, wic: Option<&IWICImagingFactory>) -> Res<(u32, u32, Vec<u8>)> {
    let f = || wic.ok_or_else(|| t("WIC nicht verfügbar", "WIC not available").to_string());
    match p {
        Paged::Pdf(d) => d.render(page, w, h).map(|data| (w, h, data)),
        Paged::Svg(s) => s.render(w, h).map(|data| (w, h, data)),
        Paged::Cad(c) => c.render(page, w, h).map(|data| (w, h, data)),
        Paged::Text(t) => t.render(f()?, page, w, h).map(|data| (w, h, data)).map_err(err),
        Paged::Jxl(r) => {
            let f = f()?;
            let full = r.full.get_or_init(|| {
                let (fw, fh, data) = r.jxl.pixels().ok()?;
                unsafe { f.CreateBitmapFromMemory(fw, fh, &GUID_WICPixelFormat32bppPBGRA, fw * 4, &data).ok() }
            });
            let src: IWICBitmapSource = full.as_ref().ok_or(t("JPEG XL nicht dekodierbar", "JPEG XL cannot be decoded"))?.cast().map_err(err)?;
            scaled(f, &src, w, h).map_err(err)
        }
        Paged::Archive(a) => {
            let f = f()?;
            let bytes = a.read(page, usize::MAX)?;
            let src = decode_bytes(f, &bytes, &a.pages[page].1)?;
            scaled(f, &src, w, h).map_err(err)
        }
        Paged::Frame(bmp) => scaled(f()?, bmp, w, h).map_err(err),
        Paged::Audio(a) => Ok((w, h, a.render(w, h))),
    }
}

/// Bild aus dem Speicher dekodieren (Archivseiten), JPEG XL über jxl-oxide.
/// Das Ergebnis darf `bytes` nicht überleben.
fn decode_bytes(f: &IWICImagingFactory, bytes: &[u8], name: &str) -> Res<IWICBitmapSource> {
    unsafe {
        if name.to_ascii_lowercase().ends_with(".jxl") {
            let (w, h, data) = Jxl::from_bytes(bytes)?.pixels()?;
            return f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, &data).and_then(|b| b.cast()).map_err(err);
        }
        let stream = f.CreateStream().map_err(err)?;
        stream.InitializeFromMemory(bytes).map_err(err)?;
        let dec = f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).map_err(err)?;
        // Der Rahmen liest bei Bedarf aus `bytes`: der Puffer muss leben, bis die Pixel kopiert sind.
        // Dafür kann der Skalierer bei JPEG direkt verkleinert dekodieren.
        let frame = dec.GetFrame(0).map_err(err)?;
        // EXIF-Drehung nur bei JPEG, passend zu `archive::image_size` (Seitenformat vorab).
        let orient = if bytes.starts_with(&[0xFF, 0xD8]) {
            frame.GetMetadataQueryReader().ok().as_ref().map(orientation).unwrap_or(WICBitmapTransformRotate0)
        } else {
            WICBitmapTransformRotate0
        };
        let src: IWICBitmapSource = frame.cast().map_err(err)?;
        if orient == WICBitmapTransformRotate0 {
            return Ok(src);
        }
        // EXIF-Drehung wie bei einzelnen Bildern.
        let rot = f.CreateBitmapFlipRotator().map_err(err)?;
        rot.Initialize(&src, orient).map_err(err)?;
        rot.cast().map_err(err)
    }
}

fn source_dims(src: &IWICBitmapSource) -> windows::core::Result<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    unsafe { src.GetSize(&mut w, &mut h)? };
    Ok((w, h))
}

/// Auf `w`×`h` verkleinern (nie vergrößern) und in PBGRA wandeln.
fn scaled(f: &IWICImagingFactory, src: &IWICBitmapSource, w: u32, h: u32) -> windows::core::Result<(u32, u32, Vec<u8>)> {
    let (sw, sh) = source_dims(src)?;
    let k = (w as f64 / sw as f64).min(h as f64 / sh as f64).min(1.0);
    let (tw, th) = (((sw as f64 * k).round() as u32).max(1), ((sh as f64 * k).round() as u32).max(1));
    unsafe {
        let mut s = src.clone();
        if (tw, th) != (sw, sh) {
            let scaler = f.CreateBitmapScaler()?;
            scaler.Initialize(&s, tw, th, WICBitmapInterpolationModeFant)?;
            s = scaler.cast()?;
        }
        let conv = f.CreateFormatConverter()?;
        conv.Initialize(&s, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let data = copy(&conv.cast()?, [0, 0, tw, th])?;
        Ok((tw, th, data))
    }
}
