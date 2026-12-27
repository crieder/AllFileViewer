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

    /// Zeichen am Punkt oder knapp daneben (zwischen zwei Zeilen, in einer Wortlücke), für Doppelklicks.
    pub fn index_near(&self, x: f32, y: f32) -> Option<usize> {
        self.index_at(x, y).or_else(|| {
            let i = self.within(x, y, 0.6).then(|| self.caret(x, y))?;
            // Rechts vom letzten Zeichen einer Zeile steht die Marke dahinter.
            if self.boxes.get(i).is_some_and(placed) { Some(i) } else { i.checked_sub(1) }
        })
    }

    /// Steht der Punkt so nahe an Text, dass Ziehen dort Text meint? Höchstens drei Zeilenhöhen entfernt.
    pub fn near(&self, x: f32, y: f32) -> bool {
        self.within(x, y, 3.0)
    }

    /// Höchstens `lines` Zeilenhöhen von einem Zeichen entfernt?
    fn within(&self, x: f32, y: f32, lines: f32) -> bool {
        self.boxes.iter().filter(|b| placed(b)).any(|b| {
            let dx = (b[0] - x).max(x - b[0] - b[2]);
            let dy = (b[1] - y).max(y - b[1] - b[3]);
            dx.max(dy) <= lines * b[3]
        })
    }

    /// Kasten um die Zeichen `a..e`.
    fn bounds(&self, a: usize, e: usize) -> Option<[f32; 4]> {
        self.boxes[a..e].iter().filter(|b| placed(b)).copied().reduce(|p, q| {
            let (x, y) = (p[0].min(q[0]), p[1].min(q[1]));
            [x, y, (p[0] + p[2]).max(q[0] + q[2]) - x, (p[1] + p[3]).max(q[1] + q[3]) - y]
        })
    }

    /// Absatz um Zeichen `i`. `flow`: umbrochener Text (Textdateien, Markdown), dort endet er am
    /// Zeilenwechsel. Sonst (PDF, Scans) gehören Zeilen mit engem Abstand und ähnlicher Höhe zusammen.
    pub fn paragraph(&self, i: usize, flow: bool) -> (usize, usize) {
        let n = self.len();
        if n == 0 {
            return (0, 0);
        }
        if flow {
            let i = i.min(n - 1);
            let brk = |c: &char| matches!(c, '\n' | '\r');
            let a = self.chars[..i].iter().rposition(brk).map_or(0, |k| k + 1);
            return (a, self.chars[i..].iter().position(brk).map_or(n, |k| i + k));
        }
        let (mut a, mut e) = self.line(i);
        let Some(first) = self.bounds(a, e) else { return (a, e) };
        let joined = |up: &[f32; 4], low: &[f32; 4]| {
            let (small, big) = (up[3].min(low[3]), up[3].max(low[3]));
            let gap = low[1] - up[1] - up[3];
            gap <= 0.8 * small && gap > -small && big <= 1.6 * small && up[0] < low[0] + low[2] && low[0] < up[0] + up[2]
        };
        let mut edge = first;
        while let Some(k) = self.boxes[..a].iter().rposition(placed) {
            let (b, end) = self.line(k);
            match self.bounds(b, end) {
                Some(r) if b < a && joined(&r, &edge) => (a, edge) = (b, r),
                _ => break,
            }
        }
        edge = first;
        while let Some(k) = self.boxes[e..].iter().position(placed) {
            let (b, end) = self.line(e + k);
            match self.bounds(b, end) {
                Some(r) if end > e && joined(&edge, &r) => (e, edge) = (end, r),
                _ => break,
            }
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
    fn near_and_paragraph() {
        let mut l = sample();
        assert!(l.near(60.0, 30.0));
        assert!(!l.near(200.0, 5.0));
        // Knapp rechts neben „d“: noch dieses Zeichen; weiter weg keines.
        assert_eq!(l.index_near(54.0, 5.0), Some(4));
        assert_eq!(l.index_near(80.0, 5.0), None);
        // Dritte Zeile mit großem Abstand: eigener Absatz.
        l.push('\n', [0.0; 4]);
        for (i, c) in "gh".chars().enumerate() {
            l.push(c, [i as f32 * 10.0, 60.0, 10.0, 12.0]);
        }
        assert_eq!(l.paragraph(1, false), (0, 8));
        assert_eq!(l.paragraph(7, false), (0, 8));
        assert_eq!(l.paragraph(9, false), (9, 11));
        assert_eq!(l.paragraph(1, true), (0, 5));
        assert_eq!(l.paragraph(9, true), (9, 11));
    }

    #[test]
    fn rects_per_line() {
        let l = sample();
        let r = l.rects(1, 8);
        assert_eq!(r, vec![[10.0, 0.0, 40.0, 12.0], [0.0, 14.0, 20.0, 12.0]]);
    }
}
