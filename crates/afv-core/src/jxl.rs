//! JPEG XL über jxl-oxide. Die Größe steht nach dem Öffnen fest, dekodiert wird beim ersten Rendern.

use crate::tr;
use std::path::Path;

use jxl_oxide::JxlImage;

pub struct Jxl {
    img: JxlImage,
}

impl Jxl {
    pub fn open(path: &Path) -> Result<Jxl, String> {
        let img = JxlImage::builder().open(path).map_err(|e| tr!("JPEG XL nicht lesbar: {e}", "JPEG XL not readable: {e}"))?;
        Ok(Jxl { img })
    }

    /// Aus dem Speicher (JPEG XL in einem Archiv).
    pub fn from_bytes(data: &[u8]) -> Result<Jxl, String> {
        let img = JxlImage::builder().read(data).map_err(|e| tr!("JPEG XL nicht lesbar: {e}", "JPEG XL not readable: {e}"))?;
        Ok(Jxl { img })
    }

    /// Größe in Pixeln, Ausrichtung berücksichtigt.
    pub fn size(&self) -> (u32, u32) {
        (self.img.width(), self.img.height())
    }

    /// Erstes Bild in voller Größe als BGRA (vormultipliziert).
    pub fn pixels(&self) -> Result<(u32, u32, Vec<u8>), String> {
        let render = self.img.render_frame(0).map_err(|e| e.to_string())?;
        let mut stream = render.stream();
        let (w, h, c) = (stream.width(), stream.height(), stream.channels() as usize);
        let mut buf = vec![0u8; w as usize * h as usize * c];
        stream.write_to_buffer(&mut buf);
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for px in buf.chunks_exact(c.max(1)) {
            let (r, g, b, a) = match c {
                1 => (px[0], px[0], px[0], 255),
                2 => (px[0], px[0], px[0], px[1]),
                3 => (px[0], px[1], px[2], 255),
                // RGBA; bei CMYK-Bildern (selten) stimmen die Farben nicht, das Bild bleibt aber sichtbar.
                _ => (px[0], px[1], px[2], px[3]),
            };
            let pm = |v: u8| ((v as u16 * a as u16 + 127) / 255) as u8;
            out.extend_from_slice(&[pm(b), pm(g), pm(r), a]);
        }
        Ok((w, h, out))
    }
}
