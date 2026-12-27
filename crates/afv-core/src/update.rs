//! Auto-Update, plattformneutraler Teil: Kanal, Adresse, `latest.json` lesen, Versionen vergleichen.
//!
//! Auf dem Webspace liegt je Kanal `<UPDATE_BASE>/<kanal>/latest.json` (die Release-Pipeline lädt sie
//! zuletzt hoch). Inhalt:
//! `{"version": "0.2.0", "notes": "…", "pub_date": "…", "url": "…/0.2.0/<Datei>.zip",
//!   "sha256": "<hex>", "signature": "<base64, r‖s>"}`
//! Signiert (ECDSA P-256 über SHA-256) ist `signed_message`: Version und SHA-256 der ZIP. So passt
//! eine alte, echt signierte ZIP nicht zu einer höheren Versionsnummer. `notes` (unsigniert) zeigt
//! der Update-Dialog als Fließtext: Abschnitte `[de]` und `[en]` aus dem CHANGELOG. Seit 1.9.2 gibt es
//! dazu `changes` (unsigniert, aus docs/AENDERUNGEN.json): die letzten Versionen gegliedert in `new`,
//! `improved` und `fixed`, je Punkt `{"de": ["Stichwort", "Nachsatz"], "en": [...]}`.

use crate::lang::t;
use crate::tr;

/// Basis der Update-Adresse; der letzte Teil ist der Dateiname des Produkts.
pub const UPDATE_BASE: &str = concat!("https://software.solutions.foryou.at/", crate::product_file!());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Rc,
}

impl Channel {
    pub fn parse(s: &str) -> Channel {
        if s.trim().eq_ignore_ascii_case("rc") { Channel::Rc } else { Channel::Stable }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Rc => "rc",
        }
    }

    pub fn latest_url(self) -> String {
        format!("{UPDATE_BASE}/{}/latest.json", self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub signature: String,
    /// Versionshinweise, `[de]`/`[en]`-Abschnitte; leer, wenn keine da sind.
    pub notes: String,
    /// Gegliederte Hinweise der letzten Versionen (neueste zuerst); leer bei älteren `latest.json`.
    pub changes: Vec<Changes>,
    /// Version vor dem ältesten Eintrag in `changes` (leer, wenn unbekannt): Ist die installierte
    /// älter, fehlen Versionen in der Liste.
    pub changes_from: String,
}

/// Ein Punkt der Versionshinweise: Stichwort und Nachsatz je Sprache.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Point {
    pub de: (String, String),
    pub en: (String, String),
}

impl Point {
    pub fn get(&self, de: bool) -> &(String, String) {
        if de || self.en.0.is_empty() { &self.de } else { &self.en }
    }
}

/// Gegliederte Hinweise einer Version: Neu, Verbessert, Behoben.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Changes {
    pub version: String,
    pub groups: [Vec<Point>; 3],
}

impl Release {
    /// `latest.json` lesen.
    pub fn parse(json: &str) -> Result<Release, String> {
        let doc = Json::parse(json).ok_or(t("latest.json: kein gültiges JSON", "latest.json: not valid JSON"))?;
        let get = |k: &str| doc.get(k).and_then(Json::str).map(str::to_string).ok_or_else(|| tr!("latest.json: „{k}“ fehlt", "latest.json: “{k}” is missing"));
        let r = Release {
            version: get("version")?,
            url: get("url")?,
            sha256: get("sha256")?.to_ascii_lowercase(),
            signature: get("signature")?,
            notes: get("notes").unwrap_or_default(),
            changes: doc.get("changes").map(changes).unwrap_or_default(),
            changes_from: get("changes_from").unwrap_or_default(),
        };
        // Die Version wird Teil eines Ordnernamens: nur Ziffern, Buchstaben, Punkt und Bindestrich.
        let plain = r.version.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') && !r.version.contains("..");
        if !plain || parse_version(&r.version).is_none() {
            return Err(tr!("latest.json: ungültige Version „{}“", "latest.json: invalid version “{}”", r.version));
        }
        // Nur von der eigenen Adresse laden.
        if !r.url.starts_with(&format!("{UPDATE_BASE}/")) {
            return Err(t("latest.json: fremde Download-Adresse", "latest.json: unknown download address").into());
        }
        Ok(r)
    }

    /// Versionshinweise in einer Sprache (`de`/`en`); ohne Abschnitte der ganze Text.
    pub fn notes_in(&self, lang: &str) -> String {
        let tag = format!("[{lang}]\n");
        match self.notes.find(&tag) {
            Some(i) => {
                let rest = &self.notes[i + tag.len()..];
                rest[..rest.find("\n[").unwrap_or(rest.len())].trim().to_string()
            }
            None if self.notes.starts_with('[') => String::new(),
            None => self.notes.trim().to_string(),
        }
    }

    /// Was die Signatur abdeckt (so auch in tools/release.py).
    pub fn signed_message(&self) -> String {
        format!("{}\n{}", self.version, self.sha256)
    }
}

/// Änderungsliste wie `docs/AENDERUNGEN.json` (Liste, neueste Version zuerst).
pub fn parse_changes(json: &str) -> Vec<Changes> {
    Json::parse(json).map(|j| changes(&j)).unwrap_or_default()
}

/// `changes` aus `latest.json`; Unlesbares wird übersprungen.
fn changes(j: &Json) -> Vec<Changes> {
    let pair = |j: Option<&Json>| -> (String, String) {
        let a = j.map(Json::list).unwrap_or_default();
        let s = |i: usize| a.get(i).and_then(|x| x.str()).unwrap_or_default().to_string();
        (s(0), s(1))
    };
    j.list()
        .iter()
        .filter_map(|v| {
            let version = v.get("version")?.str()?.to_string();
            let group = |k: &str| -> Vec<Point> {
                v.get(k)
                    .map(Json::list)
                    .unwrap_or_default()
                    .iter()
                    .map(|p| Point { de: pair(p.get("de")), en: pair(p.get("en")) })
                    .filter(|p| !p.de.0.is_empty())
                    .collect()
            };
            Some(Changes { version, groups: [group("new"), group("improved"), group("fixed")] })
        })
        .collect()
}

/// Kleiner JSON-Leser (nur was `latest.json` braucht; Zahlen und Wahrheitswerte bleiben ungedeutet).
#[derive(Debug)]
enum Json {
    Str(String),
    List(Vec<Json>),
    Obj(Vec<(String, Json)>),
    Other,
}

impl Json {
    fn parse(s: &str) -> Option<Json> {
        let mut it = s.chars().peekable();
        let v = Self::value(&mut it, 0)?;
        it.all(char::is_whitespace).then_some(v)
    }

    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    fn list(&self) -> &[Json] {
        match self {
            Json::List(l) => l,
            _ => &[],
        }
    }

    fn skip(it: &mut std::iter::Peekable<std::str::Chars>) {
        while it.peek().is_some_and(|c| c.is_whitespace()) {
            it.next();
        }
    }

    fn value(it: &mut std::iter::Peekable<std::str::Chars>, depth: u8) -> Option<Json> {
        if depth > 16 {
            return None;
        }
        Self::skip(it);
        match *it.peek()? {
            '"' => {
                it.next();
                unescape(it).map(Json::Str)
            }
            open @ ('[' | '{') => {
                it.next();
                let close = if open == '[' { ']' } else { '}' };
                let (mut list, mut obj) = (Vec::new(), Vec::new());
                Self::skip(it);
                if it.peek() == Some(&close) {
                    it.next();
                } else {
                    loop {
                        if open == '{' {
                            Self::skip(it);
                            (it.next()? == '"').then_some(())?;
                            let k = unescape(it)?;
                            Self::skip(it);
                            (it.next()? == ':').then_some(())?;
                            obj.push((k, Self::value(it, depth + 1)?));
                        } else {
                            list.push(Self::value(it, depth + 1)?);
                        }
                        Self::skip(it);
                        match it.next()? {
                            ',' => continue,
                            c if c == close => break,
                            _ => return None,
                        }
                    }
                }
                Some(if open == '[' { Json::List(list) } else { Json::Obj(obj) })
            }
            _ => {
                // Zahl, true, false, null: bis zum nächsten Trennzeichen.
                let mut any = false;
                while it.peek().is_some_and(|c| !matches!(c, ',' | ']' | '}') && !c.is_whitespace()) {
                    it.next();
                    any = true;
                }
                any.then_some(Json::Other)
            }
        }
    }
}

/// JSON-Zeichenkette nach dem öffnenden Anführungszeichen bis zum schließenden (mit Escapes).
fn unescape(it: &mut impl Iterator<Item = char>) -> Option<String> {
    let mut out = String::new();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(out),
            '\\' => match it.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'u' => {
                    let hex: String = it.by_ref().take(4).collect();
                    let mut cp = u32::from_str_radix(&hex, 16).ok()?;
                    // Ersatzpaar (Zeichen außerhalb der BMP).
                    if (0xD800..0xDC00).contains(&cp) {
                        let (a, b) = (it.next()?, it.next()?);
                        if a != '\\' || b != 'u' {
                            return None;
                        }
                        let lo: String = it.by_ref().take(4).collect();
                        let lo = u32::from_str_radix(&lo, 16).ok()?;
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.checked_sub(0xDC00)?);
                    }
                    out.push(char::from_u32(cp)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// `1.2.3` oder `1.2.3-rc.4` → vergleichbarer Schlüssel; eine Version ohne Bindestrich ist neuer als
/// jede Vorabversion derselben Zahl.
fn parse_version(v: &str) -> Option<([u64; 3], Option<Vec<String>>)> {
    let (core, pre) = match v.trim().trim_start_matches('v').split_once('-') {
        Some((c, p)) => (c, Some(p.split('.').map(str::to_string).collect())),
        None => (v.trim().trim_start_matches('v'), None),
    };
    let mut n = [0u64; 3];
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    for (k, p) in parts.iter().enumerate() {
        n[k] = p.parse().ok()?;
    }
    Some((n, pre))
}

/// Ist `candidate` neuer als `current`?
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (Some((a, ap)), Some((b, bp))) = (parse_version(candidate), parse_version(current)) else { return false };
    if a != b {
        return a > b;
    }
    match (ap, bp) {
        (None, Some(_)) => true,
        (Some(x), Some(y)) => {
            // Teile einzeln: Zahlen numerisch, sonst als Text.
            for (p, q) in x.iter().zip(&y) {
                let ord = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    _ => p.cmp(q),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord.is_gt();
                }
            }
            x.len() > y.len()
        }
        _ => false,
    }
}

/// Signatur aus `latest.json` (Base64) in 64 Bytes r‖s.
pub fn decode_signature(b64: &str) -> Option<[u8; 64]> {
    base64(b64)?.try_into().ok()
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let clean: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let v: Vec<u8> = chunk.iter().map(|&c| val(c)).collect::<Option<_>>()?;
        let n = v.iter().enumerate().fold(0u32, |acc, (i, &x)| acc | (x as u32) << (18 - 6 * i));
        out.extend(&n.to_be_bytes()[1..v.len()]);
    }
    Some(out)
}

/// Hexadezimal (SHA-256) in Kleinbuchstaben.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundled_changes() {
        let all = parse_changes(include_str!("../../../docs/AENDERUNGEN.json"));
        assert!(!all.is_empty());
        assert_eq!(all[0].version, crate::VERSION, "AENDERUNGEN.json beginnt mit der laufenden Version");
        assert!(all.iter().all(|c| c.groups.iter().any(|g| !g.is_empty())));
    }

    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "1.0.0-rc.3"));
        assert!(is_newer("1.0.0-rc.10", "1.0.0-rc.9"));
        assert!(!is_newer("1.0.0-rc.1", "1.0.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("murks", "0.1.0"));
    }

    #[test]
    fn latest_json() {
        let url = format!("{UPDATE_BASE}/0.2.0/x.zip");
        let j = format!(
            r#"{{"version": "0.2.0", "notes": "[de]\nNeu: ä \"x\"\n[en]\nNew", "pub_date": "2026-12-14",
               "url": "{url}", "sha256": "ABCD", "signature": "AAAA"}}"#
        );
        let r = Release::parse(&j).unwrap();
        assert_eq!(r.version, "0.2.0");
        assert_eq!(r.sha256, "abcd");
        assert_eq!(r.signed_message(), "0.2.0\nabcd");
        assert_eq!(r.notes, "[de]\nNeu: ä \"x\"\n[en]\nNew");
        assert!(r.changes.is_empty());
        assert_eq!(r.notes_in("de"), "Neu: ä \"x\"");
        assert_eq!(r.notes_in("en"), "New");
        assert_eq!(Release { notes: "nur Text".into(), ..r.clone() }.notes_in("en"), "nur Text");
        assert!(Release::parse(&j.replace("\"0.2.0\"", "\"0.2.0-x\\\\..\\\\y\"")).is_err());
        let bad = j.replace(UPDATE_BASE, "https://example.com");
        assert!(Release::parse(&bad).is_err());
    }

    #[test]
    fn structured_changes() {
        let url = format!("{UPDATE_BASE}/1.9.2/x.zip");
        let j = format!(
            r#"{{"version": "1.9.2", "url": "{url}", "sha256": "ab", "signature": "AA", "n": 3, "ok": true,
               "changes": [
                 {{"version": "1.9.2", "new": [{{"de": ["Menü", "neu geordnet"], "en": ["Menu", "reordered"]}}],
                   "fixed": [{{"de": ["Logo", ""]}}]}},
                 {{"version": "1.9.1", "improved": [{{"de": ["Vorladen", "schneller \u00fcber \"x\""]}}]}}
               ]}}"#
        );
        let r = Release::parse(&j).unwrap();
        assert_eq!(r.version, "1.9.2");
        assert_eq!(r.changes.len(), 2);
        assert_eq!(r.changes_from, "");
        let c = &r.changes[0];
        assert_eq!(c.groups[0][0].get(true), &("Menü".to_string(), "neu geordnet".to_string()));
        assert_eq!(c.groups[0][0].get(false).0, "Menu");
        assert!(c.groups[1].is_empty());
        assert_eq!(c.groups[2][0].get(false).0, "Logo");
        assert_eq!(r.changes[1].groups[1][0].de.1, "schneller über \"x\"");
        assert!(Release::parse("{\"version\": ").is_err());
    }

    #[test]
    fn base64_and_hex() {
        assert_eq!(base64("TWFu").unwrap(), b"Man");
        assert_eq!(base64("TWE=").unwrap(), b"Ma");
        assert_eq!(base64("TQ==").unwrap(), b"M");
        assert_eq!(decode_signature(&"A".repeat(86)).map(|s| s.len()), Some(64));
        assert_eq!(hex(&[0, 255, 16]), "00ff10");
    }

    #[test]
    fn channel_url() {
        assert_eq!(Channel::parse("RC"), Channel::Rc);
        assert_eq!(Channel::parse(""), Channel::Stable);
        assert!(Channel::Stable.latest_url().ends_with("/stable/latest.json"));
    }
}
