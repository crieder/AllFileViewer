//! winmail.dat (TNEF, MS-OXTNEF): Kopf, Nachrichtentext und Anhänge einer Outlook-Nachricht.
//! Aufbereitet als MHT (HTML mit eingebetteten Bildern) für die Windows-Vorschau und als Text für
//! den Rückfall. Komprimiertes RTF (MS-OXRTFCP) wird hier entpackt, RTF in `rtf` umgesetzt.

use crate::lang::t;
use crate::tr;
use std::fmt::Write as _;

use crate::formats::human_size;

/// 0x223E9F78, little endian.
const SIGNATURE: [u8; 4] = [0x78, 0x9F, 0x3E, 0x22];

/// Beginnt der Inhalt mit der TNEF-Signatur (unabhängig vom Dateinamen)?
pub fn is_tnef(head: &[u8]) -> bool {
    head.starts_with(&SIGNATURE)
}

#[derive(Default)]
pub struct Mail {
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    /// Sendezeit als FILETIME (100 ns seit 1601, UTC).
    pub sent: Option<u64>,
    pub text: Option<String>,
    pub html: Option<String>,
    /// Entpacktes RTF.
    pub rtf: Option<Vec<u8>>,
    pub attachments: Vec<Attachment>,
}

#[derive(Default)]
pub struct Attachment {
    pub name: String,
    pub data: Vec<u8>,
    pub mime: String,
    pub content_id: String,
}

// ---------------------------------------------------------------------------
// Lesen

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.d.len()).ok_or(t("TNEF-Datei ist abgeschnitten.", "TNEF file is truncated."))?;
        let s = &self.d[self.p..end];
        self.p = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap_or_default()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap_or_default()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap_or_default()))
    }
}

/// Wert einer MAPI-Eigenschaft (nur was die Anzeige braucht).
enum Value<'a> {
    Str(String),
    Bin(&'a [u8]),
    /// PT_OBJECT ohne die 16 Byte IID davor.
    Obj(&'a [u8]),
    Int(u64),
}

impl Value<'_> {
    fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn int(&self) -> Option<u64> {
        match self {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }
}

fn pad4(n: usize) -> usize {
    n.div_ceil(4) * 4
}

/// MAPI-Eigenschaften (attMAPIProps, attAttachment). Mehrwertige liefern ihren ersten Wert.
fn props(d: &[u8], cp: u32) -> Result<Vec<(u16, Value<'_>)>, String> {
    let mut r = Reader { d, p: 0 };
    let n = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..n {
        let ty = r.u16()?;
        let id = r.u16()?;
        // Benannte Eigenschaft: GUID, dann Nummer oder Name.
        if id >= 0x8000 {
            r.take(16)?;
            if r.u32()? == 0 {
                r.u32()?;
            } else {
                let l = r.u32()? as usize;
                r.take(pad4(l))?;
            }
        }
        let base = ty & 0x0FFF;
        let variable = matches!(base, 0x1E | 0x1F | 0x102 | 0x0D);
        let count = if ty & 0x1000 != 0 || variable { r.u32()? } else { 1 };
        for i in 0..count {
            let v = match base {
                _ if variable => {
                    let l = r.u32()? as usize;
                    let b = r.take(l)?;
                    r.take(pad4(l) - l)?;
                    match base {
                        0x1E => Value::Str(decode(cp, trim_nul(b))),
                        0x1F => Value::Str(utf16(b)),
                        0x0D => Value::Obj(b.get(16..).unwrap_or_default()),
                        _ => Value::Bin(b),
                    }
                }
                0x01..=0x04 | 0x0A | 0x0B => Value::Int(r.u32()? as u64),
                0x05..=0x07 | 0x14 | 0x40 => Value::Int(r.u64()?),
                0x48 => Value::Bin(r.take(16)?),
                _ => return Err(tr!("Unbekannter MAPI-Typ 0x{base:04X}.", "Unknown MAPI type 0x{base:04X}.")),
            };
            if i == 0 {
                out.push((id, v));
            }
        }
    }
    Ok(out)
}

fn trim_nul(b: &[u8]) -> &[u8] {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    &b[..end]
}

fn utf16(b: &[u8]) -> String {
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&w)
}

/// Bytes in einer Windows-Codepage als Text.
pub fn decode(cp: u32, b: &[u8]) -> String {
    let label = match cp {
        65001 => "utf-8".to_string(),
        1200 => "utf-16le".into(),
        1201 => "utf-16be".into(),
        874 => "windows-874".into(),
        932 => "shift_jis".into(),
        936 => "gbk".into(),
        949 => "euc-kr".into(),
        950 => "big5".into(),
        1250..=1258 => format!("windows-{cp}"),
        20866 => "koi8-r".into(),
        21866 => "koi8-u".into(),
        28591..=28606 => format!("iso-8859-{}", cp - 28590),
        50220..=50222 => "iso-2022-jp".into(),
        51932 => "euc-jp".into(),
        54936 => "gb18030".into(),
        10000 => "macintosh".into(),
        _ => "windows-1252".into(),
    };
    let enc = encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252);
    enc.decode_without_bom_handling(b).0.into_owned()
}

pub fn parse(d: &[u8]) -> Result<Mail, String> {
    if !is_tnef(d) {
        return Err(t("Keine TNEF-Datei (winmail.dat).", "Not a TNEF file (winmail.dat).").into());
    }
    let mut r = Reader { d, p: 6 };
    let mut m = Mail::default();
    let mut cp = 1252;
    let mut html_cp = None;
    let mut html_raw: Option<Vec<u8>> = None;
    let (mut sender, mut sender_mail) = (String::new(), String::new());
    let mut att: Option<Attachment> = None;
    while r.p < d.len() {
        let level = r.u8()?;
        let id = r.u32()? & 0xFFFF;
        let len = r.u32()? as usize;
        let data = r.take(len)?;
        r.u16()?;
        match (level, id) {
            (_, 0x9007) if data.len() >= 4 => cp = u32::from_le_bytes([data[0], data[1], data[2], data[3]]),
            (1, 0x8004) => m.subject = decode(cp, trim_nul(data)),
            (1, 0x800C) => m.text = Some(decode(cp, trim_nul(data))),
            (1, 0x8000) => {
                // Triple: Kennung, Länge, Namenslänge, Adresslänge, dann Name und Adresse.
                if data.len() >= 8 {
                    let cch = u16::from_le_bytes([data[4], data[5]]) as usize;
                    let rest = data.get(8..).unwrap_or_default();
                    sender = decode(cp, trim_nul(&rest[..cch.min(rest.len())]));
                    sender_mail = decode(cp, trim_nul(rest.get(cch..).unwrap_or_default()));
                }
            }
            (1, 0x9003) => {
                for (pid, v) in props(data, cp)? {
                    match pid {
                        0x0037 if m.subject.is_empty() => m.subject = v.str().unwrap_or_default().into(),
                        0x1000 => m.text = v.str().map(str::to_string),
                        0x1009 => {
                            if let Value::Bin(b) = v {
                                m.rtf = decompress_rtf(b).ok();
                            }
                        }
                        0x1013 => match v {
                            Value::Bin(b) => html_raw = Some(b.to_vec()),
                            Value::Str(s) => m.html = Some(s),
                            _ => {}
                        },
                        0x0C1A | 0x0042 if sender.is_empty() => sender = v.str().unwrap_or_default().into(),
                        0x0C1F | 0x0065 if !sender_mail.contains('@') => {
                            sender_mail = v.str().unwrap_or_default().into();
                        }
                        0x0E04 => m.to = v.str().unwrap_or_default().into(),
                        0x0E03 => m.cc = v.str().unwrap_or_default().into(),
                        0x0039 => m.sent = v.int(),
                        0x0E06 if m.sent.is_none() => m.sent = v.int(),
                        0x3FDE => html_cp = v.int().map(|n| n as u32),
                        _ => {}
                    }
                }
            }
            (2, 0x9002) => m.attachments.extend(att.replace(Attachment::default())),
            (2, 0x8010) => {
                if let Some(a) = att.as_mut().filter(|a| a.name.is_empty()) {
                    a.name = decode(cp, trim_nul(data));
                }
            }
            (2, 0x800F) => {
                if let Some(a) = att.as_mut() {
                    a.data = data.to_vec();
                }
            }
            (2, 0x9005) => {
                let Some(a) = att.as_mut() else { continue };
                let mut long = None;
                for (pid, v) in props(data, cp)? {
                    match (pid, v) {
                        (0x3707, Value::Str(s)) => long = Some(s),
                        (0x3704 | 0x3001, Value::Str(s)) if a.name.is_empty() => a.name = s,
                        (0x370E, Value::Str(s)) => a.mime = s,
                        (0x3712, Value::Str(s)) => a.content_id = s,
                        (0x3701, Value::Bin(b)) => a.data = b.to_vec(),
                        (0x3701, Value::Obj(b)) => a.data = b.to_vec(),
                        _ => {}
                    }
                }
                if let Some(l) = long.filter(|l| !l.is_empty()) {
                    a.name = l;
                }
                // Eingebettete Nachricht: selbst ein TNEF-Strom, öffnet in AFV als .dat.
                if is_tnef(&a.data) && !a.name.to_ascii_lowercase().ends_with(".dat") {
                    a.name = format!("{}.dat", if a.name.is_empty() { t("Nachricht", "Message") } else { &a.name });
                }
            }
            _ => {}
        }
    }
    m.attachments.extend(att);
    if let Some(b) = html_raw {
        m.html = Some(decode(html_cp.unwrap_or(65001), &b));
    }
    m.from = match (sender.is_empty(), sender_mail.contains('@')) {
        (false, true) if sender != sender_mail => format!("{sender} <{sender_mail}>"),
        (_, true) => sender_mail,
        _ => sender,
    };
    for (i, a) in m.attachments.iter_mut().enumerate() {
        if a.name.is_empty() {
            a.name = tr!("Anhang {}", "Attachment {}", i + 1);
        }
    }
    Ok(m)
}

// ---------------------------------------------------------------------------
// Komprimiertes RTF (MS-OXRTFCP)

const RTF_PREBUF: &[u8] = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";

pub fn decompress_rtf(d: &[u8]) -> Result<Vec<u8>, String> {
    let mut r = Reader { d, p: 0 };
    let comp = r.u32()? as usize;
    let raw = r.u32()? as usize;
    let kind = r.u32()?;
    r.u32()?;
    let body = d.get(16..(comp + 4).min(d.len())).ok_or(t("RTF ist abgeschnitten.", "RTF is truncated."))?;
    match kind {
        // „MELA“: unkomprimiert.
        0x414C_454D => return Ok(body[..raw.min(body.len())].to_vec()),
        // „LZFu“
        0x7546_5A4C => {}
        _ => return Err(t("Unbekannte RTF-Kompression.", "Unknown RTF compression.").into()),
    }
    let mut dict = [0u8; 4096];
    dict[..RTF_PREBUF.len()].copy_from_slice(RTF_PREBUF);
    let mut w = RTF_PREBUF.len();
    let mut out = Vec::with_capacity(raw);
    let mut p = 0;
    while p < body.len() {
        let ctrl = body[p];
        p += 1;
        for bit in 0..8 {
            if p >= body.len() {
                break;
            }
            if ctrl & (1 << bit) == 0 {
                out.push(body[p]);
                dict[w] = body[p];
                w = (w + 1) % 4096;
                p += 1;
            } else {
                let (Some(&hi), Some(&lo)) = (body.get(p), body.get(p + 1)) else { break };
                p += 2;
                let word = u16::from_be_bytes([hi, lo]) as usize;
                let (off, len) = (word >> 4, (word & 0xF) + 2);
                if off == w {
                    return Ok(out);
                }
                for i in 0..len {
                    let c = dict[(off + i) % 4096];
                    out.push(c);
                    dict[w] = c;
                    w = (w + 1) % 4096;
                }
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Aufbereitung

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl Mail {
    /// Anhänge für die Liste (ohne Bilder im Text), mit ihrem Index.
    pub fn listed(&self) -> impl Iterator<Item = (usize, &Attachment)> {
        self.attachments.iter().enumerate().filter(|(_, a)| !self.in_body(a))
    }

    /// Bild, auf das der Text per `cid:` verweist (HTML oder gekapseltes HTML im RTF).
    fn in_body(&self, a: &Attachment) -> bool {
        let id = a.content_id.trim_matches(['<', '>']);
        if id.is_empty() {
            return false;
        }
        let cid = format!("cid:{id}");
        self.html.as_deref().is_some_and(|h| h.contains(&cid)) || self.rtf.as_deref().is_some_and(|r| r.windows(cid.len()).any(|w| w == cid.as_bytes()))
    }

    /// Nachrichtentext als HTML, mit Formatierung wenn vorhanden: HTML, sonst RTF, sonst Text.
    fn body_html(&self) -> String {
        if let Some(h) = self.html.as_deref().filter(|h| !h.trim().is_empty()) {
            return sanitize(h);
        }
        if let Some(r) = &self.rtf {
            return sanitize(&crate::rtf::to_html(r));
        }
        let t = self.text.as_deref().unwrap_or_default();
        format!("<div style=\"white-space:pre-wrap;font-family:Segoe UI,Arial,sans-serif;font-size:10.5pt\">{}</div>", esc(t))
    }

    /// Kopfzeilen (Bezeichnung, Wert); `date` ist die Sendezeit in Ortszeit.
    fn header(&self, date: &str) -> Vec<(&'static str, String)> {
        let atts: Vec<String> = self.listed().map(|(_, a)| format!("{} ({})", a.name, human_size(a.data.len() as u64))).collect();
        [(t("Von", "From"), self.from.clone()), (t("An", "To"), self.to.clone()), ("Cc", self.cc.clone()), (t("Datum", "Date"), date.to_string()), (t("Anhänge", "Attachments"), atts.join(" · "))]
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .collect()
    }

    /// Ganze Nachricht als MHT: Kopf und Text als HTML, Bilder im Text als eingebettete Teile.
    pub fn to_mht(&self, date: &str) -> Vec<u8> {
        let mut head = String::from(
            "<div style=\"font:10pt Segoe UI,Arial,sans-serif;color:#1b1b1f;background:#eef0f7;border-bottom:1px solid #c9cde0;padding:12px 16px;margin:0 0 14px 0\">",
        );
        let subject = if self.subject.is_empty() { t("(kein Betreff)", "(no subject)") } else { &self.subject };
        let _ = write!(head, "<div style=\"font-size:15pt;font-weight:600;margin-bottom:8px\">{}</div><table style=\"font:10pt Segoe UI,Arial,sans-serif;border-collapse:collapse\">", esc(subject));
        for (k, v) in self.header(date) {
            let _ = write!(head, "<tr><td style=\"color:#5b6078;padding:1px 14px 1px 0;vertical-align:top\">{k}</td><td>{}</td></tr>", esc(&v));
        }
        head.push_str("</table></div>");
        let body = self.body_html();
        let lower = body.to_ascii_lowercase();
        let html = match lower.find("<body").and_then(|i| lower[i..].find('>').map(|j| i + j + 1)) {
            Some(at) => format!("{}{head}{}", &body[..at], &body[at..]),
            None => format!("<html><head><meta charset=\"utf-8\"></head><body style=\"margin:0\">{head}<div style=\"padding:0 16px\">{body}</div></body></html>"),
        };
        const B: &str = "----=_AFV_Teil_7c3e";
        let mut out = format!(
            "MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"{B}\"; type=\"text/html\"\r\n\r\n--{B}\r\nContent-Type: text/html; charset=\"utf-8\"\r\nContent-Transfer-Encoding: base64\r\nContent-Location: file:///nachricht.htm\r\n\r\n"
        );
        base64(html.as_bytes(), &mut out);
        for a in self.attachments.iter().filter(|a| !a.content_id.is_empty() || a.mime.starts_with("image/")) {
            let mime = if a.mime.is_empty() { "application/octet-stream" } else { &a.mime };
            let _ = write!(out, "\r\n--{B}\r\nContent-Type: {mime}\r\nContent-Transfer-Encoding: base64\r\nContent-Location: {}\r\n", header_safe(&a.name));
            if !a.content_id.is_empty() {
                let _ = write!(out, "Content-ID: <{}>\r\n", header_safe(a.content_id.trim_matches(['<', '>'])));
            }
            out.push_str("\r\n");
            base64(&a.data, &mut out);
        }
        let _ = write!(out, "\r\n--{B}--\r\n");
        out.into_bytes()
    }

    /// Ganze Nachricht als Text (Rückfall ohne Windows-Vorschau).
    pub fn to_text(&self, date: &str) -> String {
        let mut s = format!("{}\n\n", if self.subject.is_empty() { t("(kein Betreff)", "(no subject)") } else { &self.subject });
        for (k, v) in self.header(date) {
            let _ = writeln!(s, "{k}: {v}");
        }
        s.push_str("\n────────────────────────────────────────\n\n");
        match self.text.as_deref().filter(|t| !t.trim().is_empty()) {
            Some(t) => s.push_str(t),
            None => s.push_str(&html_text(&self.body_html())),
        }
        s
    }
}

fn header_safe(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() && *c != '"').collect()
}

fn base64(d: &[u8], out: &mut String) {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for (i, c) in d.chunks(3).enumerate() {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            out.push(if k <= c.len() { T[(n >> (18 - 6 * k)) as usize & 63] as char } else { '=' });
        }
        if i % 19 == 18 {
            out.push_str("\r\n");
        }
    }
}

/// Fremdes HTML entschärfen: keine Skripte, keine Ereignis-Attribute, keine Nachladungen aus dem
/// Netz (Zählpixel); die Zeichensatz-Angabe entfällt, der Text ist UTF-8.
fn sanitize(h: &str) -> String {
    let mut out = String::with_capacity(h.len());
    let mut rest = h;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find('>').map_or(tail.len(), |j| j + 1);
        let tag = &tail[..end];
        let lower = tag.to_ascii_lowercase();
        rest = &tail[end..];
        if lower.starts_with("<script") || lower.starts_with("<iframe") || lower.starts_with("<object") || lower.starts_with("<embed") {
            let name = &lower[1..lower.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(lower.len())];
            if !lower.ends_with("/>") {
                let close = format!("</{name}");
                let low_rest = rest.to_ascii_lowercase();
                rest = match low_rest.find(&close) {
                    Some(k) => &rest[k + rest[k..].find('>').map_or(rest.len() - k, |j| j + 1)..],
                    None => "",
                };
            }
            continue;
        }
        if (lower.starts_with("<meta") && lower.contains("charset")) || lower.starts_with("<base") {
            continue;
        }
        out.push_str(&clean_tag(tag));
    }
    out.push_str(rest);
    out
}

/// Attribute `on…=` und Netzadressen in `src`/`background` unschädlich machen.
fn clean_tag(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len());
    let b = tag.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start_of_attr = i > 0 && b[i - 1].is_ascii_whitespace();
        let word: String = tag[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>().to_ascii_lowercase();
        if start_of_attr && !word.is_empty() {
            let after = tag[i + word.len()..].trim_start();
            if after.starts_with('=') {
                let v = after[1..].trim_start().trim_start_matches(['"', '\'']).to_ascii_lowercase();
                let remote = v.starts_with("http:") || v.starts_with("https:") || v.starts_with("//");
                if word.starts_with("on") || matches!(word.as_str(), "src" | "background") && remote {
                    out.push_str("data-afv-");
                }
            }
        }
        let n = word.len().max(1);
        let n = tag[i..].char_indices().nth(n).map_or(tag.len() - i, |(k, _)| k);
        out.push_str(&tag[i..i + n]);
        i += n;
    }
    out
}

/// HTML grob als Text (Absätze und Zeilenumbrüche, häufige Entities).
fn html_text(h: &str) -> String {
    let mut s = String::new();
    let mut rest = h;
    let mut skip = false;
    while let Some(i) = rest.find('<') {
        if !skip {
            s.push_str(&rest[..i]);
        }
        let end = rest[i..].find('>').map_or(rest.len(), |j| i + j + 1);
        let tag = rest[i..end].to_ascii_lowercase();
        skip = tag.starts_with("<style") || tag.starts_with("<head") || (skip && !tag.starts_with("</style") && !tag.starts_with("</head"));
        if ["<br", "</p", "</div", "</tr", "</li", "</h"].iter().any(|t| tag.starts_with(t)) {
            s.push('\n');
        }
        rest = &rest[end..];
    }
    s.push_str(rest);
    let s = s.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&");
    let lines: Vec<&str> = s.lines().map(str::trim_end).collect();
    lines.join("\n").replace("\n\n\n", "\n\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kleiner TNEF-Schreiber für die Tests.
    fn attr(out: &mut Vec<u8>, level: u8, id: u32, data: &[u8]) {
        out.push(level);
        out.extend(id.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        let sum = data.iter().map(|&b| b as u32).sum::<u32>() as u16;
        out.extend(sum.to_le_bytes());
    }

    fn prop_str(out: &mut Vec<u8>, id: u16, s: &str) {
        out.extend(0x001Fu16.to_le_bytes());
        out.extend(id.to_le_bytes());
        out.extend(1u32.to_le_bytes());
        let mut w: Vec<u8> = s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect();
        out.extend((w.len() as u32).to_le_bytes());
        w.resize(pad4(w.len()), 0);
        out.extend(w);
    }

    fn prop_bin(out: &mut Vec<u8>, id: u16, b: &[u8]) {
        out.extend(0x0102u16.to_le_bytes());
        out.extend(id.to_le_bytes());
        out.extend(1u32.to_le_bytes());
        out.extend((b.len() as u32).to_le_bytes());
        out.extend(b);
        out.extend(vec![0; pad4(b.len()) - b.len()]);
    }

    fn sample() -> Vec<u8> {
        let mut t = SIGNATURE.to_vec();
        t.extend([0x01, 0x00]);
        attr(&mut t, 1, 0x0006_9007, &[0xE4, 0x04, 0, 0, 0, 0, 0, 0]);
        attr(&mut t, 1, 0x0001_8004, b"Gr\xfc\xdfe aus Klagenfurt\0");
        let mut p = 3u32.to_le_bytes().to_vec();
        prop_str(&mut p, 0x0C1A, "Max Muster");
        prop_str(&mut p, 0x0C1F, "max@example.org");
        prop_bin(&mut p, 0x1013, b"<html><head><meta charset=\"iso-8859-1\"><script>alert(1)</script></head><body onload=\"x()\"><p>Hallo <b>Welt</b></p><img src=\"cid:bild1\"><img src=\"https://tracker.example/p.gif\"></body></html>");
        attr(&mut t, 1, 0x0006_9003, &p);
        // Anhang 1: PDF mit langem Namen.
        attr(&mut t, 2, 0x0006_9002, &[0; 14]);
        attr(&mut t, 2, 0x0001_8010, b"BERICH~1.PDF\0");
        attr(&mut t, 2, 0x0006_800F, b"%PDF-1.4 test");
        let mut a = 1u32.to_le_bytes().to_vec();
        prop_str(&mut a, 0x3707, "Bericht März.pdf");
        attr(&mut t, 2, 0x0006_9005, &a);
        // Anhang 2: Bild im Text.
        attr(&mut t, 2, 0x0006_9002, &[0; 14]);
        attr(&mut t, 2, 0x0006_800F, b"\x89PNG");
        let mut a = 3u32.to_le_bytes().to_vec();
        prop_str(&mut a, 0x3707, "bild.png");
        prop_str(&mut a, 0x370E, "image/png");
        prop_str(&mut a, 0x3712, "bild1");
        attr(&mut t, 2, 0x0006_9005, &a);
        // Anhang 3: eingebettete Nachricht (PT_OBJECT, 16 Byte IID, dann TNEF), langer Name ohne Endung.
        attr(&mut t, 2, 0x0006_9002, &[0; 14]);
        let mut a = 2u32.to_le_bytes().to_vec();
        prop_str(&mut a, 0x3707, "Weitergeleitet");
        let mut obj = vec![0u8; 16];
        obj.extend(SIGNATURE);
        obj.extend([1, 0]);
        a.extend(0x000Du16.to_le_bytes());
        a.extend(0x3701u16.to_le_bytes());
        a.extend(1u32.to_le_bytes());
        a.extend((obj.len() as u32).to_le_bytes());
        a.extend(&obj);
        a.extend(vec![0; pad4(obj.len()) - obj.len()]);
        attr(&mut t, 2, 0x0006_9005, &a);
        t
    }

    #[test]
    fn parses_sample() {
        let m = parse(&sample()).unwrap();
        assert_eq!(m.subject, "Grüße aus Klagenfurt");
        assert_eq!(m.from, "Max Muster <max@example.org>");
        assert_eq!(m.attachments.len(), 3);
        assert_eq!(m.attachments[2].name, "Weitergeleitet.dat");
        assert!(is_tnef(&m.attachments[2].data));
        assert_eq!(m.attachments[0].name, "Bericht März.pdf");
        assert_eq!(m.attachments[0].data, b"%PDF-1.4 test");
        assert_eq!(m.attachments[1].content_id, "bild1");
        assert!(!is_tnef(b"PK\x03\x04"));
        assert!(parse(b"nope").is_err());
        // Abgeschnitten: Fehler statt Absturz.
        let s = sample();
        assert!(parse(&s[..s.len() - 5]).is_err());
    }

    #[test]
    fn mht_is_safe_and_complete() {
        let m = parse(&sample()).unwrap();
        let mht = String::from_utf8(m.to_mht("18.12.2026 21:00")).unwrap();
        assert!(mht.contains("Content-ID: <bild1>"));
        let html_b64: String = mht.split("\r\n\r\n").nth(2).unwrap().split("\r\n--").next().unwrap().replace("\r\n", "");
        let html = String::from_utf8(unbase64(&html_b64)).unwrap();
        assert!(html.contains("<b>Welt</b>"));
        assert!(html.contains("Max Muster"));
        assert!(html.contains("Bericht März.pdf"));
        assert!(!html.contains("alert(1)"));
        assert!(!html.contains("iso-8859-1"));
        assert!(html.contains("data-afv-onload"));
        assert!(html.contains("data-afv-src=\"https://tracker"));
        assert!(html.contains("src=\"cid:bild1\""));
        // Header steht im body, vor dem Text.
        assert!(html.find("Max Muster").unwrap() < html.find("Welt").unwrap());
        let t = m.to_text("x");
        assert!(t.contains("Hallo Welt"));
        assert_eq!(m.listed().map(|(i, _)| i).collect::<Vec<_>>(), [0, 2]);
    }

    fn unbase64(s: &str) -> Vec<u8> {
        let v = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        let b: Vec<u8> = s.bytes().filter(|&c| c != b'=').map(v).collect();
        b.chunks(4)
            .flat_map(|c| {
                let n = c.iter().enumerate().fold(0u32, |n, (i, &x)| n | (x as u32) << (18 - 6 * i));
                n.to_be_bytes()[1..c.len()].to_vec()
            })
            .collect()
    }

    #[test]
    fn base64_roundtrip() {
        for d in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0xFFu8; 100]] {
            let mut s = String::new();
            base64(d, &mut s);
            assert_eq!(unbase64(&s.replace("\r\n", "")), d);
        }
    }

    #[test]
    fn rtf_decompress() {
        assert_eq!(RTF_PREBUF.len(), 207);
        // Beispiel aus MS-OXRTFCP 3.1.1.
        let c: [u8; 51] = [
            0x2d, 0x00, 0x00, 0x00, 0x2b, 0x00, 0x00, 0x00, 0x4c, 0x5a, 0x46, 0x75, 0xf1, 0xc5, 0xc7, 0xa7, 0x03, 0x00, 0x0a, 0x00, 0x72, 0x63,
            0x70, 0x67, 0x31, 0x32, 0x35, 0x42, 0x32, 0x0a, 0xf3, 0x20, 0x68, 0x65, 0x6c, 0x09, 0x00, 0x20, 0x62, 0x77, 0x05, 0xb0, 0x6c, 0x64,
            0x7d, 0x0a, 0x80, 0x0f, 0xa0, 0x00, 0x00,
        ];
        let out = decompress_rtf(&c).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "{\\rtf1\\ansi\\ansicpg1252\\pard hello world}\r\n");
        // comp zählt ab Byte 4: 12 Byte Kopf + Daten.
        let mut mela = 17u32.to_le_bytes().to_vec();
        mela.extend(5u32.to_le_bytes());
        mela.extend(0x414C_454Du32.to_le_bytes());
        mela.extend([0; 4]);
        mela.extend(b"{x}ab");
        assert_eq!(decompress_rtf(&mela).unwrap(), b"{x}ab");
    }
}
