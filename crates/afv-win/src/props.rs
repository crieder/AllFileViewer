//! Dateiinformationen: alle anzeigbaren Windows-Eigenschaften einer Datei (Eigenschaftensystem, wie
//! im Explorer unter „Details“) lesen und einzelne Werte ändern.
//!
//! Gelesen wird in einem eigenen Thread, erst wenn die Dateiinformationen offen sind: das Öffnen
//! einer Datei wird dadurch nicht langsamer.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use afv_core::lang::t;
use afv_core::tr;
use windows::Win32::Foundation::{FILETIME, PROPERTYKEY, S_OK};
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemAlloc, CoTaskMemFree};
use windows::Win32::System::Variant::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::core::{HSTRING, Interface, PWSTR};

use crate::decode::{DocId, Output, Sink};

/// Gruppen der Dateiinformationen in ihrer Reihenfolge.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Group {
    File,
    Content,
    Description,
    Origin,
    Camera,
    Photo,
    System,
}

/// Wie sich ein Wert eingeben lässt.
#[derive(Clone, PartialEq, Debug)]
pub enum Field {
    /// Text; `true` = mehrere Werte, mit „;“ getrennt.
    Text(bool),
    /// Zahl mit ihrer Einheit (`mm`, `Sek.`).
    Number(&'static str),
    /// Auswahl: Wert und Name.
    Choice(Vec<(i64, String)>),
    Date,
    /// Fünf Sterne (1 bis 99, wie Windows sie speichert).
    Rating,
}

/// Eine Eigenschaft der Datei.
#[derive(Clone)]
pub struct Prop {
    pub key: PROPERTYKEY,
    /// Kanonischer Name (z. B. „System.DateCreated“): die Dateiinformationen ordnen danach Aktionen zu.
    pub canon: String,
    pub name: String,
    pub group: Group,
    /// Angezeigter Wert, leer = nicht ausgefüllt.
    pub value: String,
    /// Startwert im Eingabefeld.
    pub edit: String,
    /// Zahlenwert (Auswahl, Bewertung).
    pub number: Option<i64>,
    pub field: Field,
    pub writable: bool,
}

/// Neuer Wert.
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Empty,
    Text(String),
    Number(f64),
    Date(SystemTime),
}

/// Im Hintergrund lesen; Ergebnis als `Output::Props`.
pub fn load(sink: Sink, doc: DocId, path: PathBuf, image: bool) {
    let _ = std::thread::Builder::new().name("props".into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        sink.send(Output::Props { doc, props: read(&path) });
        if image && let Ok(facts) = crate::imgedit::facts(&path) {
            sink.send(Output::Facts { doc, facts });
        }
    });
}

/// Zeichenkette von Windows, ohne die unsichtbaren Richtungszeichen in Datumsangaben.
fn take(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s.replace(['\u{200e}', '\u{200f}'], "")
}

/// Felder, die sich auch ohne Auskunft des Handlers (`IPropertyStoreCapabilities`) leer ausfüllen lassen.
const USUAL: [&str; 9] = [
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

/// Stehen schon oben (Name, Ordner, Größe, Geändert), sind doppelt (Breite und Höhe unter „Größe“, die
/// vertikale Auflösung bei „Auflösung“) oder ohne Nutzen (Besitzer, Computer, Freigabe).
const HIDDEN: [&str; 25] = [
    "System.ItemNameDisplay",
    "System.FileName",
    "System.ItemFolderNameDisplay",
    "System.ItemFolderPathDisplay",
    "System.ItemPathDisplay",
    "System.ItemFolderPathDisplayNarrow",
    "System.ItemAuthors",
    "System.ItemParticipants",
    "System.Size",
    "System.DateModified",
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

fn key_of(canon: &str) -> Option<PROPERTYKEY> {
    let mut k = PROPERTYKEY::default();
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(canon), &mut k) }.ok().map(|_| k)
}

/// Feste Reihenfolge und Gruppen wie im Explorer unter „Details“: Name der Gruppe und Schlüssel.
fn details(path: &Path) -> Vec<(Group, PROPERTYKEY)> {
    let mut out = Vec::new();
    let Some(list_key) = key_of("System.PropList.FullDetails") else { return out };
    let list = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(path.as_os_str()), None).and_then(|i| i.GetPropertyDescriptionList::<IPropertyDescriptionList>(&list_key))
    };
    let Ok(list) = list else { return out };
    let mut group = Group::Content;
    for i in 0..unsafe { list.GetCount() }.unwrap_or(0) {
        let Ok(d) = (unsafe { list.GetAt::<IPropertyDescription>(i) }) else { continue };
        let canon = unsafe { d.GetCanonicalName() }.map(take).unwrap_or_default();
        if let Some(g) = canon.strip_prefix("System.PropGroup.") {
            group = match g {
                "Description" => Group::Description,
                "Origin" => Group::Origin,
                "Camera" => Group::Camera,
                "PhotoAdvanced" | "GPS" => Group::Photo,
                "FileSystem" => Group::System,
                _ => Group::Content,
            };
            continue;
        }
        let mut key = PROPERTYKEY::default();
        if unsafe { d.GetPropertyKey(&mut key) }.is_ok() {
            out.push((group, key));
        }
    }
    out
}

/// Gruppe einer Eigenschaft, die Windows unter „Details“ nicht nennt.
fn other_group(canon: &str) -> Group {
    match canon.strip_prefix("System.").unwrap_or_default() {
        c if c.starts_with("Photo.") || c.starts_with("GPS.") => Group::Photo,
        c if ["Image", "Media", "Video", "Audio", "Music", "Document"].iter().any(|k| c.starts_with(k)) => Group::Content,
        _ => Group::System,
    }
}

/// Einheit im Eingabefeld.
fn unit(canon: &str) -> &'static str {
    match canon.strip_prefix("System.Photo.").unwrap_or_default() {
        "ExposureTime" => t("Sek.", "sec."),
        "FocalLength" | "FocalLengthInFilm" => "mm",
        "SubjectDistance" => "m",
        "ExposureBias" => "EV",
        _ => "",
    }
}

/// Zahl zum Eingeben: Belichtungszeiten als Bruch, sonst mit dem Dezimalzeichen der Oberfläche.
fn number_text(v: f64, canon: &str) -> String {
    let one = 1.0 / v;
    if canon == "System.Photo.ExposureTime" && v > 0.0 && v < 0.5 && (one - one.round()).abs() < 0.02 * one {
        return format!("1/{}", one.round());
    }
    decimal(v, 4)
}

/// Höchstens `places` Nachkommastellen, ohne Nullen am Ende, mit Komma in der deutschen Oberfläche.
pub fn decimal(v: f64, places: usize) -> String {
    let s = format!("{v:.places$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    let s = if s == "-0" { "0" } else { s };
    comma(s)
}

/// Zahl mit genau `places` Nachkommastellen.
pub fn fixed(v: f64, places: usize) -> String {
    comma(&format!("{v:.places$}"))
}

/// Dezimalzeichen der Oberfläche.
fn comma(s: &str) -> String {
    if afv_core::lang::english() { s.into() } else { s.replace('.', ",") }
}

/// „0,5“, „0.5“ oder „1/250“, auch mit nachgestellter Einheit.
pub fn number(s: &str, unit: &str) -> Option<f64> {
    let s = s.trim();
    let s = s.strip_suffix(unit).unwrap_or(s).trim().trim_start_matches("f/").replace(',', ".");
    let v = match s.split_once('/') {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok().filter(|b| *b != 0.0)?,
        None => s.parse::<f64>().ok()?,
    };
    v.is_finite().then_some(v)
}

/// Feldart nach Datentyp; None = lässt sich nicht eingeben.
fn field(desc: &IPropertyDescription, canon: &str, ty: u16) -> Option<Field> {
    let (base, multi) = (VARENUM(ty & 0x0FFF), ty & VT_VECTOR.0 != 0);
    if canon == "System.Rating" {
        return Some(Field::Rating);
    }
    if base == VT_LPWSTR {
        return Some(Field::Text(multi));
    }
    if multi {
        return None;
    }
    if base == VT_FILETIME {
        return Some(Field::Date);
    }
    if unsafe { desc.GetDisplayType() }.is_ok_and(|d| d == PDDT_ENUMERATED) || base == VT_BOOL {
        let list = unsafe { desc.GetEnumTypeList::<IPropertyEnumTypeList>() }.ok()?;
        let mut out = Vec::new();
        for i in 0..unsafe { list.GetCount() }.unwrap_or(0) {
            let Ok(e) = (unsafe { list.GetAt::<IPropertyEnumType>(i) }) else { continue };
            if unsafe { e.GetEnumType() }.is_ok_and(|k| k != PET_DISCRETEVALUE) {
                continue;
            }
            let (Ok(mut v), Ok(name)) = (unsafe { e.GetValue() }, unsafe { e.GetDisplayText() }.map(take)) else { continue };
            if let (Ok(n), false) = (unsafe { PropVariantToInt64(&v) }, name.is_empty()) {
                out.push((n, name));
            }
            unsafe {
                let _ = PropVariantClear(&mut v);
            }
        }
        return (!out.is_empty()).then_some(Field::Choice(out));
    }
    [VT_I1, VT_UI1, VT_I2, VT_UI2, VT_I4, VT_UI4, VT_I8, VT_UI8, VT_R4, VT_R8].contains(&base).then(|| Field::Number(unit(canon)))
}

fn read(path: &Path) -> Vec<Prop> {
    let mut out: Vec<Prop> = Vec::new();
    let file = HSTRING::from(path.as_os_str());
    let Ok(store) = (unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&file, None, GPS_DEFAULT) }) else {
        return out;
    };
    let show = |key: &PROPERTYKEY, v: &PROPVARIANT| unsafe { PSFormatForDisplayAlloc(key, v, PDFF_DEFAULT) }.map(take).unwrap_or_default();
    // Angezeigte Zeiten der Datei: Windows liefert sie ohne eigene Angaben auch als „Inhalt erstellt“
    // und „Zuletzt gespeichert“, dann stehen sie nur einmal da.
    let times: Vec<String> = ["System.DateCreated", "System.DateModified"]
        .iter()
        .filter_map(|n| {
            let key = key_of(n)?;
            let mut v = unsafe { store.GetValue(&key) }.ok()?;
            let s = show(&key, &v);
            unsafe {
                let _ = PropVariantClear(&mut v);
            }
            Some(s)
        })
        .collect();
    let order = details(path);
    let mut keys: Vec<(Option<Group>, PROPERTYKEY)> = order.iter().map(|&(g, k)| (Some(g), k)).collect();
    for i in 0..unsafe { store.GetCount() }.unwrap_or(0) {
        let mut key = PROPERTYKEY::default();
        if unsafe { store.GetAt(i, &mut key) }.is_ok() && !order.iter().any(|o| o.1 == key) {
            keys.push((None, key));
        }
    }
    for (group, key) in keys {
        let Ok(desc) = describe(&key) else { continue };
        let flags = unsafe { desc.GetTypeFlags(PDTF_MASK_ALL) }.unwrap_or_default();
        let canon = unsafe { desc.GetCanonicalName() }.map(take).unwrap_or_default();
        if flags.0 & PDTF_ISVIEWABLE.0 == 0 || HIDDEN.contains(&canon.as_str()) || out.iter().any(|p| p.key == key) {
            continue;
        }
        let name = title(&desc, &canon);
        let Ok(mut v) = (unsafe { store.GetValue(&key) }) else { continue };
        let value = show(&key, &v);
        let field = field(&desc, &canon, unsafe { desc.GetPropertyType() }.unwrap_or_default());
        let set = !value.trim().is_empty();
        let edit = match &field {
            _ if !set => String::new(),
            Some(Field::Number(_)) => unsafe { PropVariantToDouble(&v) }.map(|n| number_text(n, &canon)).unwrap_or_default(),
            Some(Field::Date) => unsafe { PropVariantToFileTime(&v, PSTF_UTC) }.ok().and_then(from_filetime).map(date_text).unwrap_or_default(),
            _ => value.clone(),
        };
        let number = matches!(field, Some(Field::Choice(_) | Field::Rating)).then(|| unsafe { PropVariantToInt64(&v) }.ok()).flatten().filter(|_| set);
        unsafe {
            let _ = PropVariantClear(&mut v);
        }
        if name.is_empty() || canon.starts_with("System.Document.Date") && times.contains(&value) {
            continue;
        }
        let writable = field.is_some() && flags.0 & PDTF_ISINNATE.0 == 0;
        let group = group.unwrap_or_else(|| other_group(&canon));
        out.push(Prop { key, canon, name, group, value: if set { value } else { String::new() }, edit, number, field: field.unwrap_or(Field::Text(false)), writable });
    }
    // Lesespeicher zuerst schließen: sonst kann der Handler die Datei nicht zum Schreiben öffnen.
    drop(store);
    // Schreiben kann nur der Eigenschaftenhandler der Datei (nur geöffnet, nichts geändert). Kennt er
    // IPropertyStoreCapabilities, entscheidet er selbst; sonst seine eigenen Felder und die üblichen
    // Felder zum Ausfüllen. Ohne Handler (oder schreibgeschützt) lässt sich nichts ändern.
    let handler = unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&file, None, GPS_READWRITE | GPS_HANDLERPROPERTIESONLY) }.ok();
    let caps = handler.as_ref().and_then(|h| h.cast::<IPropertyStoreCapabilities>().ok());
    let mut own: Vec<PROPERTYKEY> = USUAL.iter().filter_map(|n| key_of(n)).collect();
    if let Some(h) = &handler {
        for i in 0..unsafe { h.GetCount() }.unwrap_or(0) {
            let mut k = PROPERTYKEY::default();
            if unsafe { h.GetAt(i, &mut k) }.is_ok() {
                own.push(k);
            }
        }
    }
    for p in out.iter_mut().filter(|p| p.writable) {
        p.writable = match (&handler, &caps) {
            (None, _) => false,
            (_, Some(c)) => (unsafe { c.IsPropertyWritable(&p.key) }) == S_OK,
            _ => own.contains(&p.key),
        };
    }
    // Leere Felder nur, wenn sie sich ausfüllen lassen.
    out.retain(|p| p.writable || !p.value.is_empty());
    out
}

fn from_filetime(f: FILETIME) -> Option<SystemTime> {
    let ticks = ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64).checked_sub(116_444_736_000_000_000)?;
    Some(UNIX_EPOCH + Duration::from_nanos(ticks.checked_mul(100)?))
}

fn date_text(t: SystemTime) -> String {
    crate::app::local_time(t)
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

/// Eingabe prüfen; Fehlertext = was erwartet wird.
pub fn parse(p: &Prop, text: &str) -> Result<Value, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Value::Empty);
    }
    match p.field {
        Field::Number(u) => number(text, u).map(Value::Number).ok_or_else(|| match p.canon.as_str() {
            "System.Photo.ExposureTime" => t("Eine Zahl, zum Beispiel 1/250", "A number, for example 1/250").into(),
            _ => tr!("Eine Zahl, zum Beispiel {}", "A number, for example {}", decimal(2.8, 1)),
        }),
        Field::Date => crate::app::parse_local(text).map(Value::Date).ok_or_else(date_hint),
        _ => Ok(Value::Text(text.into())),
    }
}

/// Beispiel im Format der Windows-Region.
pub fn date_hint() -> String {
    tr!("Zum Beispiel {}", "For example {}", date_text(SystemTime::now()))
}

/// So große Dateien ändert der Handler direkt, eine Kopie dauerte zu lang.
const COPY_MAX: u64 = 200 << 20;

/// Wert schreiben: in eine Kopie daneben, die danach die Datei ersetzt. Fehlertext für die Statuszeile.
pub fn write(path: &Path, p: &Prop, value: &Value) -> Result<(), String> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > COPY_MAX) {
        return store(path, p, value);
    }
    // Gleiche Endung: danach wählt Windows den Handler.
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let tmp = path.with_file_name(format!(".afv-{}{ext}", std::process::id()));
    let res = std::fs::copy(path, &tmp).map_err(|e| e.to_string()).and_then(|_| store(&tmp, p, value));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return res;
    }
    crate::imgedit::replace(&tmp, path)
}

fn store(path: &Path, p: &Prop, value: &Value) -> Result<(), String> {
    let err = |e: windows::core::Error| e.message();
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreFromParsingName(&HSTRING::from(path.as_os_str()), None, GPS_READWRITE).map_err(err)?;
        let mut v = match value {
            Value::Empty => PROPVARIANT::default(),
            Value::Text(s) if p.field == Field::Text(true) => InitPropVariantFromStringAsVector(&HSTRING::from(s)).map_err(err)?,
            Value::Text(s) => lpwstr(s),
            Value::Number(n) => {
                let mut v = PROPVARIANT::default();
                let inner = &mut *v.Anonymous.Anonymous;
                inner.vt = VT_R8;
                inner.Anonymous.dblVal = *n;
                v
            }
            Value::Date(d) => {
                let ticks = d.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100) + 116_444_736_000_000_000;
                InitPropVariantFromFileTime(&FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }).map_err(err)?
            }
        };
        // Leer löscht das Feld, umzuwandeln gibt es dann nichts.
        let ready = if *value == Value::Empty { Ok(()) } else { PSCoerceToCanonicalValue(&p.key, &mut v) };
        let res = ready.and_then(|_| store.SetValue(&p.key, &v)).and_then(|_| store.Commit());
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
    fn numbers() {
        use super::number;
        assert_eq!(number("1/250 Sek.", "Sek."), Some(0.004));
        assert_eq!(number("f/2,8", ""), Some(2.8));
        assert_eq!(number("35mm", "mm"), Some(35.0));
        assert_eq!(number("1/0", ""), None);
        assert_eq!(number("viel", ""), None);
        assert_eq!(super::number_text(0.004, "System.Photo.ExposureTime"), "1/250");
        assert_eq!(super::decimal(10.0, 2), "10");
        assert_eq!(super::decimal(-0.001, 2), "0");
    }

    #[test]
    fn spaced_names() {
        for (a, b) in [("DateAcquired", "Date acquired"), ("ISOSpeed", "ISO speed"), ("Title", "Title"), ("FNumber", "F number"), ("MIMEType", "MIME type")] {
            assert_eq!(super::spaced(a), b);
        }
    }
}
