//! Mehrfachansicht: mehrere Seiten oder Dateien gleichzeitig, als Raster aus Spalten und Zeilen.

use crate::view::Rect;

/// Raster (Spalten, Zeilen) zur Taste 2, 3, 4, 6, 8, 9 und zu 16 (4 × 4, nur über das Kontextmenü);
/// 1 und alle anderen Werte: keine Mehrfachansicht.
pub fn layout(key: u32) -> Option<(usize, usize)> {
    Some(match key {
        2 => (2, 1),
        3 => (3, 1),
        4 => (2, 2),
        6 => (3, 2),
        8 => (4, 2),
        9 => (3, 3),
        16 => (4, 4),
        _ => return None,
    })
}

/// Raster an die Fläche anpassen. Auf Querformat bis etwa 16:10 bzw. 16:9 gilt `base`; Hochformat
/// tauscht Spalten und Zeilen; auf sehr breiten Flächen (ab 2:1) darf alles in eine Zeile, wenn
/// Inhalte mit dem Seitenverhältnis `aspect` (Breite/Höhe) dann größer erscheinen.
pub fn adapt(base: (usize, usize), vw: f32, vh: f32, aspect: f32, gap: f32) -> (usize, usize) {
    let (c, r) = base;
    let screen = vw / vh.max(1.0);
    if screen < 1.0 {
        return (r, c);
    }
    if screen < 2.0 {
        return base;
    }
    let shown = |(cc, rr): (usize, usize)| {
        // In großen Einheiten, damit `fit` nicht auf mindestens 1 rundet.
        let f = fit(aspect.max(0.01) * 1000.0, 1000.0, cells(cc, rr, vw, vh, gap)[0], true);
        f.w * f.h
    };
    [(c, r), (c * r, 1)].into_iter().max_by(|a, b| shown(*a).total_cmp(&shown(*b))).unwrap_or(base)
}

/// Zellen von links oben nach rechts unten, mit `gap` Abstand (auch zum Rand).
pub fn cells(cols: usize, rows: usize, vw: f32, vh: f32, gap: f32) -> Vec<Rect> {
    let cw = ((vw - gap * (cols as f32 + 1.0)) / cols as f32).max(1.0);
    let ch = ((vh - gap * (rows as f32 + 1.0)) / rows as f32).max(1.0);
    (0..rows)
        .flat_map(|r| (0..cols).map(move |c| (r, c)))
        .map(|(r, c)| Rect { x: gap + c as f32 * (cw + gap), y: gap + r as f32 * (ch + gap), w: cw, h: ch })
        .collect()
}

/// Inhalt der Größe `w` × `h` mittig in die Zelle einpassen; `upscale` erlaubt Vergrößern über 100 %.
pub fn fit(w: f32, h: f32, cell: Rect, upscale: bool) -> Rect {
    let mut s = (cell.w / w.max(1.0)).min(cell.h / h.max(1.0));
    if !upscale {
        s = s.min(1.0);
    }
    let (fw, fh) = (w * s, h * s);
    Rect { x: cell.x + (cell.w - fw) / 2.0, y: cell.y + (cell.h - fh) / 2.0, w: fw, h: fh }
}

/// Erste Seite der nächsten bzw. vorigen Ansicht mit `n` Seiten; `None` = schon am Ende bzw. Anfang.
pub fn step(first: usize, n: usize, count: usize, forward: bool) -> Option<usize> {
    if forward {
        (first + n < count).then_some(first + n)
    } else {
        (first > 0).then(|| first.saturating_sub(n))
    }
}

/// Erste Seite der letzten Ansicht (beim Rückwärtsblättern aus der nächsten Datei).
pub fn last_first(n: usize, count: usize) -> usize {
    count.saturating_sub(1) / n * n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!(layout(1), None);
        assert_eq!(layout(5), None);
        assert_eq!(layout(4), Some((2, 2)));
        assert_eq!(layout(8), Some((4, 2)));
        for k in [2, 3, 4, 6, 8, 9, 16] {
            let (c, r) = layout(k).unwrap();
            assert_eq!(c * r, k as usize);
        }
    }

    #[test]
    fn adapt_to_screen() {
        let a4 = 210.0 / 297.0;
        // 16:9 wie vorgegeben, auch bei Hochformat-Seiten.
        for k in [2, 3, 4, 6, 8, 9] {
            let base = layout(k).unwrap();
            assert_eq!(adapt(base, 1920.0, 1080.0, a4, 8.0), base);
        }
        // Hochformat-Bildschirm: Spalten und Zeilen getauscht.
        assert_eq!(adapt((3, 2), 1080.0, 1920.0, a4, 8.0), (2, 3));
        assert_eq!(adapt((4, 2), 1080.0, 1920.0, 1.5, 8.0), (2, 4));
        // 21:9: Hochformat-Seiten in eine Zeile, Querformat-Fotos bleiben 2 × 2.
        assert_eq!(adapt((2, 2), 3440.0, 1440.0, a4, 8.0), (4, 1));
        assert_eq!(adapt((2, 2), 3440.0, 1440.0, 1.5, 8.0), (2, 2));
    }

    #[test]
    fn cells_and_fit() {
        let c = cells(2, 2, 1010.0, 810.0, 10.0);
        assert_eq!(c.len(), 4);
        assert_eq!(c[0], Rect { x: 10.0, y: 10.0, w: 490.0, h: 390.0 });
        assert_eq!(c[3].x, 510.0);
        let f = fit(980.0, 390.0, c[0], false);
        assert_eq!((f.w, f.h), (490.0, 195.0));
        assert_eq!(f.y, 10.0 + 97.5);
        // Kleines Foto bleibt in Originalgröße, Vektorseite wird vergrößert.
        assert_eq!(fit(100.0, 100.0, c[0], false).w, 100.0);
        assert_eq!(fit(100.0, 100.0, c[0], true).w, 390.0);
    }

    #[test]
    fn stepping() {
        assert_eq!(step(0, 4, 10, true), Some(4));
        assert_eq!(step(8, 4, 10, true), None);
        assert_eq!(step(4, 4, 10, false), Some(0));
        assert_eq!(step(2, 4, 10, false), Some(0));
        assert_eq!(step(0, 4, 10, false), None);
        assert_eq!(last_first(4, 10), 8);
        assert_eq!(last_first(4, 8), 4);
        assert_eq!(last_first(3, 1), 0);
    }
}
