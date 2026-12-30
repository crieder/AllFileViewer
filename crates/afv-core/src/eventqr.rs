//! Termin einer Kalenderdatei als QR-Code für die Kamera eines Handys: ein `VEVENT` nach RFC 5545.
//!
//! Zeiten stehen in Weltzeit (`…Z`), weil Leser unter Android `TZID` übergehen. Nur Serien und Termine ohne
//! Zeitzone behalten die Ortszeit, sonst verschöbe die Sommerzeit spätere Termine einer Serie.
//! Der Platz ist begrenzt: Titel, Zeit und Ort haben Vorrang; was fehlt oder gekürzt ist, steht in `Coded`.
//! Die Dateien kommen von Fremden: Steuerzeichen fallen weg, jeder Wert wird neu geschrieben.

use crate::ics::{Line, ToLocal, parse_line, unescape, unfold};
use crate::lang::t;
use crate::tr;

pub use qrcodegen::QrCode;

/// Ortszeit einer Zeitzone (IANA- oder Windows-Name) in Weltzeit.
pub type ToUtc = fn(&str, [u16; 5]) -> Option<[u16; 5]>;

/// Höchstens so viele Bytes: 97 Felder je Seite (Version 20) lassen sich vom Bildschirm noch gut scannen.
const MAX_CODE: usize = 660;
/// Längen in Zeichen, ab denen Titel und Ort gekürzt werden.
const MAX_TITLE: usize = 120;
const MAX_PLACE: usize = 120;
const MAX_RULE: usize = 160;
/// Titel und Ort höchstens so lang (mit Schutzzeichen), damit auch mit breiten Schriftzeichen alles in `MAX_CODE` passt.
const MAX_FIELD: usize = 165;
/// So viele Termine lesen; ohne die Grenzen hier hielte eine präparierte Datei das Fenster an.
pub const MAX_EVENTS: usize = 5000;
const MAX_ZONES: usize = 200;
/// Rechenaufwand je Zeitzone: eine Umstellung zählt 1, eine Regel `RULE_COST`. Echte Zeitzonen bleiben weit darunter.
const MAX_STEPS: usize = 1000;
const RULE_COST: usize = 20;
/// Mehr Zeichen von Titel, Ort und Zeitzone zeigt das Fenster ohnehin nicht.
const MAX_SHOWN: usize = 500;
/// Kürzere Reste einer Beschreibung lohnen nicht.
const MIN_TEXT: usize = 20;

/// Minuten seit 1970, ohne Zeitzone.
pub(crate) type Minutes = i64;
pub(crate) const DAY: Minutes = 24 * 60;

/// Tage seit 1970 (gregorianisch).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn month_len(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days(ny, nm, 1) - days(y, m, 1)
}

fn minutes([y, m, d, h, min]: [u16; 5]) -> Minutes {
    days(y.into(), m.into(), d.into()) * DAY + i64::from(h) * 60 + i64::from(min)
}

/// Jahr, Monat, Tag, Stunde, Minute.
pub fn civil(t: Minutes) -> [u16; 5] {
    let (z, rest) = (t.div_euclid(DAY) + 719_468, t.rem_euclid(DAY));
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    [yoe + era * 400 + i64::from(m <= 2), m, d, rest / 60, rest % 60].map(|v| v.clamp(0, 9999) as u16)
}

/// `20261222` oder `20261222T103000[Z]`: Zeit, ganztägig, Weltzeit. Unmögliche Angaben: None.
pub(crate) fn stamp(v: &str) -> Option<(Minutes, bool, bool)> {
    let v = v.trim();
    let (body, utc) = v.strip_suffix(['Z', 'z']).map_or((v, false), |b| (b, true));
    let num = |r: std::ops::Range<usize>| body.get(r).filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?.parse::<u16>().ok();
    let (y, m, d) = (num(0..4)?, num(4..6)?, num(6..8)?);
    if !(1601..=2500).contains(&y) || !(1..=12).contains(&m) || d < 1 || i64::from(d) > month_len(y.into(), m.into()) {
        return None;
    }
    if body.len() == 8 {
        return (!utc).then(|| (minutes([y, m, d, 0, 0]), true, false));
    }
    let (h, min) = (num(9..11)?, num(11..13)?);
    (body.as_bytes()[8] == b'T' && matches!(body.len(), 13 | 15) && h < 24 && min < 60).then(|| (minutes([y, m, d, h, min]), false, utc))
}

/// `P1DT2H30M` in Minuten; negativ oder unlesbar: None.
pub(crate) fn duration(v: &str) -> Option<Minutes> {
    let v = v.trim();
    let mut rest = v.strip_prefix('+').unwrap_or(v).strip_prefix('P')?;
    let (mut sum, mut time, mut any) = (0i64, false, false);
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('T') {
            (rest, time) = (r, true);
            continue;
        }
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        let value: i64 = rest.get(..n)?.parse().ok().filter(|v| *v < 1_000_000)?;
        sum += value
            * match (rest.as_bytes().get(n)?, time) {
                (b'W', false) => 7 * DAY,
                (b'D', false) => DAY,
                (b'H', true) => 60,
                (b'M', true) => 1,
                (b'S', true) => 0,
                _ => return None,
            };
        (rest, any) = (&rest[n + 1..], true);
    }
    any.then_some(sum)
}

// ---------------------------------------------------------------------------
// Zeitzonen der Datei (VTIMEZONE)

/// Umstellung, die gilt, bis die nächste kommt.
#[derive(Default)]
struct Shift {
    start: Option<Minutes>,
    /// Abstand zur Weltzeit in Minuten ab der Umstellung.
    offset: Option<i64>,
    rule: Option<String>,
    more: Vec<Minutes>,
}

struct Zone {
    id: String,
    shifts: Vec<Shift>,
    steps: usize,
}

/// `+0100` in Minuten.
fn offset(v: &str) -> Option<i64> {
    let v = v.trim();
    let sign = if v.starts_with('-') { -1 } else { 1 };
    let d = v.strip_prefix(['+', '-'])?;
    let num = |r| d.get(r).filter(|s: &&str| s.bytes().all(|b| b.is_ascii_digit()))?.parse::<i64>().ok();
    let (h, m) = (num(0..2)?, num(2..4)?);
    (h < 24 && m < 60).then_some(sign * (h * 60 + m))
}

fn part<'a>(rule: &'a str, key: &str) -> Option<&'a str> {
    rule.split(';').find_map(|p| p.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v))
}

impl Shift {
    /// Letzte Umstellung bis `at` (Ortszeit). Err = Regel nicht verstanden.
    fn last(&self, at: Minutes) -> Result<Option<Minutes>, ()> {
        let start = self.start.ok_or(())?;
        let mut found = self.more.iter().copied().chain([start]).filter(|m| *m <= at).max();
        if let Some(rule) = &self.rule {
            let [y0, m0, d0, ..] = civil(start).map(i64::from);
            if !part(rule, "FREQ").is_some_and(|f| f.eq_ignore_ascii_case("YEARLY")) || part(rule, "INTERVAL").is_some_and(|i| i != "1") || part(rule, "COUNT").is_some() {
                return Err(());
            }
            let until = part(rule, "UNTIL").map(|u| stamp(u).ok_or(())).transpose()?.map_or(i64::MAX, |u| u.0);
            let month = part(rule, "BYMONTH").map_or(Ok(m0), |m| m.parse().map_err(|_| ()))?;
            if !(1..=12).contains(&month) {
                return Err(());
            }
            let year = i64::from(civil(at)[0]);
            for y in [year - 1, year].into_iter().filter(|y| *y >= y0) {
                let day = on_day(y, month, d0, part(rule, "BYDAY"), part(rule, "BYMONTHDAY")).ok_or(())?;
                let m = days(y, month, day) * DAY + start.rem_euclid(DAY);
                // UNTIL steht in Weltzeit; ein Tag Spielraum schadet nicht, die Umstellungen liegen Monate auseinander.
                if m <= at && m <= until.saturating_add(DAY) {
                    found = found.max(Some(m));
                }
            }
        }
        Ok(found)
    }
}

/// Tag im Monat nach `BYDAY` (`-1SU`, `2SU`) und `BYMONTHDAY` (`8,9,10,11,12,13,14`).
fn on_day(y: i64, m: i64, fallback: i64, byday: Option<&str>, monthday: Option<&str>) -> Option<i64> {
    let len = month_len(y, m);
    let list = monthday.map(|l| l.split(',').map(|d| d.trim().parse::<i64>().ok().map(|d| if d < 0 { len + 1 + d } else { d })).collect::<Option<Vec<_>>>());
    let list = match list {
        Some(l) => Some(l?),
        None => None,
    };
    let Some(by) = byday else {
        return list.map_or(Some(fallback), |l| l.first().copied()).filter(|d| (1..=len).contains(d));
    };
    let (n, name) = by.split_at_checked(by.len().checked_sub(2)?)?;
    // 1970-01-01 war ein Donnerstag.
    let want = ["TH", "FR", "SA", "SU", "MO", "TU", "WE"].iter().position(|d| d.eq_ignore_ascii_case(name))? as i64;
    let mut hits = (1..=len).filter(|d| days(y, m, *d).rem_euclid(7) == want);
    match (list, n) {
        (Some(l), "") => hits.find(|d| l.contains(d)),
        (None, _) => {
            let n: i64 = n.parse().ok()?;
            let hits: Vec<i64> = hits.collect();
            let i = if n < 0 { hits.len() as i64 + n } else { n - 1 };
            hits.get(usize::try_from(i).ok()?).copied()
        }
        _ => None,
    }
}

impl Zone {
    fn to_utc(&self, at: Minutes) -> Option<Minutes> {
        let mut best: Option<(Minutes, i64)> = None;
        for s in &self.shifts {
            if let Some(m) = s.last(at).ok()?
                && best.is_none_or(|b| m > b.0)
            {
                best = Some((m, s.offset?));
            }
        }
        Some(at - best?.1)
    }
}

// ---------------------------------------------------------------------------
// Termine

/// Zeitangabe eines Termins.
#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    /// Ganzer Tag.
    Day(Minutes),
    Utc(Minutes),
    /// Uhrzeit ohne (bekannte) Zeitzone: gilt dort, wo das Handy ist.
    Floating(Minutes),
}

impl When {
    fn at(self) -> Minutes {
        match self {
            When::Day(m) | When::Utc(m) | When::Floating(m) => m,
        }
    }

    fn plus(self, by: Minutes) -> When {
        match self {
            When::Day(m) => When::Day(m + by),
            When::Utc(m) => When::Utc(m + by),
            When::Floating(m) => When::Floating(m + by),
        }
    }

    fn property(self, name: &str) -> String {
        let [y, m, d, h, min] = civil(self.at());
        match self {
            When::Day(_) => format!("{name};VALUE=DATE:{y:04}{m:02}{d:02}"),
            When::Utc(_) => format!("{name}:{y:04}{m:02}{d:02}T{h:02}{min:02}00Z"),
            When::Floating(_) => format!("{name}:{y:04}{m:02}{d:02}T{h:02}{min:02}00"),
        }
    }

    /// In der Zeitzone dieses PCs, zum Anzeigen.
    fn local(self, local: ToLocal) -> Minutes {
        match self {
            When::Utc(m) => local(civil(m)).map_or(m, minutes),
            _ => self.at(),
        }
    }
}

/// Ein Termin, bereit für den QR-Code.
#[derive(Debug, Default)]
pub struct Event {
    pub title: String,
    /// Beginn und Ende lesbar; leer = der Beginn ist nicht lesbar, dann gibt es keinen Code.
    pub when: String,
    pub place: String,
    pub canceled: bool,
    /// Zeitzone, die niemand kennt: Die Uhrzeit gilt dann unverändert auf dem Handy.
    pub unknown_zone: Option<String>,
    start: Option<When>,
    end: Option<When>,
    rule: Option<String>,
    text: String,
    /// Angaben der Datei, die nie im Code stehen.
    dropped: Vec<&'static str>,
}

/// Fertiger Code und was darin fehlt.
pub struct Coded {
    pub qr: QrCode,
    pub payload: String,
    /// Namen der gekürzten Angaben.
    pub shortened: Vec<&'static str>,
    /// Namen der weggelassenen Angaben.
    pub left_out: Vec<&'static str>,
}

/// Steuerzeichen und unsichtbare Richtungszeichen weg; Zeilenumbrüche nur, wo sie erlaubt sind.
fn clean(v: &str, lines: bool) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            '\n' if lines => out.push('\n'),
            '\n' | '\t' | '\u{2028}' | '\u{2029}' => out.push(' '),
            '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

fn escape(v: &str) -> String {
    let mut out = String::with_capacity(v.len() + 8);
    for c in v.chars() {
        match c {
            '\\' | ',' | ';' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

/// Auf höchstens `max` Zeichen und `room` Bytes (mit Schutzzeichen) kürzen; true = gekürzt.
fn shorten(v: &str, max: usize, room: usize) -> (String, bool) {
    if v.chars().count() <= max && escape(v).len() <= room {
        return (v.to_string(), false);
    }
    let mut used = '…'.len_utf8();
    let fits = v.chars().take(max.saturating_sub(1)).take_while(|c| {
        used += if matches!(c, '\\' | ',' | ';' | '\n') { 2 } else { c.len_utf8() };
        used <= room
    });
    let cut: String = fits.collect();
    (format!("{}…", cut.trim_end()), true)
}

/// Text zum Anzeigen, ohne unsichtbare Zeichen und nicht endlos.
fn shown_text(v: &str) -> String {
    shorten(&clean(v, false), MAX_SHOWN, usize::MAX).0
}

fn push_once(list: &mut Vec<&'static str>, name: &'static str) {
    if !list.contains(&name) {
        list.push(name);
    }
}

/// Zeitangabe lesen; dazu die Uhrzeit, wie sie in der Datei steht, und eine unbekannte Zeitzone.
fn when(l: &Line, zones: &[Zone], to_utc: ToUtc) -> Option<(When, Option<String>)> {
    let (m, day, utc) = stamp(&l.value)?;
    if day {
        return Some((When::Day(m), None));
    }
    let id = l.param("TZID").filter(|_| !utc).map(|z| z.trim_start_matches('/'));
    Some(match id {
        None => (if utc { When::Utc(m) } else { When::Floating(m) }, None),
        Some(id) => {
            let own = zones.iter().find(|z| z.id == id).and_then(|z| z.to_utc(m));
            match own.or_else(|| to_utc(id, civil(m)).map(minutes)) {
                Some(u) => (When::Utc(u), None),
                None => (When::Floating(m), Some(shown_text(id))),
            }
        }
    })
}

/// Zeitzonen der Datei. Übertrieben große fehlen: Dann gilt die gleichnamige von Windows, sonst ist sie unbekannt.
fn zones(lines: &[Line]) -> Vec<Zone> {
    let (mut out, mut zone, mut shift): (Vec<Zone>, Option<Zone>, Option<Shift>) = (Vec::new(), None, None);
    for l in lines {
        let v = l.value.trim();
        let is = |s: &str| v.eq_ignore_ascii_case(s);
        match (l.name.as_str(), &mut zone, &mut shift) {
            ("BEGIN", _, _) if is("VTIMEZONE") => zone = Some(Zone { id: String::new(), shifts: Vec::new(), steps: 0 }),
            ("END", _, _) if is("VTIMEZONE") => {
                let new = zone.take().filter(|z| z.steps <= MAX_STEPS && out.len() < MAX_ZONES);
                out.extend(new);
            }
            ("BEGIN", Some(_), _) if is("STANDARD") || is("DAYLIGHT") => shift = Some(Shift::default()),
            ("END", Some(z), s @ Some(_)) if is("STANDARD") || is("DAYLIGHT") => {
                z.steps += 1;
                let new = s.take().filter(|_| z.steps <= MAX_STEPS);
                z.shifts.extend(new);
            }
            ("TZID", Some(z), None) => z.id = v.trim_start_matches('/').to_string(),
            ("DTSTART", _, Some(s)) => s.start = stamp(v).map(|d| d.0),
            ("TZOFFSETTO", _, Some(s)) => s.offset = offset(v),
            ("RRULE", Some(z), Some(s)) => {
                z.steps += if v.len() > MAX_RULE { MAX_STEPS + 1 } else { RULE_COST };
                s.rule = (z.steps <= MAX_STEPS).then(|| v.to_string());
            }
            ("RDATE", Some(z), Some(s)) => {
                let old = s.more.len();
                s.more.extend(v.split(',').take((MAX_STEPS + 1).saturating_sub(z.steps)).filter_map(stamp).map(|d| d.0));
                z.steps += s.more.len() - old;
            }
            _ => {}
        }
    }
    out
}

/// Nur Regeln aus den Zeichen, die RFC 5545 kennt.
fn rule(v: &str) -> Option<String> {
    let v = v.trim().to_ascii_uppercase();
    (v.starts_with("FREQ=") && v.len() <= MAX_RULE && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"=;,+-".contains(&b))).then_some(v)
}

/// Serie in der Uhrzeit des PCs: Beginn, Ende und `UNTIL` müssen dieselbe Art Zeit haben.
fn local_series(e: &mut Event, wall: Minutes, local: ToLocal) {
    let Some(When::Utc(start)) = e.start else { return };
    let until = e.rule.as_deref().and_then(|r| part(r, "UNTIL")).map(str::to_string);
    let until_local = until.as_deref().map(|u| stamp(u).map(|(m, day, utc)| if utc && !day { When::Utc(m).local(local) } else { m }));
    if When::Utc(start).local(local) != wall || until_local == Some(None) {
        // Serie in einer anderen Zeitzone: In Weltzeit verschöbe sie sich, also nur der erste Termin.
        e.rule = None;
        push_once(&mut e.dropped, t("Wiederholung", "Repeats"));
        return;
    }
    e.start = Some(When::Floating(wall));
    e.end = e.end.map(|w| When::Floating(w.local(local)));
    if let (Some(r), Some(old), Some(Some(m))) = (&mut e.rule, until, until_local) {
        let [y, mo, d, h, min] = civil(m);
        *r = r.replace(&format!("UNTIL={old}"), &format!("UNTIL={y:04}{mo:02}{d:02}T{h:02}{min:02}00"));
    }
}

/// Enthält die Datei einen Termin? Viel schneller als `events`.
pub fn has_event(text: &str) -> bool {
    text.lines().any(|l| l.trim_end().eq_ignore_ascii_case("BEGIN:VEVENT"))
}

/// Termine der Datei in ihrer Reihenfolge; Aufgaben und Notizen haben keinen Code. Höchstens
/// `MAX_EVENTS` + 1: Der letzte sagt nur, dass es noch mehr gibt.
pub fn events(text: &str, local: ToLocal, to_utc: ToUtc) -> Vec<Event> {
    let lines: Vec<Line> = unfold(text).iter().filter_map(|s| parse_line(s)).collect();
    let zones = zones(&lines);
    let mut out = Vec::new();
    let mut cur: Option<(Event, Option<Minutes>, Option<Minutes>, String)> = None;
    let (mut nested, mut all_canceled) = (0usize, false);
    for l in &lines {
        let v = l.value.trim();
        let Some((e, wall, span, link)) = &mut cur else {
            match l.name.as_str() {
                "BEGIN" if v.eq_ignore_ascii_case("VEVENT") => cur = Some(Default::default()),
                "METHOD" => all_canceled = v.eq_ignore_ascii_case("CANCEL"),
                _ => {}
            }
            continue;
        };
        match l.name.as_str() {
            "BEGIN" => {
                nested += 1;
                if v.eq_ignore_ascii_case("VALARM") {
                    push_once(&mut e.dropped, t("Erinnerung", "reminder"));
                }
            }
            "END" if nested > 0 => nested -= 1,
            "END" => {
                if let Some(c) = cur.take() {
                    out.push(finish(c, local, all_canceled));
                    if out.len() > MAX_EVENTS {
                        break;
                    }
                }
            }
            _ if nested > 0 => {}
            "SUMMARY" => e.title = shown_text(&unescape(v)),
            "LOCATION" => e.place = shown_text(&unescape(v).replace('\n', ", ")),
            "DESCRIPTION" => e.text = clean(&unescape(v), true),
            "URL" if v.starts_with("https://") || v.starts_with("http://") => *link = clean(v, false),
            // Nur die erste Angabe zählt, mehrere erlaubt die Norm nicht.
            "DTSTART" if e.start.is_none() => {
                if let Some((w, unknown)) = when(l, &zones, to_utc) {
                    (e.start, e.unknown_zone) = (Some(w), unknown);
                    *wall = stamp(v).map(|s| s.0);
                }
            }
            "DTEND" if e.end.is_none() => e.end = when(l, &zones, to_utc).map(|w| w.0),
            "DURATION" => *span = duration(v),
            "RRULE" => {
                e.rule = rule(v);
                if e.rule.is_none() {
                    push_once(&mut e.dropped, t("Wiederholung", "Repeats"));
                }
            }
            "EXDATE" | "EXRULE" | "RDATE" => push_once(&mut e.dropped, t("Ausnahmen der Serie", "exceptions to the series")),
            "ATTENDEE" => push_once(&mut e.dropped, t("Teilnehmer", "attendees")),
            "ORGANIZER" => push_once(&mut e.dropped, t("Organisator", "organizer")),
            "ATTACH" => push_once(&mut e.dropped, t("Anhänge", "attachments")),
            "CATEGORIES" => push_once(&mut e.dropped, t("Kategorien", "categories")),
            "STATUS" => e.canceled = v.eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }
    // Abgeschnittene Datei: der letzte Termin ohne END.
    out.extend(cur.map(|c| finish(c, local, all_canceled)));
    out
}

/// Der nächste Termin, der zur Zeit `now` dieses PCs noch nicht vorbei ist; sonst eine Serie, sonst der letzte.
pub fn next(events: &[Event], now: [u16; 5], local: ToLocal) -> usize {
    let now = minutes(now);
    let open = |e: &Event| {
        let start = e.start?.local(local);
        (e.end.map_or(start, |w| w.local(local)) > now).then_some(start)
    };
    let coming = events.iter().enumerate().filter_map(|(i, e)| Some((open(e)?, i))).min();
    let last = || events.iter().enumerate().filter_map(|(i, e)| Some((e.start?.local(local), i))).max();
    coming.or_else(|| Some((0, events.iter().position(|e| e.rule.is_some())?))).or_else(last).map_or(0, |c| c.1)
}

/// Ende ergänzen, Serie und Anzeige fertigstellen.
fn finish((mut e, wall, span, link): (Event, Option<Minutes>, Option<Minutes>, String), local: ToLocal, canceled: bool) -> Event {
    e.canceled |= canceled;
    if !link.is_empty() && !e.text.contains(&link) {
        // Der Link steht vorne, damit er beim Kürzen bleibt; ein eigenes Feld dafür übergehen manche Leser.
        e.text = if e.text.is_empty() { link } else { format!("{link}\n{}", e.text) };
    }
    let Some(start) = e.start else { return e };
    let day = matches!(start, When::Day(_));
    // Ganztägig endet am Tag danach; ein Ende vor dem Beginn oder von anderer Art zählt nicht.
    let same = |w: &When| w.at() >= start.at() && std::mem::discriminant(w) == std::mem::discriminant(&start);
    let end = e.end.filter(same).or_else(|| span.map(|s| start.plus(s)));
    e.end = if day { Some(end.filter(|w| w.at() > start.at()).unwrap_or(start.plus(DAY))) } else { end };
    if let (Some(w), true) = (wall, e.rule.is_some()) {
        // Steht der Beginn schon in Weltzeit, bleibt die Serie, wie sie ist.
        if e.start != Some(When::Utc(w)) {
            local_series(&mut e, w, local);
        }
    }
    e.when = shown(&e, local);
    e
}

/// „Di, 22.12.2026, 10:30 bis 11:30“ (englisch „Tue, 12/22/2026, 10:30 AM to 11:30 AM“), ganztägig ohne Uhrzeit.
fn shown(e: &Event, local: ToLocal) -> String {
    let Some(start) = e.start else { return String::new() };
    let date = |m: Minutes| {
        let [y, mo, d, ..] = civil(m);
        // Der 1.1.1970 war ein Donnerstag.
        let day = (m.div_euclid(DAY) + 4).rem_euclid(7) as usize;
        let (de, en) = (["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"][day], ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][day]);
        tr!("{de}, {d:02}.{mo:02}.{y}", "{en}, {mo}/{d}/{y}")
    };
    let clock = |m: Minutes| {
        let [.., h, min] = civil(m);
        let (h12, half) = ((h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" });
        tr!("{h:02}:{min:02}", "{h12}:{min:02} {half}")
    };
    let to = t("bis", "to");
    let a = start.local(local);
    let b = e.end.map(|w| w.local(local)).filter(|b| *b > a);
    if matches!(start, When::Day(_)) {
        let last = b.unwrap_or(a + DAY) - DAY;
        let days = if last > a { format!("{} {to} {}", date(a), date(last)) } else { date(a) };
        return tr!("{days}, ganztägig", "{days}, all day");
    }
    match b {
        Some(b) if a.div_euclid(DAY) == b.div_euclid(DAY) => format!("{}, {} {to} {}", date(a), clock(a), clock(b)),
        Some(b) => format!("{}, {} {to} {}, {}", date(a), clock(a), date(b), clock(b)),
        None => format!("{}, {}", date(a), clock(a)),
    }
}

impl Event {
    /// Steht die Wiederholung im Code?
    pub fn in_code_repeats(&self) -> bool {
        self.rule.is_some()
    }

    /// QR-Code des Termins; None = kein lesbarer Beginn.
    pub fn code(&self) -> Option<Coded> {
        let start = self.start?;
        let (mut shortened, mut left_out) = (Vec::new(), Vec::new());
        let mut field = |v: &str, max: usize, name: &'static str| {
            let (s, cut) = shorten(v, max, MAX_FIELD);
            if cut {
                shortened.push(name);
            }
            s
        };
        let title = if self.title.is_empty() { t("Termin", "Event").to_string() } else { field(&self.title, MAX_TITLE, t("Titel", "title")) };
        let place = field(&self.place, MAX_PLACE, t("Ort", "location"));
        let mut body = vec![format!("SUMMARY:{}", escape(&title)), start.property("DTSTART")];
        body.extend(self.end.map(|w| w.property("DTEND")));
        body.extend(self.rule.as_ref().map(|r| format!("RRULE:{r}")));
        if !place.is_empty() {
            body.push(format!("LOCATION:{}", escape(&place)));
        }
        let wrap = |body: &[String]| format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n{}\r\nEND:VEVENT\r\nEND:VCALENDAR", body.join("\r\n"));
        if !self.text.is_empty() {
            let room = MAX_CODE.saturating_sub(wrap(&body).len() + "\r\nDESCRIPTION:".len());
            match fit(&self.text, room) {
                Some((s, cut)) => {
                    body.push(format!("DESCRIPTION:{s}"));
                    if cut {
                        shortened.push(t("Beschreibung", "Description"));
                    }
                }
                None => left_out.push(t("Beschreibung", "Description")),
            }
        }
        left_out.extend(&self.dropped);
        let payload = wrap(&body);
        let qr = QrCode::encode_binary(payload.as_bytes(), qrcodegen::QrCodeEcc::Medium).ok()?;
        Some(Coded { qr, payload, shortened, left_out })
    }
}

/// Beschreibung in höchstens `room` Bytes (mit Schutzzeichen); true = gekürzt, None = lohnt nicht.
fn fit(text: &str, room: usize) -> Option<(String, bool)> {
    let whole = escape(text);
    if whole.len() <= room {
        return Some((whole, false));
    }
    let cut = shorten(text, usize::MAX, room).0;
    (cut.chars().count() > MIN_TEXT).then(|| (escape(&cut), true))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PC in Wien: Winter +1, Sommer (April bis Oktober) +2.
    fn vienna(t: [u16; 5]) -> Option<[u16; 5]> {
        Some(civil(minutes(t) + if (4..=10).contains(&t[1]) { 120 } else { 60 }))
    }

    fn by_name(id: &str, t: [u16; 5]) -> Option<[u16; 5]> {
        match id {
            "Europe/Vienna" => Some(civil(minutes(t) - if (4..=10).contains(&t[1]) { 120 } else { 60 })),
            "America/New_York" => Some(civil(minutes(t) + 300)),
            _ => None,
        }
    }

    fn one(body: &str) -> Event {
        let all = events(&format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{body}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"), vienna, by_name);
        assert_eq!(all.len(), 1);
        all.into_iter().next().unwrap()
    }

    /// Code als Bild mit Rand zeichnen und mit einem fremden Leser zurücklesen.
    fn read_back(qr: &QrCode) -> String {
        let (n, k, rim) = (qr.size(), 4, 4);
        let side = ((n + 2 * rim) * k) as usize;
        let mut img = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| {
            if qr.get_module(x as i32 / k - rim, y as i32 / k - rim) { 0 } else { 255 }
        });
        let grids = img.detect_grids();
        assert_eq!(grids.len(), 1);
        grids[0].decode().unwrap().1
    }

    /// Felder des Codes wieder als Termin lesen und mit der Quelle vergleichen.
    fn check(e: &Event) -> (Coded, Event) {
        let c = e.code().unwrap();
        assert!(c.payload.len() <= MAX_CODE, "{}", c.payload.len());
        assert_eq!(read_back(&c.qr), c.payload);
        let again = events(&c.payload, vienna, by_name).into_iter().next().unwrap();
        assert_eq!((again.start, again.end, &again.rule, &again.when), (e.start, e.end, &e.rule, &e.when));
        (c, again)
    }

    #[test]
    fn calendar_math() {
        for m in [0, minutes([2026, 12, 31, 23, 59]), minutes([2024, 2, 29, 0, 0]), minutes([1969, 7, 20, 20, 17])] {
            assert_eq!(minutes(civil(m)), m);
        }
        assert_eq!(civil(minutes([2026, 12, 31, 23, 30]) + 60), [2027, 1, 1, 0, 30]);
        assert!(stamp("20260229").is_none() && stamp("20261301").is_none() && stamp("20261222T2500").is_none() && stamp("morgen").is_none());
        assert_eq!(duration("P1DT2H30M"), Some(DAY + 150));
        assert_eq!(duration("P2W"), Some(14 * DAY));
        assert!(duration("-PT5M").is_none() && duration("P").is_none() && duration("PT").is_none() && duration("PÄ").is_none());
    }

    #[test]
    fn zones_to_utc() {
        // Weltzeit bleibt, IANA-Name rechnet Windows um, Ortszeit bleibt Ortszeit.
        assert!(one("SUMMARY:A\r\nDTSTART:20261222T093000Z").code().unwrap().payload.contains("DTSTART:20261222T093000Z"));
        let e = one("SUMMARY:A\r\nDTSTART;TZID=Europe/Vienna:20260701T103000\r\nDTEND;TZID=Europe/Vienna:20260701T113000");
        let (c, _) = check(&e);
        assert!(c.payload.contains("DTSTART:20260701T083000Z") && c.payload.contains("DTEND:20260701T093000Z"));
        assert_eq!(e.when, "Mi, 01.07.2026, 10:30 bis 11:30");
        assert!(one("DTSTART:20261222T093000").code().unwrap().payload.contains("DTSTART:20261222T093000\r\n"));
        // Unbekannte Zone: Uhrzeit bleibt, der Hinweis nennt sie.
        let e = one("DTSTART;TZID=Mond/Krater:20261222T093000");
        assert_eq!(e.unknown_zone.as_deref(), Some("Mond/Krater"));
        assert!(e.code().unwrap().payload.contains("DTSTART:20261222T093000\r\n"));
    }

    #[test]
    fn zone_of_the_file() {
        // Outlook: eigener Name mit Regeln, die Windows nicht kennt.
        let file = |at: &str| {
            format!(
                "BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:Eigene Zone\r\nBEGIN:STANDARD\r\nDTSTART:16011028T030000\r\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nEND:STANDARD\r\n\
BEGIN:DAYLIGHT\r\nDTSTART:16010325T020000\r\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nDTSTART;TZID=\"Eigene Zone\":{at}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
            )
        };
        for (at, utc) in [("20260328T120000", "20260328T110000Z"), ("20260329T120000", "20260329T100000Z"), ("20261024T120000", "20261024T100000Z"), ("20261025T120000", "20261025T110000Z"), ("20260110T120000", "20260110T110000Z")] {
            let e = events(&file(at), vienna, by_name).remove(0);
            assert_eq!(e.start.unwrap().property("X"), format!("X:{utc}"), "{at}");
            assert!(e.unknown_zone.is_none());
        }
        assert_eq!(on_day(2026, 3, 1, Some("2SU"), None), Some(8));
        assert_eq!(on_day(2026, 11, 1, Some("SU"), Some("1,2,3,4,5,6,7")), Some(1));
        assert_eq!(on_day(2026, 3, 1, Some("9SU"), None), None);
        assert_eq!(on_day(2026, 3, 1, Some("Ä"), None), None);
    }

    #[test]
    fn all_day() {
        let e = one("SUMMARY:Feiertag\r\nDTSTART;VALUE=DATE:20261225");
        let (c, _) = check(&e);
        assert!(c.payload.contains("DTSTART;VALUE=DATE:20261225\r\nDTEND;VALUE=DATE:20261226"));
        assert_eq!(e.when, "Fr, 25.12.2026, ganztägig");
        assert_eq!(one("DTSTART;VALUE=DATE:20261230\r\nDTEND;VALUE=DATE:20270102").when, "Mi, 30.12.2026 bis Fr, 01.01.2027, ganztägig");
        // Dauer statt Ende, auch über Mitternacht.
        let e = one("DTSTART:20261231T230000\r\nDURATION:PT2H");
        assert_eq!(e.when, "Do, 31.12.2026, 23:00 bis Fr, 01.01.2027, 01:00");
        check(&e);
    }

    #[test]
    fn series() {
        // Gleiche Zone wie der PC: Ortszeit, damit 10:30 auch nach der Umstellung 10:30 bleibt.
        let e = one("SUMMARY:Jour fixe\r\nDTSTART;TZID=Europe/Vienna:20260309T103000\r\nDTEND;TZID=Europe/Vienna:20260309T113000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20261214T093000Z\r\nEXDATE;TZID=Europe/Vienna:20260406T103000");
        let (c, _) = check(&e);
        assert!(c.payload.contains("DTSTART:20260309T103000\r\nDTEND:20260309T113000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20261214T103000\r\n"), "{}", c.payload);
        assert_eq!(c.left_out, ["Ausnahmen der Serie"]);
        // Andere Zone: nur der erste Termin, mit Hinweis.
        let e = one("DTSTART;TZID=America/New_York:20260309T230000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO");
        let c = e.code().unwrap();
        assert!(!c.payload.contains("RRULE") && c.payload.contains("DTSTART:20260310T040000Z"));
        assert_eq!(c.left_out, ["Wiederholung"]);
        // Weltzeit und ganztägig: unverändert.
        assert!(one("DTSTART:20260309T093000Z\r\nRRULE:FREQ=DAILY;COUNT=3").code().unwrap().payload.contains("DTSTART:20260309T093000Z\r\nRRULE:FREQ=DAILY;COUNT=3"));
        check(&one("DTSTART;VALUE=DATE:20261225\r\nRRULE:FREQ=YEARLY"));
        // Unsinn in der Regel kommt nicht in den Code.
        let c = one("DTSTART:20260309T093000Z\r\nRRULE:FREQ=DAILY\\nATTENDEE:x").code().unwrap();
        assert!(!c.payload.contains("ATTENDEE") && c.left_out == ["Wiederholung"]);
    }

    #[test]
    fn umlauts_and_signs() {
        let e = one("SUMMARY:Größe\\, Maß\\; Übung \\\\ 100 % 🎉 漢字\r\nDTSTART:20261222T093000Z\r\nLOCATION:Fischlstraße 61\\n9020 Klagenfurt\r\nDESCRIPTION:Zeile 1\\nZeile 2: „ok“\r\nURL:https://example.at/a?b=1&c=2");
        let (_, again) = check(&e);
        assert_eq!(again.title, "Größe, Maß; Übung \\ 100 % 🎉 漢字");
        assert_eq!(again.place, "Fischlstraße 61, 9020 Klagenfurt");
        assert_eq!(again.text, "https://example.at/a?b=1&c=2\nZeile 1\nZeile 2: „ok“");
    }

    #[test]
    fn nothing_smuggled_in() {
        let e = one("SUMMARY:Harmlos\\nATTENDEE:mailto:x@example.at\\nEND:VEVENT\r\nDTSTART:20261222T093000Z\r\nLOCATION:A\rDTSTART:19990101\u{202e}\r\nURL:file:///c:/x");
        let (c, again) = check(&e);
        assert_eq!(c.payload.lines().filter(|l| l.starts_with("ATTENDEE") || l.starts_with("END:VEVENT")).count(), 1);
        assert_eq!(again.title, "Harmlos ATTENDEE:mailto:x@example.at END:VEVENT");
        assert_eq!(e.place, "ADTSTART:19990101");
        assert!(!c.payload.contains("file:"));
    }

    #[test]
    fn long_event_is_shortened() {
        let e = one(&format!(
            "SUMMARY:{}\r\nDTSTART:20261222T093000Z\r\nLOCATION:Raum\r\nDESCRIPTION:{}\r\nATTENDEE:mailto:a@example.at\r\nATTENDEE:mailto:b@example.at\r\nBEGIN:VALARM\r\nDESCRIPTION:x\r\nEND:VALARM",
            "Ä".repeat(300),
            "Wörter, viele; ".repeat(200)
        ));
        let (c, again) = check(&e);
        assert_eq!(c.shortened, ["Titel", "Beschreibung"]);
        assert_eq!(c.left_out, ["Teilnehmer", "Erinnerung"]);
        assert_eq!(again.place, "Raum");
        assert!(again.text.ends_with('…'));
        assert!(c.qr.version().value() <= 20);
        // Längster Titel und Ort aus breiten Zeichen: passt noch, die Beschreibung fällt weg.
        let e = one(&format!("SUMMARY:{}\r\nDTSTART:20261222T093000Z\r\nLOCATION:{}\r\nDESCRIPTION:Hallo zusammen, bis dann", "漢".repeat(300), "漢".repeat(300)));
        let c = e.code().unwrap();
        assert_eq!(read_back(&c.qr), c.payload);
        assert_eq!(c.shortened, ["Titel", "Ort"]);
        assert!(c.payload.len() <= MAX_CODE && c.qr.version().value() <= 20);
    }

    /// Präparierte Dateien mit 8 MB: Das Lesen läuft im Fenster und darf es nicht anhalten.
    #[test]
    fn huge_files() {
        let fill = |head: String, event: &str| {
            let n = (crate::text::MAX_BYTES - head.len()) / event.len();
            head + &event.repeat(n)
        };
        let zone = |body: String| format!("BEGIN:VTIMEZONE\r\nTZID:X\r\n{body}END:VTIMEZONE\r\n");
        let shift = |more: &str| format!("BEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETTO:+0100\r\n{more}END:STANDARD\r\n");
        let dates = format!("RDATE:{}\r\n", vec!["19700101T000000"; 500].join(","));
        let event = "BEGIN:VEVENT\r\nDTSTART;TZID=X:20261222T093000\r\nDTEND;TZID=X:20261222T103000\r\nEND:VEVENT\r\n";
        // Über der Grenze: Die Zeitzone fällt weg und gilt als unbekannt.
        for more in [dates.clone(), format!("RRULE:FREQ=YEARLY;BYMONTHDAY={}1\r\n", "1,".repeat(100_000))] {
            let start = std::time::Instant::now();
            let all = events(&fill(zone(shift(&more).repeat(5)), event), vienna, by_name);
            assert_eq!(all.len(), MAX_EVENTS + 1);
            assert_eq!(all[0].unknown_zone.as_deref(), Some("X"));
            assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        }
        // Knapp darunter: Sie gilt, und auch der größte erlaubte Aufwand bleibt kurz.
        for file in [
            fill(zone(shift("RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\n").repeat(47)), event),
            fill(zone(shift(&dates)), "BEGIN:VEVENT\r\nDTSTART;TZID=X:20261222T093000\r\nEND:VEVENT\r\n"),
        ] {
            let start = std::time::Instant::now();
            let all = events(&file, vienna, by_name);
            assert!(all.len() == MAX_EVENTS + 1 && all[0].unknown_zone.is_none());
            assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        }
        // Ein einziger Termin mit sehr vielen Zeitangaben.
        let start = std::time::Instant::now();
        let all = events(&fill(zone(shift(&dates)) + "BEGIN:VEVENT\r\n", "DTSTART;TZID=X:20261222T093000\r\n"), vienna, by_name);
        assert!(all.len() == 1 && start.elapsed().as_secs() < 5);
        assert!(has_event(event) && !has_event("BEGIN:VTODO\r\nEND:VTODO"));
    }

    #[test]
    fn odd_files() {
        assert!(events("kein Kalender", vienna, by_name).is_empty());
        assert!(events("BEGIN:VTODO\r\nSUMMARY:x\r\nEND:VTODO", vienna, by_name).is_empty());
        let e = one("SUMMARY:Ohne Beginn\r\nDTSTART:morgen");
        assert!(e.code().is_none() && e.when.is_empty());
        // Ende vor dem Beginn zählt nicht; abgeschnittene Datei; abgesagt.
        assert_eq!(one("DTSTART:20261222T093000\r\nDTEND:20261221T093000").when, "Di, 22.12.2026, 09:30");
        let e = events("METHOD:CANCEL\r\nBEGIN:VEVENT\r\nDTSTART:20261222T093000", vienna, by_name).remove(0);
        assert!(e.canceled && e.code().is_some());
    }

    #[test]
    fn next_event() {
        let ev = |start: &str, more: &str| format!("BEGIN:VEVENT\nDTSTART:{start}\n{more}END:VEVENT\n");
        let all = |list: &[String]| events(&list.concat(), vienna, by_name);
        let (past, march, january) = (ev("20200101T100000Z", ""), ev("20270301T080000Z", ""), ev("20270104T173000Z", ""));
        let weekly = ev("20200106T173000Z", "RRULE:FREQ=WEEKLY\n");
        let now = [2026, 12, 30, 2, 0];
        assert_eq!(next(&all(&[past.clone(), march, january]), now, vienna), 2);
        assert_eq!(next(&all(&[past.clone(), weekly]), now, vienna), 1);
        assert_eq!(next(&all(&[past.clone(), ev("20260101T100000Z", ""), past]), now, vienna), 1);
        // Läuft gerade.
        assert_eq!(next(&all(&[ev("20270104T173000Z", ""), ev("20261230T003000Z", "DURATION:PT2H\n")]), now, vienna), 1);
    }
}
