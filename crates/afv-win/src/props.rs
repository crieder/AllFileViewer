//! Dateiinformationen: alle anzeigbaren Windows-Eigenschaften einer Datei (Eigenschaftensystem, wie
//! im Explorer unter „Details“) lesen und einzelne Werte ändern.
//!
//! Gelesen wird in einem eigenen Thread, erst wenn die Dateiinformationen offen sind: das Öffnen
//! einer Datei wird dadurch nicht langsamer.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromStringAsVector, PROPVARIANT, PropVariantClear};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemAlloc, CoTaskMemFree};
use windows::Win32::System::Variant::{VT_LPWSTR, VT_VECTOR};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::core::{HSTRING, Interface, PWSTR};

use crate::decode::{DocId, Output, Sink};

/// Eine Eigenschaft: Schlüssel, Name, angezeigter Wert, änderbar, mehrere Werte (mit „;“ getrennt).
#[derive(Clone)]
pub struct Prop {
    pub key: PROPERTYKEY,
    /// Kanonischer Name (z. B. „System.DateCreated“): die Dateiinformationen ordnen danach Aktionen zu.
    pub canon: String,
    pub name: String,
    pub value: String,
    pub writable: bool,
    pub multi: bool,
}

/// Im Hintergrund lesen; Ergebnis als `Output::Props`.
pub fn load(sink: Sink, doc: DocId, path: PathBuf) {
    let _ = std::thread::Builder::new().name("props".into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        sink.send(Output::Props { doc, props: read(&path) });
    });
}

fn take(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// Felder, die der Explorer unter „Details“ auch leer zum Ausfüllen anbietet (wenn die Datei sie speichern kann).
pub const EDITABLE: [&str; 9] = [
    "System.Title",
    "System.Subject",
    "System.Keywords",
    "System.Comment",
    "System.Author",
    "System.Copyright",
    "System.Photo.CameraManufacturer",
    "System.Photo.CameraModel",
    "System.Company",
];

/// Ohne Nutzen in den Dateiinformationen (Besitzer, Computer, Freigabe) oder doppelt (Breite und
/// Höhe stehen schon unter „Abmessungen“, der Typ oben, die vertikale Auflösung bei „Auflösung“).
const HIDDEN: [&str; 15] = [
    "System.FileExtension",
    "System.ItemType",
    "System.FileOwner",
    "System.ComputerName",
    "System.IsShared",
    "System.SharedWith",
    "System.SharingStatus",
    "System.Image.HorizontalSize",
    "System.Image.VerticalSize",
    "System.Image.Dimensions",
    "System.Image.VerticalResolution",
    "System.ItemTypeText",
    "System.PerceivedType",
    "System.ItemDate",
    "System.Kind",
];

fn read(path: &Path) -> Vec<Prop> {
    let mut out = Vec::new();
    // Schon oben in den Dateiinformationen (Datei, Ordner, Größe, Geändert): nicht doppelt.
    let shown: Vec<PROPERTYKEY> = ["System.ItemNameDisplay", "System.FileName", "System.ItemFolderNameDisplay", "System.ItemFolderPathDisplay", "System.ItemPathDisplay", "System.Size", "System.DateModified"]
        .iter()
        .filter_map(|n| {
            let mut k = PROPERTYKEY::default();
            unsafe { PSGetPropertyKeyFromName(&HSTRING::from(*n), &mut k) }.ok().map(|_| k)
        })
        .collect();
    let Ok(store) = (unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&HSTRING::from(path.as_os_str()), None, GPS_DEFAULT) }) else {
        return out;
    };
    // Angezeigte Zeiten der Datei: Windows liefert sie ohne eigene Angaben auch als „Inhalt erstellt“
    // und „Zuletzt gespeichert“, dann stehen sie nur einmal da.
    let shows = |key: &PROPERTYKEY| -> Option<String> {
        let mut v = unsafe { store.GetValue(key) }.ok()?;
        let s = unsafe { PSFormatForDisplayAlloc(key, &v, PDFF_DEFAULT) }.map(take).ok();
        unsafe {
            let _ = PropVariantClear(&mut v);
        }
        s
    };
    let times: Vec<String> = ["System.DateCreated", "System.DateModified"]
        .iter()
        .filter_map(|n| {
            let mut k = PROPERTYKEY::default();
            unsafe { PSGetPropertyKeyFromName(&HSTRING::from(*n), &mut k) }.ok().and_then(|_| shows(&k))
        })
        .collect();
    let n = unsafe { store.GetCount() }.unwrap_or(0);
    for i in 0..n {
        let mut key = PROPERTYKEY::default();
        if unsafe { store.GetAt(i, &mut key) }.is_err() || shown.contains(&key) {
            continue;
        }
        let Ok(desc) = describe(&key) else { continue };
        let flags = unsafe { desc.GetTypeFlags(PDTF_MASK_ALL) }.unwrap_or_default();
        if flags.0 & PDTF_ISVIEWABLE.0 == 0 {
            continue;
        }
        let canon = unsafe { desc.GetCanonicalName() }.map(take).unwrap_or_default();
        if HIDDEN.contains(&canon.as_str()) {
            continue;
        }
        let Some(value) = shows(&key) else { continue };
        if canon.starts_with("System.Document.Date") && times.contains(&value) {
            continue;
        }
        let name = title(&desc, &canon);
        if name.is_empty() || value.trim().is_empty() {
            continue;
        }
        let ty = unsafe { desc.GetPropertyType() }.unwrap_or(0);
        let text = ty & 0x0FFF == VT_LPWSTR.0;
        out.push(Prop {
            key,
            canon,
            name,
            value,
            writable: text && flags.0 & PDTF_ISINNATE.0 == 0,
            multi: ty & VT_VECTOR.0 != 0,
        });
    }
    // Lesespeicher zuerst schließen: sonst kann der Handler die Datei nicht zum Schreiben öffnen.
    drop(store);
    // Schreiben kann nur der Eigenschaftenhandler der Datei (nur geöffnet, nichts geändert). Kennt er
    // IPropertyStoreCapabilities, entscheidet er selbst; sonst seine eigenen Felder und die üblichen
    // Felder zum Ausfüllen. Ohne Handler (oder schreibgeschützt) lässt sich nichts ändern.
    let handler = unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&HSTRING::from(path.as_os_str()), None, GPS_READWRITE | GPS_HANDLERPROPERTIESONLY) }.ok();
    let caps = handler.as_ref().and_then(|h| h.cast::<IPropertyStoreCapabilities>().ok());
    let own: Vec<PROPERTYKEY> = handler
        .as_ref()
        .map(|h| {
            (0..unsafe { h.GetCount() }.unwrap_or(0))
                .filter_map(|i| {
                    let mut k = PROPERTYKEY::default();
                    unsafe { h.GetAt(i, &mut k) }.ok().map(|_| k)
                })
                .collect()
        })
        .unwrap_or_default();
    let editable: Vec<PROPERTYKEY> = EDITABLE
        .iter()
        .filter_map(|n| {
            let mut k = PROPERTYKEY::default();
            unsafe { PSGetPropertyKeyFromName(&HSTRING::from(*n), &mut k) }.ok().map(|_| k)
        })
        .collect();
    let can_write = |key: &PROPERTYKEY| match (&handler, &caps) {
        (None, _) => false,
        (_, Some(c)) => (unsafe { c.IsPropertyWritable(key) }) == S_OK,
        (Some(_), None) => own.contains(key) || editable.contains(key),
    };
    for p in out.iter_mut().filter(|p| p.writable) {
        p.writable = can_write(&p.key);
    }
    for &key in &editable {
        if out.iter().any(|p| p.key == key) || !can_write(&key) {
            continue;
        }
        let Ok(desc) = describe(&key) else { continue };
        let canon = unsafe { desc.GetCanonicalName() }.map(take).unwrap_or_default();
        let name = title(&desc, &canon);
        let ty = unsafe { desc.GetPropertyType() }.unwrap_or(0);
        if !name.is_empty() && ty & 0x0FFF == VT_LPWSTR.0 {
            out.push(Prop { key, canon, name, value: String::new(), writable: true, multi: ty & VT_VECTOR.0 != 0 });
        }
    }
    // Die Felder zum Ausfüllen stehen immer zusammen am Ende (wie im Explorer unter „Beschreibung“).
    out.sort_by_key(|p| editable.iter().position(|k| *k == p.key).map_or(0, |i| i + 1));
    out
}

/// Name des Felds. Windows nennt ihn in der eigenen Sprache; bei englischer Oberfläche auf einem
/// anderssprachigen Windows entsteht er deshalb aus dem festen Namen („System.Photo.FNumber“).
fn title(desc: &IPropertyDescription, canon: &str) -> String {
    if afv_core::lang::english() && crate::dialog::windows_language() != 0x09 && !canon.is_empty() {
        let (group, name) = canon.strip_prefix("System.").unwrap_or(canon).rsplit_once('.').unwrap_or(("", canon.rsplit('.').next().unwrap_or(canon)));
        // „Encoding bitrate“ gibt es bei Ton und Bild.
        return if matches!(group, "Audio" | "Video") { spaced(&format!("{group}{name}")) } else { spaced(name) };
    }
    unsafe { desc.GetDisplayName() }.map(take).unwrap_or_default()
}

/// „DateAcquired“ → „Date acquired“, „ISOSpeed“ → „ISO speed“.
fn spaced(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, &ch) in c.iter().enumerate() {
        let lower_next = c.get(i + 1).is_some_and(|n| n.is_lowercase());
        let start = i > 0 && ch.is_uppercase() && (c[i - 1].is_lowercase() || lower_next);
        if start {
            out.push(' ');
        }
        // Abkürzungen (ISO, GPS) bleiben groß.
        out.extend(if start && lower_next { ch.to_lowercase().collect::<Vec<_>>() } else { vec![ch] });
    }
    out
}

fn describe(key: &PROPERTYKEY) -> windows::core::Result<IPropertyDescription> {
    let mut ptr = std::ptr::null_mut();
    unsafe {
        PSGetPropertyDescription(key, &IPropertyDescription::IID, &mut ptr)?;
        Ok(IPropertyDescription::from_raw(ptr))
    }
}

/// Wert schreiben (Text; bei mehreren Werten mit „;“ getrennt). Fehlertext für die Statuszeile.
pub fn write(path: &Path, p: &Prop, text: &str) -> Result<(), String> {
    let err = |e: windows::core::Error| e.message();
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreFromParsingName(&HSTRING::from(path.as_os_str()), None, GPS_READWRITE).map_err(err)?;
        let mut v = if p.multi { InitPropVariantFromStringAsVector(&HSTRING::from(text)).map_err(err)? } else { lpwstr(text) };
        let res = PSCoerceToCanonicalValue(&p.key, &mut v).and_then(|_| store.SetValue(&p.key, &v)).and_then(|_| store.Commit());
        let _ = PropVariantClear(&mut v);
        res.map_err(err)
    }
}

/// PROPVARIANT mit einer Zeichenkette (Speicher von CoTaskMemAlloc, gibt PropVariantClear frei).
unsafe fn lpwstr(text: &str) -> PROPVARIANT {
    let w: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let mut v = PROPVARIANT::default();
    unsafe {
        let mem = CoTaskMemAlloc(w.len() * 2) as *mut u16;
        if mem.is_null() {
            return v;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), mem, w.len());
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = PWSTR(mem);
    }
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn spaced_names() {
        for (a, b) in [("DateAcquired", "Date acquired"), ("ISOSpeed", "ISO speed"), ("Title", "Title"), ("FNumber", "F number"), ("MIMEType", "MIME type")] {
            assert_eq!(super::spaced(a), b);
        }
    }
}
