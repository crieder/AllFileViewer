//! Texte für „Über“ in der Hilfe (F1): Impressum, Datenschutz, Lizenz und Haftung aus docs/UEBER.md.
//! Die E-Mail-Adresse steht nicht im Text; der Link in der Hilfe legt sie erst beim Klick in die
//! Zwischenablage.

pub const EMAIL: &str = "office@software.solutions.foryou.at";

/// Platzhalter im Impressum: dort zeichnet die Hilfe den Link „E-Mail-Adresse kopieren“.
pub const EMAIL_LINK: char = '\u{1}';
/// Text des Links.
pub const EMAIL_TEXT: &str = "E-Mail-Adresse kopieren";

/// Texte (docs/UEBER.md, Markdown): erst Deutsch, nach `---` Englisch.
const UEBER: &str = include_str!("../../../docs/UEBER.md");
const LICENSE: &str = include_str!("../../../LICENSE");

/// MIT-Lizenztext.
pub fn license() -> String {
    LICENSE.replace('\r', "")
}

/// Abschnitte (Überschrift, Text) der deutschen Fassung ohne den Titel: Markdown in Klartext
/// (`**` und `` ` `` weg, Absätze zu einer Zeile, `\` am Zeilenende als Umbruch). Lizenztext und
/// Drittlizenzen haben in der Hilfe eigene Links.
pub fn sections() -> Vec<(String, String)> {
    // Checkout unter Windows kann CRLF liefern.
    let md = UEBER.replace('\r', "");
    let de = md.split("\n---\n").next().unwrap_or(&md);
    let de = de
        .replace("{VERSION}", afv_core::VERSION)
        .replace("{EMAIL_KOPIEREN}", &EMAIL_LINK.to_string())
        .replace("{LICENSE}", "Den Lizenztext zeigt „Lizenztext anzeigen“ unten.")
        .replace("{THIRD_PARTY}", "Siehe „Lizenzen Dritter“ unten.");
    let mut out: Vec<(String, String)> = Vec::new();
    for block in de.split("\n## ").skip(1) {
        let (head, body) = block.split_once('\n').unwrap_or((block, ""));
        let mut text = String::new();
        for para in body.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            let mut lines = para.lines().peekable();
            while let Some(line) = lines.next() {
                let line = line.trim().replace("**", "").replace('`', "");
                let (t, hard) = match line.strip_suffix('\\') {
                    Some(t) => (t.to_string(), true),
                    None => (line, false),
                };
                text.push_str(&t);
                if lines.peek().is_some() {
                    text.push(if hard { '\n' } else { ' ' });
                }
            }
        }
        out.push((head.trim().to_string(), text));
    }
    out
}
