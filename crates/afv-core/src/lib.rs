//! Plattformneutraler Kern von AllFileViewer: Zustand, Layout, Formate, PDFium, Text, SVG, JPEG XL, ZIP,
//! 3D-Modelle (STL, 3MF), Audio-Wellenform, winmail.dat (TNEF).

/// Produktname, an einer Stelle.
/// Fenstertitel, Fensterklasse, Registry-Schlüssel, Datenordner und Update-Adresse leiten sich davon ab.
/// Als Makro, damit `concat!` daraus feste Zeichenketten bilden kann.
#[macro_export]
macro_rules! product_name {
    () => {
        "AllFileViewer"
    };
}

/// Dateiname ohne Endung, klein geschrieben; muss zu `[[bin]] name` in afv-win/Cargo.toml passen
/// (die Release-Pipeline prüft das).
#[macro_export]
macro_rules! product_file {
    () => {
        "allfileviewer"
    };
}

pub const PRODUCT_NAME: &str = product_name!();
pub const EXE_NAME: &str = concat!(product_file!(), ".exe");
/// Version aus Cargo.toml (Release-Tag `v<version>`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod update;

pub mod archive;
pub mod cad;
pub mod formats;
pub mod grid;
pub mod jxl;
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
