//! Audio-Wellenform: Spitzenwerte je Block sammeln und in beliebiger Größe zeichnen.

/// Abtastwerte je Block (je Kanal). 1 h bei 48 kHz ergibt etwa 675 000 Blöcke (5 MB).
pub const BLOCK: usize = 256;

#[derive(Default)]
pub struct Wave {
    /// Kleinster und größter Wert je Block, über alle Kanäle.
    pub peaks: Vec<(f32, f32)>,
    channels: u32,
    cur: (f32, f32),
    in_block: usize,
}

impl Wave {
    pub fn new(channels: u32) -> Wave {
        Wave { channels: channels.max(1), ..Default::default() }
    }

    /// Verschachtelte f32-Werte (alle Kanäle) anhängen.
    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks(self.channels as usize) {
            for &s in frame {
                self.cur.0 = self.cur.0.min(s);
                self.cur.1 = self.cur.1.max(s);
            }
            self.in_block += 1;
            if self.in_block == BLOCK {
                self.flush();
            }
        }
    }

    /// Angefangenen Block abschließen (am Dateiende).
    pub fn finish(&mut self) {
        if self.in_block > 0 {
            self.flush();
        }
    }

    fn flush(&mut self) {
        self.peaks.push(self.cur);
        self.cur = (0.0, 0.0);
        self.in_block = 0;
    }

    /// BGRA (vormultipliziert, deckend) in `w`×`h`: dunkle Fläche, Mittellinie, Wellenform.
    /// `total`: erwartete Blöcke insgesamt; solange noch dekodiert wird, bleibt rechts Platz.
    pub fn render(&self, w: u32, h: u32, total: usize) -> Vec<u8> {
        const BG: [u8; 4] = [0x2e, 0x1a, 0x14, 0xff];
        const MID: [u8; 4] = [0x5a, 0x44, 0x3a, 0xff];
        const FG: [u8; 4] = [0xff, 0x86, 0x9a, 0xff];
        let (w, h) = (w.max(1) as usize, h.max(1) as usize);
        let mut px = BG.repeat(w * h);
        let mut put = |x: usize, y0: usize, y1: usize, c: [u8; 4]| {
            for y in y0.min(h - 1)..=y1.min(h - 1) {
                let o = (y * w + x) * 4;
                px[o..o + 4].copy_from_slice(&c);
            }
        };
        let mid = h / 2;
        let have = self.peaks.len();
        let n = total.max(have);
        for x in 0..w {
            put(x, mid, mid, MID);
            // Blöcke dieser Spalte zusammenfassen (mindestens einer).
            let a = x * n / w;
            if a >= have {
                continue;
            }
            let b = ((x + 1) * n / w).max(a + 1).min(have);
            let (lo, hi) = self.peaks[a..b].iter().fold((0.0f32, 0.0f32), |(l, u), p| (l.min(p.0), u.max(p.1)));
            let y = |v: f32| ((1.0 - v.clamp(-1.0, 1.0)) * 0.5 * (h - 1) as f32).round() as usize;
            put(x, y(hi), y(lo), FG);
        }
        px
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_per_block_and_render() {
        let mut w = Wave::new(2);
        // Ein Block Stille, dann ein Block mit ±0,5 (Stereo, verschachtelt).
        w.push(&vec![0.0; BLOCK * 2]);
        w.push(&[0.5, -0.5].repeat(BLOCK));
        w.push(&[0.25, 0.25]);
        w.finish();
        assert_eq!(w.peaks, vec![(0.0, 0.0), (-0.5, 0.5), (0.0, 0.25)]);
        let px = w.render(3, 9, 0);
        assert_eq!(px.len(), 3 * 9 * 4);
        // Spalte 1, oberste Zeile: Hintergrund; Zeile 2 (Wert 0,5): Wellenfarbe.
        assert_eq!(&px[(0 * 3 + 1) * 4..][..4], &[0x2e, 0x1a, 0x14, 0xff]);
        assert_eq!(&px[(2 * 3 + 1) * 4..][..4], &[0xff, 0x86, 0x9a, 0xff]);
        // Noch nicht dekodiert (6 Blöcke erwartet): rechte Hälfte nur Mittellinie.
        let px = w.render(2, 9, 6);
        assert_eq!(&px[(2 * 2 + 1) * 4..][..4], &[0x2e, 0x1a, 0x14, 0xff]);
    }
}
