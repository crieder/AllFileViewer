//! Bilder ändern (Dateiinformationen): Bildgröße, Dateigröße, Dateityp, Farbtiefe und Auflösung.
//! Über WIC (Teil von Windows); Metadaten (EXIF, Aufnahmedatum …) gehen mit, wenn das Format gleich
//! bleibt. Die Auflösung (nur JPEG und PNG) wird ohne Neukodieren in den Bytes gesetzt.

use afv_core::lang::t;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream, STREAM_SEEK_END, STREAM_SEEK_SET};
use windows::Win32::System::Variant::{VARIANT, VT_R4};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{GUID, HSTRING, Interface, PCWSTR, PWSTR};

/// Ziel-Farbtiefe.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Depth {
    Gray8,
    Rgb24,
    Rgba32,
}

impl Depth {
    pub fn label(self) -> &'static str {
        match self {
            Depth::Gray8 => t("Graustufen (8 Bit)", "Grayscale (8-bit)"),
            Depth::Rgb24 => t("Farbe (24 Bit)", "Color (24-bit)"),
            Depth::Rgba32 => t("Farbe mit Transparenz (32 Bit)", "Color with transparency (32-bit)"),
        }
    }

    fn format(self) -> GUID {
        match self {
            Depth::Gray8 => GUID_WICPixelFormat8bppGray,
            Depth::Rgb24 => GUID_WICPixelFormat24bppBGR,
            Depth::Rgba32 => GUID_WICPixelFormat32bppBGRA,
        }
    }
}

/// Mögliche Farbtiefen je Endung.
pub fn depths(ext: &str) -> &'static [Depth] {
    match ext {
        "jpg" | "jpeg" | "jpe" | "jfif" => &[Depth::Gray8, Depth::Rgb24],
        "png" | "tif" | "tiff" | "bmp" | "dib" | "jxr" | "wdp" => &[Depth::Gray8, Depth::Rgb24, Depth::Rgba32],
        _ => &[],
    }
}

/// Zielformate für „Dateityp ändern“: Name und Endung.
pub const FORMATS: [(&str, &str); 6] = [("JPEG", "jpg"), ("PNG", "png"), ("TIFF", "tif"), ("BMP", "bmp"), ("GIF", "gif"), ("JPEG XR", "jxr")];

/// Container nach Endung (nur Formate mit Encoder in Windows).
pub fn container(ext: &str) -> Option<GUID> {
    Some(match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => GUID_ContainerFormatJpeg,
        "png" => GUID_ContainerFormatPng,
        "tif" | "tiff" => GUID_ContainerFormatTiff,
        "bmp" | "dib" => GUID_ContainerFormatBmp,
        "gif" => GUID_ContainerFormatGif,
        "jxr" | "wdp" | "hdp" => GUID_ContainerFormatWmp,
        _ => return None,
    })
}

/// Lässt sich die Datei hier bearbeiten (Encoder für ihr Format vorhanden)?
pub fn editable(path: &Path) -> bool {
    ext(path).is_some_and(|e| container(&e).is_some())
}

fn ext(path: &Path) -> Option<String> {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())
}

/// Änderung beim Neukodieren.
#[derive(Clone, Copy, Default)]
pub struct Edit {
    /// Neue Größe (wie angezeigt, also nach EXIF-Drehung).
    pub size: Option<(u32, u32)>,
    /// JPEG-Qualität 0..1.
    pub quality: Option<f32>,
    pub depth: Option<Depth>,
}

fn err(e: windows::core::Error) -> String {
    e.message().to_string()
}

fn factory() -> Result<IWICImagingFactory, String> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.map_err(err)
}

/// Was beim Umwandeln eines Bilds zählt.
#[derive(Clone, Copy, Default)]
pub struct Facts {
    /// Animation oder mehrseitiges TIFF.
    pub several: bool,
    /// Hat durchsichtige Stellen.
    pub alpha: bool,
}

/// `Facts` einer Bilddatei; liest das Bild ganz, wenn sein Format Transparenz kennt.
pub fn facts(src: &Path) -> Result<Facts, String> {
    const SIDE: u32 = 512;
    let f = factory()?;
    unsafe {
        let dec = f.CreateDecoderFromFilename(&HSTRING::from(src.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).map_err(err)?;
        if dec.GetFrameCount().unwrap_or(1) > 1 {
            return Ok(Facts { several: true, alpha: false });
        }
        let frame = dec.GetFrame(0).map_err(err)?;
        let format = frame.GetPixelFormat().map_err(err)?;
        let info: IWICPixelFormatInfo2 = f.CreateComponentInfo(&format).and_then(|i| i.cast()).map_err(err)?;
        let palette = || {
            let p = f.CreatePalette()?;
            frame.CopyPalette(&p)?;
            p.HasAlpha()
        };
        if !info.SupportsTransparency().map_err(err)?.as_bool() && !palette().is_ok_and(|a| a.as_bool()) {
            return Ok(Facts::default());
        }
        let conv = f.CreateFormatConverter().map_err(err)?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).map_err(err)?;
        // Verkleinert gemittelt: Auch kleine durchsichtige Stellen bleiben unter 255.
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).map_err(err)?;
        let k = (SIDE as f64 / w.max(h).max(1) as f64).min(1.0);
        let (w, h) = (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1));
        let small = f.CreateBitmapScaler().map_err(err)?;
        small.Initialize(&conv, w, h, WICBitmapInterpolationModeFant).map_err(err)?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        small.CopyPixels(std::ptr::null(), w * 4, &mut px).map_err(err)?;
        Ok(Facts { several: false, alpha: px.chunks_exact(4).any(|p| p[3] < 255) })
    }
}

/// `src` neu kodieren, als Bytes im Format der Endung `out_ext`.
pub fn encode(src: &Path, out_ext: &str, e: &Edit) -> Result<Vec<u8>, String> {
    let target = container(out_ext).ok_or(t("Für dieses Format hat Windows keinen Encoder.", "Windows has no encoder for this format."))?;
    let f = factory()?;
    unsafe {
        let dec = f.CreateDecoderFromFilename(&HSTRING::from(src.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnLoad).map_err(err)?;
        // Animation oder mehrseitiges TIFF: nur das erste Bild würde übernommen.
        if dec.GetFrameCount().unwrap_or(1) > 1 {
            return Err(t("Die Datei enthält mehrere Bilder (Animation oder Seiten); AllroundFileViewer ändert nur einzelne Bilder.", "The file contains several images (animation or pages); AllroundFileViewer only edits single images.").into());
        }
        let same = dec.GetContainerFormat().is_ok_and(|c| c == target);
        let frame = dec.GetFrame(0).map_err(err)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).map_err(err)?;
        let (mut dx, mut dy) = (96.0f64, 96.0f64);
        let _ = frame.GetResolution(&mut dx, &mut dy);
        let mut source: IWICBitmapSource = frame.cast().map_err(err)?;
        if let Some((nw, nh)) = e.size {
            // Gedrehtes Foto (EXIF): die angezeigte Größe ist die Rohgröße mit vertauschten Seiten.
            let (raw, want, swapped) = (w as f64 / h.max(1) as f64, nw as f64 / nh.max(1) as f64, nh as f64 / nw.max(1) as f64);
            let (nw, nh) = if (swapped - raw).abs() < (want - raw).abs() { (nh, nw) } else { (nw, nh) };
            let sc = f.CreateBitmapScaler().map_err(err)?;
            sc.Initialize(&source, nw.max(1), nh.max(1), WICBitmapInterpolationModeHighQualityCubic).map_err(err)?;
            source = sc.cast().map_err(err)?;
            (w, h) = (nw.max(1), nh.max(1));
        }
        if let Some(d) = e.depth {
            let conv = f.CreateFormatConverter().map_err(err)?;
            conv.Initialize(&source, &d.format(), WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).map_err(err)?;
            source = conv.cast().map_err(err)?;
        }
        let stream: IStream = SHCreateMemStream(None).ok_or(t("Speicherstrom", "memory stream"))?;
        let enc = f.CreateEncoder(&target, std::ptr::null()).map_err(err)?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(err)?;
        let (mut fe, mut bag): (Option<IWICBitmapFrameEncode>, Option<IPropertyBag2>) = (None, None);
        enc.CreateNewFrame(&mut fe, &mut bag).map_err(err)?;
        let fe = fe.ok_or(t("Bild", "image"))?;
        if let (Some(q), Some(bag), true) = (e.quality, bag.as_ref(), target == GUID_ContainerFormatJpeg) {
            let mut name: Vec<u16> = "ImageQuality".encode_utf16().chain(Some(0)).collect();
            let opt = PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..Default::default() };
            let mut var = VARIANT::default();
            let inner = &mut *var.Anonymous.Anonymous;
            inner.vt = VT_R4;
            inner.Anonymous.fltVal = q.clamp(0.05, 1.0);
            let _ = bag.Write(1, &opt, &var);
        }
        fe.Initialize(bag.as_ref()).map_err(err)?;
        fe.SetSize(w, h).map_err(err)?;
        let _ = fe.SetResolution(dx, dy);
        let mut pf = source.GetPixelFormat().map_err(err)?;
        let wanted = pf;
        fe.SetPixelFormat(&mut pf).map_err(err)?;
        // Indiziert (GIF) aus Vollfarbe: Palette aus dem Bild (256 Farben) und mit Fehlerverteilung umrechnen.
        if pf == GUID_WICPixelFormat8bppIndexed && wanted != pf {
            let pal = f.CreatePalette().map_err(err)?;
            pal.InitializeFromBitmap(&source, 256, false).map_err(err)?;
            fe.SetPalette(&pal).map_err(err)?;
            let conv = f.CreateFormatConverter().map_err(err)?;
            conv.Initialize(&source, &pf, WICBitmapDitherTypeErrorDiffusion, &pal, 0.0, WICBitmapPaletteTypeCustom).map_err(err)?;
            source = conv.cast().map_err(err)?;
        } else if pf != wanted {
            // Der Encoder kann das Format nicht: auf sein Format umrechnen.
            let conv = f.CreateFormatConverter().map_err(err)?;
            conv.Initialize(&source, &pf, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).map_err(err)?;
            source = conv.cast().map_err(err)?;
        }
        if same {
            if let (Ok(br), Ok(bw)) = (frame.cast::<IWICMetadataBlockReader>(), fe.cast::<IWICMetadataBlockWriter>()) {
                let _ = bw.InitializeFromBlockReader(&br);
            }
        }
        fe.WriteSource(&source, std::ptr::null()).map_err(err)?;
        fe.Commit().map_err(err)?;
        enc.Commit().map_err(err)?;
        read_all(&stream)
    }
}

unsafe fn read_all(stream: &IStream) -> Result<Vec<u8>, String> {
    unsafe {
        let mut end = 0u64;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut end)).map_err(err)?;
        stream.Seek(0, STREAM_SEEK_SET, None).map_err(err)?;
        let mut out = vec![0u8; end as usize];
        let mut read = 0u32;
        stream.Read(out.as_mut_ptr().cast(), end as u32, Some(&mut read)).ok().map_err(err)?;
        out.truncate(read as usize);
        Ok(out)
    }
}

/// Auf höchstens `target` Bytes bringen: JPEG über die Qualität, sonst (und wenn das nicht reicht)
/// über kleinere Abmessungen. Liefert die Bytes im selben Format.
pub fn shrink(src: &Path, target: u64, shown: (u32, u32)) -> Result<Vec<u8>, String> {
    let out = ext(src).unwrap_or_default();
    let jpeg = container(&out) == Some(GUID_ContainerFormatJpeg);
    let mut best: Option<Vec<u8>> = None;
    if jpeg {
        for q in [0.9, 0.8, 0.7, 0.6, 0.5, 0.4] {
            let b = encode(src, &out, &Edit { quality: Some(q), ..Default::default() })?;
            if b.len() as u64 <= target {
                return Ok(b);
            }
            best = Some(b);
        }
    }
    let (mut w, mut h) = shown;
    for _ in 0..6 {
        let len = best.as_ref().map_or_else(|| std::fs::metadata(src).map_or(target * 2, |m| m.len()), |b| b.len() as u64);
        let k = ((target as f64 / len.max(1) as f64).sqrt() * 0.95).clamp(0.2, 0.95);
        (w, h) = (((w as f64 * k) as u32).max(16), ((h as f64 * k) as u32).max(16));
        let b = encode(src, &out, &Edit { size: Some((w, h)), quality: jpeg.then_some(0.8), ..Default::default() })?;
        if b.len() as u64 <= target {
            return Ok(b);
        }
        best = Some(b);
    }
    Err(t("Diese Dateigröße ist nicht erreichbar.", "This file size cannot be reached.").into())
}

/// Auflösung setzen: nur JPEG und PNG, ohne Neukodieren (verlustfrei).
pub fn with_dpi(src: &Path, dpi: u16) -> Result<Vec<u8>, String> {
    let mut bytes = std::fs::read(src).map_err(|e| e.to_string())?;
    if afv_core::imgmeta::set_jpeg_dpi(&mut bytes, dpi) || afv_core::imgmeta::set_png_dpi(&mut bytes, dpi) {
        Ok(bytes)
    } else {
        Err(t("Die Auflösung lässt sich nur bei JPEG und PNG ändern.", "The resolution can only be changed for JPEG and PNG.").into())
    }
}

/// Lässt sich die Auflösung ohne Neukodieren setzen?
pub fn dpi_editable(path: &Path) -> bool {
    ext(path).is_some_and(|e| matches!(e.as_str(), "jpg" | "jpeg" | "jpe" | "jfif" | "png"))
}

/// Bytes nach `dst` schreiben: erst eine Zwischendatei daneben, dann ersetzen (nie halb geschrieben).
pub fn save(bytes: &[u8], dst: &Path) -> Result<(), String> {
    let mut tmp = dst.as_os_str().to_owned();
    tmp.push(".afv-neu");
    let tmp = PathBuf::from(tmp);
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    replace(&tmp, dst)
}

/// `dst` durch `tmp` ersetzen wie Windows: Attribute, Berechtigungen und Erstelldatum der alten Datei bleiben.
/// Gibt es `dst` nicht, wird `tmp` nur umbenannt. Danach ist `tmp` weg, außer es wäre sonst alles verloren.
pub fn replace(tmp: &Path, dst: &Path) -> Result<(), String> {
    use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
    let res = if dst.exists() { unsafe { ReplaceFileW(&HSTRING::from(dst.as_os_str()), &HSTRING::from(tmp.as_os_str()), PCWSTR::null(), REPLACEFILE_IGNORE_MERGE_ERRORS, None, None) }.map_err(err) } else { Ok(()) };
    // Scheitert Windows mittendrin, kann das Original schon weg sein: Dann ist `tmp` die einzige Fassung.
    if !dst.exists() {
        return std::fs::rename(tmp, dst).map_err(|e| e.to_string());
    }
    if res.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    res
}

/// „Foto (JPEG)“ und „Foto (JPEG 2)“ ohne die Klammer vom letzten Umwandeln: nur ein Typ bleibt stehen.
fn without_format(stem: &str) -> &str {
    let mut s = stem;
    while let Some((head, inner)) = s.strip_suffix(')').and_then(|r| r.rsplit_once(" (")) {
        let ours = crate::convert::is_type_name(inner.rsplit_once(' ').filter(|(_, n)| n.bytes().all(|c| c.is_ascii_digit())).map_or(inner, |(n, _)| n));
        if !ours || head.is_empty() {
            break;
        }
        s = head;
    }
    s
}

/// Freier Name neben `path`: „Name (Zusatz).ext“, bei Bedarf mit Zähler.
pub fn sibling(path: &Path, note: &str, ext: &str) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = if crate::convert::is_type_name(note) { without_format(&stem) } else { &stem };
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem} ({note}).{ext}") } else { format!("{stem} ({note} {n}).{ext}") };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_format_in_brackets() {
        for (a, b) in [
            ("Foto", "Foto"),
            ("Foto (JPEG)", "Foto"),
            ("Foto (JPEG) (PNG 2)", "Foto"),
            ("Foto (JPEG XR)", "Foto"),
            ("Foto (Urlaub)", "Foto (Urlaub)"),
            ("Foto (Urlaub) (GIF)", "Foto (Urlaub)"),
            ("Foto (PNGs)", "Foto (PNGs)"),
            ("Foto (TXT 3)", "Foto"),
        ] {
            assert_eq!(super::without_format(a), b);
        }
    }
}
