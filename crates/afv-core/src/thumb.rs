//! Eingebettete Vorschaubilder aus CAD-Dateien (DWG, SKP, F3D/F3Z, DWF, DWFx).
//! Liefert die Bytes einer PNG- oder BMP-Datei, die WIC dekodiert. Nur Dateianalyse
//! nach öffentlich beschriebenen Formaten, nichts davon zeichnet die Zeichnung selbst.

use std::io::{Cursor, Read};

/// Vorschaubild aus den Bytes einer Datei, je nach Endung (klein geschrieben).
pub fn extract(ext: &str, data: &[u8]) -> Option<Vec<u8>> {
    match ext {
        "dwg" => dwg(data),
        "skp" => skp(data),
        "f3d" | "dwfx" => zip_image(data, false),
        // F3Z: Archiv aus mehreren F3D; das Bild steckt im ersten F3D.
        "f3z" => zip_image(data, true),
        // DWF 6: „(DWF V06.00)“, danach ein ZIP. Je nach Schreiber zählen die Offsets ab Dateianfang
        // oder ab dem ZIP; beides versuchen.
        "dwf" => zip_image(data, false).or_else(|| zip_image(data.get(data.windows(4).position(|w| w == b"PK\x03\x04")?..)?, false)),
        _ => None,
    }
}

/// DWG ab R13 (AC1012): Bei 0x0D steht der Zeiger auf den Bildbereich. Dort folgen 16 Byte
/// Kennung, die Gesamtgröße (u32), die Zahl der Einträge (u8) und je Eintrag Typ (u8),
/// Start (u32) und Größe (u32). Typ 2 = BMP ohne Dateikopf, 6 = PNG, 3 = WMF (nicht genutzt).
/// R12 und älter haben kein solches Bild.
fn dwg(d: &[u8]) -> Option<Vec<u8>> {
    if d.len() < 0x11 || !d.starts_with(b"AC10") || &d[..6] < &b"AC1012"[..] {
        return None;
    }
    let u32_at = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let p = u32_at(0x0D)?;
    let n = *d.get(p + 20)? as usize;
    let mut q = p + 21;
    let (mut png, mut bmp) = (None, None);
    for _ in 0..n {
        let (code, start, size) = (*d.get(q)?, u32_at(q + 1)?, u32_at(q + 5)?);
        q += 9;
        let body = d.get(start..start.checked_add(size)?)?;
        match code {
            6 => png = Some(body),
            2 => bmp = Some(body),
            _ => {}
        }
    }
    if let Some(p) = png.filter(|p| p.starts_with(PNG)) {
        return Some(p.to_vec());
    }
    dib_to_bmp(bmp?)
}

/// Einem DIB (BITMAPINFOHEADER + Palette + Pixel) den 14-Byte-Dateikopf voranstellen.
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let hdr = u32::from_le_bytes(dib.get(0..4)?.try_into().ok()?) as usize;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?) as usize;
    let used = u32::from_le_bytes(dib.get(32..36)?.try_into().ok()?) as usize;
    if hdr < 40 || dib.len() <= hdr {
        return None;
    }
    let colors = if used > 0 { used } else if bits <= 8 { 1 << bits } else { 0 };
    let off = 14 + hdr + colors * 4;
    let mut out = Vec::with_capacity(14 + dib.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(off as u32).to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// SketchUp: Das Vorschaubild ist ein PNG direkt in der Datei. Das größte vollständige PNG nehmen.
fn skp(d: &[u8]) -> Option<Vec<u8>> {
    let mut best: Option<&[u8]> = None;
    let mut i = 0;
    while let Some(s) = d[i..].windows(8).position(|w| w == PNG).map(|s| s + i) {
        let Some(e) = d[s..].windows(8).position(|w| w == b"IEND\xAE\x42\x60\x82").map(|e| s + e + 8) else { break };
        if best.is_none_or(|b| e - s > b.len()) {
            best = Some(&d[s..e]);
        }
        i = e;
    }
    best.map(<[u8]>::to_vec)
}

/// ZIP-Container (F3D/F3Z, DWF, DWFx): bevorzugt ein Eintrag mit „thumbnail“ oder „preview“
/// im Namen, sonst das größte PNG/JPEG.
fn zip_image(d: &[u8], nested: bool) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(Cursor::new(d)).ok()?;
    let mut pick: Option<(bool, u64, usize)> = None;
    let mut inner = None;
    for i in 0..z.len() {
        let f = z.by_index_raw(i).ok()?;
        let name = f.name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
        if nested && inner.is_none() && name.ends_with(".f3d") {
            inner = Some(i);
        }
        if !(name.ends_with(".png") || name.ends_with(".jpg") || name.ends_with(".jpeg")) {
            continue;
        }
        if f.size() == 0 {
            continue;
        }
        let named = name.contains("thumbnail") || name.contains("preview");
        let key = (named, f.size(), i);
        if pick.is_none_or(|p| (key.0, key.1) > (p.0, p.1)) {
            pick = Some(key);
        }
    }
    let read = |z: &mut zip::ZipArchive<Cursor<&[u8]>>, i: usize| -> Option<Vec<u8>> {
        let mut f = z.by_index(i).ok()?;
        let mut out = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut out).ok()?;
        Some(out)
    };
    match (pick, inner) {
        (Some(p), _) => read(&mut z, p.2),
        (None, Some(i)) => zip_image(&read(&mut z, i)?, false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kleine DWG-Attrappe mit einem Bildbereich nach dem öffentlichen Aufbau.
    fn fake_dwg(code: u8, body: &[u8]) -> Vec<u8> {
        let mut d = b"AC1032".to_vec();
        d.resize(0x0D, 0);
        let p = 0x20u32;
        d.extend_from_slice(&p.to_le_bytes());
        d.resize(p as usize, 0);
        d.extend_from_slice(&[0x1F; 16]);
        d.extend_from_slice(&0u32.to_le_bytes());
        d.push(1);
        let start = p as usize + 21 + 9;
        d.push(code);
        d.extend_from_slice(&(start as u32).to_le_bytes());
        d.extend_from_slice(&(body.len() as u32).to_le_bytes());
        d.extend_from_slice(body);
        d
    }

    #[test]
    fn dwg_png() {
        let png = [PNG, b"rest"].concat();
        assert_eq!(extract("dwg", &fake_dwg(6, &png)), Some(png));
    }

    #[test]
    fn dwg_bmp_gets_header() {
        let mut dib = vec![0u8; 40 + 4 * 256 + 16];
        dib[0] = 40;
        dib[14] = 8;
        let bmp = extract("dwg", &fake_dwg(2, &dib)).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 14 + 40 + 1024);
        assert_eq!(bmp.len(), 14 + dib.len());
    }

    #[test]
    fn dwg_old_or_broken() {
        assert_eq!(extract("dwg", b"AC1009 alte Zeichnung ohne Bild"), None);
        assert_eq!(extract("dwg", &fake_dwg(6, b"kein png")[..40]), None);
    }

    #[test]
    fn skp_largest_png() {
        let small = [PNG, b"a", b"IEND\xAE\x42\x60\x82"].concat();
        let big = [PNG, b"groesser", b"IEND\xAE\x42\x60\x82"].concat();
        let d = [b"xx".as_slice(), &small, b"yy", &big, b"zz"].concat();
        assert_eq!(extract("skp", &d), Some(big));
    }
}
