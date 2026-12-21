//! Markieren: Textebene einer Seite (Zeichen mit Kasten in Punkt), Einfügemarke zum Mauspunkt,
//! Wort und Zeile, Markierungsrechtecke und Text der Auswahl.

/// Stelle im Dokument: Seite und Zeichenindex (Einfügemarke vor dem Zeichen).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub page: usize,
    pub idx: usize,
}

/// Text einer weiteren Seite anhängen; Seiten trennt ein Zeilenwechsel.
pub fn append_page(text: &mut String, page: &str) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(page);
}

/// Text einer Seite mit der Lage jedes Zeichens.
#[derive(Clone, Debug, Default)]
pub struct TextLayer {
    pub chars: Vec<char>,
    /// Kasten je Zeichen `[x, y, b, h]` in Punkt, Ursprung links oben. Breite oder Höhe 0:
    /// Zeichen ohne Lage (Zeilenende, erzeugtes Leerzeichen).
    pub boxes: Vec<[f32; 4]>,
}

fn placed(b: &[f32; 4]) -> bool {
    b[2] > 0.0 && b[3] > 0.0
}

impl TextLayer {
    pub fn push(&mut self, c: char, b: [f32; 4]) {
        self.chars.push(c);
        self.boxes.push(b);
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    /// Keine Zeichen mit Lage: nichts zum Markieren.
    pub fn is_empty(&self) -> bool {
        !self.boxes.iter().any(placed)
    }

    /// Zeichen unter dem Punkt (Kasten waagrecht etwas großzügiger, damit Lücken zählen).
    pub fn index_at(&self, x: f32, y: f32) -> Option<usize> {
        self.boxes.iter().position(|b| placed(b) && x >= b[0] - 2.0 && x <= b[0] + b[2] + 2.0 && y >= b[1] && y <= b[1] + b[3])
    }

    /// Einfügemarke zum Punkt (0..=len): erst die Zeile, dann das Zeichen darin;
    /// rechts von der Zeichenmitte liegt die Marke hinter dem Zeichen.
    pub fn caret(&self, x: f32, y: f32) -> usize {
        let mut best: Option<(f32, usize)> = None;
        for (i, b) in self.boxes.iter().enumerate() {
            if !placed(b) {
                continue;
            }
            let dy = if y < b[1] { b[1] - y } else if y > b[1] + b[3] { y - b[1] - b[3] } else { 0.0 };
            let dx = if x < b[0] { b[0] - x } else if x > b[0] + b[2] { x - b[0] - b[2] } else { 0.0 };
            let d = dy * 1000.0 + dx;
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, i));
            }
        }
        match best {
            Some((_, i)) => {
                let b = self.boxes[i];
                if x > b[0] + b[2] / 2.0 { i + 1 } else { i }
            }
            None => 0,
        }
    }

    /// Wort um Zeichen `i` (Buchstaben und Ziffern; sonst das einzelne Zeichen).
    pub fn word(&self, i: usize) -> (usize, usize) {
        let n = self.chars.len();
        if i >= n {
            return (n, n);
        }
        let w = |c: char| c.is_alphanumeric() || c == '_';
        if !w(self.chars[i]) {
            return (i, i + 1);
        }
        let mut a = i;
        while a > 0 && w(self.chars[a - 1]) {
            a -= 1;
        }
        let mut e = i;
        while e < n && w(self.chars[e]) {
            e += 1;
        }
        (a, e)
    }

    /// Zeile um Zeichen `i`: bis zum Zeilenwechsel im Text bzw. bis die Zeichen
    /// eine andere Zeile beginnen.
    pub fn line(&self, i: usize) -> (usize, usize) {
        let n = self.chars.len();
        if n == 0 {
            return (0, 0);
        }
        let i = i.min(n - 1);
        let brk = |c: char| c == '\n' || c == '\r';
        let same = |a: usize, b: usize| {
            let (p, q) = (self.boxes[a], self.boxes[b]);
            !placed(&p) || !placed(&q) || overlap(&p, &q)
        };
        let mut a = i;
        while a > 0 && !brk(self.chars[a - 1]) && same(a - 1, i) {
            a -= 1;
        }
        let mut e = i;
        while e < n && !brk(self.chars[e]) && same(e, i) {
            e += 1;
        }
        (a, e)
    }

    /// Markierung `a..e` als Rechtecke, je Zeile eines.
    pub fn rects(&self, a: usize, e: usize) -> Vec<[f32; 4]> {
        let mut out: Vec<[f32; 4]> = Vec::new();
        for b in self.boxes.get(a.min(self.len())..e.min(self.len())).unwrap_or(&[]) {
            if !placed(b) {
                continue;
            }
            match out.last_mut() {
                Some(r) if overlap(r, b) && b[0] >= r[0] - 1.0 => {
                    let (x1, y1) = ((r[0] + r[2]).max(b[0] + b[2]), (r[1] + r[3]).max(b[1] + b[3]));
                    r[1] = r[1].min(b[1]);
                    r[2] = x1 - r[0];
                    r[3] = y1 - r[1];
                }
                _ => out.push(*b),
            }
        }
        out
    }

    /// Text von `a..e`, ohne Steuerzeichen (außer Zeilenwechsel und Tabulator).
    pub fn text(&self, a: usize, e: usize) -> String {
        self.chars
            .get(a.min(self.len())..e.min(self.len()))
            .unwrap_or(&[])
            .iter()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
            .collect()
    }
}

/// Zwei Kästen in derselben Zeile: senkrecht zur Hälfte der kleineren Höhe überlappend.
fn overlap(p: &[f32; 4], q: &[f32; 4]) -> bool {
    let top = p[1].max(q[1]);
    let bottom = (p[1] + p[3]).min(q[1] + q[3]);
    bottom - top >= 0.5 * p[3].min(q[3])
}

/// Text für die Zwischenablage: Zeilenwechsel als CR LF.
pub fn clipboard_text(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zwei Zeilen „ab cd“ / „ef“, Zeichen 10 pt breit, 12 pt hoch.
    fn sample() -> TextLayer {
        let mut l = TextLayer::default();
        for (i, c) in "ab cd".chars().enumerate() {
            l.push(c, [i as f32 * 10.0, 0.0, 10.0, 12.0]);
        }
        l.push('\n', [0.0; 4]);
        for (i, c) in "ef".chars().enumerate() {
            l.push(c, [i as f32 * 10.0, 14.0, 10.0, 12.0]);
        }
        l
    }

    #[test]
    fn caret_and_hit() {
        let l = sample();
        assert_eq!(l.index_at(5.0, 5.0), Some(0));
        assert_eq!(l.index_at(80.0, 5.0), None);
        assert_eq!(l.caret(4.0, 5.0), 0);
        assert_eq!(l.caret(6.0, 5.0), 1);
        // Rechts neben der ersten Zeile: hinter „d“, nicht in der zweiten Zeile.
        assert_eq!(l.caret(200.0, 5.0), 5);
        assert_eq!(l.caret(200.0, 20.0), 8);
        assert_eq!(l.caret(-5.0, 100.0), 6);
    }

    #[test]
    fn word_line_text() {
        let l = sample();
        assert_eq!(l.word(4), (3, 5));
        assert_eq!(l.word(2), (2, 3));
        assert_eq!(l.line(1), (0, 5));
        assert_eq!(l.line(7), (6, 8));
        assert_eq!(l.text(3, 8), "cd\nef");
        assert_eq!(clipboard_text("a\nb\r\nc"), "a\r\nb\r\nc");
    }

    #[test]
    fn rects_per_line() {
        let l = sample();
        let r = l.rects(1, 8);
        assert_eq!(r, vec![[10.0, 0.0, 40.0, 12.0], [0.0, 14.0, 20.0, 12.0]]);
    }
}
