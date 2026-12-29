//! Nutzungsstatistik (Pfad `/afv/ping/v1`; Beschreibung in `docs/UEBER.md`).
//!
//! - Eigene Zufallskennung (UUID v4, 32 Hex-Zeichen, Kleinbuchstaben), nur dafür erzeugt und nur lokal
//!   gespeichert; nie in einer Adresse oder einem Protokoll.
//! - Gesendet werden nur Produkt, Kennung, Version, Art (Setup oder Portable) und die vollen Minuten Laufzeit seit der letzten
//!   angenommenen Meldung (höchstens [`MAX_MIN`] je Meldung), höchstens alle drei Stunden.
//! - Antworten: 204 angenommen (gemeldete Minuten abziehen), 410 mit `widersprochen` nie wieder senden,
//!   sonst später wieder (Minuten bleiben).
//!
//! Hier steht nur die Logik ohne Windows; Senden und Speichern macht `afv-win`.

/// Server und Pfad der Schnittstelle
pub const HOST: &str = "software.solutions.foryou.at";
pub const PATH: &str = "/afv/ping/v1";
/// Obergrenze der Minuten je Meldung (14 Tage; der Server nimmt 0 bis 20160, wie bei KLAAS)
pub const MAX_MIN: u32 = 20_160;
/// Obergrenze der gesammelten Laufzeit
pub const MAX_SECS: u32 = MAX_MIN * 60;

/// Kennung aus 16 Zufallsbytes: UUID v4 ohne Bindestriche, Kleinbuchstaben.
pub fn id_from(mut b: [u8; 16]) -> String {
    b[6] = (b[6] & 0x0f) | 0x40; // Version 4
    b[8] = (b[8] & 0x3f) | 0x80; // Variante RFC 4122
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(32);
    for x in b {
        s.push(HEX[(x >> 4) as usize] as char);
        s.push(HEX[(x & 15) as usize] as char);
    }
    s
}

/// Gültige Kennung (32 Hex-Zeichen, klein)? Alles andere wird nicht gesendet, sondern ersetzt.
pub fn valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Laufzeit addieren (Sekunden), höchstens [`MAX_SECS`].
pub fn add_secs(stored: u32, secs: u64) -> u32 {
    (stored as u64).saturating_add(secs).min(MAX_SECS as u64) as u32
}

/// Zu meldende volle Minuten.
pub fn minutes(secs: u32) -> u32 {
    (secs / 60).min(MAX_MIN)
}

/// Nach angenommener Meldung: gemeldete Minuten abziehen, inzwischen gezählte Zeit bleibt.
pub fn settle(secs_now: u32, sent_min: u32) -> u32 {
    secs_now.saturating_sub(sent_min.saturating_mul(60))
}

/// Inhalt von `melden`. `id` ist geprüft (nur Hex), `version` kommt aus dem Programm, `art` ist
/// „setup“ oder „portable“.
pub fn report_body(id: &str, version: &str, art: &str, minutes: u32) -> String {
    format!(r#"{{"produkt":"afv","installation":"{id}","version":"{version}","art":"{art}","laufzeit_min":{}}}"#, minutes.min(MAX_MIN))
}

/// Inhalt von `loeschen`.
pub fn delete_body(id: &str) -> String {
    format!(r#"{{"produkt":"afv","installation":"{id}"}}"#)
}

/// Der Server kennt einen Widerspruch zu dieser Kennung? Nur 410 zusammen mit `{"status":"widersprochen"}`
/// zählt; eine andere 410 (etwa eine Fehlerseite) gilt als fehlgeschlagene Meldung.
pub fn objected(status: u16, body: &str) -> bool {
    status == 410 && body.split_whitespace().collect::<String>().contains(r#""status":"widersprochen""#)
}

/// Abstand zwischen zwei Meldungen (beim Start und während AllroundFileViewer läuft).
pub const INTERVAL_SECS: u64 = 3 * 3600;

/// Wieder melden? Nach einem Widerspruch (`off`) nie. `last`: Zeitpunkt der letzten Meldung (Unix-Sekunden), `now` jetzt. Eine Uhr, die
/// zurückgestellt wurde (`last` in der Zukunft), blockiert nicht.
pub fn due_again(off: bool, last: Option<u64>, now: u64) -> bool {
    !off && last.is_none_or(|t| t > now || now - t >= INTERVAL_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_is_uuid_v4() {
        let id = id_from([0xff; 16]);
        assert_eq!(id.len(), 32);
        assert!(valid_id(&id));
        assert_eq!(&id[12..13], "4");
        assert_eq!(&id[16..17], "b");
        assert!(!valid_id("ABCDEF0123456789abcdef0123456789"));
        assert!(!valid_id("abc"));
    }

    #[test]
    fn runtime_counts_and_caps() {
        assert_eq!(add_secs(0, 125), 125);
        assert_eq!(minutes(125), 2);
        assert_eq!(add_secs(MAX_SECS - 5, 1000), MAX_SECS);
        assert_eq!(minutes(MAX_SECS), MAX_MIN);
        assert_eq!(settle(200, 2), 80);
        assert_eq!(settle(50, 2), 0);
    }

    #[test]
    fn bodies() {
        assert_eq!(report_body("ab", "1.9.1", "setup", 99_999), r#"{"produkt":"afv","installation":"ab","version":"1.9.1","art":"setup","laufzeit_min":20160}"#);
        assert_eq!(delete_body("ab"), r#"{"produkt":"afv","installation":"ab"}"#);
    }

    #[test]
    fn objection_needs_status_and_body() {
        assert!(objected(410, r#"{"status":"widersprochen"}"#));
        assert!(objected(410, "{ \"status\": \"widersprochen\" }\n"));
        assert!(!objected(410, "<html>Gone</html>"));
        assert!(!objected(200, r#"{"status":"widersprochen"}"#));
    }

    #[test]
    fn interval() {
        assert!(due_again(false, None, 100));
        assert!(!due_again(false, Some(1000), 1000 + INTERVAL_SECS - 1));
        assert!(due_again(false, Some(1000), 1000 + INTERVAL_SECS));
        assert!(due_again(false, Some(5000), 1000));
    }

    #[test]
    fn never_due_after_objection() {
        assert!(!due_again(true, None, 100));
        assert!(!due_again(true, Some(1000), 1000 + INTERVAL_SECS));
    }
}
