//! RTF als HTML für die Mail-Ansicht. Aus HTML gekapseltes RTF (`\fromhtml1`, Outlook) wird
//! wieder das Original-HTML (MS-OXRTFEX); sonst entsteht einfaches HTML mit Absätzen, Ausrichtung,
//! fett, kursiv, unterstrichen, durchgestrichen, Schrift, Größe und Farbe.

use crate::tnef::decode;

#[derive(Clone, Copy, Default, PartialEq)]
enum Dest {
    #[default]
    Body,
    Fonts,
    Colors,
    Skip,
}

#[derive(Clone, Default)]
struct State {
    dest: Dest,
    /// Gekapseltes HTML: Text in `{\*\htmltag …}` ist HTML.
    html_tag: bool,
    /// Gekapseltes HTML: `\htmlrtf` … `\htmlrtf0` gehört nur zur RTF-Darstellung.
    htmlrtf: bool,
    /// `\*` gesehen: das nächste Steuerwort ist ein optionales Ziel.
    star: bool,
    b: bool,
    i: bool,
    u: bool,
    s: bool,
    fs: i32,
    cf: usize,
    f: i32,
    uc: usize,
    align: &'static str,
}

struct Conv<'a> {
    d: &'a [u8],
    p: usize,
    st: State,
    stack: Vec<State>,
    cp: u32,
    html: bool,
    out: String,
    /// Textbytes, die noch in der Codepage dekodiert werden.
    bytes: Vec<u8>,
    /// Nach `\u`: so viele Ersatzzeichen überspringen.
    skip_n: usize,
    fonts: Vec<(i32, String)>,
    font_id: i32,
    font_name: Vec<u8>,
    colors: Vec<String>,
    rgb: Option<[u8; 3]>,
    para: bool,
    span: Option<String>,
}

pub fn to_html(rtf: &[u8]) -> String {
    let html = rtf.windows(9).take(512).any(|w| w == b"\\fromhtml");
    let st = State { fs: 24, uc: 1, ..State::default() };
    let mut c = Conv {
        d: rtf,
        p: 0,
        st,
        stack: Vec::new(),
        cp: 1252,
        html,
        out: String::new(),
        bytes: Vec::new(),
        skip_n: 0,
        fonts: Vec::new(),
        font_id: 0,
        font_name: Vec::new(),
        colors: Vec::new(),
        rgb: None,
        para: false,
        span: None,
    };
    c.run();
    c.flush();
    c.end_para();
    c.out
}

impl Conv<'_> {
    fn run(&mut self) {
        while self.p < self.d.len() {
            let b = self.d[self.p];
            self.p += 1;
            match b {
                b'{' => {
                    self.flush();
                    self.stack.push(self.st.clone());
                    self.st.star = false;
                }
                b'}' => {
                    self.flush();
                    if let Some(s) = self.stack.pop() {
                        self.st = s;
                    }
                }
                b'\\' => self.control(),
                b'\r' | b'\n' => {}
                b'\t' => self.word("tab", None),
                _ => self.byte(b),
            }
        }
    }

    fn control(&mut self) {
        let Some(&c) = self.d.get(self.p) else { return };
        self.p += 1;
        match c {
            b'a'..=b'z' | b'A'..=b'Z' => {
                let start = self.p - 1;
                while self.d.get(self.p).is_some_and(u8::is_ascii_alphabetic) {
                    self.p += 1;
                }
                let name = String::from_utf8_lossy(&self.d[start..self.p]).into_owned();
                let num_start = self.p;
                if self.d.get(self.p) == Some(&b'-') {
                    self.p += 1;
                }
                while self.d.get(self.p).is_some_and(u8::is_ascii_digit) {
                    self.p += 1;
                }
                let param = std::str::from_utf8(&self.d[num_start..self.p]).ok().and_then(|s| s.parse::<i32>().ok());
                if self.d.get(self.p) == Some(&b' ') {
                    self.p += 1;
                }
                self.word(&name, param);
            }
            b'\'' => {
                let hex = self.d.get(self.p..self.p + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                self.p += 2;
                if let Some(h) = hex {
                    self.byte(h);
                }
            }
            b'*' => self.st.star = true,
            b'~' => self.chr('\u{a0}'),
            b'_' => self.chr('-'),
            b'\r' | b'\n' => self.word("par", None),
            b'-' => {}
            _ => self.byte(c),
        }
    }

    /// Wird Inhalt an dieser Stelle gezeigt (nicht übersprungen, nicht nur RTF-Darstellung)?
    fn visible(&self) -> bool {
        self.st.dest == Dest::Body && !(self.html && self.st.htmlrtf && !self.st.html_tag)
    }

    fn byte(&mut self, b: u8) {
        if self.skip_n > 0 {
            self.skip_n -= 1;
            return;
        }
        match self.st.dest {
            Dest::Fonts if b == b';' => {
                let name = decode(self.cp, &self.font_name).trim().to_string();
                self.fonts.push((self.font_id, name));
                self.font_name.clear();
            }
            Dest::Fonts => self.font_name.push(b),
            Dest::Colors if b == b';' => {
                let c = self.rgb.take().map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}")).unwrap_or_default();
                self.colors.push(c);
            }
            Dest::Body if self.visible() => self.bytes.push(b),
            _ => {}
        }
    }

    fn chr(&mut self, c: char) {
        if self.visible() {
            self.flush();
            self.emit(&c.to_string());
        }
    }

    fn flush(&mut self) {
        if self.bytes.is_empty() {
            return;
        }
        let b = std::mem::take(&mut self.bytes);
        let s = decode(self.cp, &b);
        self.emit(&s);
    }

    /// Text ausgeben: gekapseltes HTML wörtlich, sonst maskiert und formatiert.
    fn emit(&mut self, s: &str) {
        if self.html {
            self.out.push_str(s);
            return;
        }
        if !self.para {
            let align = if self.st.align.is_empty() { String::new() } else { format!(" style=\"text-align:{}\"", self.st.align) };
            self.out.push_str(&format!("<div{align}>"));
            self.para = true;
        }
        let style = self.style();
        if self.span.as_ref() != Some(&style) {
            if self.span.is_some() {
                self.out.push_str("</span>");
            }
            self.out.push_str(&format!("<span style=\"{style}\">"));
            self.span = Some(style);
        }
        self.out.push_str(&s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
    }

    fn style(&self) -> String {
        let st = &self.st;
        let mut s = format!("font-size:{}pt", st.fs as f32 / 2.0);
        if let Some((_, f)) = self.fonts.iter().find(|(id, n)| *id == st.f && !n.is_empty()) {
            s.push_str(&format!(";font-family:'{}'", f.replace(['\'', '"'], "")));
        }
        if let Some(c) = self.colors.get(st.cf).filter(|c| !c.is_empty()) {
            s.push_str(&format!(";color:{c}"));
        }
        if st.b {
            s.push_str(";font-weight:bold");
        }
        if st.i {
            s.push_str(";font-style:italic");
        }
        match (st.u, st.s) {
            (true, true) => s.push_str(";text-decoration:underline line-through"),
            (true, false) => s.push_str(";text-decoration:underline"),
            (false, true) => s.push_str(";text-decoration:line-through"),
            _ => {}
        }
        s
    }

    fn end_para(&mut self) {
        if self.html {
            return;
        }
        if self.span.take().is_some() {
            self.out.push_str("</span>");
        }
        if self.para {
            self.out.push_str("</div>");
            self.para = false;
        } else {
            self.out.push_str("<div>&nbsp;</div>");
        }
    }

    fn word(&mut self, name: &str, param: Option<i32>) {
        let on = param != Some(0);
        let n = param.unwrap_or(0);
        if std::mem::take(&mut self.st.star) {
            self.flush();
            match name {
                "htmltag" if self.html => self.st.html_tag = true,
                _ => self.st.dest = Dest::Skip,
            }
            return;
        }
        match name {
            "ansicpg" => self.cp = n.max(0) as u32,
            "htmlrtf" => {
                self.flush();
                self.st.htmlrtf = on;
            }
            "fonttbl" => self.st.dest = if self.html { Dest::Skip } else { Dest::Fonts },
            "colortbl" => self.st.dest = if self.html { Dest::Skip } else { Dest::Colors },
            "f" if self.st.dest == Dest::Fonts => self.font_id = n,
            "red" => self.rgb.get_or_insert([0; 3])[0] = n as u8,
            "green" => self.rgb.get_or_insert([0; 3])[1] = n as u8,
            "blue" => self.rgb.get_or_insert([0; 3])[2] = n as u8,
            "pict" | "object" | "info" | "stylesheet" | "header" | "footer" | "headerl" | "headerr" | "headerf" | "footerl"
            | "footerr" | "footerf" | "footnote" | "fldinst" | "xmlnstbl" | "listtable" | "listoverridetable" | "rsidtbl"
            | "generator" | "themedata" | "colorschememapping" | "latentstyles" | "datastore" | "pgdsctbl" | "pntext"
            | "pntxta" | "pntxtb" | "filetbl" | "revtbl" | "mmathPr" | "nonshppict" | "bin" | "mhtmltag" => {
                self.flush();
                self.st.dest = Dest::Skip;
                if name == "bin" {
                    self.p += n.max(0) as usize;
                }
            }
            "uc" => self.st.uc = n.max(0) as usize,
            "u" => {
                let c = char::from_u32(if n < 0 { (n + 65536) as u32 } else { n as u32 }).unwrap_or('\u{fffd}');
                self.chr(c);
                self.skip_n = self.st.uc;
            }
            "par" | "line" | "sect" | "page" | "row" if self.visible() => {
                self.flush();
                if self.html {
                    self.out.push_str("\r\n");
                } else if name == "line" {
                    self.emit("");
                    self.out.push_str("<br>");
                } else {
                    self.end_para();
                }
            }
            "tab" | "cell" => self.chr('\t'),
            "emdash" => self.chr('—'),
            "endash" => self.chr('–'),
            "bullet" => self.chr('•'),
            "lquote" => self.chr('‘'),
            "rquote" => self.chr('’'),
            "ldblquote" => self.chr('“'),
            "rdblquote" => self.chr('”'),
            _ if self.html => {}
            _ => {
                self.flush();
                let st = &mut self.st;
                match name {
                    "b" => st.b = on,
                    "i" => st.i = on,
                    "ul" => st.u = on,
                    "ulnone" => st.u = false,
                    "strike" => st.s = on,
                    "fs" => st.fs = n.max(2),
                    "cf" => st.cf = n.max(0) as usize,
                    "f" => st.f = n,
                    "plain" => (st.b, st.i, st.u, st.s, st.fs, st.cf) = (false, false, false, false, 24, 0),
                    "pard" => st.align = "",
                    "qc" => st.align = "center",
                    "qr" => st.align = "right",
                    "qj" => st.align = "justify",
                    "ql" => st.align = "",
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encapsulated_html() {
        let r = br#"{\rtf1\ansi\ansicpg1252\fromhtml1 \deff0{\fonttbl{\f0\fswiss Arial;}}
{\*\htmltag19 <html>}{\*\htmltag50 <body>}\htmlrtf {\b fett nur RTF}\htmlrtf0
{\*\htmltag84 <p>}Gr\'fc\'dfe \u8364?{\*\htmltag244 </p>}{\*\mhtmltag84 <x>}\par
{\*\htmltag58 </body>}}"#;
        let h = to_html(r);
        assert!(h.starts_with("<html><body>"), "{h}");
        assert!(h.contains("<p>Grüße €</p>"), "{h}");
        assert!(!h.contains("fett"));
        assert!(!h.contains("<x>"));
    }

    #[test]
    fn formatted_rtf() {
        let r = br"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fswiss Arial;}{\f1\fmodern Courier New;}}{\colortbl;\red255\green0\blue0;}
{\*\generator Test;}\pard\qc{\b Titel}\par\pard Normal {\i kursiv} {\cf1 rot} a<b\line {\f1 code}\par}";
        let h = to_html(r);
        assert!(h.contains("<div style=\"text-align:center\">"), "{h}");
        assert!(h.contains("font-weight:bold\">Titel"), "{h}");
        assert!(h.contains("font-style:italic\">kursiv"), "{h}");
        assert!(h.contains("color:#ff0000\">rot"), "{h}");
        assert!(h.contains("a&lt;b"), "{h}");
        assert!(h.contains("<br>"), "{h}");
        assert!(h.contains("font-family:'Courier New'"), "{h}");
        assert!(!h.contains("Test"), "{h}");
    }
}
