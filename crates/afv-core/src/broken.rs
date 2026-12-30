//! Defekte Programmeinträge in Windows: die Regeln, ohne Zugriff auf die Registry (den hat `cleanup` in afv-win).
//! Im Zweifel gilt ein Eintrag als in Ordnung, denn entfernt wird nur, was sicher nicht funktionieren kann.

/// Was ein Aufruf (`shell\open\command`) über den Eintrag sagt.
#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    /// Kein Programm genannt, nur die Datei selbst (`"%1"`): sicher defekt.
    Empty,
    /// Vollständiger Pfad in Anführungszeichen: defekt, wenn die Datei sicher fehlt.
    File(String),
    /// Alles andere bleibt unangetastet.
    Fine,
}

pub fn judge(command: &str) -> Call {
    let c = command.trim();
    if c.is_empty() || ["\"%1\"", "%1", "\"%l\"", "%l"].contains(&c.to_ascii_lowercase().as_str()) {
        return Call::Empty;
    }
    // Ohne Anführungszeichen probiert Windows mehrere Trennstellen, Namen ohne Pfad sucht es selbst, und
    // Variablen können bei einem anderen Benutzer woanders hinzeigen: nicht beurteilen.
    let Some((path, _)) = c.strip_prefix('"').and_then(|r| r.split_once('"')) else { return Call::Fine };
    let b = path.as_bytes();
    let full = b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    if full && !path.contains(['%', '/']) && path.to_ascii_lowercase().ends_with(".exe") {
        Call::File(path.into())
    } else {
        Call::Fine
    }
}

/// Endung mit Punkt, die der Viewer öffnet. Nur solche fasst das Bereinigen an.
pub fn valid_ext(ext: &str) -> bool {
    ext.strip_prefix('.').is_some_and(|e| crate::formats::all_extensions().any(|x| x == e))
}

/// Kennungen, ohne die Windows selbst nicht mehr funktioniert.
const BLOCKED: [&str; 14] = [
    "exefile", "batfile", "cmdfile", "comfile", "piffile", "scrfile", "lnkfile", "Folder", "Directory", "Drive", "*", "CLSID",
    "Applications", "SystemFileAssociations",
];

/// Kennung (ProgID), die nur einen Schlüssel direkt unter `Classes` nennen kann.
pub fn valid_progid(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= 200
        && !id.starts_with('.')
        && id.trim() == id
        && !id.chars().any(|c| c.is_control() || matches!(c, '\\' | '/' | '"'))
        && !BLOCKED.iter().any(|b| b.eq_ignore_ascii_case(id))
}

/// Nummer einer Sicherung: `JJJJMMTT-hhmmss`, bei Bedarf mit angehängter Zahl.
pub fn valid_backup(id: &str) -> bool {
    matches!(id.len(), 15 | 17 | 18) && id.char_indices().all(|(i, c)| if i == 8 || i == 15 { c == '-' } else { c.is_ascii_digit() })
}

/// Programm hinter einer Kennung, wenn sonst kein Name bekannt ist: `QuickTime.bmp` → `QuickTime`.
pub fn vendor(id: &str) -> &str {
    id.split('.').next().unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_calls_without_a_program_are_empty() {
        for c in ["", "  ", " \"%1\"", "%1", "\"%L\"", "%l"] {
            assert_eq!(judge(c), Call::Empty, "{c}");
        }
        for c in ["\"%1\" %*", "\"%1\" /S", "notepad.exe %1", r"C:\Program Files\App\app.exe %1", r#""%LOCALAPPDATA%\a.exe" "%1""#,
            r#""%ProgramFiles%\a.exe" "%1""#, r#""\\server\x\a.exe" "%1""#, r#""app.exe" "%1""#, r#""C:\x\app" "%1""#, r#""C:\x\app.exe"#]
        {
            assert_eq!(judge(c), Call::Fine, "{c}");
        }
        assert_eq!(judge(r#""C:\Program Files\App\App.EXE" "%1""#), Call::File(r"C:\Program Files\App\App.EXE".into()));
    }

    #[test]
    fn system_entries_and_paths_are_refused() {
        for id in ["", "exefile", "EXEFILE", "*", "Applications", r"a\b", "a/b", ".png", "a\"b", "a\nb", " a", "a "] {
            assert!(!valid_progid(id), "{id}");
        }
        assert!(!valid_progid(&"x".repeat(201)));
        assert!(valid_progid("QuickTime.bmp") && valid_progid("Foo Bar.1"));
        assert!(valid_ext(".png") && !valid_ext("png") && !valid_ext(".exe") && !valid_ext("..png") && !valid_ext(r".png\x"));
        assert!(valid_backup("20261229-235959") && valid_backup("20261229-235959-2"));
        assert!(!valid_backup("20261229-2359") && !valid_backup(r"20261229-235959\x") && !valid_backup("20261229-235959-"));
    }
}
