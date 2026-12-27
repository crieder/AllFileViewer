//! Text als Absätze mit Farb- und Schriftläufen: Quellcode (syntect), Markdown
//! (pulldown-cmark), JSON/XML eingerückt. Plattformneutral; das Zeichnen macht die Oberfläche.

use crate::lang::t;
use crate::tr;
use std::sync::OnceLock;

use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

/// Schriftart eines Absatzes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Mono,
    Sans,
}

/// Lauf innerhalb eines Absatzes, Byte-Grenzen in `Para::text`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    /// 0xRRGGBB
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Para {
    pub text: String,
    pub spans: Vec<Span>,
    pub font: Font,
    /// Schriftgröße in DIP (1/96 Zoll).
    pub size: f32,
    pub indent: f32,
    pub space_before: f32,
    /// Hintergrund (Codeblock), 0xRRGGBB.
    pub fill: Option<u32>,
    /// Waagrechte Linie statt Text.
    pub rule: bool,
    /// Fortsetzung einer geteilten langen Zeile.
    pub cont: bool,
}

impl Para {
    pub(crate) fn new(font: Font, size: f32) -> Para {
        Para { text: String::new(), spans: Vec::new(), font, size, indent: 0.0, space_before: 0.0, fill: None, rule: false, cont: false }
    }
}

pub struct RichText {
    pub paras: Vec<Para>,
    /// Markdown bricht um; Code nicht (lange Zeilen werden vorher geteilt).
    pub wrap: bool,
    /// Syntaxfarben kommen erst beim Zeichnen, Seite für Seite (große Dateien öffnen sofort).
    pub colors: Option<Colorizer>,
}

impl RichText {
    pub(crate) fn plain(paras: Vec<Para>, wrap: bool) -> RichText {
        RichText { paras, wrap, colors: None }
    }

    /// Absätze bis `upto` (ausschließlich) einfärben, falls noch nicht geschehen.
    pub fn color(&mut self, upto: usize) {
        if let Some(c) = &mut self.colors {
            c.color(&mut self.paras, upto);
        }
    }
}

/// Standard-Textfarbe auf weißem Papier.
pub const INK: u32 = 0x1f2328;
const CODE_SIZE: f32 = 13.0;
/// Längere Zeilen werden für die Anzeige geteilt.
const MAX_COLS: usize = 240;
/// Nur so viele Zeilen bekommen Syntaxfarben (große Logdateien bleiben schnell).
const HIGHLIGHT_LINES: usize = 20_000;
/// Größte angezeigte Textmenge.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

fn syntaxes() -> &'static SyntaxSet {
    static S: OnceLock<SyntaxSet> = OnceLock::new();
    S.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn theme() -> &'static Theme {
    static T: OnceLock<Theme> = OnceLock::new();
    T.get_or_init(|| {
        let mut set = ThemeSet::load_defaults();
        set.themes.remove("InspiredGitHub").unwrap_or_default()
    })
}

fn syntax_for(token: &str) -> &'static SyntaxReference {
    let ss = syntaxes();
    ss.find_syntax_by_extension(token)
        .or_else(|| ss.find_syntax_by_token(token))
        .unwrap_or_else(|| ss.find_syntax_plain_text())
}

/// Bytes als Text lesen: UTF-8 (mit oder ohne BOM), UTF-16 mit BOM, sonst Windows-1252.
pub fn decode(bytes: &[u8]) -> String {
    let bytes = &bytes[..bytes.len().min(MAX_BYTES)];
    if let Some(b) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(b).into_owned();
    }
    let utf16 = |b: &[u8], le: bool| {
        let units: Vec<u16> = b
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(b) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(b, true);
    }
    if let Some(b) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(b, false);
    }
    if let Some(le) = utf16_guess(bytes) {
        return utf16(bytes, le);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        // Am Ende abgeschnittenes UTF-8-Zeichen ist kein Grund für Latin-1.
        Err(e) if e.error_len().is_none() => String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

/// UTF-16 ohne BOM (Windows-Exporte): fast jedes zweite Byte ist 0. Some(true) = Little Endian.
fn utf16_guess(bytes: &[u8]) -> Option<bool> {
    let head = &bytes[..bytes.len().min(4096) & !1];
    if head.len() < 4 {
        return None;
    }
    let pairs = head.len() / 2;
    let even = head.iter().step_by(2).filter(|&&b| b == 0).count();
    let odd = head.iter().skip(1).step_by(2).filter(|&&b| b == 0).count();
    if odd * 10 > pairs * 4 && even * 20 < pairs {
        Some(true)
    } else if even * 10 > pairs * 4 && odd * 20 < pairs {
        Some(false)
    } else {
        None
    }
}

/// Keine Textdatei: mehrere NUL-Bytes oder viele Steuerzeichen am Anfang (verschlüsselte oder
/// gepackte Daten, auch mit Textendung wie .cfg). Dateien mit BOM und UTF-16 ohne BOM sind Text,
/// ebenso ein einzelnes verirrtes NUL und farbige Protokolle (ESC-Folgen).
pub fn is_binary(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(8192)];
    if head.is_empty() || head.starts_with(&[0xEF, 0xBB, 0xBF]) || head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return false;
    }
    if utf16_guess(head).is_some() {
        return false;
    }
    let nul = head.iter().filter(|&&b| b == 0).count();
    let ctrl = head.iter().filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1A | 0x1B)).count();
    nul > 1 + head.len() / 1000 || ctrl * 20 > head.len()
}

/// So viel einer Binärdatei zeigt die Hexansicht.
pub const HEX_MAX: usize = 1024 * 1024;

/// Hexansicht einer Binärdatei: Versatz, 16 Bytes hexadezimal, dieselben als Zeichen. `total`:
/// Dateigröße (für den Hinweis, wenn nur der Anfang gezeigt wird).
pub fn hexdump(bytes: &[u8], total: u64) -> RichText {
    let shown = &bytes[..bytes.len().min(HEX_MAX)];
    let mut paras = Vec::with_capacity(shown.len() / 16 + 2);
    let mut head = Para::new(Font::Mono, CODE_SIZE);
    head.text = if (shown.len() as u64) < total {
        tr!("Binärdatei – Hexansicht der ersten {} von {} Bytes", "Binary file – hex view of the first {} of {} bytes", shown.len(), total)
    } else {
        tr!("Binärdatei – Hexansicht ({total} Bytes)", "Binary file – hex view ({total} bytes)")
    };
    head.spans.push(Span { start: 0, end: head.text.len(), color: INK, bold: true, italic: false, mono: true });
    paras.push(head);
    for (i, chunk) in shown.chunks(16).enumerate() {
        let mut t = format!("{:08X}  ", i * 16);
        for k in 0..16 {
            if k == 8 {
                t.push(' ');
            }
            match chunk.get(k) {
                Some(&b) => {
                    const HEX: &[u8; 16] = b"0123456789ABCDEF";
                    t.push(HEX[(b >> 4) as usize] as char);
                    t.push(HEX[(b & 15) as usize] as char);
                    t.push(' ');
                }
                None => t.push_str("   "),
            }
        }
        let chars = t.len() + 1;
        t.push(' ');
        t.extend(chunk.iter().map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '·' }));
        let mut p = Para::new(Font::Mono, CODE_SIZE);
        p.spans.push(Span { start: 0, end: 8, color: MUTED, bold: false, italic: false, mono: true });
        p.spans.push(Span { start: chars, end: t.len(), color: MUTED, bold: false, italic: false, mono: true });
        p.text = t;
        paras.push(p);
    }
    RichText::plain(paras, false)
}

fn cp1252(b: u8) -> char {
    const HIGH: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D,
        0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
        0x0153, 0x9D, 0x017E, 0x0178,
    ];
    match b {
        0x80..=0x9F => char::from_u32(HIGH[(b - 0x80) as usize] as u32).unwrap_or('?'),
        _ => b as char,
    }
}

// ---------------------------------------------------------------------------
// Quellcode und Text

/// Text mit Syntaxfarben. Die Sprache kommt aus der Endung `ext`; bei Endungen ohne eigene Sprache
/// (.txt, .log, .cfg, keine) aus dem Inhalt. `structure`: JSON einrücken, gepresstes XML ebenso
/// (im Menü umschaltbar; aus = Text wie in der Datei).
pub fn code(text: &str, ext: &str, structure: bool) -> RichText {
    let ext = ext.to_ascii_lowercase();
    // .txt gehört in syntect zu „Plain Text“: dann wie eine unbekannte Endung am Inhalt erkennen.
    let ss = syntaxes();
    let known = ss.find_syntax_by_extension(&ext).or_else(|| ss.find_syntax_by_token(&ext)).filter(|s| s.name != "Plain Text");
    let syntax = known.or_else(|| sniff(text)).unwrap_or_else(|| syntax_for(&ext));
    let pretty = match syntax.name.as_str() {
        _ if !structure => None,
        // Schon gegliederte große Dateien nicht neu umbrechen (langsam, kaum Gewinn).
        "JSON" if is_compact(text) || text.len() <= PRETTY_MAX => pretty_json(text),
        "XML" if is_compact(text) => pretty_xml(text),
        _ => None,
    };
    let text = pretty.as_deref().unwrap_or(text);
    RichText { paras: lines(text, 0.0, None), wrap: false, colors: Some(Colorizer::new(syntax)) }
}

/// Sprache am Inhalt erkennen: JSON, XML, HTML, SQL, erste Zeile (`#!/bin/sh`, `<?php` …).
fn sniff(text: &str) -> Option<&'static SyntaxReference> {
    let ss = syntaxes();
    let t = text.trim_start_matches('\u{feff}').trim();
    let head: String = t.chars().take(64).collect::<String>().to_ascii_lowercase();
    let token = match t.as_bytes().first()? {
        b'{' if t.ends_with('}') => "json",
        b'[' if t.ends_with(']') && t[1..].trim_start().starts_with(['{', '[', '"']) => "json",
        b'<' if head.starts_with("<!doctype html") || head.starts_with("<html") => "html",
        b'<' if head.starts_with("<?php") => "php",
        b'<' if t.ends_with('>') => "xml",
        _ => {
            // Nur bei #! oder Editor-Modezeile: die Erste-Zeile-Muster aller Sprachen zu übersetzen
            // kostet beim ersten Mal spürbar Zeit.
            let first = t.lines().next().unwrap_or_default();
            if (first.starts_with("#!") || first.contains("-*-"))
                && let Some(s) = ss.find_syntax_by_first_line(first)
            {
                return Some(s);
            }
            let word = head.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or_default();
            if matches!(word, "select" | "insert" | "update" | "delete" | "create" | "alter" | "drop" | "with") && head.len() > word.len() {
                "sql"
            } else {
                return None;
            }
        }
    };
    ss.find_syntax_by_extension(token)
}

/// Bis zu dieser Größe wird auch schon gegliedertes JSON einheitlich eingerückt.
const PRETTY_MAX: usize = 1 << 20;

/// Gepresst = wenige, sehr lange Zeilen.
fn is_compact(text: &str) -> bool {
    let lines = text.lines().count().max(1);
    text.len() / lines > 200
}

/// Jede Zeile wird ein Absatz (lange Zeilen geteilt), noch ohne Farben.
fn lines(text: &str, indent: f32, fill: Option<u32>) -> Vec<Para> {
    let mut out = Vec::new();
    for raw in text.split('\n') {
        let mut p = Para::new(Font::Mono, CODE_SIZE);
        p.indent = indent;
        p.fill = fill;
        p.text = expand_tabs(raw.strip_suffix('\r').unwrap_or(raw));
        out.extend(split_long(p));
    }
    // Abschließender Zeilenumbruch erzeugt keine leere Extrazeile.
    if text.ends_with('\n') && out.last().is_some_and(|p| p.text.is_empty()) {
        out.pop();
    }
    out
}

/// Färbt Codezeilen fortlaufend ein; syntect braucht dafür alle Zeilen davor.
pub struct Colorizer {
    hl: HighlightLines<'static>,
    ink: u32,
    /// Nächster nicht eingefärbter Absatz.
    next: usize,
    lines: usize,
}

impl Colorizer {
    fn new(syntax: &'static SyntaxReference) -> Colorizer {
        let theme = theme();
        let ink = theme.settings.foreground.map_or(INK, |c| rgb(c.r, c.g, c.b));
        Colorizer { hl: HighlightLines::new(syntax, theme), ink, next: 0, lines: 0 }
    }

    pub fn color(&mut self, paras: &mut [Para], upto: usize) {
        let upto = upto.min(paras.len());
        while self.next < upto && self.lines < HIGHLIGHT_LINES {
            let start = self.next;
            let mut end = start + 1;
            while end < paras.len() && paras[end].cont {
                end += 1;
            }
            self.next = end;
            self.lines += 1;
            let mut line: String = paras[start..end].iter().map(|p| p.text.as_str()).collect();
            line.push('\n');
            let Ok(ranges) = self.hl.highlight_line(&line, syntaxes()) else { continue };
            // Bereiche auf die Teilabsätze der Zeile verteilen.
            let (mut pos, mut k, mut base) = (0, start, 0);
            for (st, seg) in ranges {
                let (mut a, b) = (pos, pos + seg.len());
                pos = b;
                let color = match rgb(st.foreground.r, st.foreground.g, st.foreground.b) {
                    // Türkis aus InspiredGitHub (Zahlen, true/false) hat auf Weiß nur etwa 3,4:1; #0e7490 ~5,4:1.
                    0x0086b3 => 0x0e7490,
                    c => c,
                };
                if color == self.ink && st.font_style == FontStyle::empty() {
                    continue;
                }
                while a < b {
                    while k < end && a >= base + paras[k].text.len() {
                        base += paras[k].text.len();
                        k += 1;
                    }
                    if k >= end {
                        break;
                    }
                    let e = b.min(base + paras[k].text.len());
                    paras[k].spans.push(Span {
                        start: a - base,
                        end: e - base,
                        color,
                        bold: st.font_style.contains(FontStyle::BOLD),
                        italic: st.font_style.contains(FontStyle::ITALIC),
                        mono: true,
                    });
                    a = e;
                }
            }
        }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

fn expand_tabs(s: &str) -> String {
    if !s.contains('\t') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len() + 16);
    let mut col = 0;
    for c in s.chars() {
        if c == '\t' {
            let n = 4 - col % 4;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// Zeilen über `MAX_COLS` Zeichen in Folgeabsätze teilen.
fn split_long(p: Para) -> Vec<Para> {
    if p.text.len() <= MAX_COLS {
        return vec![p];
    }
    let cuts: Vec<usize> = p
        .text
        .char_indices()
        .map(|(i, _)| i)
        .enumerate()
        .filter(|(n, _)| n % MAX_COLS == 0)
        .map(|(_, i)| i)
        .chain(Some(p.text.len()))
        .collect();
    cuts.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let mut q = Para { text: p.text[a..b].to_owned(), spans: Vec::new(), cont: a > 0, ..p.clone() };
            q.spans = p
                .spans
                .iter()
                .filter(|s| s.end > a && s.start < b)
                .map(|s| Span { start: s.start.max(a) - a, end: s.end.min(b) - a, ..*s })
                .collect();
            q
        })
        .collect()
}

// ---------------------------------------------------------------------------
// JSON / XML einrücken

/// Gepresstes JSON mit zwei Leerzeichen einrücken; `None`, wenn die Klammern nicht passen.
pub fn pretty_json(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len() + s.len() / 4);
    let mut depth = 0usize;
    let (mut in_str, mut esc) = (false, false);
    let mut chars = s.chars().peekable();
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', depth * 2));
    };
    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            match (esc, c) {
                (true, _) => esc = false,
                (false, '\\') => esc = true,
                (false, '"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            // Nach dem ersten Wert nichts mehr (JSON Lines u. Ä. bleiben wie in der Datei).
            _ if depth == 0 && !out.is_empty() && !c.is_whitespace() => return None,
            '"' => {
                in_str = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                // Leere Klammern bleiben auf einer Zeile.
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                if matches!(chars.peek(), Some('}' | ']')) {
                    out.push(chars.next()?);
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.checked_sub(1)?;
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() || c == '\u{feff}' => {}
            // Nur Zahlen und true/false/null; Kommentare oder freie Wörter: kein JSON, nicht anfassen.
            c if c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E' | 't' | 'r' | 'u' | 'f' | 'a' | 'l' | 's' | 'n') => out.push(c),
            _ => return None,
        }
    }
    (depth == 0 && !in_str && !out.is_empty()).then_some(out)
}

/// Gepresstes XML einrücken; `None` bei Lesefehlern.
pub fn pretty_xml(s: &str) -> Option<String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(s);
    reader.config_mut().trim_text(true);
    let mut writer = quick_xml::Writer::new_with_indent(Vec::new(), b' ', 2);
    loop {
        match reader.read_event().ok()? {
            Event::Eof => break,
            e => writer.write_event(e).ok()?,
        }
    }
    String::from_utf8(writer.into_inner()).ok()
}

// ---------------------------------------------------------------------------
// Markdown

const LINK: u32 = 0x0969da;
pub(crate) const MUTED: u32 = 0x59636e;
const CODE_INLINE: u32 = 0x8250df;
const CODE_FILL: u32 = 0xf6f8fa;
pub(crate) const BODY: f32 = 15.0;

struct Md {
    paras: Vec<Para>,
    cur: Option<Para>,
    /// Nur der Aufzählungspunkt steht schon da (lockere Listen).
    bullet_only: bool,
    bold: u32,
    italic: u32,
    link: u32,
    quote: u32,
    lists: Vec<Option<u64>>,
    code: Option<(String, String)>,
}

impl Md {
    fn indent(&self) -> f32 {
        self.lists.len() as f32 * 22.0 + self.quote as f32 * 18.0
    }

    fn start(&mut self, size: f32, space: f32) -> &mut Para {
        if !self.bullet_only {
            self.flush();
        }
        self.bullet_only = false;
        let indent = self.indent();
        self.cur.get_or_insert_with(|| {
            let mut p = Para::new(Font::Sans, size);
            p.indent = indent;
            p.space_before = space;
            p
        })
    }

    fn flush(&mut self) {
        if let Some(p) = self.cur.take() {
            if !p.text.trim().is_empty() {
                self.paras.push(p);
            }
        }
        self.bullet_only = false;
    }

    fn push(&mut self, s: &str, mono: bool) {
        let (bold, italic, quote) = (self.bold > 0, self.italic > 0, self.quote > 0);
        let color = if self.link > 0 {
            LINK
        } else if mono {
            CODE_INLINE
        } else if quote {
            MUTED
        } else {
            INK
        };
        if self.cur.is_none() {
            self.start(BODY, 8.0);
        }
        let Some(p) = self.cur.as_mut() else { return };
        let start = p.text.len();
        p.text.push_str(s);
        if bold || italic || mono || color != INK {
            p.spans.push(Span { start, end: p.text.len(), color, bold, italic, mono });
        }
        self.bullet_only = false;
    }
}

/// Markdown als gestaltete Absätze (Überschriften, Listen, Zitate, Codeblöcke mit Syntaxfarben).
pub fn markdown(text: &str) -> RichText {
    use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut md = Md { paras: Vec::new(), cur: None, bullet_only: false, bold: 0, italic: 0, link: 0, quote: 0, lists: Vec::new(), code: None };
    for ev in Parser::new_ext(text, opts) {
        if let Some((_, buf)) = md.code.as_mut() {
            match ev {
                Event::Text(t) => buf.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let (lang, buf) = md.code.take().unwrap_or_default();
                    md.flush();
                    let syntax = syntax_for(if lang.is_empty() { "txt" } else { &lang });
                    let mut block = lines(buf.trim_end_matches('\n'), md.indent() + 8.0, Some(CODE_FILL));
                    let n = block.len();
                    Colorizer::new(syntax).color(&mut block, n);
                    if let Some(first) = block.first_mut() {
                        first.space_before = 8.0;
                    }
                    md.paras.extend(block);
                }
                _ => {}
            }
            continue;
        }
        match ev {
            Event::Start(Tag::Paragraph) => {
                md.start(BODY, 8.0);
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let size = match level {
                    HeadingLevel::H1 => 28.0,
                    HeadingLevel::H2 => 22.0,
                    HeadingLevel::H3 => 18.0,
                    _ => 16.0,
                };
                md.flush();
                md.start(size, size * 0.8);
                md.bold += 1;
            }
            Event::End(TagEnd::Heading(_)) => {
                md.bold = md.bold.saturating_sub(1);
                md.flush();
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::TableRow | TagEnd::TableHead) => md.flush(),
            Event::Start(Tag::BlockQuote(_)) => {
                md.flush();
                md.quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                md.flush();
                md.quote = md.quote.saturating_sub(1);
            }
            Event::Start(Tag::List(first)) => {
                md.flush();
                md.lists.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                md.flush();
                md.lists.pop();
            }
            Event::Start(Tag::Item) => {
                md.flush();
                let depth = md.lists.len().saturating_sub(1) as f32;
                let marker = match md.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "•  ".to_owned(),
                };
                let p = md.start(BODY, 4.0);
                p.indent = depth * 22.0 + 6.0;
                p.text.push_str(&marker);
                md.bullet_only = true;
            }
            Event::TaskListMarker(done) => md.push(if done { "☑ " } else { "☐ " }, false),
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or("").to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                md.code = Some((lang, String::new()));
            }
            Event::Start(Tag::Emphasis) => md.italic += 1,
            Event::End(TagEnd::Emphasis) => md.italic = md.italic.saturating_sub(1),
            Event::Start(Tag::Strong) => md.bold += 1,
            Event::End(TagEnd::Strong) => md.bold = md.bold.saturating_sub(1),
            Event::Start(Tag::Link { .. }) => md.link += 1,
            Event::End(TagEnd::Link) => md.link = md.link.saturating_sub(1),
            Event::Start(Tag::Image { .. }) => md.push(t("[Bild: ", "[Image: "), false),
            Event::End(TagEnd::Image) => md.push("]", false),
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                md.flush();
                md.start(BODY, 4.0);
            }
            Event::Start(Tag::TableCell) => {
                if md.cur.as_ref().is_some_and(|p| !p.text.is_empty()) {
                    md.push("   │   ", false);
                }
            }
            Event::Text(t) => md.push(&t, false),
            Event::Code(t) => md.push(&t, true),
            Event::SoftBreak => md.push(" ", false),
            Event::HardBreak => md.push("\n", false),
            Event::Rule => {
                md.flush();
                let mut p = Para::new(Font::Sans, BODY);
                p.rule = true;
                p.space_before = 12.0;
                p.text.push(' ');
                md.paras.push(p);
            }
            Event::Html(h) | Event::InlineHtml(h) => {
                // HTML wird nicht gerendert; Kommentare fallen weg, der Rest bleibt lesbar.
                if !h.trim_start().starts_with("<!--") {
                    md.push(h.trim_end_matches('\n'), true);
                }
            }
            _ => {}
        }
    }
    md.flush();
    RichText::plain(md.paras, true)
}

/// Inhaltsliste eines Archivs ohne Bilder als Text.
pub fn listing(entries: &[(String, u64)]) -> RichText {
    let mut paras = Vec::with_capacity(entries.len() + 1);
    let mut head = Para::new(Font::Mono, CODE_SIZE);
    head.text = tr!("{} Einträge", "{} entries", entries.len());
    head.spans.push(Span { start: 0, end: head.text.len(), color: INK, bold: true, italic: false, mono: true });
    paras.push(head);
    for (name, size) in entries {
        let mut p = Para::new(Font::Mono, CODE_SIZE);
        p.text = format!("{size:>12}  {name}");
        p.spans.push(Span { start: 0, end: 12, color: MUTED, bold: false, italic: false, mono: true });
        paras.push(p);
    }
    RichText::plain(paras, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_pretty() {
        let p = pretty_json(r#"{"a":[1,2,{}],"b":"x,{y}","c":[]}"#).unwrap();
        assert_eq!(p, "{\n  \"a\": [\n    1,\n    2,\n    {}\n  ],\n  \"b\": \"x,{y}\",\n  \"c\": []\n}");
        assert!(pretty_json("{\"a\":1").is_none());
        assert!(pretty_json("}").is_none());
        // Kommentare, JSON Lines und freie Wörter bleiben unangetastet.
        assert!(pretty_json("{\n  // Kommentar\n  \"a\": 1\n}").is_none());
        assert!(pretty_json("{\"a\":1}\n{\"b\":2}").is_none());
        assert!(pretty_json("{ hello world }").is_none());
        assert!(pretty_json("\u{feff}{\"a\":true,\"b\":null,\"c\":-1.5e3}").is_some());
    }

    #[test]
    fn xml_pretty() {
        let p = pretty_xml("<a><b x=\"1\">t</b><c/></a>").unwrap();
        assert_eq!(p.lines().count(), 4);
        assert!(p.contains("\n  <b x=\"1\">t</b>"));
    }

    #[test]
    fn decoding() {
        assert_eq!(decode(b"\xEF\xBB\xBFgr\xC3\xBC\xC3\x9F"), "grüß");
        assert_eq!(decode(b"gr\xFC\xDF \x80"), "grüß €");
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
        assert_eq!(decode(&[b'a', 0, b'b', 0, b'c', 0, b'd', 0]), "abcd");
    }

    #[test]
    fn binary_detection_and_hex() {
        assert!(!is_binary(b"key=value\r\n# Kommentar\tmit Tab\n"));
        assert!(!is_binary(&[b'a', 0, b'b', 0, b'c', 0, b'd', 0]));
        assert!(!is_binary(b"\xEF\xBB\xBFgr\xC3\xBC\xC3\x9F"));
        assert!(is_binary(&[0x1f, 0x8b, 0x08, 0x00, 0x12, 0x34, 0x00, 0x03]));
        // einzelnes NUL in einem Protokoll, farbige Ausgabe: Text
        let mut log = b"2026-12-22 INFO Start\n".repeat(40);
        log[100] = 0;
        assert!(!is_binary(&log));
        assert!(!is_binary(&b"\x1b[32mOK\x1b[0m Test\n".repeat(50)));
        let h = hexdump(b"ABC\x00\x01", 5);
        assert_eq!(h.paras.len(), 2);
        assert!(h.paras[1].text.starts_with("00000000  41 42 43 00 01 "));
        assert!(h.paras[1].text.ends_with(" ABC··"));
    }

    #[test]
    fn code_lines_and_colors() {
        let mut t = code("fn main() {\n\tlet x = 1;\n}\n", "rs", true);
        assert!(t.paras.iter().all(|p| p.spans.is_empty()));
        t.color(usize::MAX);
        assert!(!t.wrap);
        assert_eq!(t.paras.len(), 3);
        assert_eq!(t.paras[1].text, "    let x = 1;");
        assert!(t.paras[0].spans.iter().any(|s| s.color != INK));
        let mut long = code(&format!("\"{}\"", "x".repeat(498)), "json", true);
        assert_eq!(long.paras.len(), 3);
        assert!(long.paras[1].cont && long.paras[2].cont && !long.paras[0].cont);
        long.color(usize::MAX);
        // Die Zeichenkette ist über alle drei Teile gefärbt.
        assert!(long.paras.iter().all(|p| p.spans.iter().any(|s| s.color != INK)));
    }

    #[test]
    fn code_by_content() {
        // JSON in einer .txt: erkannt, eingerückt und gefärbt; ausgeschaltet bleibt es eine Zeile.
        let j = r#"{"a": [1, 2], "b": {"c": "x"}}"#;
        let mut t = code(j, "txt", true);
        assert_eq!(t.paras[0].text, "{");
        assert!(t.paras.len() > 4);
        t.color(usize::MAX);
        assert!(t.paras.iter().any(|p| p.spans.iter().any(|s| s.color != INK)));
        assert_eq!(code(j, "txt", false).paras.len(), 1);
        // XML, Shell (erste Zeile) und SQL ohne passende Endung.
        assert_eq!(sniff("<root><a/></root>").map(|s| s.name.as_str()), Some("XML"));
        assert_eq!(sniff("<!DOCTYPE html><html></html>").map(|s| s.name.as_str()), Some("HTML"));
        assert_eq!(sniff("#!/bin/bash\necho hi\n").map(|s| s.name.as_str()), Some("Bourne Again Shell (bash)"));
        assert_eq!(sniff("SELECT * FROM t;").map(|s| s.name.as_str()), Some("SQL"));
        // Gewöhnlicher Text bleibt Text.
        assert!(sniff("Hallo Welt\nzweite Zeile").is_none());
        assert!(sniff("[2026-12-22 10:00] Start").is_none());
        let x = code("<a><b>1</b></a>", "log", true);
        assert_eq!(x.paras.len(), 1);
    }

    #[test]
    fn markdown_blocks() {
        let t = markdown("# Titel\n\nText mit **fett** und `code`.\n\n- eins\n- zwei\n\n```rust\nlet a = 1;\n```\n\n---\n");
        assert!(t.wrap);
        assert_eq!(t.paras[0].text, "Titel");
        assert!(t.paras[0].size > BODY);
        assert!(t.paras[1].spans.iter().any(|s| s.bold));
        assert!(t.paras[1].spans.iter().any(|s| s.mono));
        assert!(t.paras.iter().any(|p| p.text == "•  eins"));
        assert!(t.paras.iter().any(|p| p.fill.is_some() && p.text == "let a = 1;"));
        assert!(t.paras.last().unwrap().rule);
    }
}
