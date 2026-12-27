//! ZIP/CBZ ohne Entpacken: Bilder darin werden Seiten, in natürlicher Reihenfolge.

use crate::lang::t;
use crate::tr;
use std::cmp::Ordering;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::formats::is_archive_image;

pub struct Archive {
    zip: zip::ZipArchive<File>,
    /// Index im ZIP und Name je Seite.
    pub pages: Vec<(usize, String)>,
}

impl Archive {
    pub fn open(path: &Path) -> Result<Archive, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| tr!("Kein lesbares ZIP: {e}", "Not a readable ZIP: {e}"))?;
        let mut pages = Vec::new();
        for i in 0..zip.len() {
            let Ok(f) = zip.by_index_raw(i) else { continue };
            let Ok(name) = f.name().map(|n| n.into_owned()) else { continue };
            // Mac-Ressourcen („__MACOSX/…“) sind keine Seiten.
            if !f.is_dir() && is_archive_image(&name) && !name.starts_with("__MACOSX") {
                pages.push((i, name));
            }
        }
        pages.sort_by(|a, b| natural_cmp(&a.1, &b.1));
        Ok(Archive { zip, pages })
    }

    /// Alle Einträge (Name, Größe) für die Inhaltsliste.
    pub fn entries(&mut self) -> Vec<(String, u64)> {
        (0..self.zip.len())
            .filter_map(|i| {
                let f = self.zip.by_index_raw(i).ok()?;
                (!f.is_dir()).then(|| (f.name().map(|n| n.into_owned()).unwrap_or_default(), f.size()))
            })
            .collect()
    }

    /// Die ersten `limit` Bytes einer Seite (für die Bildgröße), oder alles bei `usize::MAX`.
    pub fn read(&mut self, page: usize, limit: usize) -> Result<Vec<u8>, String> {
        let (index, _) = self.pages.get(page).ok_or(t("Seite fehlt", "Page missing"))?;
        let f = self.zip.by_index(*index).map_err(|e| e.to_string())?;
        let mut buf = Vec::with_capacity((f.size() as usize).min(limit).min(64 << 20));
        f.take(limit as u64).read_to_end(&mut buf).map_err(|e| e.to_string())?;
        Ok(buf)
    }
}

/// Alle Dateien eines ZIP nach `dir` entpacken (Update-Paket). Pfade außerhalb von `dir` werden abgelehnt.
pub fn extract_all(zip_path: &Path, dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| tr!("Kein lesbares ZIP: {e}", "Not a readable ZIP: {e}"))?;
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        if f.is_dir() {
            continue;
        }
        let rel = f.enclosed_name().ok_or_else(|| tr!("Unzulässiger Pfad im ZIP: {}", "Invalid path in the ZIP: {}", f.name().unwrap_or_default()))?;
        let target = dir.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut w = File::create(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        std::io::copy(&mut f, &mut w).map_err(|e| format!("{}: {e}", target.display()))?;
        out.push(target);
    }
    Ok(out)
}

fn num(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut s = String::new();
    while let Some(c) = it.next_if(|c| c.is_ascii_digit()) {
        s.push(c);
    }
    s
}

/// Wie der Explorer: Ziffernfolgen als Zahlen, sonst ohne Groß-/Kleinschreibung.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let (m, n) = (num(&mut x), num(&mut y));
                let (mt, nt) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let o = mt.len().cmp(&nt.len()).then_with(|| mt.cmp(nt)).then_with(|| m.len().cmp(&n.len()));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Bildgröße aus dem Dateikopf (JPEG, PNG, GIF, BMP, WebP), ohne zu dekodieren.
/// Größe wie angezeigt: bei JPEG mit EXIF-Drehung um 90° (Ausrichtung 5–8) vertauscht.
pub fn image_size(d: &[u8]) -> Option<(u32, u32)> {
    let be16 = |i: usize| Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]) as u32);
    let le16 = |i: usize| Some(u16::from_le_bytes([*d.get(i)?, *d.get(i + 1)?]) as u32);
    let be32 = |i: usize| Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?));
    let le32 = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?));
    let le24 = |i: usize| Some(le32(i)? & 0xFF_FFFF);
    if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be32(16)?, be32(20)?));
    }
    if d.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if d.starts_with(b"BM") {
        return Some((le32(18)?, (le32(22)? as i32).unsigned_abs()));
    }
    if d.starts_with(b"RIFF") && d.get(8..12) == Some(&b"WEBP"[..]) {
        return match d.get(12..16)? {
            b"VP8 " => Some((le16(26)? & 0x3FFF, le16(28)? & 0x3FFF)),
            b"VP8L" => {
                let b = le32(21)?;
                Some(((b & 0x3FFF) + 1, ((b >> 14) & 0x3FFF) + 1))
            }
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            _ => None,
        };
    }
    if d.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        let mut turned = false;
        while i + 9 < d.len() {
            if d[i] != 0xFF {
                return None;
            }
            let m = d[i + 1];
            match m {
                0xFF => i += 1,
                0xD8 | 0x01 | 0xD0..=0xD7 => i += 2,
                0xC0..=0xCF if !matches!(m, 0xC4 | 0xC8 | 0xCC) => {
                    let (w, h) = (be16(i + 7)?, be16(i + 5)?);
                    return Some(if turned { (h, w) } else { (w, h) });
                }
                _ => {
                    let len = be16(i + 2)? as usize;
                    if m == 0xE1 {
                        let seg = d.get(i + 4..(i + 2 + len).min(d.len()))?;
                        turned |= exif_orientation(seg).is_some_and(|o| (5..=8).contains(&o));
                    }
                    i += 2 + len;
                }
            }
        }
    }
    None
}

/// EXIF-Ausrichtung (Tag 274) aus dem Inhalt eines JPEG-APP1-Segments.
pub fn exif_orientation(seg: &[u8]) -> Option<u16> {
    let t = seg.strip_prefix(b"Exif\0\0")?;
    let le = match t.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |i: usize| t.get(i..i + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let u32_at = |i: usize| t.get(i..i + 4).map(|b| {
        let a = [b[0], b[1], b[2], b[3]];
        if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }
    });
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    (0..n).map(|k| ifd + 2 + k * 12).find(|&e| u16_at(e) == Some(0x0112)).and_then(|e| u16_at(e + 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["Seite 10.jpg", "seite 2.jpg", "Seite 1.jpg", "a/001.png", "a/01.png"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a/01.png", "a/001.png", "Seite 1.jpg", "seite 2.jpg", "Seite 10.jpg"]);
    }

    #[test]
    fn jpeg_exif_rotation_swaps_size() {
        // APP1 mit EXIF (Big Endian, ein Eintrag: Ausrichtung 6), dann SOF0 mit 40 × 30.
        let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01".to_vec();
        tiff.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0]);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(&tiff);
        assert_eq!(exif_orientation(&app1), Some(6));
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpg.extend(((app1.len() + 2) as u16).to_be_bytes());
        jpg.extend(&app1);
        jpg.extend([0xFF, 0xC0, 0, 11, 8, 0, 30, 0, 40, 3, 0, 0, 0, 0]);
        assert_eq!(image_size(&jpg), Some((30, 40)));
    }

    #[test]
    fn sizes_from_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&640u32.to_be_bytes());
        png.extend_from_slice(&480u32.to_be_bytes());
        assert_eq!(image_size(&png), Some((640, 480)));
        let gif = b"GIF89a\x20\x03\x58\x02";
        assert_eq!(image_size(gif), Some((800, 600)));
        // JPEG: SOI, APP0 (Länge 16), SOF0 mit 600×800 (Höhe, Breite)
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16];
        jpg.extend_from_slice(&[0; 14]);
        jpg.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8, 0x02, 0x58, 0x03, 0x20, 3]);
        jpg.extend_from_slice(&[0; 12]);
        assert_eq!(image_size(&jpg), Some((800, 600)));
        assert_eq!(image_size(b"nichts"), None);
    }
}
