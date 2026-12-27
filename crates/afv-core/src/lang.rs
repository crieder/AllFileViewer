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

/// Text mit Werten (wie `format!`) in der gewählten Sprache.
#[macro_export]
macro_rules! tr {
    ($de:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::english() { format!($en $(, $arg)*) } else { format!($de $(, $arg)*) }
    };
}
