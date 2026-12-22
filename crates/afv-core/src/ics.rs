//! Kalenderdateien (.ics, .ical; iCalendar nach RFC 5545) als lesbare Übersicht: je Termin bzw.
//! Aufgabe Titel, Beginn, Ende, Ort, Beschreibung … Übernehmen in den Kalender macht das
//! Standardprogramm der Endung (Knopf in der Statuszeile).

use crate::text::{BODY, Font, INK, MUTED, Para, RichText, Span};

/// Eine Zeile `NAME;PARAM=…:WERT` nach dem Entfalten.
struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Line {
    fn param(&self, key: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// Fortsetzungszeilen (beginnen mit Leerzeichen oder Tab) an die vorige hängen.
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match (raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t')), out.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ if raw.is_empty() => {}
            _ => out.push(raw.to_string()),
        }
    }
    out
}

fn parse_line(s: &str) -> Option<Line> {
    // Der Wert beginnt beim ersten Doppelpunkt außerhalb von Anführungszeichen.
    let mut quoted = false;
    let colon = s.char_indices().find(|&(_, c)| {
        if c == '"' {
            quoted = !quoted;
        }
        c == ':' && !quoted
    })?;
    let (head, value) = (&s[..colon.0], &s[colon.0 + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim_matches('"').to_string()))
        .collect();
    Some(Line { name, params, value: value.to_string() })
}

/// `\n`, `\,`, `\;` und `\\` im Text auflösen.
fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

/// `20261222` bzw. `20261222T103000Z` lesbar: `22.12.2026` bzw. `22.12.2026 10:30 UTC`.
fn date(l: &Line) -> String {
    let v = l.value.trim();
    let d = v.as_bytes();
    let digits = |r: std::ops::Range<usize>| v.get(r).filter(|s| s.bytes().all(|b| b.is_ascii_digit()));
    let (Some(y), Some(m), Some(day)) = (digits(0..4), digits(4..6), digits(6..8)) else { return v.to_string() };
    let mut out = format!("{day}.{m}.{y}");
    if d.get(8) == Some(&b'T') {
        if let (Some(h), Some(min)) = (digits(9..11), digits(11..13)) {
            out.push_str(&format!(" {h}:{min}"));
            if v.ends_with('Z') {
                out.push_str(" UTC");
            } else if let Some(tz) = l.param("TZID") {
                out.push_str(&format!(" ({tz})"));
            }
        }
    }
    out
}

/// `mailto:a@b.at` mit CN als „Name <a@b.at>“.
fn person(l: &Line) -> String {
    let mail = l.value.trim();
    let mail = mail.strip_prefix("mailto:").or_else(|| mail.strip_prefix("MAILTO:")).unwrap_or(mail);
    match l.param("CN") {
        Some(cn) if !cn.is_empty() && cn != mail => format!("{cn} <{mail}>"),
        _ => mail.to_string(),
    }
}

/// Wiederholung grob auf Deutsch (FREQ und INTERVAL), sonst die Regel selbst.
fn repeat(v: &str) -> String {
    let get = |k: &str| v.split(';').find_map(|p| p.strip_prefix(k).and_then(|r| r.strip_prefix('=')));
    let n: u32 = get("INTERVAL").and_then(|i| i.parse().ok()).unwrap_or(1);
    let unit = match (get("FREQ"), n) {
        (Some("DAILY"), 1) => "täglich".to_string(),
        (Some("WEEKLY"), 1) => "wöchentlich".to_string(),
        (Some("MONTHLY"), 1) => "monatlich".to_string(),
        (Some("YEARLY"), 1) => "jährlich".to_string(),
        (Some("DAILY"), n) => format!("alle {n} Tage"),
        (Some("WEEKLY"), n) => format!("alle {n} Wochen"),
        (Some("MONTHLY"), n) => format!("alle {n} Monate"),
        (Some("YEARLY"), n) => format!("alle {n} Jahre"),
        _ => return v.to_string(),
    };
    match (get("COUNT"), get("UNTIL")) {
        (Some(c), _) => format!("{unit}, {c}-mal"),
        (_, Some(u)) => format!("{unit} bis {}", date(&Line { name: String::new(), params: Vec::new(), value: u.to_string() })),
        _ => unit,
    }
}

/// Ein Termin bzw. eine Aufgabe: Art, Titel und Felder (Name, Wert) in Anzeigereihenfolge.
#[derive(Debug, Default, PartialEq)]
pub struct Item {
    pub kind: &'static str,
    pub title: String,
    pub fields: Vec<(&'static str, String)>,
}

/// Termine, Aufgaben und Notizen der Datei; dazu der Kalendername, falls angegeben.
pub fn parse(text: &str) -> (Option<String>, Vec<Item>) {
    const ORDER: [&str; 13] =
        ["Beginn", "Ende", "Fällig", "Dauer", "Ganztägig", "Wiederholung", "Ort", "Organisator", "Teilnehmer", "Status", "Kategorien", "Link", "Beschreibung"];
    let (mut name, mut items, mut cur): (Option<String>, Vec<Item>, Option<Item>) = (None, Vec::new(), None);
    // Verschachtelte Teile eines Eintrags (Erinnerung VALARM): deren Felder zählen nicht.
    let mut nested = 0usize;
    for l in unfold(text).iter().filter_map(|s| parse_line(s)) {
        let v = l.value.trim();
        if cur.is_some() {
            match l.name.as_str() {
                "BEGIN" => {
                    nested += 1;
                    continue;
                }
                "END" if nested > 0 => {
                    nested -= 1;
                    continue;
                }
                _ if nested > 0 => continue,
                _ => {}
            }
        }
        match (l.name.as_str(), cur.as_mut()) {
            ("BEGIN", None) => {
                let kind = match v.to_ascii_uppercase().as_str() {
                    "VEVENT" => "Termin",
                    "VTODO" => "Aufgabe",
                    "VJOURNAL" => "Notiz",
                    _ => continue,
                };
                cur = Some(Item { kind, ..Default::default() });
            }
            ("END", Some(it)) if matches!(v.to_ascii_uppercase().as_str(), "VEVENT" | "VTODO" | "VJOURNAL") => {
                it.fields.sort_by_key(|(k, _)| ORDER.iter().position(|o| o == k));
                items.extend(cur.take());
            }
            ("X-WR-CALNAME", None) => name = Some(unescape(v)),
            (_, None) => {}
            (field, Some(it)) => {
                let entry = match field {
                    "SUMMARY" => {
                        it.title = unescape(v);
                        continue;
                    }
                    "DTSTART" => {
                        // Ganztägig nur bei reinem Datum (nicht, wenn der Wert unlesbar ist).
                        if l.param("VALUE").is_some_and(|p| p.eq_ignore_ascii_case("DATE")) || (v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit())) {
                            it.fields.push(("Ganztägig", "ja".into()));
                        }
                        ("Beginn", date(&l))
                    }
                    "DTEND" => ("Ende", date(&l)),
                    "DUE" => ("Fällig", date(&l)),
                    "DURATION" => ("Dauer", v.to_string()),
                    "LOCATION" => ("Ort", unescape(v)),
                    "DESCRIPTION" => ("Beschreibung", unescape(v)),
                    "ORGANIZER" => ("Organisator", person(&l)),
                    "ATTENDEE" => ("Teilnehmer", person(&l)),
                    "RRULE" => ("Wiederholung", repeat(v)),
                    "STATUS" => ("Status", v.to_string()),
                    "CATEGORIES" => ("Kategorien", unescape(v)),
                    "URL" => ("Link", v.to_string()),
                    _ => continue,
                };
                if entry.1.trim().is_empty() {
                    continue;
                }
                // Mehrere Teilnehmer in einer Zeile.
                match it.fields.iter_mut().find(|(k, _)| *k == entry.0 && entry.0 == "Teilnehmer") {
                    Some((_, list)) => {
                        list.push_str(", ");
                        list.push_str(&entry.1);
                    }
                    None => it.fields.push(entry),
                }
            }
        }
    }
    // Eintrag ohne END am Dateiende (abgeschnittene Datei): trotzdem zeigen.
    if let Some(mut it) = cur {
        it.fields.sort_by_key(|(k, _)| ORDER.iter().position(|o| o == k));
        items.push(it);
    }
    (name, items)
}

fn para(text: String, size: f32, font: Font, color: u32, bold: bool, before: f32, indent: f32) -> Para {
    let mut p = Para::new(font, size);
    p.spans.push(Span { start: 0, end: text.len(), color, bold, italic: false, mono: font == Font::Mono });
    p.text = text;
    p.space_before = before;
    p.indent = indent;
    p
}

/// Übersicht als Text zum Anzeigen; None ohne Termine (dann als normaler Text zeigen).
pub fn render(text: &str) -> Option<RichText> {
    let (name, items) = parse(text);
    if items.is_empty() {
        return None;
    }
    let mut paras = Vec::new();
    let count = match items.len() {
        1 => format!("1 {}", items[0].kind),
        n => format!("{n} Einträge"),
    };
    let head = match name {
        Some(n) => format!("Kalender „{n}“ · {count}"),
        None => format!("Kalenderdatei · {count}"),
    };
    paras.push(para(head, 13.0, Font::Sans, MUTED, false, 0.0, 0.0));
    for it in &items {
        let title = if it.title.is_empty() { format!("({} ohne Titel)", it.kind) } else { it.title.clone() };
        paras.push(para(title, 24.0, Font::Sans, INK, true, 22.0, 0.0));
        for (k, v) in &it.fields {
            let mut lines = v.lines();
            let first = lines.next().unwrap_or_default();
            let label = format!("{k}:  ");
            let mut p = Para::new(Font::Sans, BODY);
            p.text = format!("{label}{first}");
            p.spans.push(Span { start: 0, end: label.len(), color: MUTED, bold: true, italic: false, mono: false });
            p.spans.push(Span { start: label.len(), end: p.text.len(), color: INK, bold: false, italic: false, mono: false });
            p.space_before = 6.0;
            paras.push(p);
            // Weitere Zeilen der Beschreibung eingerückt darunter.
            for more in lines {
                paras.push(para(more.to_string(), BODY, Font::Sans, INK, false, 2.0, 24.0));
            }
        }
    }
    Some(RichText::plain(paras, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Büro\r\nBEGIN:VEVENT\r\nSUMMARY:Besprechung\\, Teil 2\r\n\
DTSTART;TZID=Europe/Vienna:20261222T103000\r\nDTEND:20261222T113000Z\r\nLOCATION:Klagenfurt\r\n\
DESCRIPTION:Erste Zeile\\nZweite Zeile mit langer\r\n  Fortsetzung\r\nORGANIZER;CN=\"Rieder\":mailto:office@example.at\r\n\
ATTENDEE;CN=A:mailto:a@example.at\r\nATTENDEE:mailto:b@example.at\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nBEGIN:VALARM\r\nDESCRIPTION:Erinnerung\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nSUMMARY:Feiertag\r\nDTSTART;VALUE=DATE:20261225\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn parses_events() {
        let (name, items) = parse(SAMPLE);
        assert_eq!(name.as_deref(), Some("Büro"));
        assert_eq!(items.len(), 2);
        let e = &items[0];
        assert_eq!(e.kind, "Termin");
        assert_eq!(e.title, "Besprechung, Teil 2");
        let get = |k: &str| e.fields.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Beginn"), Some("22.12.2026 10:30 (Europe/Vienna)"));
        assert_eq!(get("Ende"), Some("22.12.2026 11:30 UTC"));
        assert_eq!(get("Beschreibung"), Some("Erste Zeile\nZweite Zeile mit langer Fortsetzung"));
        assert_eq!(get("Organisator"), Some("Rieder <office@example.at>"));
        assert_eq!(get("Teilnehmer"), Some("A <a@example.at>, b@example.at"));
        assert_eq!(get("Wiederholung"), Some("wöchentlich, 3-mal"));
        assert_eq!(e.fields[0].0, "Beginn");
        assert_eq!(e.fields.last().map(|f| f.0), Some("Beschreibung"));
        let h = &items[1];
        assert!(h.fields.contains(&("Beginn", "25.12.2026".into())));
        assert!(h.fields.contains(&("Ganztägig", "ja".into())));
    }

    #[test]
    fn odd_files() {
        // unlesbarer Beginn: nicht ganztägig; fehlendes END: Termin trotzdem da
        let (_, items) = parse("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Kaputt\r\nDTSTART:morgen\r\n");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Kaputt");
        assert!(!items[0].fields.iter().any(|(k, _)| *k == "Ganztägig"));
        let (_, items) = parse("BEGIN:VEVENT\r\nDTSTART:20261225\r\nEND:VEVENT\r\n");
        assert!(items[0].fields.contains(&("Ganztägig", "ja".into())));
    }

    #[test]
    fn renders_or_falls_back() {
        let t = render(SAMPLE).unwrap();
        assert!(t.wrap);
        assert!(t.paras[0].text.contains("Büro"));
        assert!(t.paras.iter().any(|p| p.text == "Besprechung, Teil 2"));
        assert!(render("kein Kalender").is_none());
    }
}
