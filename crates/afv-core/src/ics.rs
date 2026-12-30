//! Kalenderdateien (.ics, .ical; iCalendar nach RFC 5545) als lesbare Übersicht: je Termin bzw.
//! Aufgabe Titel, Beginn, Ende, Ort, Beschreibung … Übernehmen in den Kalender macht das
//! Standardprogramm der Endung (Knopf in der Statuszeile).

use crate::eventqr::{DAY, Minutes, civil, duration, stamp};
use crate::lang::t;
use crate::tr;
use crate::text::{BODY, Font, INK, MUTED, Para, RichText, Span};

/// Eine Zeile `NAME;PARAM=…:WERT` nach dem Entfalten.
pub(crate) struct Line {
    pub name: String,
    params: Vec<(String, String)>,
    pub value: String,
}

impl Line {
    pub fn param(&self, key: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// Fortsetzungszeilen (beginnen mit Leerzeichen oder Tab) an die vorige hängen.
pub(crate) fn unfold(text: &str) -> Vec<String> {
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

pub(crate) fn parse_line(s: &str) -> Option<Line> {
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
pub(crate) fn unescape(v: &str) -> String {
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

/// Weltzeit in Ortszeit (Jahr, Monat, Tag, Stunde, Minute); None: nicht umrechenbar.
pub type ToLocal = fn([u16; 5]) -> Option<[u16; 5]>;

/// `20261222` bzw. `20261222T103000Z` lesbar: `22.12.2026` bzw. in Ortszeit `22.12.2026 11:30`.
fn date(l: &Line, local: ToLocal) -> String {
    let v = l.value.trim();
    let d = v.as_bytes();
    let digits = |r: std::ops::Range<usize>| v.get(r).filter(|s| s.bytes().all(|b| b.is_ascii_digit()));
    let (Some(y), Some(m), Some(day)) = (digits(0..4), digits(4..6), digits(6..8)) else { return v.to_string() };
    let mut out = format!("{day}.{m}.{y}");
    if d.get(8) == Some(&b'T') {
        if let (Some(h), Some(min)) = (digits(9..11), digits(11..13)) {
            if v.ends_with('Z')
                && let Some([y, m, d, h, min]) = [y, m, day, h, min].map(|s| s.parse().ok()).into_iter().collect::<Option<Vec<u16>>>().and_then(|t| local(t.try_into().ok()?))
            {
                return format!("{d:02}.{m:02}.{y} {h:02}:{min:02}");
            }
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

/// Wiederholung grob in Worten (FREQ und INTERVAL), sonst die Regel selbst.
fn repeat(v: &str, local: ToLocal) -> String {
    let get = |k: &str| v.split(';').find_map(|p| p.strip_prefix(k).and_then(|r| r.strip_prefix('=')));
    let n: u32 = get("INTERVAL").and_then(|i| i.parse().ok()).unwrap_or(1);
    let unit = match (get("FREQ"), n) {
        (Some("DAILY"), 1) => t("täglich", "daily").to_string(),
        (Some("WEEKLY"), 1) => t("wöchentlich", "weekly").to_string(),
        (Some("MONTHLY"), 1) => t("monatlich", "monthly").to_string(),
        (Some("YEARLY"), 1) => t("jährlich", "yearly").to_string(),
        (Some("DAILY"), n) => tr!("alle {n} Tage", "every {n} days"),
        (Some("WEEKLY"), n) => tr!("alle {n} Wochen", "every {n} weeks"),
        (Some("MONTHLY"), n) => tr!("alle {n} Monate", "every {n} months"),
        (Some("YEARLY"), n) => tr!("alle {n} Jahre", "every {n} years"),
        _ => return v.to_string(),
    };
    match (get("COUNT"), get("UNTIL")) {
        (Some(c), _) => tr!("{unit}, {c}-mal", "{unit}, {c} times"),
        (_, Some(u)) => tr!("{unit} bis {}", "{unit} until {}", date(&Line { name: String::new(), params: Vec::new(), value: u.to_string() }, local)),
        _ => unit,
    }
}

/// Dauer in Worten; Sekunden zählen nicht. Unlesbares bleibt, wie es ist.
fn span(v: &str) -> String {
    let Some(m) = duration(v).filter(|m| *m > 0) else { return v.to_string() };
    let parts = [(m / DAY, t("Tag", "day"), t("Tage", "days")), (m % DAY / 60, t("Stunde", "hour"), t("Stunden", "hours")), (m % 60, t("Minute", "minute"), t("Minuten", "minutes"))];
    let words: Vec<String> = parts.iter().filter(|p| p.0 > 0).map(|(n, one, many)| format!("{n} {}", if *n == 1 { one } else { many })).collect();
    words.join(" ")
}

fn status(v: &str) -> String {
    match v.to_ascii_uppercase().as_str() {
        "CANCELLED" => t("Abgesagt", "Canceled"),
        "CONFIRMED" => t("Bestätigt", "Confirmed"),
        "TENTATIVE" => t("Mit Vorbehalt", "Tentative"),
        "NEEDS-ACTION" => t("Offen", "Not started"),
        "IN-PROCESS" => t("In Arbeit", "In progress"),
        "COMPLETED" => t("Erledigt", "Completed"),
        "DRAFT" => t("Entwurf", "Draft"),
        "FINAL" => t("Endgültig", "Final"),
        _ => v,
    }
    .to_string()
}

/// Eintrag fertig: Ein ganztägiges Ende nennt die Datei als den Tag danach. Dann die Felder ordnen.
fn finish(it: &mut Item, days: [Option<Minutes>; 2], order: &[&str]) {
    if let [Some(start), Some(end)] = days
        && end > start
        && let Some(f) = it.fields.iter_mut().find(|f| f.0 == t("Ende", "End"))
    {
        let [y, m, d, ..] = civil(end - DAY);
        f.1 = format!("{d:02}.{m:02}.{y}");
    }
    it.fields.sort_by_key(|(k, _)| order.iter().position(|o| o == k));
}

/// Ein Termin bzw. eine Aufgabe: Art, Titel und Felder (Name, Wert) in Anzeigereihenfolge.
#[derive(Debug, Default, PartialEq)]
pub struct Item {
    pub kind: &'static str,
    pub title: String,
    pub fields: Vec<(&'static str, String)>,
}

/// Termine, Aufgaben und Notizen der Datei; dazu der Kalendername, falls angegeben.
pub fn parse(text: &str, local: ToLocal) -> (Option<String>, Vec<Item>) {
    let order: [&str; 13] =
        [t("Beginn", "Start"), t("Ende", "End"), t("Fällig", "Due"), t("Dauer", "Duration"), t("Ganztägig", "All day"), t("Wiederholung", "Repeats"), t("Ort", "Location"), t("Organisator", "Organizer"), t("Teilnehmer", "Attendees"), "Status", t("Kategorien", "Categories"), "Link", t("Beschreibung", "Description")];
    let (mut name, mut items, mut cur): (Option<String>, Vec<Item>, Option<Item>) = (None, Vec::new(), None);
    // Verschachtelte Teile eines Eintrags (Erinnerung VALARM): deren Felder zählen nicht.
    let mut nested = 0usize;
    // Beginn und Ende, wenn sie nur aus einem Datum bestehen.
    let mut days = [None; 2];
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
                    "VEVENT" => t("Termin", "Event"),
                    "VTODO" => t("Aufgabe", "Task"),
                    "VJOURNAL" => t("Notiz", "Note"),
                    _ => continue,
                };
                cur = Some(Item { kind, ..Default::default() });
                days = [None; 2];
            }
            ("END", Some(it)) if matches!(v.to_ascii_uppercase().as_str(), "VEVENT" | "VTODO" | "VJOURNAL") => {
                finish(it, days, &order);
                items.extend(cur.take());
            }
            ("X-WR-CALNAME", None) => name = Some(unescape(v)),
            (_, None) => {}
            (field, Some(it)) => {
                if let Some(i) = ["DTSTART", "DTEND"].iter().position(|n| *n == field) {
                    days[i] = stamp(v).filter(|s| s.1).map(|s| s.0);
                }
                let entry = match field {
                    "SUMMARY" => {
                        it.title = unescape(v);
                        continue;
                    }
                    "DTSTART" => {
                        // Ganztägig nur bei reinem Datum (nicht, wenn der Wert unlesbar ist).
                        if l.param("VALUE").is_some_and(|p| p.eq_ignore_ascii_case("DATE")) || (v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit())) {
                            it.fields.push((t("Ganztägig", "All day"), t("ja", "yes").into()));
                        }
                        (t("Beginn", "Start"), date(&l, local))
                    }
                    "DTEND" => (t("Ende", "End"), date(&l, local)),
                    "DUE" => (t("Fällig", "Due"), date(&l, local)),
                    "DURATION" => (t("Dauer", "Duration"), span(v)),
                    "LOCATION" => (t("Ort", "Location"), unescape(v)),
                    "DESCRIPTION" => (t("Beschreibung", "Description"), unescape(v)),
                    "ORGANIZER" => (t("Organisator", "Organizer"), person(&l)),
                    "ATTENDEE" => (t("Teilnehmer", "Attendees"), person(&l)),
                    "RRULE" => (t("Wiederholung", "Repeats"), repeat(v, local)),
                    "STATUS" => ("Status", status(v)),
                    "CATEGORIES" => (t("Kategorien", "Categories"), unescape(v)),
                    "URL" => ("Link", v.to_string()),
                    _ => continue,
                };
                if entry.1.trim().is_empty() {
                    continue;
                }
                // Mehrere Teilnehmer in einer Zeile.
                match it.fields.iter_mut().find(|(k, _)| *k == entry.0 && entry.0 == t("Teilnehmer", "Attendees")) {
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
        finish(&mut it, days, &order);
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
pub fn render(text: &str, local: ToLocal) -> Option<RichText> {
    let (name, items) = parse(text, local);
    if items.is_empty() {
        return None;
    }
    let mut paras = Vec::new();
    let count = match items.len() {
        1 => format!("1 {}", items[0].kind),
        n => tr!("{n} Einträge", "{n} entries"),
    };
    let head = match name {
        Some(n) => tr!("Kalender „{n}“ · {count}", "Calendar “{n}” · {count}"),
        None => tr!("Kalenderdatei · {count}", "Calendar file · {count}"),
    };
    paras.push(para(head, 13.0, Font::Sans, MUTED, false, 0.0, 0.0));
    for it in &items {
        let title = if it.title.is_empty() { tr!("({} ohne Titel)", "({} without title)", it.kind) } else { it.title.clone() };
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
        let (name, items) = parse(SAMPLE, |t| Some([t[0], t[1], t[2], t[3] + 1, t[4]]));
        assert_eq!(name.as_deref(), Some("Büro"));
        assert_eq!(items.len(), 2);
        let e = &items[0];
        assert_eq!(e.kind, "Termin");
        assert_eq!(e.title, "Besprechung, Teil 2");
        let get = |k: &str| e.fields.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Beginn"), Some("22.12.2026 10:30 (Europe/Vienna)"));
        assert_eq!(get("Ende"), Some("22.12.2026 12:30"));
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
        let (_, items) = parse("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Kaputt\r\nDTSTART:morgen\r\n", |_| None);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Kaputt");
        assert!(!items[0].fields.iter().any(|(k, _)| *k == "Ganztägig"));
        let (_, items) = parse("BEGIN:VEVENT\r\nDTSTART:20261225\r\nEND:VEVENT\r\n", |_| None);
        assert!(items[0].fields.contains(&("Ganztägig", "ja".into())));
    }

    #[test]
    fn readable_values() {
        let get = |body: &str, k: &str| {
            let (_, items) = parse(&format!("BEGIN:VEVENT\r\n{body}\r\nEND:VEVENT"), |_| None);
            items[0].fields.iter().find(|(n, _)| *n == k).map(|f| f.1.clone()).unwrap_or_default()
        };
        // Ganztägig: Das Ende in der Datei ist der Tag danach.
        assert_eq!(get("DTSTART;VALUE=DATE:20270510\r\nDTEND;VALUE=DATE:20270513", "Ende"), "12.05.2027");
        assert_eq!(get("DTEND;VALUE=DATE:20270101\r\nDTSTART;VALUE=DATE:20261231", "Ende"), "31.12.2026");
        assert_eq!(get("DTSTART;VALUE=DATE:20270510\r\nDTEND;VALUE=DATE:20270510", "Ende"), "10.05.2027");
        assert_eq!(get("DTSTART:20270510T100000\r\nDTEND:20270513T100000", "Ende"), "13.05.2027 10:00");
        assert_eq!(get("DURATION:PT45M", "Dauer"), "45 Minuten");
        assert_eq!(get("DURATION:P1DT1H30M", "Dauer"), "1 Tag 1 Stunde 30 Minuten");
        assert_eq!(get("DURATION:bald", "Dauer"), "bald");
        assert_eq!(get("STATUS:CANCELLED", "Status"), "Abgesagt");
        assert_eq!(get("STATUS:X-NEU", "Status"), "X-NEU");
    }

    #[test]
    fn renders_or_falls_back() {
        let t = render(SAMPLE, |_| None).unwrap();
        assert!(t.wrap);
        assert!(t.paras[0].text.contains("Büro"));
        assert!(t.paras.iter().any(|p| p.text == "Besprechung, Teil 2"));
        assert!(render("kein Kalender", |_| None).is_none());
    }
}
