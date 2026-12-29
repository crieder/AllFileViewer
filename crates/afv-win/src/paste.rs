//! Strg+V: Inhalt der Zwischenablage anzeigen. Dateien öffnen sich direkt; ein Bild (PNG, sonst DIB)
//! oder Text wird als Datei in einen Temp-Ordner dieser Sitzung geschrieben und dort geöffnet, damit
//! Speichern, Verschieben, Ziehen und Kopieren wie bei jeder Datei gehen. Beim Beenden gelöscht.

use afv_core::lang::t;
use afv_core::tr;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::w;

fn temp_root() -> PathBuf {
    // Fester Name: nach einem Wechsel der Sprache muss das Aufräumen denselben Ordner finden.
    std::env::temp_dir().join(format!("{}-zwischenablage-{}", afv_core::product_file!(), std::process::id()))
}

/// Aus der Zwischenablage geschrieben (wird beim Beenden gelöscht)?
pub fn is_temp(p: &std::path::Path) -> bool {
    p.starts_with(temp_root())
}

/// Temporäre Dateien dieser Sitzung löschen (beim Beenden).
pub fn cleanup() {
    let _ = std::fs::remove_dir_all(temp_root());
}

fn png_format() -> u32 {
    static PNG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PNG.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("PNG")) })
}

/// Nur Text aus der Zwischenablage (Suchfeld).
pub fn text() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let t = global_bytes(CF_UNICODETEXT.0 as u32).map(|b| utf16(&b));
        let _ = CloseClipboard();
        t
    }
}

fn utf16(b: &[u8]) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&u)
}

/// Liegt etwas Anzeigbares in der Zwischenablage? (Billig, ohne sie zu öffnen.)
pub fn available() -> bool {
    [CF_HDROP.0 as u32, png_format(), CF_DIB.0 as u32, CF_UNICODETEXT.0 as u32]
        .into_iter()
        .any(|f| unsafe { IsClipboardFormatAvailable(f).is_ok() })
}

/// Inhalt der Zwischenablage als Datei: vorhandene Datei oder neu geschriebene Temp-Datei.
pub fn take() -> Result<PathBuf, String> {
    unsafe {
        OpenClipboard(None).map_err(|_| t("Die Zwischenablage ist gerade belegt.", "The clipboard is in use at the moment.").to_string())?;
        let r = read();
        let _ = CloseClipboard();
        let (ext, data) = match r? {
            Content::File(p) => return Ok(p),
            Content::Bytes(ext, data) => (ext, data),
        };
        let data = if ext == "bmp" { dib_to_png(&data)? } else { data };
        let ext = if ext == "bmp" { "png" } else { ext };
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = temp_root();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let n = N.fetch_add(1, Ordering::Relaxed) + 1;
        let name = if n == 1 { tr!("Zwischenablage.{ext}", "Clipboard.{ext}") } else { tr!("Zwischenablage {n}.{ext}", "Clipboard {n}.{ext}") };
        let p = dir.join(name);
        std::fs::write(&p, data).map_err(|e| e.to_string())?;
        Ok(p)
    }
}

enum Content {
    File(PathBuf),
    Bytes(&'static str, Vec<u8>),
}

/// Bei geöffneter Zwischenablage: Datei vor Text vor PNG vor DIB. Text vor Bild, weil Excel und Word
/// kopierte Zellen bzw. Absätze auch als Bild ablegen; reine Bilder (Snipping Tool, Browser) haben keinen Text.
unsafe fn read() -> Result<Content, String> {
    unsafe {
        if let Ok(h) = GetClipboardData(CF_HDROP.0 as u32) {
            let drop = HDROP(h.0);
            let mut buf = vec![0u16; DragQueryFileW(drop, 0, None) as usize + 1];
            let n = DragQueryFileW(drop, 0, Some(&mut buf)) as usize;
            if n > 0 {
                return Ok(Content::File(PathBuf::from(OsString::from_wide(&buf[..n]))));
            }
        }
        if let Some(text) = global_bytes(CF_UNICODETEXT.0 as u32).map(|b| utf16(&b)).filter(|t| !t.trim().is_empty()) {
            return Ok(Content::Bytes("txt", text.into_bytes()));
        }
        if let Some(png) = global_bytes(png_format()) {
            return Ok(Content::Bytes("png", png));
        }
        if let Some(dib) = global_bytes(CF_DIB.0 as u32) {
            return Ok(Content::Bytes("bmp", dib));
        }
        Err(t("In der Zwischenablage liegt nichts, was AllroundFileViewer anzeigen kann.", "The clipboard contains nothing AllroundFileViewer can display.").into())
    }
}

unsafe fn global_bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let h: HANDLE = GetClipboardData(format).ok()?;
        let g = HGLOBAL(h.0);
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(p, GlobalSize(g)).to_vec();
        let _ = GlobalUnlock(g);
        Some(data)
    }
}

/// DIB (BITMAPINFOHEADER + Daten) über WIC als PNG; der BMP-Dateikopf wird vorangestellt.
fn dib_to_png(dib: &[u8]) -> Result<Vec<u8>, String> {
    let err = crate::icons::err;
    if dib.len() < 40 {
        return Err(t("Bild in der Zwischenablage unvollständig", "Incomplete image in the clipboard").into());
    }
    let u32_at = |o: usize| u32::from_le_bytes([dib[o], dib[o + 1], dib[o + 2], dib[o + 3]]);
    let (hdr, bits, compression, used) = (u32_at(0), u16::from_le_bytes([dib[14], dib[15]]), u32_at(16), u32_at(32));
    // BI_BITFIELDS mit kleinem Kopf: drei Masken folgen; Palette bis 8 bpp.
    let masks = if compression == 3 && hdr == 40 { 12 } else { 0 };
    let colors = if bits <= 8 { if used == 0 { 1u32 << bits } else { used } } else { used };
    let off = 14 + hdr + masks + colors * 4;
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&off.to_le_bytes());
    bmp.extend_from_slice(dib);
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        let src = wic.CreateStream().map_err(err)?;
        src.InitializeFromMemory(&bmp).map_err(err)?;
        let dec = wic.CreateDecoderFromStream(&src, std::ptr::null(), WICDecodeMetadataCacheOnDemand).map_err(err)?;
        let frame = dec.GetFrame(0).map_err(err)?;
        crate::icons::png_bytes(&wic, &frame)
    }
}
