//! Startzeit-Messung für die Abnahme: mit `AFV_TIMING=<Datei>` werden die Zeiten vom
//! Prozessstart bis zum ersten Inhalt („erstes“, z. B. EXIF-Vorschaubild oder grobe PDF-Seite)
//! und bis zur scharfen Darstellung („scharf“) angehängt. `AFV_EXIT_AFTER_FIRST=1`
//! beendet nach „scharf“ (für automatische Messreihen), regulär über die Nachrichtenschleife. Mit `AFV_RASTER=<n>` (Start in der
//! Mehrfachansicht) tragen die Ereignisse die Zahl im Namen („erstes4“, „scharf4“). Bilder melden
//! zusätzlich die Stufen des Dekodierens („dek-offen“, „dek-vorschau“, „dek-bild“), zur Ursachensuche.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();

pub fn start() {
    let _ = START.set(Instant::now());
}

pub fn event(what: &str) {
    let Some(target) = std::env::var_os("AFV_TIMING") else { return };
    let ms = START.get().map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
    let file = std::env::args_os().nth(1).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(target) {
        use std::io::Write;
        let raster = std::env::var("AFV_RASTER").unwrap_or_default();
        // Eine Zeile in einem Schreibaufruf, sonst mischen sich Ereignisse aus zwei Threads.
        let _ = f.write_all(format!("{what}{raster}\t{ms:.1}\t{file}\n").as_bytes());
    }
}

/// Messreihe: nach „scharf“ beenden.
pub fn quit_after_sharp() -> bool {
    std::env::var_os("AFV_TIMING").is_some() && std::env::var_os("AFV_EXIT_AFTER_FIRST").is_some()
}
