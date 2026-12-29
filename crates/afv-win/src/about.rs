//! Texte für „Über“ in der Hilfe (F1): Impressum, Datenschutz, Lizenz und Haftung aus docs/UEBER.md.
//! Die E-Mail-Adresse steht nicht im Text; der Link in der Hilfe legt sie erst beim Klick in die
//! Zwischenablage.

use afv_core::lang::t;

pub const EMAIL: &str = "office@software.solutions.foryou.at";

/// Platzhalter im Impressum: dort zeichnet die Hilfe den Link „E-Mail-Adresse kopieren“.
pub const EMAIL_LINK: char = '\u{1}';
/// Text des Links.
pub fn email_text() -> &'static str {
    t("E-Mail-Adresse kopieren", "Copy email address")
}

/// Texte (docs/UEBER.md, Markdown): erst Deutsch, nach `---` Englisch.
const UEBER: &str = include_str!("../../../docs/UEBER.md");
const LICENSE: &str = include_str!("../../../LICENSE");

/// MIT-Lizenztext.
pub fn license() -> String {
    LICENSE.replace('\r', "")
}

/// Wortverbinder: verhindert in der Anzeige den Zeilenumbruch, ist aber unsichtbar.
pub const NOBREAK: char = '\u{2060}';

/// `Code` (Pfade, Registry-Schlüssel) ohne Backticks und ohne Umbruch: zwischen je zwei Zeichen ein
/// Wortverbinder. DirectWrite bricht sonst etwa nach `%` oder `\` um.
fn code_nobreak(line: &str) -> String {
    let mut out = String::with_capacity(line.len() * 2);
    for (i, part) in line.split('`').enumerate() {
        if i % 2 == 0 {
            out.push_str(part);
            continue;
        }
        for (j, c) in part.chars().enumerate() {
            if j > 0 {
                out.push(NOBREAK);
            }
            out.push(c);
        }
    }
    out
}

/// Text ohne Wortverbinder. Die Hilfe lässt sich nicht markieren oder kopieren; der Test stellt sicher,
/// dass der Text ohne Wortverbinder genau dem Original entspricht, falls das je dazukommt.
#[cfg(test)]
fn plain(s: &str) -> String {
    s.replace(NOBREAK, "")
}

/// Abschnitte in der Sprache der Oberfläche.
pub fn sections() -> Vec<(String, String)> {
    sections_in(afv_core::lang::english())
}

/// Abschnitte (Überschrift, Text) der deutschen oder englischen Fassung ohne den Titel: Markdown in Klartext
/// (`**` und `` ` `` weg, Absätze zu einer Zeile, `\` am Zeilenende als Umbruch). Lizenztext und
/// Drittlizenzen haben in der Hilfe eigene Links.
fn sections_in(en: bool) -> Vec<(String, String)> {
    // Checkout unter Windows kann CRLF liefern.
    let md = UEBER.replace('\r', "");
    let (de, english) = md.split_once("\n---\n").unwrap_or((&md, ""));
    let (part, license, third) = if en {
        (english, "“Show license text” shows the license.", "See “Third-party licenses”.")
    } else {
        (de, "Den Lizenztext zeigt „Lizenztext anzeigen“.", "Siehe „Lizenzen Dritter“.")
    };
    let part = part
        .replace("{VERSION}", afv_core::VERSION)
        .replace(if en { "{EMAIL_COPY}" } else { "{EMAIL_KOPIEREN}" }, &EMAIL_LINK.to_string())
        .replace("{LICENSE}", license)
        .replace("{THIRD_PARTY}", third);
    let mut out: Vec<(String, String)> = Vec::new();
    for block in part.split("\n## ").skip(1) {
        let (head, body) = block.split_once('\n').unwrap_or((block, ""));
        let mut text = String::new();
        for para in body.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            let mut lines = para.lines().peekable();
            while let Some(line) = lines.next() {
                let line = code_nobreak(&line.trim().replace("**", ""));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_do_not_break_but_copy_clean() {
        let t = code_nobreak("unter `%LOCALAPPDATA%\\AllroundFileViewer` und mehr");
        assert!(t.contains("%\u{2060}L"), "Pfad ohne Umbruchstelle");
        assert!(!t.contains('`'));
        assert_eq!(plain(&t), "unter %LOCALAPPDATA%\\AllroundFileViewer und mehr");
        assert!(!plain(&t).contains(NOBREAK));
    }

    #[test]
    fn both_languages_complete() {
        for en in [false, true] {
            let s = sections_in(en);
            assert_eq!(s.len(), 4);
            assert!(s[0].1.contains(EMAIL_LINK));
            assert!(s.iter().all(|(_, t)| !t.contains('{')), "Platzhalter übrig");
        }
    }

    #[test]
    fn sections_keep_paths_whole() {
        let all: String = sections().into_iter().map(|(h, t)| h + &t).collect();
        assert!(all.contains(&code_nobreak("`%LOCALAPPDATA%\\AllroundFileViewer`")));
        assert!(plain(&all).contains("%LOCALAPPDATA%\\AllroundFileViewer"));
        assert!(!plain(&all).contains(NOBREAK));
    }
}
