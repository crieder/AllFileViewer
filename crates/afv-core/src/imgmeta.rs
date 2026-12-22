//! Auflösung (dpi) in JPEG und PNG ändern, ohne die Bilddaten neu zu kodieren: JFIF-Kopf,
//! EXIF-Auflösung bzw. der PNG-Block `pHYs` werden direkt in den Bytes gesetzt.

/// JPEG: JFIF-Dichte und EXIF-Auflösung (IFD0) auf `dpi` setzen; fehlt beides, wird ein JFIF-Kopf
/// eingefügt. false = kein JPEG.
pub fn set_jpeg_dpi(b: &mut Vec<u8>, dpi: u16) -> bool {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    let mut found = false;
    let mut i = 2;
    while i + 4 <= b.len() && b[i] == 0xFF {
        let marker = b[i + 1];
        // Start der Bilddaten: keine Kopfdaten mehr.
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        let (seg, end) = (i + 4, (i + 2 + len).min(b.len()));
        if marker == 0xE0 && b.get(seg..seg + 5) == Some(b"JFIF\0") && seg + 12 <= end {
            b[seg + 7] = 1; // Einheit: Zoll
            b[seg + 8..seg + 10].copy_from_slice(&dpi.to_be_bytes());
            b[seg + 10..seg + 12].copy_from_slice(&dpi.to_be_bytes());
            found = true;
        }
        if marker == 0xE1 && seg + 6 <= end && b.get(seg..seg + 6) == Some(b"Exif\0\0") {
            found |= exif_dpi(&mut b[seg + 6..end], dpi);
        }
        i += 2 + len;
    }
    if !found {
        let mut app0 = vec![0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 1];
        app0.extend_from_slice(&dpi.to_be_bytes());
        app0.extend_from_slice(&dpi.to_be_bytes());
        app0.extend_from_slice(&[0, 0]);
        b.splice(2..2, app0);
    }
    true
}

/// XResolution, YResolution (RATIONAL) und ResolutionUnit im ersten IFD eines TIFF-Blocks.
fn exif_dpi(t: &mut [u8], dpi: u16) -> bool {
    let le = match t.get(0..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return false,
    };
    let rd16 = |t: &[u8], o: usize| t.get(o..o + 2).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) });
    let rd32 = |t: &[u8], o: usize| {
        t.get(o..o + 4).map(|s| if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
    };
    let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let Some(ifd) = rd32(t, 4).map(|o| o as usize) else { return false };
    let Some(n) = rd16(t, ifd) else { return false };
    let mut hit = false;
    for k in 0..n as usize {
        let e = ifd + 2 + k * 12;
        let (Some(tag), Some(ty)) = (rd16(t, e), rd16(t, e + 2)) else { break };
        match (tag, ty) {
            (0x011A | 0x011B, 5) => {
                let Some(off) = rd32(t, e + 8).map(|o| o as usize) else { continue };
                if off + 8 <= t.len() {
                    t[off..off + 4].copy_from_slice(&w32(dpi as u32));
                    t[off + 4..off + 8].copy_from_slice(&w32(1));
                    hit = true;
                }
            }
            (0x0128, 3) if e + 10 <= t.len() => {
                t[e + 8..e + 10].copy_from_slice(&w16(2));
            }
            _ => {}
        }
    }
    hit
}

/// PNG: Block `pHYs` (Pixel je Meter) setzen bzw. nach IHDR einfügen. false = kein PNG.
pub fn set_png_dpi(b: &mut Vec<u8>, dpi: u16) -> bool {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if !b.starts_with(&SIG) {
        return false;
    }
    let ppm = (dpi as f64 / 0.0254).round() as u32;
    let mut data = Vec::with_capacity(9);
    data.extend_from_slice(&ppm.to_be_bytes());
    data.extend_from_slice(&ppm.to_be_bytes());
    data.push(1); // Einheit: Meter
    let mut chunk = Vec::with_capacity(21);
    chunk.extend_from_slice(&9u32.to_be_bytes());
    chunk.extend_from_slice(b"pHYs");
    chunk.extend_from_slice(&data);
    chunk.extend_from_slice(&crc32(&chunk[4..]).to_be_bytes());
    let mut i = 8;
    let mut after_ihdr = None;
    while i + 8 <= b.len() {
        let len = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        let kind = &b[i + 4..i + 8];
        let end = i + 12 + len;
        if kind == b"pHYs" && end <= b.len() {
            b.splice(i..end, chunk);
            return true;
        }
        if kind == b"IHDR" {
            after_ihdr = Some(end);
        }
        if kind == b"IDAT" || kind == b"IEND" {
            break;
        }
        i = end;
    }
    match after_ihdr.filter(|&e| e <= b.len()) {
        Some(at) => {
            b.splice(at..at, chunk);
            true
        }
        None => false,
    }
}

/// CRC-32 (PNG, ZIP).
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &byte in data {
        c ^= byte as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_known_value() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }

    #[test]
    fn jpeg_jfif_and_exif() {
        // SOI, JFIF (72 dpi), EXIF mit XResolution 72/1 (Little Endian), SOS.
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 1, 0, 72, 0, 72, 0, 0];
        let mut tiff = b"II".to_vec();
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x011Au16.to_le_bytes());
        tiff.extend_from_slice(&5u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(&72u32.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        let len = (2 + 6 + tiff.len()) as u16;
        j.extend_from_slice(&[0xFF, 0xE1]);
        j.extend_from_slice(&len.to_be_bytes());
        j.extend_from_slice(b"Exif\0\0");
        let exif_at = j.len();
        j.extend_from_slice(&tiff);
        j.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02]);
        assert!(set_jpeg_dpi(&mut j, 300));
        assert_eq!(&j[14..18], &[1, 44, 1, 44]);
        assert_eq!(&j[exif_at + 26..exif_at + 30], &300u32.to_le_bytes());
    }

    #[test]
    fn jpeg_without_header_gets_jfif() {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02];
        assert!(set_jpeg_dpi(&mut j, 150));
        assert_eq!(&j[2..8], &[0xFF, 0xE0, 0x00, 0x10, b'J', b'F']);
        assert_eq!(&j[14..18], &[0, 150, 0, 150]);
        assert!(!set_jpeg_dpi(&mut b"GIF89a".to_vec(), 72));
    }

    #[test]
    fn png_inserts_and_replaces_phys() {
        let mut p = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        p.extend_from_slice(&13u32.to_be_bytes());
        p.extend_from_slice(b"IHDR");
        p.extend_from_slice(&[0; 13]);
        p.extend_from_slice(&[0; 4]);
        p.extend_from_slice(&0u32.to_be_bytes());
        p.extend_from_slice(b"IEND");
        p.extend_from_slice(&0xAE42_6082u32.to_be_bytes());
        let base = p.len();
        assert!(set_png_dpi(&mut p, 96));
        assert_eq!(p.len(), base + 21);
        assert_eq!(&p[37..41], b"pHYs");
        assert_eq!(u32::from_be_bytes([p[41], p[42], p[43], p[44]]), 3780);
        assert!(set_png_dpi(&mut p, 300));
        assert_eq!(p.len(), base + 21);
        assert_eq!(u32::from_be_bytes([p[41], p[42], p[43], p[44]]), 11811);
    }
}
