//! Welche Dateien der Viewer anzeigt, erkannt an der Endung.

use crate::lang::t;
use crate::tr;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Rasterbild, dekodiert vom Betriebssystem (WIC unter Windows).
    Image,
    Pdf,
    Svg,
    /// JPEG XL (eigener Decoder).
    Jxl,
    /// Text und Quellcode mit Syntaxfarben; JSON/XML eingerückt.
    Text,
    Markdown,
    /// ZIP/CBZ: Bilder darin als Seiten, sonst die Liste der Einträge.
    Archive,
    /// Office, E-Mail u. a.: Windows-Vorschauhandler (wie im Explorer-Vorschaufenster).
    Preview,
    /// winmail.dat (TNEF): als MHT über den Windows-Vorschauhandler, Anhänge in einer Leiste.
    Mail,
    /// Video: erstes Bild (Media Foundation).
    Video,
    /// Audio: Wellenform (Media Foundation).
    Audio,
    /// 3D-Modell (STL, 3MF, OBJ), mit der Maus drehbar.
    Model,
    /// CAD: DWG und DXF gezeichnet, sonst (SKP, F3D, DWF) das eingebettete Vorschaubild.
    Cad,
}

impl Kind {
    /// Seitenweise Dokumente (alles außer WIC-Bildern) laufen über den Dokument-Thread.
    pub fn is_paged(self) -> bool {
        !matches!(self, Kind::Image | Kind::Preview | Kind::Mail | Kind::Model)
    }

    /// Vektorinhalte werden beim Zoomen neu und scharf gerendert, auch über 100 %.
    pub fn is_vector(self) -> bool {
        matches!(self, Kind::Pdf | Kind::Svg | Kind::Text | Kind::Markdown | Kind::Audio | Kind::Cad)
    }

    /// Eingepasst auch über 100 % vergrößern: Vektoren und (kleine) Bilder füllen das Fenster.
    pub fn upscales(self) -> bool {
        self.is_vector() || matches!(self, Kind::Image | Kind::Jxl | Kind::Archive | Kind::Video)
    }
}

/// Typgruppe: Farbe des Dateisymbols und „gleicher Typ“ in der Mehrfachansicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Photo,
    Vector,
    Pdf,
    Text,
    Markdown,
    Archive,
    Office,
    Video,
    Audio,
    Model,
}

impl Kind {
    pub fn group(self) -> Group {
        match self {
            Kind::Image | Kind::Jxl => Group::Photo,
            Kind::Svg => Group::Vector,
            Kind::Pdf => Group::Pdf,
            Kind::Text => Group::Text,
            Kind::Markdown => Group::Markdown,
            Kind::Archive => Group::Archive,
            Kind::Preview | Kind::Mail => Group::Office,
            Kind::Video => Group::Video,
            Kind::Audio => Group::Audio,
            Kind::Model | Kind::Cad => Group::Model,
        }
    }

    /// Mehrfachansicht (Tasten 1–9): Seiten bzw. Dateien nebeneinander. Nicht für Medien,
    /// 3D-Modelle und Vorschauhandler (die zeichnen selbst).
    pub fn can_grid(self) -> bool {
        !matches!(self, Kind::Preview | Kind::Mail | Kind::Model | Kind::Video | Kind::Audio)
    }
}

const IMAGE_EXT: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "tif", "tiff", "ico", "webp",
    "heic", "heif", "hif", "avif", "jxr", "wdp", "hdp", "dds",
    // RAW (Raw Image Extension)
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "srw",
    "pef", "erf", "kdc", "mrw", "3fr", "iiq", "x3f",
];

/// Text und Quellcode. Die Syntaxfarben wählt syntect anhand der Endung.
const TEXT_EXT: &[&str] = &[
    "txt", "log", "text", "csv", "tsv", "ini", "cfg", "conf", "properties", "env",
    "json", "jsonc", "geojson", "xml", "xsd", "xsl", "xslt", "plist", "csproj", "props", "targets",
    "yaml", "yml", "toml", "lock",
    "rs", "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "cs", "java", "kt", "kts", "go", "py", "pyw", "rb",
    "php", "pl", "pm", "lua", "swift", "m", "mm", "scala", "groovy", "gradle", "dart", "r", "jl",
    "js", "mjs", "cjs", "jsx", "ts", "tsx", "html", "htm", "xhtml", "css", "scss", "sass", "less",
    "sql", "sh", "bash", "zsh", "ps1", "psm1", "psd1", "bat", "cmd", "vb", "vbs", "fs", "fsx",
    "hs", "ml", "clj", "erl", "ex", "exs", "elm", "d", "pas", "asm", "s", "tex", "bib",
    "diff", "patch", "makefile", "mk", "cmake", "dockerfile", "gitignore", "gitattributes", "editorconfig",
    "rst", "adoc", "srt", "vtt", "reg", "nfo", "ics", "ical", "ifb",
];

/// Endungen je Art; die erste passende Liste gilt.
static KINDS: [(Kind, &[&str]); 13] = [
    (Kind::Pdf, &["pdf"]),
    (Kind::Svg, &["svg", "svgz"]),
    (Kind::Jxl, &["jxl"]),
    (Kind::Markdown, &["md", "markdown", "mdown", "mkd"]),
    (Kind::Archive, &["zip", "cbz"]),
    (Kind::Image, IMAGE_EXT),
    (Kind::Text, TEXT_EXT),
    (Kind::Preview, PREVIEW_EXT),
    (Kind::Video, &["mp4", "m4v", "mov", "mkv", "avi", "wmv", "webm", "mpg", "mpeg", "m2ts", "mts", "3gp", "3g2", "asf"]),
    (Kind::Audio, &["mp3", "wav", "flac", "m4a", "aac", "wma", "ogg", "opus", "aiff", "aif", "amr"]),
    (Kind::Model, &["stl", "3mf", "obj", "stp", "step", "ifc"]),
    (Kind::Cad, &["dwg", "dxf", "skp", "f3d", "f3z", "dwf", "dwfx"]),
    (Kind::Mail, &["dat"]),
];

pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    KINDS.iter().find(|(_, list)| list.contains(&ext.as_str())).map(|(k, _)| *k)
}

/// Wie `kind_of`, aber nach Inhalt, wo die Endung nicht reicht: .dat ist nur mit TNEF-Signatur
/// eine Mail; mit `any_name` auch Dateien mit anderer oder ohne Endung (ausdrücklich geöffnet).
pub fn detect(path: &Path, any_name: bool) -> Option<Kind> {
    let tnef = || {
        let mut head = [0u8; 4];
        std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && crate::tnef::is_tnef(&head)
    };
    match kind_of(path) {
        Some(Kind::Mail) => tnef().then_some(Kind::Mail),
        None if any_name && tnef() => Some(Kind::Mail),
        k => k,
    }
}

/// Über Vorschauhandler (Office, Outlook, Windows). Fehlt der Handler, erscheint ein Hinweis.
const PREVIEW_EXT: &[&str] = &[
    "docx", "docm", "doc", "dotx", "rtf", "odt", "xlsx", "xlsm", "xlsb", "xls", "ods", "pptx", "pptm", "ppt",
    "ppsx", "odp", "vsdx", "vsd", "pub", "eml", "msg", "oft", "vcf",
];

/// Alle Endungen, die der Viewer öffnet (für die Registrierung als Kandidat).
pub fn all_extensions() -> impl Iterator<Item = &'static str> {
    KINDS.iter().flat_map(|(_, list)| list.iter().copied())
}

/// Bildendungen innerhalb von Archiven (CBZ).
pub fn is_archive_image(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "jxl")
}

/// Dateigröße lesbar, mit Dezimalkomma.
pub fn human_size(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1024 {
        return tr!("{n} Bytes", "{n} bytes");
    }
    let mut v = n as f64 / 1024.0;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    crate::lang::decimal(format!("{v:.1} {}", UNITS[u]))
}

/// Hinweis auf eine fehlende Codec-Erweiterung, passend zur Endung.
pub fn codec_hint(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "heic" | "heif" | "hif" => t("Benötigt „HEIF-Bilderweiterungen“ und „HEVC-Videoerweiterungen“ aus dem Microsoft Store.", "Requires “HEIF Image Extensions” and “HEVC Video Extensions” from the Microsoft Store."),
        "avif" => t("Benötigt „AV1 Video Extension“ aus dem Microsoft Store.", "Requires “AV1 Video Extension” from the Microsoft Store."),
        "webm" => t("Benötigt „VP9-Videoerweiterungen“ aus dem Microsoft Store.", "Requires “VP9 Video Extensions” from the Microsoft Store."),
        "ogg" | "opus" => t("Benötigt „Web Media Extensions“ aus dem Microsoft Store.", "Requires “Web Media Extensions” from the Microsoft Store."),
        "dng" | "cr2" | "cr3" | "crw" | "nef" | "nrw" | "arw" | "srf" | "sr2" | "orf" | "rw2"
        | "raf" | "srw" | "pef" | "erf" | "kdc" | "mrw" | "3fr" | "iiq" | "x3f" => {
            t("Benötigt „Raw Image Extension“ aus dem Microsoft Store.", "Requires “Raw Image Extension” from the Microsoft Store.")
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kinds() {
        assert_eq!(kind_of(Path::new("a/B.PDF")), Some(Kind::Pdf));
        assert_eq!(kind_of(Path::new("x.JPG")), Some(Kind::Image));
        assert_eq!(kind_of(Path::new("x.txt")), Some(Kind::Text));
        assert_eq!(kind_of(Path::new("Plan.DWG")), Some(Kind::Cad));
        assert_eq!(kind_of(Path::new("a.dwfx")), Some(Kind::Cad));
        assert_eq!(kind_of(Path::new("x.json")), Some(Kind::Text));
        assert_eq!(kind_of(Path::new("x.md")), Some(Kind::Markdown));
        assert_eq!(kind_of(Path::new("x.cbz")), Some(Kind::Archive));
        assert_eq!(kind_of(Path::new("x.svg")), Some(Kind::Svg));
        assert_eq!(kind_of(Path::new("x.jxl")), Some(Kind::Jxl));
        assert_eq!(kind_of(Path::new("x.exe")), None);
        assert_eq!(kind_of(Path::new("Brief.DOCX")), Some(Kind::Preview));
        assert_eq!(kind_of(Path::new("mail.eml")), Some(Kind::Preview));
        assert_eq!(kind_of(Path::new("Termin.ics")), Some(Kind::Text));
        assert_eq!(kind_of(Path::new("router.cfg")), Some(Kind::Text));
        assert_eq!(kind_of(Path::new("Film.MP4")), Some(Kind::Video));
        assert_eq!(kind_of(Path::new("lied.flac")), Some(Kind::Audio));
        assert_eq!(kind_of(Path::new("teil.3mf")), Some(Kind::Model));
        // .ts bleibt TypeScript (MPEG-TS-Videos heißen meist .m2ts/.mts).
        assert_eq!(kind_of(Path::new("app.ts")), Some(Kind::Text));
        assert_eq!(kind_of(Path::new("noext")), None);
        assert_eq!(kind_of(Path::new("winmail.dat")), Some(Kind::Mail));
        // Jede registrierte Endung wird auch erkannt.
        assert!(all_extensions().all(|e| kind_of(Path::new(&format!("a.{e}"))).is_some()));
        assert_eq!(Kind::Jxl.group(), Kind::Image.group());
        assert!(!Kind::Video.can_grid());
        assert!(is_archive_image("Kapitel 1/003.JPG"));
        assert!(!is_archive_image("info.txt"));
    }
}
