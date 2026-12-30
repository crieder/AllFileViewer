//! Plattformneutraler Kern von AllroundFileViewer: Zustand, Layout, Formate, PDFium, Text, SVG, JPEG XL, ZIP,
//! 3D-Modelle (STL, 3MF), Audio-Wellenform, winmail.dat (TNEF).

/// Produktname, an einer Stelle.
/// Fenstertitel, Fensterklasse, Registry-Schlüssel, Datenordner und Update-Adresse leiten sich davon ab.
/// Als Makro, damit `concat!` daraus feste Zeichenketten bilden kann.
#[macro_export]
macro_rules! product_name {
    () => {
        "AllroundFileViewer"
    };
}

/// Dateiname ohne Endung, klein geschrieben; muss zu `[[bin]] name` in afv-win/Cargo.toml passen
/// (die Release-Pipeline prüft das).
#[macro_export]
macro_rules! product_file {
    () => {
        "allroundfileviewer"
    };
}

pub const PRODUCT_NAME: &str = product_name!();
pub const EXE_NAME: &str = concat!(product_file!(), ".exe");
/// Version aus Cargo.toml (Release-Tag `v<version>`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Programmordner der Installation: `%LOCALAPPDATA%\Programs\<Produkt>` (Viewer und Setup).
pub fn install_dir() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_default().join("Programs").join(PRODUCT_NAME)
}

/// Bis 1.9.4 hieß das Programm so. Installationen unter diesem Namen übernimmt das Setup.
pub const OLD_NAME: &str = "AllFileViewer";
pub const OLD_FILE: &str = "allfileviewer";

/// Programmordner bis 1.9.4.
pub fn old_install_dir() -> std::path::PathBuf {
    install_dir().with_file_name(OLD_NAME)
}

/// Fehlertext einer fehlgeschlagenen Installation (`--install` schreibt, Setup und Startfenster lesen).
pub fn setup_error_file() -> std::path::PathBuf {
    std::env::temp_dir().join("afv-setup-fehler.txt")
}

/// Fehlertext der letzten Installation, danach gelöscht.
pub fn take_setup_error() -> Option<String> {
    let f = setup_error_file();
    let text = std::fs::read_to_string(&f).ok()?;
    let _ = std::fs::remove_file(f);
    Some(text)
}

pub mod update;
pub mod usage;

pub mod archive;
pub mod broken;
pub mod cad;
pub mod export;
pub mod formats;
pub mod grid;
pub mod eventqr;
pub mod ics;
pub mod imgmeta;
pub mod jxl;
pub mod keys;
pub mod lang;
pub mod mesh;
#[cfg(feature = "ifc")]
mod mesh_ifc;
#[cfg(feature = "step")]
mod mesh_step;
pub mod pdf;
pub mod select;
pub mod rtf;
pub mod state;
pub mod svg;
pub mod text;
pub mod thumb;
pub mod tnef;
pub mod view;
pub mod wave;
