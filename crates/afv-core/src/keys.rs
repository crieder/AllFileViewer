//! Tastenkürzel: die Karten der Hilfe (F1) und die Kürzel des Kontextmenüs an einer Stelle; ein Test
//! prüft, dass jedes Kürzel des Menüs auch in der Hilfe steht.

/// Eine Zeile: Alternativen (je eine Kombination aus Kappen), Beschreibung, neu in dieser Version.
pub type Row = (&'static [&'static [&'static str]], &'static str, bool);

pub struct Group {
    pub color: u32,
    pub title: &'static str,
    pub rows: &'static [Row],
}

pub const KEYS: &[Group] = &[
    Group {
        color: 0x22c3e6,
        title: "Blättern",
        rows: &[
            (&[&["←"], &["→"]], "Vorige / nächste Datei", false),
            (&[&["Bild ↑"], &["Bild ↓"]], "In der Datei blättern", false),
            (&[&["Leertaste"]], "Weiterblättern, am Ende nächste Datei", false),
            (&[&["Pos1"], &["Ende"]], "Anfang / Ende der Datei", false),
            (&[&["Strg", "L"]], "Zur letzten Stelle der vorigen Sitzung", false),
        ],
    },
    Group {
        color: 0xffd23f,
        title: "Zoom und Ansicht",
        rows: &[
            (&[&["+"], &["−"]], "Zoomen", false),
            (&[&["Strg", "0"]], "Einpassen", false),
            (&[&["Strg", "1"]], "100 %", false),
            (&[&["Strg", "2"]], "Breite", false),
            (&[&["F11"]], "Vollbild", false),
            (&[&["I"]], "Dateiinformationen", true),
            (&[&["N"]], "Navigationszeile ein/aus", true),
            (&[&["F"]], "Filmstreifen", false),
            (&[&["G"]], "Code gliedern ein/aus (JSON, XML)", true),
            (&[&["R"]], "Rechts drehen", false),
            (&[&["L"], &["Umschalt", "R"]], "Links drehen", true),
        ],
    },
    Group {
        color: 0xff9a3c,
        title: "Mehrfachansicht",
        rows: &[
            (&[&["2"], &["3"]], "Zwei oder drei Seiten nebeneinander", false),
            (&[&["4"], &["6"]], "2 × 2 oder 3 × 2", false),
            (&[&["8"], &["9"]], "4 × 2 oder 3 × 3", false),
            (&[&["1"], &["Esc"]], "Zurück zu einer Seite", false),
        ],
    },
    Group {
        color: 0x3ddc84,
        title: "Markieren und Kopieren",
        rows: &[
            (&[&["Strg", "C"]], "Markierung kopieren, sonst Bild oder Seite", false),
            (&[&["Strg", "A"]], "Alles markieren", false),
            (&[&["Strg", "Umschalt", "C"]], "Dateipfad kopieren", false),
            (&[&["Strg", "Umschalt", "T"]], "Text erkennen und kopieren", true),
            (&[&["Strg", "F"], &["F3"]], "Suchen / nächster Treffer", false),
            (&[&["Esc"]], "Markierung aufheben", false),
        ],
    },
    Group {
        color: 0xf266c8,
        title: "Datei und Weitergeben",
        rows: &[
            (&[&["Enter"]], "Im Standardprogramm öffnen", false),
            (&[&["Umschalt", "Enter"]], "Öffnen in anderer App", false),
            (&[&["Alt", "Enter"]], "Eigenschaften", false),
            (&[&["E"]], "Im Explorer anzeigen", false),
            (&[&["Entf"]], "Löschen (in den Papierkorb)", false),
            (&[&["Umschalt", "1 … 9"]], "Zielordner für die Ziffer festlegen", false),
            (&[&["Alt", "1 … 9"]], "In den Zielordner verschieben", false),
            (&[&["Strg", "V"]], "Aus Zwischenablage öffnen", false),
            (&[&["Strg", "S"]], "winmail.dat: alle Anhänge speichern", false),
        ],
    },
    Group {
        color: 0x9a86ff,
        title: "Fenster, Hilfe, Updates",
        rows: &[
            (&[&["Strg", "N"]], "Neues Fenster", true),
            (&[&["Strg", "O"]], "Datei öffnen", false),
            (&[&["Strg", "D"]], "Als Standard-App festlegen", false),
            (&[&["F1"]], "Hilfe ein- und ausblenden", false),
            (&[&["Strg", "U"]], "Nach Updates suchen", false),
            (&[&["Esc"]], "Zweimal: beenden (die Stelle wird gespeichert)", false),
        ],
    },
];

pub const MOUSE: &[Group] = &[
    Group {
        color: 0x22c3e6,
        title: "Maus",
        rows: &[
            (&[&["Mausrad"]], "In der Datei blättern", false),
            (&[&["Strg", "Mausrad"]], "Zoomen", false),
            (&[&["Mittlere Taste ziehen"]], "Verschieben", false),
            (&[&["Doppelklick"]], "Im Standardprogramm öffnen", false),
            (&[&["Rechtsklick"]], "Menü", false),
            (&[&["Alt", "Ziehen"]], "Datei hinausziehen (Explorer, Mail, Upload)", false),
            (&[&["Titelleistensymbol ziehen"]], "Datei hinausziehen", false),
        ],
    },
    Group {
        color: 0xffd23f,
        title: "Touchpad und Touch",
        rows: &[
            (&[&["Wischen"]], "Vorige / nächste Datei", false),
            (&[&["Zwei Finger"]], "In der Datei blättern", false),
            (&[&["Spreizen"]], "Zoomen", false),
        ],
    },
    Group {
        color: 0xff9a3c,
        title: "3D-Modelle",
        rows: &[
            (&[&["Ziehen"]], "Drehen und kippen", false),
            (&[&["Mausrad"]], "Zoomen", false),
            (&[&["Doppelklick"]], "Im Standardprogramm öffnen", false),
        ],
    },
    Group {
        color: 0x3ddc84,
        title: "Markieren",
        rows: &[
            (&[&["Ziehen"]], "Text markieren, in Bildern einen Rahmen", false),
            (&[&["Doppelklick"]], "Wort markieren", false),
            (&[&["Dreifachklick"]], "Zeile markieren", false),
            (&[&["Umschalt", "Klick"]], "Markierung erweitern", false),
        ],
    },
];

// Kürzel der Menübefehle (das Menü in afv-win nimmt sie von hier).
pub const NEW_WINDOW: &str = "Strg+N";
pub const EDIT: &str = "Enter";
pub const OPEN_WITH: &str = "Umschalt+Enter";
pub const FULL: &str = "F11";
pub const INFO: &str = "I";
pub const NAV: &str = "N";
pub const STRIP: &str = "F";
pub const CODE: &str = "G";
pub const ROT_RIGHT: &str = "R";
pub const ROT_LEFT: &str = "L";
pub const EXPLORER: &str = "E";
pub const COPY: &str = "Strg+C";
pub const COPY_PATH: &str = "Strg+Umschalt+C";
pub const EXTRACT: &str = "Strg+Umschalt+T";
pub const PASTE: &str = "Strg+V";
pub const RECYCLE: &str = "Entf";
pub const PROPS: &str = "Alt+Enter";
pub const DEFAULT: &str = "Strg+D";
pub const UPDATE: &str = "Strg+U";
pub const HELP: &str = "F1";
pub const ZOOM_IN: &str = "+";
pub const ZOOM_OUT: &str = "−";
pub const FIT: &str = "Strg+0";
pub const ACTUAL: &str = "Strg+1";
pub const WIDTH: &str = "Strg+2";

/// Alle Kürzel des Menüs, auch die der Rasteransicht.
pub const MENU: &[&str] = &[
    NEW_WINDOW,
    EDIT,
    OPEN_WITH,
    FULL,
    INFO,
    NAV,
    STRIP,
    CODE,
    ROT_RIGHT,
    ROT_LEFT,
    EXPLORER,
    COPY,
    COPY_PATH,
    EXTRACT,
    PASTE,
    RECYCLE,
    PROPS,
    DEFAULT,
    UPDATE,
    HELP,
    ZOOM_IN,
    ZOOM_OUT,
    FIT,
    ACTUAL,
    WIDTH,
    // Rasteransicht
    "1",
    "2",
    "3",
    "4",
    "6",
    "9",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_keys_in_help() {
        let help: Vec<Vec<&str>> = KEYS.iter().flat_map(|g| g.rows.iter()).flat_map(|r| r.0.iter()).map(|c| c.to_vec()).collect();
        for k in MENU {
            let caps: Vec<&str> = if *k == "+" { vec!["+"] } else { k.split('+').collect() };
            assert!(help.contains(&caps), "Kürzel {k} aus dem Menü fehlt in der Hilfe");
        }
    }
}
