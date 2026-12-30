//! Tastenkürzel: die Karten der Hilfe (F1) und die Kürzel des Kontextmenüs an einer Stelle; ein Test
//! prüft, dass jedes Kürzel des Menüs auch in der Hilfe steht.

/// Eine Zeile: Tasten nebeneinander (je eine Kombination aus Kappen; `OR` steht als Wort dazwischen, wenn
/// beide dasselbe tun), Beschreibung deutsch und englisch, neu in
/// dieser Version. Kappen stehen deutsch in der Tabelle, `cap` übersetzt sie beim Zeichnen.
pub type Row = (&'static [&'static [&'static str]], &'static str, &'static str, bool);

pub struct Group {
    pub color: u32,
    /// Deutsch, englisch.
    pub title: (&'static str, &'static str),
    pub rows: &'static [Row],
}

/// Wort zwischen zwei Tasten, die dasselbe tun.
pub const OR: &[&str] = &["oder"];

/// Englische Beschriftung der Kappen.
const CAPS: &[(&str, &str)] = &[
    ("Strg", "Ctrl"),
    ("Umschalt", "Shift"),
    ("Entf", "Del"),
    ("Leertaste", "Space"),
    ("Pos1", "Home"),
    ("Ende", "End"),
    ("oder", "or"),
    ("Bild ↑", "Page ↑"),
    ("Bild ↓", "Page ↓"),
    ("Mausrad", "Wheel"),
    ("Mittlere Taste ziehen", "Drag middle button"),
    ("Doppelklick", "Double-click"),
    ("Dreifachklick", "Triple-click"),
    ("Rechtsklick", "Right-click"),
    ("Klick", "Click"),
    ("Ziehen", "Drag"),
    ("Titelleistensymbol ziehen", "Drag title bar icon"),
    ("Wischen", "Swipe"),
    ("Zwei Finger", "Two fingers"),
    ("Spreizen", "Pinch"),
];

fn cap_en(k: &'static str) -> &'static str {
    CAPS.iter().find(|c| c.0 == k).map_or(k, |c| c.1)
}

/// Beschriftung einer Tastenkappe in der gewählten Sprache.
pub fn cap(k: &'static str) -> &'static str {
    if crate::lang::english() { cap_en(k) } else { k }
}

/// Kürzel (`Strg+Umschalt+T`) in der gewählten Sprache.
pub fn label(k: &'static str) -> String {
    if k == "+" { k.into() } else { k.split('+').map(cap).collect::<Vec<_>>().join("+") }
}

pub const KEYS: &[Group] = &[
    Group {
        color: 0x22c3e6,
        title: ("Blättern", "Browse"),
        rows: &[
            (&[&["←"], &["→"]], "Vorige / nächste Datei", "Previous / next file", false),
            (&[&["Bild ↑"], &["Bild ↓"]], "In der Datei blättern", "Scroll within the file", false),
            (&[&["Leertaste"]], "Weiterblättern, am Ende nächste Datei", "Scroll on, next file at the end", false),
            (&[&["Pos1"], &["Ende"]], "Anfang / Ende der Datei", "Start / end of the file", false),
            (&[&["Strg", "L"]], "Zur letzten Stelle der vorigen Sitzung", "To the last position of the previous session", false),
        ],
    },
    Group {
        color: 0xffd23f,
        title: ("Zoom und Ansicht", "Zoom and view"),
        rows: &[
            (&[&["+"], &["−"]], "Zoomen", "Zoom", false),
            (&[&["Strg", "0"]], "Einpassen", "Fit", false),
            (&[&["Strg", "1"]], "100 %", "100 %", false),
            (&[&["Strg", "2"]], "Breite", "Width", false),
            (&[&["F11"]], "Vollbild", "Full screen", false),
            (&[&["I"]], "Dateiinformationen", "File information", false),
            (&[&["TAB"], &["Cursor"], &["Enter"]], "In der Seitenleiste: Bereich wechseln, wählen, auslösen", "In the sidebar: switch area, select, press", true),
            (&[&["N"]], "Navigationszeile ein/aus", "Navigation bar on/off", false),
            (&[&["F"]], "Filmstreifen", "Filmstrip", false),
            (&[&["G"]], "Code gliedern ein/aus (JSON, XML)", "Structure code on/off (JSON, XML)", false),
            (&[&["R"]], "Rechts drehen", "Rotate right", false),
            (&[&["L"]], "Links drehen", "Rotate left", false),
        ],
    },
    Group {
        color: 0xff9a3c,
        title: ("Rasteransicht", "Grid view"),
        rows: &[
            (&[&["2"], &["3"]], "Zwei oder drei Seiten nebeneinander", "Two or three pages side by side", false),
            (&[&["4"], &["6"]], "2 × 2 oder 3 × 2", "2 × 2 or 3 × 2", false),
            (&[&["8"], &["9"]], "4 × 2 oder 3 × 3", "4 × 2 or 3 × 3", false),
            (&[&["1"], OR, &["Esc"]], "Zurück zu einer Seite", "Back to a single page", false),
        ],
    },
    Group {
        color: 0x3ddc84,
        title: ("Markieren und Kopieren", "Select and copy"),
        rows: &[
            (&[&["Strg", "C"]], "Markierung kopieren, sonst Bild oder Seite", "Copy the selection, otherwise image or page", false),
            (&[&["Strg", "A"]], "Alles markieren", "Select all", false),
            (&[&["Strg", "Umschalt", "C"]], "Dateipfad kopieren", "Copy file path", false),
            (&[&["Strg", "Umschalt", "T"]], "Text erkennen und kopieren", "Recognize and copy text", false),
            (&[&["Strg", "F"], &["F3"]], "Suchen / nächster Treffer", "Find / next match", false),
            (&[&["Esc"]], "Markierung aufheben", "Clear the selection", false),
        ],
    },
    Group {
        color: 0xf266c8,
        title: ("Datei und Weitergeben", "File and sharing"),
        rows: &[
            (&[&["Enter"]], "Im Standardprogramm öffnen", "Open in default app", false),
            (&[&["Umschalt", "Enter"]], "Öffnen in anderer App", "Open in another app", false),
            (&[&["Alt", "Enter"]], "Eigenschaften", "Properties", false),
            (&[&["E"]], "Im Explorer anzeigen", "Show in Explorer", false),
            (&[&["Q"]], "Kalenderdatei: Termin als QR-Code", "Calendar file: event as QR code", true),
            (&[&["B"]], "Bearbeiten: Datei umbenennen", "Edit: rename the file", true),
            (&[&["Entf"]], "Löschen (in den Papierkorb)", "Delete (to the Recycle Bin)", false),
            (&[&["Umschalt", "1 … 9"]], "Zielordner für die Ziffer festlegen", "Set the target folder for the digit", false),
            (&[&["Alt", "1 … 9"]], "In den Zielordner verschieben", "Move to the target folder", false),
            (&[&["Strg", "V"]], "Aus Zwischenablage öffnen", "Open from clipboard", false),
            (&[&["Strg", "S"]], "winmail.dat: alle Anhänge speichern", "winmail.dat: save all attachments", false),
        ],
    },
    Group {
        color: 0x9a86ff,
        title: ("Fenster, Hilfe, Updates", "Window, help, updates"),
        rows: &[
            (&[&["Strg", "N"]], "Neues Fenster", "New window", false),
            (&[&["Strg", "O"]], "Datei öffnen", "Open file", false),
            (&[&["Strg", "D"]], "Als Standard-App festlegen", "Set as default app", false),
            (&[&["F1"]], "Hilfe ein- und ausblenden", "Show or hide the help", false),
            (&[&["Strg", "TAB"]], "In der Hilfe: Reiter wechseln", "In the help: switch tabs", false),
            (&[&["TAB"], &["Enter"]], "Im Startfenster: Knopf wählen, auslösen", "In the start window: select, press button", false),
            (&[&["Strg", "U"]], "Nach Updates suchen", "Check for updates", false),
            (&[&["Esc"]], "Zweimal: beenden (die Stelle wird gespeichert)", "Twice: exit (the position is saved)", false),
        ],
    },
];

pub const MOUSE: &[Group] = &[
    Group {
        color: 0x22c3e6,
        title: ("Maus", "Mouse"),
        rows: &[
            (&[&["Mausrad"]], "In der Datei blättern", "Scroll within the file", false),
            (&[&["Strg", "Mausrad"]], "Zoomen", "Zoom", false),
            (&[&["Mittlere Taste ziehen"]], "Verschieben", "Pan", false),
            (&[&["Doppelklick"]], "Im Standardprogramm öffnen", "Open in default app", false),
            (&[&["Rechtsklick"]], "Menü", "Menu", false),
            (&[&["Alt", "Ziehen"]], "Datei hinausziehen (Explorer, Mail, Upload)", "Drag the file out (Explorer, mail, upload)", false),
            (&[&["Titelleistensymbol ziehen"]], "Datei hinausziehen", "Drag the file out", false),
        ],
    },
    Group {
        color: 0xffd23f,
        title: ("Touchpad und Touch", "Touchpad and touch"),
        rows: &[
            (&[&["Wischen"]], "Vorige / nächste Datei", "Previous / next file", false),
            (&[&["Zwei Finger"]], "In der Datei blättern", "Scroll within the file", false),
            (&[&["Spreizen"]], "Zoomen", "Zoom", false),
        ],
    },
    Group {
        color: 0xff9a3c,
        title: ("3D-Modelle", "3D models"),
        rows: &[
            (&[&["Ziehen"]], "Drehen und kippen", "Rotate and tilt", false),
            (&[&["Mausrad"]], "Zoomen", "Zoom", false),
            (&[&["Doppelklick"]], "Im Standardprogramm öffnen", "Open in default app", false),
        ],
    },
    Group {
        color: 0x3ddc84,
        title: ("Markieren", "Select"),
        rows: &[
            (&[&["Ziehen"]], "Text markieren, in Bildern einen Rahmen", "Select text, in images draw a frame", false),
            (&[&["Doppelklick"]], "Wort markieren", "Select a word", false),
            (&[&["Dreifachklick"]], "Absatz markieren", "Select a paragraph", false),
            (&[&["Strg", "Ziehen"]], "Rahmen auch über Text", "Draw a frame over text", false),
            (&[&["Umschalt", "Klick"]], "Markierung erweitern", "Extend the selection", false),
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
pub const RENAME: &str = "B";
pub const EVENT_QR: &str = "Q";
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
    RENAME,
    EVENT_QR,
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

    /// Jede Kappe mit einem deutschen Wort hat eine englische Beschriftung.
    #[test]
    fn caps_translated() {
        for k in KEYS.iter().chain(MOUSE).flat_map(|g| g.rows).flat_map(|r| r.0).flat_map(|c| c.iter()) {
            let same = k.chars().filter(|c| c.is_alphabetic()).count() < 3 || matches!(*k, "Alt" | "Esc" | "Enter" | "TAB" | "Cursor" | "F11");
            assert!(same || cap_en(k) != *k, "Kappe {k} ohne Englisch");
        }
    }

    #[test]
    fn menu_keys_in_help() {
        let help: Vec<Vec<&str>> = KEYS.iter().flat_map(|g| g.rows.iter()).flat_map(|r| r.0.iter()).map(|c| c.to_vec()).collect();
        for k in MENU {
            let caps: Vec<&str> = if *k == "+" { vec!["+"] } else { k.split('+').collect() };
            assert!(help.contains(&caps), "Kürzel {k} aus dem Menü fehlt in der Hilfe");
        }
    }
}
