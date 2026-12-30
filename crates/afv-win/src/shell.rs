//! Windows-Shell: Ordnerliste in Explorer-Reihenfolge, Datei-Öffnen-Dialog, Ablageort.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use afv_core::formats::detect;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH, StrCmpLogicalW};
use windows::core::{PCWSTR, w};

/// Ordner für Zustand und Einstellungen.
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(afv_core::PRODUCT_NAME)
}

/// Ordner der Exe (dort liegt `pdfium.dll`).
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

/// Endung in Kleinbuchstaben, ohne Punkt.
pub fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Dateiname zum Anzeigen.
pub fn name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Festes Laufwerk, kein Netz- oder Wechsellaufwerk? `root` = `C:\\`
pub fn is_fixed(root: &str) -> bool {
    const DRIVE_FIXED: u32 = 3;
    unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&windows::core::HSTRING::from(root)) == DRIVE_FIXED }
}

/// Anzeigbare Dateien im Ordner von `file`, sortiert wie im Explorer: Ist der Ordner in einem
/// Explorer-Fenster offen, gilt dessen Reihenfolge, sonst Explorer-Namenssortierung. Versteckte und
/// Systemdateien bleiben weg. Dazu die Größen aus der Ordnerliste (fürs Vorladen). Läuft im Hintergrund.
pub fn folder_files(file: &Path) -> (Vec<PathBuf>, std::collections::HashMap<PathBuf, u64>) {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
    let Some(dir) = file.parent() else { return (vec![file.to_path_buf()], Default::default()) };
    let Ok(rd) = std::fs::read_dir(dir) else { return (vec![file.to_path_buf()], Default::default()) };
    let mut sizes = std::collections::HashMap::new();
    let mut items: Vec<(Vec<u16>, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| detect(&e.path(), false).is_some())
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file() && m.file_attributes() & HIDDEN_OR_SYSTEM == 0)?;
            sizes.insert(e.path(), m.len());
            Some((e.file_name().encode_wide().chain(Some(0)).collect(), e.path()))
        })
        .collect();
    items.sort_by(|a, b| unsafe { StrCmpLogicalW(PCWSTR(a.0.as_ptr()), PCWSTR(b.0.as_ptr())) }.cmp(&0));
    let mut files: Vec<PathBuf> = items.into_iter().map(|(_, p)| p).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    if let Some(order) = crate::explorer::view_order(dir) {
        let key = |p: &Path| p.as_os_str().to_ascii_lowercase();
        let known: std::collections::HashSet<_> = files.iter().map(|p| key(p)).collect();
        let mut ordered: Vec<PathBuf> = order.into_iter().filter(|p| known.contains(&key(p))).collect();
        let placed: std::collections::HashSet<_> = ordered.iter().map(|p| key(p)).collect();
        ordered.extend(files.into_iter().filter(|p| !placed.contains(&key(p))));
        files = ordered;
    }
    if file.exists() && !files.iter().any(|p| same_file(p, file)) {
        files.push(file.to_path_buf());
    }
    (files, sizes)
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    let (a, b) = (a.as_os_str(), b.as_os_str());
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    if a.is_ascii() && b.is_ascii() {
        return false;
    }
    // Umlaute u. a. („über.jpg“ / „Über.jpg“): ohne Groß/Klein wie das Dateisystem
    match (a.to_str(), b.to_str()) {
        (Some(x), Some(y)) => x.chars().flat_map(char::to_lowercase).eq(y.chars().flat_map(char::to_lowercase)),
        _ => false,
    }
}

#[cfg(test)]
mod same_file_tests {
    use super::same_file;
    use std::path::Path;

    #[test]
    fn case_insensitive_with_umlauts() {
        assert!(same_file(Path::new(r"C:\Bilder\über.jpg"), Path::new(r"c:\bilder\Über.JPG")));
        assert!(same_file(Path::new(r"C:\a.txt"), Path::new(r"c:\A.TXT")));
        assert!(!same_file(Path::new(r"C:\über.jpg"), Path::new(r"C:\uber.jpg")));
        assert!(!same_file(Path::new(r"C:\a.txt"), Path::new(r"C:\b.txt")));
    }
}

/// Datei-Öffnen-Dialog (Strg+O und Startfenster), gefiltert auf alle anzeigbaren Dateien.
pub fn pick_file() -> Option<PathBuf> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let spec: String = afv_core::formats::all_extensions().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
        let spec = windows::core::HSTRING::from(spec);
        let all = windows::core::HSTRING::from(afv_core::lang::t("Alle anzeigbaren Dateien", "All supported files"));
        let any = windows::core::HSTRING::from(afv_core::lang::t("Alle Dateien", "All files"));
        let filters = [
            COMDLG_FILTERSPEC { pszName: PCWSTR(all.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: PCWSTR(any.as_ptr()), pszSpec: w!("*.*") },
        ];
        let _ = dlg.SetFileTypes(&filters);
        dlg.Show(None).ok()?;
        let item = dlg.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0 as *const _));
        Some(path)
    }
}
