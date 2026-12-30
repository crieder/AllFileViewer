//! Defekte Programmeinträge bereinigen: Einträge, deren Aufruf kein Programm nennt oder deren Programmdatei
//! fehlt, stehen in „Öffnen in“ von Windows als „\“ oder tun nichts.
//!
//! Entfernt werden nur Verweise einer Endung auf die defekte Kennung (ProgID), nie ein Schlüssel und nie
//! `UserChoice`. Vorher kommt jeder Verweis in eine Sicherung (`Software\<Produkt>\Bereinigung\<Nummer>`).
//! Einträge des Benutzers (`HKCU`) ändert der Viewer selbst, die für alle Benutzer (`HKLM`) ein eigener Aufruf
//! mit Administratorrechten (`elevated_main`). Der bekommt nur Endungen und Kennungen und prüft alles selbst
//! noch einmal, schreibt keine Datei, öffnet kein Fenster und meldet sich nur mit seinem Rückgabewert.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

use afv_core::broken::{Call, judge, valid_backup, valid_ext, valid_progid, vendor};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE, HLOCAL, HWND, LocalFree, WIN32_ERROR};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemDirectoryW};
use windows::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

const CLASSES: &str = r"Software\Classes";
const REGISTERED: &str = r"Software\RegisteredApplications";
const FILE_EXTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
const PRODUCT: &str = concat!(r"Software\", afv_core::product_name!());
const BACKUP: &str = concat!(r"Software\", afv_core::product_name!(), r"\Bereinigung");

const ARG_CLEAN: &str = "--bereinigen";
const ARG_UNDO: &str = "--bereinigung-zurueck";
/// Mehr Verweise nimmt der Aufruf mit Administratorrechten nicht an.
const MAX_PAIRS: usize = 1000;
/// So viele Verweise fasst eine Sicherung (vier Ziffern je Eintrag).
const MAX_LINKS: usize = 9999;
/// Windows erlaubt 32767 Zeichen für einen Aufruf. Was nicht mehr passt, bleibt beim ersten Mal stehen.
const MAX_ARGS: usize = 30_000;

// ---------------------------------------------------------------------------
// Registry

/// Wessen Einträge: die des Benutzers (`HKCU`) oder die für alle (`HKLM`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    User,
    Machine,
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

impl Key {
    /// Vorhandenen Schlüssel öffnen, zum Schreiben nur mit dem Recht, Werte zu setzen.
    fn open(scope: Scope, path: &str, write: bool, view32: bool) -> Option<Key> {
        let root = if scope == Scope::User { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE };
        let access = if write { KEY_QUERY_VALUE | KEY_SET_VALUE } else { KEY_READ };
        let view = if view32 { KEY_WOW64_32KEY } else { KEY_WOW64_64KEY };
        let mut key = HKEY::default();
        let r = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, access | view, &mut key) };
        (r == ERROR_SUCCESS).then_some(Key(key))
    }

    fn read(scope: Scope, path: &str) -> Option<Key> {
        Key::open(scope, path, false, false)
    }

    /// Wert mit seiner Art; der Standardwert heißt "".
    fn value(&self, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        self.query(name).ok()
    }

    /// Fehlt der Wert sicher? Ein Lesefehler zählt nicht.
    fn lacks(&self, name: &str) -> bool {
        self.query(name).is_err_and(|e| e == ERROR_FILE_NOT_FOUND)
    }

    fn query(&self, name: &str) -> Result<(REG_VALUE_TYPE, Vec<u8>), WIN32_ERROR> {
        let name = HSTRING::from(name);
        let (mut kind, mut len) = (REG_NONE, 0u32);
        unsafe {
            let check = |r: WIN32_ERROR| if r == ERROR_SUCCESS { Ok(()) } else { Err(r) };
            check(RegQueryValueExW(self.0, &name, None, Some(&mut kind), None, Some(&mut len)))?;
            let mut data = vec![0u8; len as usize];
            if len > 0 {
                check(RegQueryValueExW(self.0, &name, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut len)))?;
            }
            data.truncate(len as usize);
            Ok((kind, data))
        }
    }

    fn text(&self, name: &str) -> Option<String> {
        self.value(name).and_then(|v| as_text(&v))
    }

    fn set(&self, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> bool {
        unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, kind, Some(data)) == ERROR_SUCCESS }
    }

    fn set_text(&self, name: &str, text: &str) -> bool {
        let data: Vec<u8> = text.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
        self.set(name, REG_SZ, &data)
    }

    fn remove(&self, name: &str) -> bool {
        unsafe { RegDeleteValueW(self.0, &HSTRING::from(name)) == ERROR_SUCCESS }
    }

    /// Namen der Unterschlüssel.
    fn keys(&self) -> Vec<String> {
        // Ein Schlüsselname hat höchstens 255 Zeichen.
        self.list(256, |i, buf, len| unsafe { RegEnumKeyExW(self.0, i, Some(buf), len, None, None, None, None) })
    }

    /// Namen der Werte. Sehr lange kommen nicht vor, wo wir lesen; sie beenden die Liste.
    fn values(&self) -> Vec<String> {
        self.list(1024, |i, buf, len| unsafe { RegEnumValueW(self.0, i, Some(buf), len, None, None, None, None) })
    }

    fn list(&self, size: usize, next: impl Fn(u32, PWSTR, &mut u32) -> WIN32_ERROR) -> Vec<String> {
        let mut buf = vec![0u16; size];
        let mut out = Vec::new();
        loop {
            let mut len = size as u32;
            if next(out.len() as u32, PWSTR(buf.as_mut_ptr()), &mut len) != ERROR_SUCCESS {
                return out;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
    }
}

/// Nur Zeichenfolgen; andere Arten zählen nicht als Text.
fn as_text((kind, data): &(REG_VALUE_TYPE, Vec<u8>)) -> Option<String> {
    if !matches!(*kind, REG_SZ | REG_EXPAND_SZ) {
        return None;
    }
    let wide: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&wide))
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

// ---------------------------------------------------------------------------
// Erkennen

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    /// Der Aufruf nennt kein Programm.
    NoCall,
    /// Die Programmdatei fehlt.
    NoFile,
}

enum State {
    /// Hier steht kein Aufruf zum Öffnen.
    Nothing,
    /// Funktioniert oder ist nicht sicher zu beurteilen.
    Fine,
    Broken(Reason, String),
}

/// Fehlt diese Programmdatei aus „Öffnen in“ sicher? Namen ohne Laufwerk zählen nicht.
pub fn missing(file: &str) -> bool {
    matches!(file.as_bytes(), [d, b':', b'\\', ..] if d.is_ascii_alphabetic()) && surely_missing(file)
}

/// Fehlt die Programmdatei sicher? Nur auf einem festen Laufwerk, das da ist; „kein Zugriff“ zählt nicht.
fn surely_missing(file: &str) -> bool {
    let root = &file[..3];
    crate::shell::is_fixed(root)
        && std::fs::metadata(root).is_ok()
        // 2 = Datei, 3 = Pfad nicht gefunden
        && std::fs::symlink_metadata(file).is_err_and(|e| matches!(e.raw_os_error(), Some(2 | 3)))
}

/// Zustand einer Kennung in einem der beiden Zweige.
fn state(scope: Scope, id: &str) -> State {
    let base = format!(r"{CLASSES}\{id}");
    let Some(key) = Key::read(scope, &base) else { return State::Nothing };
    if !key.lacks("URL Protocol") || key.keys().iter().any(|k| same(k, "CurVer")) {
        return State::Fine;
    }
    let mut found = State::Nothing;
    for verb in Key::read(scope, &format!(r"{base}\shell")).map(|k| k.keys()).unwrap_or_default() {
        let path = format!(r"{base}\shell\{verb}");
        let Some(v) = Key::read(scope, &path) else { return State::Fine };
        // Andere Wege, das Programm zu starten; ohne `command` ist nichts sicher.
        if v.keys().iter().any(|k| same(k, "DropTarget") || same(k, "ddeexec")) || ["DelegateExecute", "DropTarget", "ExplorerCommandHandler"].iter().any(|n| !v.lacks(n)) {
            return State::Fine;
        }
        let Some(c) = Key::read(scope, &format!(r"{path}\command")) else { return State::Fine };
        // `command` als Wert: Installation bei Bedarf.
        if ["DelegateExecute", "DropTarget", "ddeexec", "command"].iter().any(|n| !c.lacks(n)) {
            return State::Fine;
        }
        let call = match c.value("") {
            None if c.lacks("") => String::new(),
            v => match v.as_ref().and_then(as_text) {
                Some(t) => t,
                None => return State::Fine,
            },
        };
        let broken = match judge(&call) {
            Call::Empty => State::Broken(Reason::NoCall, String::new()),
            Call::File(f) if surely_missing(&f) => State::Broken(Reason::NoFile, f),
            _ => return State::Fine,
        };
        if same(&verb, "open") {
            found = broken;
        }
    }
    found
}

struct Defect {
    reason: Reason,
    /// Fehlende Programmdatei, sonst leer.
    file: String,
    /// Schon der Eintrag für alle Benutzer ist defekt. Nur dann fasst das Bereinigen Verweise in `HKLM` an:
    /// Was der Benutzer in `HKCU` einträgt, darf dort nichts auslösen.
    machine: bool,
}

/// Ist die Kennung defekt? Funktioniert sie in einem der beiden Zweige, ist sie es nicht.
fn defect(id: &str) -> Option<Defect> {
    if !valid_progid(id) {
        return None;
    }
    match (state(Scope::Machine, id), state(Scope::User, id)) {
        (State::Fine, _) | (_, State::Fine) => None,
        (State::Broken(reason, file), _) => Some(Defect { reason, file, machine: true }),
        (_, State::Broken(reason, file)) => Some(Defect { reason, file, machine: false }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Verweise

/// Programm, das seine Dateitypen über `RegisteredApplications` anmeldet.
struct App {
    scope: Scope,
    /// Name in `RegisteredApplications` und der dort genannte Schlüssel (`…\Capabilities`).
    name: String,
    path: String,
    view32: bool,
    /// Anzeigename, wenn er als Text dasteht.
    title: Option<String>,
    /// Endung und Kennung.
    types: Vec<(String, String)>,
}

fn app_path(scope: Scope, name: &str, view32: bool) -> Option<String> {
    let path = Key::open(scope, REGISTERED, false, view32)?.text(name)?;
    let ok = !path.is_empty() && path.chars().count() <= 400 && !path.starts_with('\\') && !path.chars().any(char::is_control);
    ok.then_some(path)
}

fn apps(scope: Scope) -> Vec<App> {
    let views: &[bool] = if scope == Scope::Machine { &[false, true] } else { &[false] };
    let mut out = Vec::new();
    for &view32 in views {
        for name in Key::open(scope, REGISTERED, false, view32).map(|k| k.values()).unwrap_or_default() {
            let Some(path) = app_path(scope, &name, view32) else { continue };
            // `Software\Clients` ist in beiden Sichten derselbe Schlüssel.
            if view32 && path.to_lowercase().starts_with(r"software\clients\") {
                continue;
            }
            let Some(key) = Key::open(scope, &format!(r"{path}\FileAssociations"), false, view32) else { continue };
            let types = key.values().into_iter().filter_map(|ext| Some((ext.to_lowercase(), key.text(&ext)?))).collect();
            let title = Key::open(scope, &path, false, view32).and_then(|k| k.text("ApplicationName")).filter(|t| !t.starts_with('@'));
            out.push(App { scope, name, path, view32, title, types });
        }
    }
    out
}

fn all_apps() -> Vec<App> {
    let mut v = apps(Scope::Machine);
    v.extend(apps(Scope::User));
    v
}

/// Stelle, an der eine Endung auf eine Kennung verweist.
#[derive(Clone, PartialEq, Debug)]
enum Place {
    /// Wert in `Classes\<Endung>\OpenWithProgids`.
    ProgIds,
    /// Standardwert von `Classes\<Endung>`.
    Default,
    /// Von Windows gemerkt, `FileExts\<Endung>\OpenWithProgids`; nur beim Benutzer.
    Recent,
    /// Anmeldung eines Programms, `<Capabilities>\FileAssociations`.
    App { name: String, path: String, view32: bool },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Link {
    scope: Scope,
    place: Place,
    ext: String,
    id: String,
}

impl Link {
    fn key(&self, write: bool) -> Option<Key> {
        let Link { scope, ext, .. } = self;
        match &self.place {
            Place::ProgIds => Key::open(*scope, &format!(r"{CLASSES}\{ext}\OpenWithProgids"), write, false),
            Place::Default => Key::open(*scope, &format!(r"{CLASSES}\{ext}"), write, false),
            Place::Recent => Key::open(*scope, &format!(r"{FILE_EXTS}\{ext}\OpenWithProgids"), write, false),
            Place::App { path, view32, .. } => Key::open(*scope, &format!(r"{path}\FileAssociations"), write, *view32),
        }
    }

    fn value_name(&self) -> &str {
        match self.place {
            Place::ProgIds | Place::Recent => &self.id,
            Place::Default => "",
            Place::App { .. } => &self.ext,
        }
    }

    /// Verweist dieser Wert auf die Kennung? Bei `OpenWithProgids` zählt der Name des Werts, sonst sein Text.
    fn points(&self, value: &(REG_VALUE_TYPE, Vec<u8>)) -> bool {
        matches!(self.place, Place::ProgIds | Place::Recent) || as_text(value).is_some_and(|t| same(&t, &self.id))
    }

    /// Der Wert, solange der Verweis besteht.
    fn read(&self) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        self.key(false)?.value(self.value_name()).filter(|v| self.points(v))
    }

    fn remove(&self) -> bool {
        self.read().is_none() || self.key(true).is_some_and(|k| k.remove(self.value_name()))
    }

    /// Zurückschreiben, aber nur in einen vorhandenen Schlüssel und nie über einen anderen Wert. false = gescheitert.
    fn restore(&self, (kind, data): &(REG_VALUE_TYPE, Vec<u8>)) -> bool {
        // Erst lesen: Steht der Wert noch da, etwa weil er sich nicht ändern ließ, ist nichts zu schreiben.
        let Some(now) = self.key(false) else { return true };
        match now.value(self.value_name()) {
            Some(v) if self.points(&v) => true,
            // Ein leerer Standardwert ist kein neuerer Eintrag.
            Some(v) if self.place != Place::Default || as_text(&v).is_none_or(|t| !t.is_empty()) => true,
            _ => self.key(true).is_some_and(|k| k.set(self.value_name(), *kind, data)),
        }
    }
}

/// Alle bestehenden Verweise einer Endung auf eine Kennung in einem Zweig.
fn links(scope: Scope, ext: &str, id: &str, apps: &[App]) -> Vec<Link> {
    let mut places = vec![Place::ProgIds, Place::Default];
    if scope == Scope::User {
        places.push(Place::Recent);
    }
    let named = apps.iter().filter(|a| a.scope == scope && a.types.iter().any(|(e, i)| e == ext && same(i, id)));
    places.extend(named.map(|a| Place::App { name: a.name.clone(), path: a.path.clone(), view32: a.view32 }));
    let all = places.into_iter().map(|place| Link { scope, place, ext: ext.into(), id: id.into() });
    all.filter(|l| l.read().is_some()).collect()
}

/// Kennungen, auf die eine Endung irgendwo verweist.
fn ids(ext: &str, apps: &[App]) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = apps.iter().flat_map(|a| &a.types).filter(|(e, _)| e == ext).map(|(_, i)| i.clone()).collect();
    for scope in [Scope::Machine, Scope::User] {
        let base = format!(r"{CLASSES}\{ext}");
        out.extend(Key::read(scope, &base).and_then(|k| k.text("")));
        out.extend(Key::read(scope, &format!(r"{base}\OpenWithProgids")).map(|k| k.values()).unwrap_or_default());
    }
    out.extend(Key::read(Scope::User, &format!(r"{FILE_EXTS}\{ext}\OpenWithProgids")).map(|k| k.values()).unwrap_or_default());
    out
}

// ---------------------------------------------------------------------------
// Programme mit defekten Einträgen

/// Ein Dateityp mit einem defekten Eintrag.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Endung mit Punkt.
    pub ext: String,
    pub id: String,
    /// Der defekte Eintrag ist hier auch das Standardprogramm.
    pub default: bool,
    links: Vec<Link>,
}

/// Ein Programm mit seinen defekten Einträgen, über alle Dateitypen des Viewers.
#[derive(Clone, Debug)]
pub struct Program {
    /// Unverwechselbarer Schlüssel (Programmdatei oder Anfang der Kennung).
    pub key: String,
    /// None = kein brauchbarer Name bekannt.
    pub name: Option<String>,
    pub reason: Reason,
    pub entries: Vec<Entry>,
}

impl Program {
    /// Dateitypen, jeder einmal.
    pub fn exts(&self) -> BTreeSet<&str> {
        self.entries.iter().map(|e| e.ext.as_str()).collect()
    }

    pub fn has(&self, scope: Scope) -> bool {
        self.entries.iter().flat_map(|e| &e.links).any(|l| l.scope == scope)
    }
}

/// Was sich bereinigen lässt.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub programs: Vec<Program>,
    /// Es gibt auch Einträge für alle Benutzer, und dieser Benutzer ist kein Administrator.
    pub rest: bool,
}

/// Defekte Programme bei dieser Endung (ohne Punkt), wie sie „Öffnen in“ von Windows zeigt: `no_name` = es steht
/// ein Eintrag ohne lesbaren Namen in der Liste, `files` = Programmdateien der Liste.
pub fn find(ext: &str, no_name: bool, files: &[String]) -> Found {
    let ext = format!(".{}", ext.to_lowercase());
    if !valid_ext(&ext) || (!no_name && files.iter().all(|f| std::path::Path::new(f).exists())) {
        return Found::default();
    }
    let apps = all_apps();
    let shown = |d: &Defect| match d.reason {
        Reason::NoCall => no_name,
        Reason::NoFile => files.iter().any(|f| same(f, &d.file)),
    };
    let wanted: BTreeSet<String> =
        ids(&ext, &apps).iter().filter_map(|id| defect(id).filter(shown).map(|d| program_key(id, &d))).collect();
    if wanted.is_empty() {
        return Found::default();
    }
    // Dieselben Programme bei allen anderen Dateitypen. Viele Endungen nennen dieselben Kennungen.
    let mut known: std::collections::HashMap<String, Option<(Defect, String)>> = std::collections::HashMap::new();
    let mut programs: Vec<Program> = Vec::new();
    let all: BTreeSet<&str> = afv_core::formats::all_extensions().collect();
    for ext in all.iter().map(|e| format!(".{e}")) {
        for id in ids(&ext, &apps) {
            let found = known.entry(id.clone()).or_insert_with(|| defect(&id).map(|d| (program_key(&id, &d), d)).filter(|(k, _)| wanted.contains(k)).map(|(k, d)| (d, k)));
            let Some((d, key)) = found.as_ref() else { continue };
            let mut l = if d.machine { links(Scope::Machine, &ext, &id, &apps) } else { Vec::new() };
            l.extend(links(Scope::User, &ext, &id, &apps));
            if l.is_empty() {
                continue;
            }
            let default = crate::setup::effective(&ext[1..]).is_some_and(|p| same(&p, &id));
            let entry = Entry { ext: ext.clone(), links: l, id: id.clone(), default };
            match programs.iter_mut().find(|p| p.key == *key) {
                Some(p) => {
                    p.name = p.name.take().or_else(|| app_title(&entry.ext, &entry.id, &apps));
                    p.entries.push(entry);
                }
                None => programs.push(Program { key: key.clone(), name: app_title(&entry.ext, &entry.id, &apps), reason: d.reason, entries: vec![entry] }),
            }
        }
    }
    for p in &mut programs {
        p.name = p.name.take().or_else(|| plain_name(&p.entries[0].id, p.reason, &p.key));
    }
    let mut found = Found { programs, rest: false };
    if !is_admin_user() {
        found.keep_own();
    }
    found.programs.sort_by_key(|p| p.name.as_ref().map(|n| n.to_lowercase()));
    found
}

impl Found {
    /// Nur die Einträge des Benutzers. Was Windows zu einem Eintrag für alle gemerkt hat, zählt nicht dazu: Es
    /// käme sofort wieder.
    fn keep_own(&mut self) {
        for p in &mut self.programs {
            self.rest |= p.has(Scope::Machine);
            for e in &mut p.entries {
                if e.links.iter().all(|l| l.scope == Scope::Machine || l.place == Place::Recent) && e.links.iter().any(|l| l.scope == Scope::Machine) {
                    e.links.clear();
                }
                e.links.retain(|l| l.scope == Scope::User);
            }
            p.entries.retain(|e| !e.links.is_empty());
        }
        self.programs.retain(|p| !p.entries.is_empty());
    }
}

fn program_key(id: &str, d: &Defect) -> String {
    if d.reason == Reason::NoFile { d.file.to_lowercase() } else { vendor(id).to_lowercase() }
}

/// Name, unter dem das Programm seine Dateitypen angemeldet hat.
fn app_title(ext: &str, id: &str, apps: &[App]) -> Option<String> {
    let a = apps.iter().find(|a| a.types.iter().any(|(e, i)| e == ext && same(i, id)))?;
    Some(a.title.clone().unwrap_or_else(|| a.name.clone())).filter(|n| readable(n))
}

/// Ohne Anmeldung: Name der fehlenden Datei oder Anfang der Kennung.
fn plain_name(id: &str, reason: Reason, key: &str) -> Option<String> {
    let name = match reason {
        Reason::NoFile => std::path::Path::new(key).file_stem()?.to_string_lossy().into_owned(),
        Reason::NoCall => vendor(id).to_string(),
    };
    Some(name).filter(|n| readable(n))
}

fn readable(name: &str) -> bool {
    name.chars().count() <= 100 && name.chars().any(char::is_alphanumeric) && !name.chars().any(char::is_control)
}

// ---------------------------------------------------------------------------
// Sicherung

/// Eine Bereinigung, die sich rückgängig machen lässt.
#[derive(Clone, Debug)]
pub struct Saved {
    pub id: String,
    /// `JJJJ-MM-TT hh:mm`
    pub date: String,
    /// Name (leer = unbekannt) und Dateitypen je Programm.
    pub programs: Vec<(String, BTreeSet<String>)>,
    links: Vec<(Link, (REG_VALUE_TYPE, Vec<u8>))>,
}

impl Saved {
    pub fn needs_admin(&self) -> bool {
        self.links.iter().any(|(l, _)| l.scope == Scope::Machine)
    }
}

/// Neuer Schlüssel unter `path`. In `HKLM` gehört er Administratoren, alle anderen dürfen nur lesen; gibt es ihn
/// schon, muss er diese Rechte haben. Sonst ließe sich über „Rückgängig“ etwas für alle Benutzer eintragen.
fn own_key(scope: Scope, path: &str) -> Option<(Key, bool)> {
    let (root, view) = if scope == Scope::User { (HKEY_CURRENT_USER, REG_SAM_FLAGS(0)) } else { (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY) };
    let mut sd = PSECURITY_DESCRIPTOR::default();
    let mut key = HKEY::default();
    let mut how = REG_CREATE_KEY_DISPOSITION::default();
    let r = unsafe {
        if scope == Scope::Machine {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("O:BAD:P(A;CI;KA;;;BA)(A;CI;KA;;;SY)(A;CI;KR;;;BU)"), SDDL_REVISION_1, &mut sd, None).ok()?;
        }
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: BOOL(0) };
        let r = RegCreateKeyExW(
            root,
            &HSTRING::from(path),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE | view,
            (scope == Scope::Machine).then_some(&raw const sa),
            &mut key,
            Some(&mut how),
        );
        if !sd.0.is_null() {
            let _ = LocalFree(Some(HLOCAL(sd.0)));
        }
        r
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let (key, new) = (Key(key), how == REG_CREATED_NEW_KEY);
    (new || scope == Scope::User || only_admins_write(&key)).then_some((key, new))
}

/// Gehört der Schlüssel Windows oder Administratoren, und darf sonst niemand schreiben?
fn only_admins_write(key: &Key) -> bool {
    const WRITE: u32 = 0x0002 | 0x0004 | 0x0020 | 0x0001_0000 | 0x0004_0000 | 0x0008_0000 | 0x4000_0000 | 0x1000_0000;
    const ALLOW: u8 = 0;
    const DENY: u8 = 1;
    /// Gilt nur für neue Unterschlüssel; unsere bekommen ihre Rechte ausdrücklich.
    const INHERIT_ONLY: u8 = 8;
    let trusted = |sid: PSID| unsafe {
        let mut s = PWSTR::null();
        IsWellKnownSid(sid, WinBuiltinAdministratorsSid).as_bool()
            || IsWellKnownSid(sid, WinLocalSystemSid).as_bool()
            || (ConvertSidToStringSidW(sid, &mut s).is_ok() && {
                let text = s.to_string().unwrap_or_default();
                let _ = LocalFree(Some(HLOCAL(s.0.cast())));
                // TrustedInstaller
                text == "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"
            })
    };
    unsafe {
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let mut len = 0u32;
        let _ = RegGetKeySecurity(key.0, what, None, &mut len);
        // u64: richtig ausgerichtet
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        let sd = PSECURITY_DESCRIPTOR(buf.as_mut_ptr().cast());
        if RegGetKeySecurity(key.0, what, Some(sd), &mut len) != ERROR_SUCCESS {
            return false;
        }
        let (mut owner, mut by_default) = (PSID::default(), BOOL(0));
        if GetSecurityDescriptorOwner(sd, &mut owner, &mut by_default).is_err() || owner.0.is_null() || !trusted(owner) {
            return false;
        }
        let (mut present, mut dacl) = (BOOL(0), std::ptr::null_mut::<ACL>());
        // Ohne Liste dürfte jeder alles.
        if GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut by_default).is_err() || !present.as_bool() || dacl.is_null() {
            return false;
        }
        (0..(*dacl).AceCount as u32).all(|i| {
            let mut ace = std::ptr::null_mut();
            if GetAce(dacl, i, &mut ace).is_err() {
                return false;
            }
            let head = &*ace.cast::<ACE_HEADER>();
            match head.AceType {
                _ if head.AceFlags & INHERIT_ONLY != 0 => true,
                DENY => true,
                ALLOW => {
                    let a = &*ace.cast::<ACCESS_ALLOWED_ACE>();
                    a.Mask & WRITE == 0 || trusted(PSID((&raw const a.SidStart).cast_mut().cast()))
                }
                // Unbekannte Art: lieber nicht.
                _ => false,
            }
        })
    }
}

/// Datum und Nummer für eine neue Sicherung.
fn stamp() -> (String, String) {
    let t = unsafe { GetLocalTime() };
    let date = format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
    (date, format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond))
}

/// Verweise sichern und zurücklesen. Some(Nummer) nur, wenn alles richtig dasteht. `id` = Nummer der Sicherung für
/// alle Benutzer, die zur selben Bereinigung gehört.
fn save(scope: Scope, id: Option<&str>, links: &[(Link, String)]) -> Option<String> {
    let (date, now) = stamp();
    own_key(scope, PRODUCT)?;
    own_key(scope, BACKUP)?;
    let (id, key) = match id {
        Some(id) => (id.to_string(), own_key(scope, &format!(r"{BACKUP}\{id}")).filter(|(_, new)| *new)?.0),
        None => std::iter::once(now.clone()).chain((2..100).map(|n| format!("{now}-{n}"))).find_map(|id| {
            own_key(scope, &format!(r"{BACKUP}\{id}")).filter(|(_, new)| *new).map(|(k, _)| (id, k))
        })?,
    };
    let saved = key.set_text("Datum", &date) && key.set_text("Version", afv_core::VERSION) && {
        let values: Vec<_> = links.iter().map(|(l, program)| (l, program, l.read())).collect();
        values.iter().enumerate().all(|(i, (l, program, value))| {
            let Some((kind, data)) = value else { return false };
            let Some((k, _)) = own_key(scope, &format!(r"{BACKUP}\{id}\{:04}", i + 1)) else { return false };
            let place = match &l.place {
                Place::ProgIds => "OpenWithProgids",
                Place::Default => "Standard",
                Place::Recent => "FileExts",
                Place::App { name, path, view32 } => {
                    if !(k.set_text("Anmeldung", name) && k.set_text("Pfad", path) && k.set_text("Sicht", if *view32 { "32" } else { "64" })) {
                        return false;
                    }
                    "Capabilities"
                }
            };
            k.set_text("Programm", program) && k.set_text("Ort", place) && k.set_text("Endung", &l.ext) && k.set_text("Kennung", &l.id) && k.set("Wert", *kind, data)
        }) && load(scope, &id).is_some_and(|s| {
            s.links.len() == values.len() && s.links.iter().zip(&values).all(|((l, v), (link, _, value))| l == *link && Some(v) == value.as_ref())
        })
    };
    if !saved {
        forget(scope, &id);
        return None;
    }
    Some(id)
}

/// Eine Sicherung lesen. Einträge, die nicht dem festen Muster entsprechen, fallen weg.
fn load(scope: Scope, id: &str) -> Option<Saved> {
    if !valid_backup(id) {
        return None;
    }
    let base = format!(r"{BACKUP}\{id}");
    let key = Key::read(scope, &base)?;
    let mut out = Saved { id: id.into(), date: key.text("Datum").unwrap_or_default(), programs: Vec::new(), links: Vec::new() };
    let mut names = key.keys();
    names.sort();
    for n in names.iter().take(MAX_LINKS) {
        let Some(k) = Key::read(scope, &format!(r"{base}\{n}")) else { continue };
        let entry = || {
            let place = match k.text("Ort")?.as_str() {
                "OpenWithProgids" => Place::ProgIds,
                "Standard" => Place::Default,
                "FileExts" if scope == Scope::User => Place::Recent,
                "Capabilities" => {
                    let (name, view32) = (k.text("Anmeldung")?, k.text("Sicht")? == "32");
                    // Der Schlüssel muss noch der sein, den das Programm bei Windows angemeldet hat.
                    let path = app_path(scope, &name, view32).filter(|p| Some(p) == k.text("Pfad").as_ref())?;
                    Place::App { name, path, view32 }
                }
                _ => return None,
            };
            let link = Link { scope, place, ext: k.text("Endung")?, id: k.text("Kennung")? };
            let value = k.value("Wert").filter(|v| v.1.len() <= 1024 && link.points(v))?;
            (valid_ext(&link.ext) && valid_progid(&link.id)).then_some((link, value))
        };
        if let Some(e) = entry() {
            add_program(&mut out.programs, k.text("Programm").unwrap_or_default(), &e.0.ext);
            out.links.push(e);
        }
    }
    Some(out)
}

fn add_program(list: &mut Vec<(String, BTreeSet<String>)>, name: String, ext: &str) {
    match list.iter_mut().find(|p| p.0 == name) {
        Some(p) => {
            p.1.insert(ext.into());
        }
        None => list.push((name, BTreeSet::from([ext.into()]))),
    }
}

/// Eigene Sicherung löschen, danach auch die leeren Schlüssel darüber.
fn forget(scope: Scope, id: &str) {
    if !valid_backup(id) {
        return;
    }
    if let Some((k, _)) = own_key(scope, BACKUP) {
        unsafe {
            let _ = RegDeleteTreeW(k.0, &HSTRING::from(id));
        }
    }
    let root = if scope == Scope::User { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE };
    // Die Einstellungen des Benutzers liegen in PRODUCT; der Schlüssel bleibt, solange etwas darin steht.
    for path in [BACKUP, PRODUCT] {
        if !Key::read(scope, path).is_some_and(|k| k.keys().is_empty() && k.values().is_empty()) {
            break;
        }
        unsafe {
            let _ = RegDeleteKeyExW(root, &HSTRING::from(path), KEY_WOW64_64KEY.0, None);
        }
    }
}

// ---------------------------------------------------------------------------
// Bereinigen und Rückgängig in einem Zweig

/// Rückgabewerte des Aufrufs mit Administratorrechten.
const DONE: i32 = 0;
const NOTHING: i32 = 1;
const FAILED: i32 = 2;
const REFUSED: i32 = 3;

/// Verweise entfernen, vorher sichern. Prüft jede Angabe selbst. Liefert die Nummer der Sicherung.
fn clean(scope: Scope, backup: Option<&str>, pairs: &[(String, String)]) -> Result<String, i32> {
    if pairs.len() > MAX_PAIRS || !pairs.iter().all(|(ext, id)| valid_ext(ext) && valid_progid(id)) {
        return Err(REFUSED);
    }
    let apps = apps(scope);
    let mut found: Vec<(Link, String)> = Vec::new();
    for (ext, id) in pairs {
        let Some(d) = defect(id).filter(|d| d.machine || scope == Scope::User) else { continue };
        for l in links(scope, ext, id, &apps) {
            if !found.iter().any(|(f, _)| *f == l) {
                let name = app_title(ext, id, &apps).or_else(|| plain_name(id, d.reason, &program_key(id, &d)));
                found.push((l, name.unwrap_or_default()));
            }
        }
    }
    if found.is_empty() {
        return Err(NOTHING);
    }
    if found.len() > MAX_LINKS {
        return Err(REFUSED);
    }
    let id = save(scope, backup, &found).ok_or(FAILED)?;
    let mut removed = 0;
    for (l, _) in &found {
        removed += usize::from(l.remove());
    }
    if removed == 0 {
        forget(scope, &id);
        return Err(FAILED);
    }
    Ok(id)
}

/// Verweise einer Sicherung zurückschreiben und die Sicherung löschen.
fn restore(scope: Scope, id: &str) -> i32 {
    let Some(saved) = load(scope, id) else { return REFUSED };
    // Nur lesen heißt noch nicht, dass die Sicherung von uns stammt: dieselbe Prüfung wie beim Anlegen.
    let safe = |p: &str| Key::read(scope, p).is_some_and(|k| only_admins_write(&k));
    let own = format!(r"{BACKUP}\{id}");
    if scope == Scope::Machine {
        let entries = Key::read(scope, &own).map(|k| k.keys()).unwrap_or_default();
        if ![PRODUCT, BACKUP, &own].iter().all(|p| safe(p)) || !entries.iter().all(|n| safe(&format!(r"{own}\{n}"))) {
            return REFUSED;
        }
    }
    let mut ok = true;
    for (l, v) in &saved.links {
        // Ohne den Schlüssel der Kennung zeigte der Verweis ins Leere.
        if scope == Scope::User || Key::read(scope, &format!(r"{CLASSES}\{}", l.id)).is_some() {
            ok &= l.restore(v);
        }
    }
    if !ok {
        // Sicherung behalten: Ein zweiter Versuch schreibt nur, was noch fehlt.
        return FAILED;
    }
    forget(scope, id);
    DONE
}

// ---------------------------------------------------------------------------
// Aufruf mit Administratorrechten

/// Ganz am Anfang von `main`, vor allem anderen. None = gewöhnlicher Start.
pub fn elevated_main() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    let what = args.next()?;
    let clean_up = what == ARG_CLEAN;
    if !clean_up && what != ARG_UNDO {
        return None;
    }
    let Some(args) = args.map(|a| a.into_string().ok()).collect::<Option<Vec<String>>>() else { return Some(REFUSED) };
    Some(match args.as_slice() {
        [id] if !clean_up => restore(Scope::Machine, id),
        list if clean_up && !list.is_empty() && list.len() % 2 == 0 => {
            let pairs: Vec<_> = list.chunks_exact(2).map(|p| (p[0].clone(), p[1].clone())).collect();
            clean(Scope::Machine, None, &pairs).map_or_else(|code| code, |_| DONE)
        }
        _ => REFUSED,
    })
}

/// Gehört der Benutzer selbst zu den Administratoren? Gilt auch ohne erhöhte Rechte; Windows führt die Gruppe
/// dann nur „zum Verweigern“.
pub fn is_admin_user() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenGroups, None, 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        let ok = GetTokenInformation(token, TokenGroups, Some(buf.as_mut_ptr().cast()), len, &mut len).is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return false;
        }
        let groups = buf.as_ptr().cast::<TOKEN_GROUPS>();
        let list = std::slice::from_raw_parts((&raw const (*groups).Groups).cast::<SID_AND_ATTRIBUTES>(), (*groups).GroupCount as usize);
        list.iter().any(|g| IsWellKnownSid(g.Sid, WinBuiltinAdministratorsSid).as_bool())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Elevated {
    Exit(i32),
    /// Der Benutzer hat die Abfrage von Windows abgebrochen.
    Canceled,
    Failed,
}

/// Diese Exe mit Administratorrechten starten und auf ihr Ende warten. `approved` = der Benutzer hat zugestimmt.
fn elevate(hwnd: HWND, params: &str, approved: &AtomicBool) -> Elevated {
    let Ok(exe) = std::env::current_exe() else { return Elevated::Failed };
    let (exe, params) = (HSTRING::from(exe.as_os_str()), HSTRING::from(params));
    // Arbeitsordner von Windows: Dort kann niemand eine fremde Bibliothek ablegen.
    let mut dir = [0u16; 260];
    unsafe { GetSystemDirectoryW(Some(&mut dir[..259])) };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        ..Default::default()
    };
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut info) {
            return if e.code() == ERROR_CANCELLED.to_hresult() { Elevated::Canceled } else { Elevated::Failed };
        }
        approved.store(true, Ordering::Relaxed);
        if info.hProcess.is_invalid() {
            return Elevated::Failed;
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = FAILED as u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        Elevated::Exit(code as i32)
    }
}

// ---------------------------------------------------------------------------
// Aufruf aus der Oberfläche (blockiert, also in einem eigenen Thread)

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Dateitypen, die jetzt in Ordnung sind, und alle; Nummer der Sicherung.
    Cleaned { done: usize, all: usize, backup: Option<String> },
    /// Zurückgeschrieben; so viele neuere Einträge blieben.
    Restored { kept: usize },
    /// Inzwischen ist alles in Ordnung.
    Nothing,
    Canceled,
    Failed,
}

/// In einem eigenen Thread ausführen, was `ShellExecuteEx` braucht (COM).
pub fn with_com<R>(f: impl FnOnce() -> R) -> R {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let r = f();
        if com {
            CoUninitialize();
        }
        r
    }
}

/// Bereinigt die Programme: zuerst mit Administratorrechten, damit bei „Abbrechen“ noch nichts geändert ist.
pub fn run(hwnd: HWND, programs: &[Program], approved: &AtomicBool) -> Outcome {
    let entries: Vec<&Entry> = programs.iter().flat_map(|p| &p.entries).collect();
    let open = || -> BTreeSet<&str> { entries.iter().filter(|e| e.links.iter().any(|l| l.read().is_some())).map(|e| e.ext.as_str()).collect() };
    if open().is_empty() {
        return Outcome::Nothing;
    }
    let pairs = |scope: Scope| -> Vec<(String, String)> {
        entries.iter().filter(|e| e.links.iter().any(|l| l.scope == scope)).map(|e| (e.ext.clone(), e.id.clone())).collect()
    };
    let machine = pairs(Scope::Machine);
    let mut backup = None;
    if !machine.is_empty() {
        let before = backups(Scope::Machine);
        // Kennungen enthalten weder Anführungszeichen noch „\“: Sie lassen sich nicht aus dem Aufruf lösen.
        let mut list = String::new();
        for (ext, id) in machine.iter().take(MAX_PAIRS) {
            let one = format!(" \"{ext}\" \"{id}\"");
            if list.len() + one.len() <= MAX_ARGS {
                list += &one;
            }
        }
        match elevate(hwnd, &format!("{ARG_CLEAN}{list}"), approved) {
            Elevated::Canceled => return Outcome::Canceled,
            Elevated::Exit(DONE) => backup = backups(Scope::Machine).into_iter().find(|b| !before.contains(b)),
            _ => {}
        }
    }
    let user = pairs(Scope::User);
    if !user.is_empty() {
        backup = clean(Scope::User, backup.as_deref(), &user).ok().or(backup);
    }
    crate::setup::associations_changed();
    let exts: BTreeSet<&str> = entries.iter().map(|e| e.ext.as_str()).collect();
    match exts.len() - open().len() {
        // Nichts gelungen, aber etwas gesichert: Ein Teil der Verweise ist weg, also „0 von n“.
        0 if backup.is_none() => Outcome::Failed,
        done => Outcome::Cleaned { done, all: exts.len(), backup },
    }
}

fn backups(scope: Scope) -> Vec<String> {
    let mut v = Key::read(scope, BACKUP).map(|k| k.keys()).unwrap_or_default();
    v.retain(|id| valid_backup(id));
    v
}

/// Gibt es eine Sicherung für alle Benutzer? (Hinweis nach der Deinstallation)
pub fn machine_backup() -> bool {
    !backups(Scope::Machine).is_empty()
}

/// Lässt sich eine Bereinigung rückgängig machen?
pub fn has_backup() -> bool {
    !backups(Scope::User).is_empty() || machine_backup() && is_admin_user()
}

/// Die letzte Bereinigung, die sich noch rückgängig machen lässt. Ohne Administratorrechte nur die eigene.
pub fn last_backup() -> Option<Saved> {
    let mut ids = backups(Scope::User);
    let admin = is_admin_user();
    if admin {
        ids.extend(backups(Scope::Machine));
    }
    ids.sort();
    ids.last().and_then(|id| backup(id, admin))
}

fn backup(id: &str, admin: bool) -> Option<Saved> {
    let machine = admin.then(|| load(Scope::Machine, id)).flatten();
    match (machine, load(Scope::User, id)) {
        (Some(mut m), Some(u)) => {
            for (name, exts) in u.programs {
                exts.iter().for_each(|e| add_program(&mut m.programs, name.clone(), e));
            }
            m.links.extend(u.links);
            Some(m)
        }
        (m, u) => m.or(u),
    }
}

/// Eine Bereinigung zurücknehmen, wie `run` zuerst mit Administratorrechten.
pub fn undo(hwnd: HWND, saved: &Saved, approved: &AtomicBool) -> Outcome {
    if saved.needs_admin() {
        match elevate(hwnd, &format!("{ARG_UNDO} {}", saved.id), approved) {
            Elevated::Exit(DONE) => {}
            Elevated::Canceled => return Outcome::Canceled,
            _ => return Outcome::Failed,
        }
    }
    if saved.links.iter().any(|(l, _)| l.scope == Scope::User) && restore(Scope::User, &saved.id) != DONE {
        return Outcome::Failed;
    }
    crate::setup::associations_changed();
    let kept: BTreeSet<&str> = saved.links.iter().filter(|(l, _)| l.read().is_none()).map(|(l, _)| l.ext.as_str()).collect();
    Outcome::Restored { kept: kept.len() }
}
