//! Sprache der Oberfläche: Deutsch oder Englisch, gewählt beim Start (siehe `setup::apply_language`
//! in afv-win). Beide Fassungen stehen nebeneinander im Code: `t("Menü", "Menu")` für feste Texte,
//! `tr!("{n} Dateien", "{n} files")` für Texte mit Werten.

use std::sync::atomic::{AtomicBool, Ordering};

/// Umgebungsvariable, mit der der Viewer seinem Hilfsprogramm afv-cad die Sprache nennt.
pub const ENV: &str = "AFV_LANG";

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_english(on: bool) {
    ENGLISH.store(on, Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Fester Text in der gewählten Sprache.
pub fn t(de: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { de }
}

/// Zahl mit Dezimalzeichen der gewählten Sprache (`s` mit Punkt).
pub fn decimal(s: String) -> String {
    if english() { s } else { s.replace('.', ",") }
}

/// Fehlertext für die Anzeige: häufige Dateifehler in der Sprache der Oberfläche (Windows liefert sie in
/// seiner eigenen), sonst ohne den Zusatz „(os error …)“.
pub fn file_error(e: &str) -> String {
    let has = |codes: &[&str]| codes.iter().any(|c| e.contains(c));
    if has(&["(os error 2)", "(os error 3)", "0x80070002", "0x80070003"]) {
        t("Die Datei wurde nicht gefunden.", "The file was not found.").into()
    } else if has(&["(os error 5)", "0x80070005"]) {
        t("Kein Zugriff auf die Datei.", "Access to the file was denied.").into()
    } else if has(&["(os error 32)", "0x80070020"]) {
        t("Ein anderes Programm verwendet die Datei gerade.", "The file is in use by another program.").into()
    } else {
        match e.rfind(" (os error ") {
            Some(i) if e.ends_with(')') => e[..i].into(),
            _ => e.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::file_error;

    #[test]
    fn file_errors_are_readable() {
        assert_eq!(file_error("Das System kann die angegebene Datei nicht finden. (os error 2)"), "Die Datei wurde nicht gefunden.");
        assert_eq!(file_error("Zu wenig Platz. (os error 112)"), "Zu wenig Platz.");
        assert_eq!(file_error("Datei beschädigt"), "Datei beschädigt");
    }
}

/// Text mit Werten (wie `format!`) in der gewählten Sprache.
#[macro_export]
macro_rules! tr {
    ($de:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::english() { format!($en $(, $arg)*) } else { format!($de $(, $arg)*) }
    };
}
