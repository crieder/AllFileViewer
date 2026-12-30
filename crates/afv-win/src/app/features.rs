//! Aktionen auf der aktuellen Datei: Editor, Papierkorb, Zielordner, Kopieren,
//! PDF-Suche, Kontextmenü, Hinweise.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use afv_core::pdf::Hit;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::core::PCWSTR;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};

use super::status::Notice;
use super::*;
use crate::actions;
use afv_core::keys;

pub const TIMER_TOAST: usize = 2;
pub const TIMER_UPDATE: usize = 3;
/// Viertelstündlich: Ist die Nutzungsstatistik wieder fällig (alle 3 Stunden), wenn AFV lange läuft?
pub const TIMER_USAGE: usize = 6;
const USAGE_POLL_MS: u32 = 15 * 60 * 1000;
/// Strg+D: Sekundentakt, bis die Standard-App gesetzt ist (Assistent).
pub const TIMER_DEFAULT: usize = 5;
/// So lange wartet der Assistent auf die Einstellung.
const DEFAULT_WAIT: std::time::Duration = std::time::Duration::from_secs(300);
const TOAST_TIME: u32 = 4000;
const ERROR_TIME: u32 = 10_000;
/// Größte Pixelzahl beim Kopieren eines Bildes in die Zwischenablage.
const COPY_MAX_PX: u64 = 50_000_000;
/// Auflösung beim Kopieren einer PDF-Seite.
const COPY_DPI: f32 = 200.0;

/// Laufende Textsuche im PDF.
pub struct Search {
    pub text: String,
    pub hit: Option<Hit>,
    pub busy: bool,
    pub status: String,
}

// Befehle des Kontextmenüs.
const CMD_EDIT: usize = 1;
use super::clean::CMD_OPEN_WITH;
const CMD_EXPLORER: usize = 3;
const CMD_COPY: usize = 4;
const CMD_COPY_PATH: usize = 5;
const CMD_ROT_RIGHT: usize = 6;
const CMD_ROT_LEFT: usize = 7;
const CMD_RECYCLE: usize = 8;
const CMD_PROPS: usize = 9;
const CMD_INFO: usize = 10;
const CMD_STRIP: usize = 11;
const CMD_FULL: usize = 12;
const CMD_DEFAULT: usize = 13;
const CMD_HELP: usize = 14;
const CMD_ZOOM_IN: usize = 15;
const CMD_ZOOM_OUT: usize = 16;
const CMD_FIT: usize = 17;
const CMD_ACTUAL: usize = 18;
const CMD_WIDTH: usize = 19;
const CMD_PASTE: usize = 20;
const CMD_UPDATE: usize = 21;
const CMD_EXTRACT: usize = 22;
const CMD_NEW_WINDOW: usize = 23;
const CMD_NAV: usize = 24;
const CMD_OCR_HINT: usize = 25;
const CMD_CODE: usize = 26;
const CMD_UNDO_CLEAN: usize = 27;
const CMD_NAME: usize = 28;
const CMD_EVENT_QR: usize = 29;
/// Darstellung: `CMD_THEME + Wert` (0 dunkel, 1 hell, 2 wie Windows).
const CMD_THEME: usize = 30;
/// Sprache: `CMD_LANG + Wert` (0 wie Windows, 1 Deutsch, 2 Englisch).
const CMD_LANG: usize = 40;
/// Einstellung: Hinweis nach der Texterkennung ohne Rahmen (0 = aus).
const OCR_HINT_SETTING: &str = "TexterkennungHinweis";
/// Rasteransicht: `CMD_GRID + Taste` (1 = Einzelansicht, 16 = 4 × 4 ohne eigene Taste).
const CMD_GRID: usize = 100;
/// Untermenü Rasteransicht: Taste, Beschriftung (Zeilen × Spalten), Kürzel.
const GRID_MENU: [(u32, &str, &str); 7] =
    [(1, "1", "1"), (2, "1 × 2", "2"), (3, "1 × 3", "3"), (4, "2 × 2", "4"), (6, "2 × 3", "6"), (9, "3 × 3", "9"), (16, "4 × 4", "")];

/// Kürzel der Menübefehle, aus afv_core::keys (dort prüft ein Test, dass die Hilfe sie zeigt).
const KEYS: &[(usize, &str)] = &[
    (CMD_NEW_WINDOW, keys::NEW_WINDOW),
    (CMD_EDIT, keys::EDIT),
    (CMD_OPEN_WITH, keys::OPEN_WITH),
    (CMD_FULL, keys::FULL),
    (CMD_INFO, keys::INFO),
    (CMD_NAV, keys::NAV),
    (CMD_STRIP, keys::STRIP),
    (CMD_CODE, keys::CODE),
    (CMD_ROT_RIGHT, keys::ROT_RIGHT),
    (CMD_ROT_LEFT, keys::ROT_LEFT),
    (CMD_EXPLORER, keys::EXPLORER),
    (CMD_NAME, keys::RENAME),
    (CMD_EVENT_QR, keys::EVENT_QR),
    (CMD_COPY, keys::COPY),
    (CMD_COPY_PATH, keys::COPY_PATH),
    (CMD_EXTRACT, keys::EXTRACT),
    (CMD_PASTE, keys::PASTE),
    (CMD_RECYCLE, keys::RECYCLE),
    (CMD_PROPS, keys::PROPS),
    (CMD_DEFAULT, keys::DEFAULT),
    (CMD_UPDATE, keys::UPDATE),
    (CMD_HELP, keys::HELP),
    (CMD_ZOOM_IN, keys::ZOOM_IN),
    (CMD_ZOOM_OUT, keys::ZOOM_OUT),
    (CMD_FIT, keys::FIT),
    (CMD_ACTUAL, keys::ACTUAL),
    (CMD_WIDTH, keys::WIDTH),
];

/// Code gliedern ist an, solange es nicht ausgeschaltet wurde.
fn code_structure() -> bool {
    crate::setup::setting_dword(crate::textdoc::STRUCTURE_SETTING) != Some(0)
}

fn key(cmd: usize) -> String {
    KEYS.iter().find(|k| k.0 == cmd).map(|k| keys::label(k.1)).unwrap_or_default()
}

/// Untermenü mit drei Werten einer Einstellung (0, 1, 2; ohne Eintrag gilt 0).
fn choice(text: &str, setting: &str, default: u32, first: usize, values: [(u32, &str); 3]) -> crate::menu::Item {
    use crate::menu::Item;
    let cur = crate::setup::setting_dword(setting).filter(|v| *v <= 2).unwrap_or(default);
    Item::sub(text, values.iter().map(|&(v, name)| Item::new(first + v as usize, name, "").checked(cur == v)).collect())
}

impl App {
    pub(super) fn cur_path(&self) -> Option<PathBuf> {
        self.cur().map(|d| d.path.clone())
    }

    /// Nach dem Start: Sind Update-Suche oder Nutzungsstatistik fällig, warten sie, bis alles geladen ist.
    pub(crate) fn check_update(&mut self) {
        self.update_due |= crate::update::due();
        self.usage_due |= crate::usage::due();
        // Nur beim ersten Aufruf nach dem Start fällig; spätere Aufrufe lassen einen offenen Hinweis stehen.
        self.installed_from = self.installed_from.take().or_else(crate::update::installed_from);
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_USAGE, USAGE_POLL_MS, None);
        }
        if self.update_due || self.usage_due || self.installed_from.is_some() {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_UPDATE, 1000, None);
            }
        }
    }

    /// Lange Läufe: wird die Statistik fällig, wie beim Start im Leerlauf senden.
    pub(super) fn usage_poll(&mut self) {
        if !self.usage_due && crate::usage::due() {
            self.usage_due = true;
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_UPDATE, 1000, None);
            }
        }
    }

    /// Sekundentakt nach dem Start: Erst wenn die Dekoder eine Weile ruhen und nichts mehr
    /// gezeichnet werden muss, startet die Suche (sie stört dann das Öffnen nicht).
    pub(super) fn update_idle(&mut self) {
        if !(self.update_due || self.usage_due || self.installed_from.is_some()) || self.last_output.elapsed() < std::time::Duration::from_millis(1500) || self.needs_frame() {
            return;
        }
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_UPDATE);
        }
        // Erst den Hinweis „Update installiert“, wenn die Datei fertig gezeigt ist.
        if let Some(from) = self.installed_from.take() {
            crate::updatedlg::show_installed(self.hwnd, &from);
            crate::update::mark_seen();
        }
        if std::mem::take(&mut self.update_due) {
            crate::update::check(self.sink.clone(), false);
        }
        if std::mem::take(&mut self.usage_due) {
            crate::usage::report();
        }
    }

    /// Beim Beenden (ESC, X, Alt+F4): geladenes Update jetzt installieren? Nur das letzte offene
    /// Fenster fragt.
    pub(super) fn confirm_exit(&mut self) {
        if self.install_on_exit.is_some() || crate::instance::other_window(self.hwnd) {
            return;
        }
        // Auch wenn ein anderes, schon geschlossenes Fenster das Update geladen hat.
        let Some((r, exe)) = self.update.clone().or_else(crate::update::prepared) else { return };
        if crate::update::ask(self.hwnd, &r) == Some(true) {
            self.install_on_exit = Some(exe);
        }
    }

    /// Strg+U: gefundenes Update laden und installieren (das Fenster schließt die Installation),
    /// sonst sofort nachsehen.
    pub(super) fn start_update(&mut self) {
        // Bleibt gemerkt: schlägt der Download fehl, kann Strg+U es noch einmal versuchen.
        match self.update.clone() {
            Some((r, exe)) => {
                if crate::update::ask(self.hwnd, &r) == Some(true) {
                    self.install_now(&r, &exe);
                }
            }
            None if crate::update::installed() => {
                self.toast(t("Suche nach Updates …", "Checking for updates…"));
                self.update_manual = true;
                crate::update::check(self.sink.clone(), true);
            }
            None => crate::update::inform(
                self.hwnd,
                t("Windows Portable aktualisiert sich nicht automatisch. Im Startfenster lässt sich AllroundFileViewer für diesen Benutzer installieren; danach kommen Updates von selbst.", "Windows Portable does not update automatically. You can install AllroundFileViewer for this user from the start window; after that, updates arrive on their own."),
                false,
                true,
            ),
        }
    }

    /// Geladenes Update jetzt installieren (das Setup schließt die Fenster und startet neu).
    pub(super) fn install_now(&mut self, r: &afv_core::update::Release, exe: &Path) {
        self.toast(tr!("Version {} wird installiert …", "Installing version {}…", r.version));
        // Die Stelle in der Datei sichern, bevor das Setup das Programm ersetzt und neu startet.
        self.save_state(true);
        if let Err(e) = crate::update::run_installer(exe, true) {
            self.toast_error(tr!("Update fehlgeschlagen: {e}", "Update failed: {e}"));
        }
    }

    /// Rückmeldung nach dem Kopieren: Meldung, kurzes Aufblitzen und ein leiser Klick.
    pub(super) fn copied(&mut self, msg: impl Into<String>) {
        self.toast(msg);
        self.flash = Some(Instant::now());
        actions::click_sound();
    }

    pub(super) fn toast(&mut self, msg: impl Into<String>) {
        self.show_toast(msg.into(), Sign::Done, TOAST_TIME);
    }

    /// Hinweis ohne Haken: Es ist nichts geschehen, aber auch nichts fehlgeschlagen.
    pub(super) fn toast_info(&mut self, msg: impl Into<String>) {
        self.show_toast(msg.into(), Sign::Info, TOAST_TIME);
    }

    /// Fehler nie als Dialog: Hinweis im Fenster, verschwindet von selbst oder mit ESC.
    pub(crate) fn toast_error(&mut self, msg: impl Into<String>) {
        self.show_toast(msg.into(), Sign::Warn, ERROR_TIME);
    }

    /// Meldung mit Knopf: bleibt 30 Sekunden, auf Wunsch mit Warnsymbol.
    pub(super) fn show_notice(&mut self, msg: String, warn: bool, notice: Notice) {
        self.show_toast(msg, if warn { Sign::Warn } else { Sign::Done }, 1000);
        self.notice = Some(notice);
    }

    /// Zeitgeber der Meldung. Eine mit Knopf zählt im Sekundentakt und ruht unter der Maus und mit Fokus.
    pub(super) fn toast_tick(&mut self) {
        let held = self.status.hover == Some(status::StatusBtn::Notice) || self.focus == Some(Focus::Notice);
        match &mut self.notice {
            Some(_) if held => {}
            Some(n) if n.left > 1 => n.left -= 1,
            _ => self.toast_expired(),
        }
    }

    pub(super) fn show_toast(&mut self, msg: String, sign: Sign, ms: u32) {
        self.drop_notice();
        self.toast = Some((msg, sign));
        // Vollbild: die Statuszeile blendet sich für die Meldung ein.
        self.status.shown |= self.status_auto();
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_TOAST, ms, None);
        }
        self.dirty = true;
    }

    pub(super) fn toast_expired(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TOAST);
        }
        self.toast = None;
        self.drop_notice();
        self.dirty = true;
        self.status_hide_later();
    }

    fn drop_notice(&mut self) {
        self.notice = None;
        // Der Knopf ist weg: Der Fokus geht zurück zum Dokument.
        if self.focus == Some(Focus::Notice) {
            self.set_focus(None);
        }
    }

    pub(super) fn edit(&self) {
        if let Some(p) = self.cur_path() {
            actions::open_in_default(self.hwnd, &p);
        }
    }

    /// Hilfe → Über: Hinweise oder Lizenzen Dritter aus dem Programmordner zeigen.
    pub(super) fn open_notices(&mut self, file: &str) {
        let path = shell::exe_dir().join(file);
        if path.exists() {
            self.open(path, None);
        } else {
            self.toast_error(tr!("{file} fehlt im Programmordner.", "{file} is missing in the program folder."));
        }
    }

    /// Datei für Strg+D: die angezeigte, im Startfenster die zuletzt angesehene.
    pub(super) fn default_target(&self) -> Option<PathBuf> {
        self.cur_path().or_else(|| self.store.current().map(|c| c.path.clone()).filter(|p| p.exists()))
    }

    /// Strg+D: Viewer für die Endung bereitstellen (nur HKCU). Hat der Benutzer für sie noch nichts
    /// gewählt, gilt der Viewer sofort. Sonst zeigt Windows seine Auswahl mit „Immer“, und der
    /// Assistent meldet, sobald es geklappt hat.
    pub(super) fn make_default(&mut self) {
        // Ohne Datei: die Seite „Standard-Apps“ von Windows.
        let Some(p) = self.default_target() else {
            crate::setup::open_default_apps();
            return;
        };
        // Auch unbekannte Endungen, nur keine, die Windows ausführt (.exe, .lnk …).
        let known = |e: &str| kind_of(Path::new(&format!("a.{e}"))).is_some();
        let Some(ext) = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).filter(|e| known(e) || !crate::setup::is_dangerous(e)) else {
            self.toast_info(t("Für diesen Dateityp nicht möglich.", "Not possible for this file type."));
            return;
        };
        if let Err(e) = crate::setup::prepare_default(&ext) {
            self.toast_error(tr!("Registrierung fehlgeschlagen: {e}", "Registration failed: {e}"));
            return;
        }
        if crate::setup::is_default_for(&ext) {
            self.toast(tr!("{} ist schon Standard für .{ext}.", "{} is already the default for .{ext}.", afv_core::PRODUCT_NAME));
            return;
        }
        if let Some(old) = crate::setup::dead_end(&ext) {
            let main = tr!("{} als Standard für .{ext} festlegen?", "Set {} as the default for .{ext}?", afv_core::PRODUCT_NAME);
            let text = tr!(
                "Bisher öffnet „{old}“ diese Dateien. Windows bietet dafür keine andere Auswahl an, deshalb wird die Zuordnung gelöscht und neu gesetzt. Andere Dateitypen bleiben, wie sie sind.",
                "So far “{old}” opens these files. Windows offers no other choice here, so the association is deleted and set again. Other file types stay as they are."
            );
            if !actions::ask(self.hwnd, &main, &text, t("Als Standard festlegen", "Set as default"), true) {
                return;
            }
            if !crate::setup::clear_dead_end(&ext) {
                self.toast_error(tr!("Windows lässt das für .{ext} nicht zu, „{old}“ bleibt Standard.", "Windows does not allow this for .{ext}, “{old}” stays the default."));
                return;
            }
        }
        self.dirty = true;
        if crate::setup::set_class_default(&ext) {
            self.copied(tr!("{} ist jetzt Standard für .{ext}.", "{} is now the default for .{ext}.", afv_core::PRODUCT_NAME));
            return;
        }
        let hint = if !actions::choose_default(self.hwnd, &p) {
            // Ohne Auswahlfenster: der Weg über die Eigenschaften der Datei.
            actions::properties(self.hwnd, &p);
            t("Klicke auf „Ändern …“, wähle „AllroundFileViewer“ und bestätige.", "Click “Change…”, choose “AllroundFileViewer” and confirm.")
        } else if crate::setup::has_always_button() {
            t("Wähle „AllroundFileViewer“ und dann „Immer“.", "Choose “AllroundFileViewer”, then “Always”.")
        } else {
            t("Wähle „AllroundFileViewer“, setze den Haken bei „Immer“ und klicke auf „OK“.", "Choose “AllroundFileViewer”, tick “Always” and click “OK”.")
        };
        self.default_wait = Some((ext.clone(), Instant::now()));
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_DEFAULT, 1000, None);
        }
        self.show_toast(hint.to_string(), Sign::Done, 30_000);
    }

    /// Assistent nach Strg+D: gesetzt? Dann melden und das Fenster nach vorne holen.
    pub(super) fn default_tick(&mut self) {
        let done = self.default_wait.as_ref().map(|(ext, t0)| (crate::setup::is_default_for(ext), t0.elapsed() > DEFAULT_WAIT));
        match done {
            Some((false, false)) => return,
            Some((true, _)) => {
                let ext = self.default_wait.as_ref().map(|(e, _)| e.clone()).unwrap_or_default();
                self.copied(tr!("Geschafft: {} ist jetzt Standard für .{ext}.", "Done: {} is now the default for .{ext}.", afv_core::PRODUCT_NAME));
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
            }
            _ => {}
        }
        self.default_wait = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_DEFAULT);
        }
    }

    pub(super) fn rotate(&mut self, quarter: i32) {
        self.with_view(|v| v.rotate(quarter));
    }

    // -----------------------------------------------------------------------
    // Papierkorb und Zielordner

    pub(super) fn recycle_current(&mut self) {
        let Some(p) = self.cur_path() else { return };
        let bin = actions::has_recycle_bin(&p);
        if !bin {
            let name = crate::shell::name(&p);
            if !actions::ask(self.hwnd, t("Die Datei wird endgültig gelöscht.", "The file will be permanently deleted."), &name, t("Löschen", "Delete"), false) {
                return;
            }
        }
        // Der Vorschauhandler hält die Datei offen: vorher freigeben (startet bei Fehlschlag neu).
        self.close_previews();
        if actions::recycle(self.hwnd, &p, bin) {
            self.remove_current(&p, if bin { t("In den Papierkorb verschoben", "Moved to the Recycle Bin") } else { t("Endgültig gelöscht", "Permanently deleted") }.into());
        } else {
            self.toast_error(t("Löschen fehlgeschlagen (Datei geöffnet oder schreibgeschützt?)", "Deleting failed (file open or write-protected?)"));
        }
    }

    /// Alt+Ziffer 1–9: in den Zielordner verschieben; ohne Ziel erst einen wählen.
    pub(super) fn move_current(&mut self, slot: usize) {
        let Some(p) = self.cur_path() else { return };
        // Ziel fehlt oder ist verschwunden (Laufwerk ab): neu wählen.
        let target = match self.targets[slot].clone().filter(|t| t.is_dir()) {
            Some(t) => t,
            None => match self.choose_target(slot) {
                Some(t) => t,
                None => return,
            },
        };
        self.move_to_dir(&p, &target);
    }

    pub(super) fn move_to_dir(&mut self, p: &Path, target: &Path) {
        // Der Vorschauhandler hält die Datei offen: vorher freigeben (startet bei Fehlschlag neu).
        self.close_previews();
        if actions::move_to(self.hwnd, p, target) {
            let name = crate::shell::name(&target);
            self.remove_current(p, tr!("Verschoben nach „{name}“", "Moved to “{name}”"));
        } else {
            self.toast_error(t("Verschieben fehlgeschlagen (Ziel nicht erreichbar oder Datei geöffnet?)", "Moving failed (target not reachable or file open?)"));
        }
    }

    /// Umschalt+Ziffer: Zielordner festlegen.
    pub(super) fn choose_target(&mut self, slot: usize) -> Option<PathBuf> {
        let title = tr!("Zielordner für Taste {}", "Target folder for key {}", slot + 1);
        let dir = actions::pick_folder(self.hwnd, &title)?;
        self.targets[slot] = Some(dir.clone());
        save_targets(&self.targets);
        let name = crate::shell::name(&dir);
        self.toast(tr!("Taste {}: „{name}“", "Key {}: “{name}”", slot + 1));
        Some(dir)
    }

    /// Die Datei ist weg (Papierkorb, verschoben): Nachbarin zeigen.
    pub(super) fn remove_current(&mut self, path: &Path, msg: String) {
        if let Some(id) = self.current.take() {
            self.drop_docs(&[id]);
        }
        self.view = None;
        self.search = None;
        self.thumbs.remove(path);
        self.files.retain(|f| !shell::same_file(f, path));
        if self.files.is_empty() {
            // Ordnerliste noch nicht da oder leer: neu lesen.
            self.list_folder(path.to_path_buf());
        } else {
            self.index = self.index.min(self.files.len() - 1);
            let next = self.files[self.index].clone();
            self.open(next, None);
        }
        self.update_title();
        self.toast(msg);
    }

    // -----------------------------------------------------------------------
    // Zwischenablage

    pub(super) fn copy(&mut self) {
        if self.copy_selection() {
            return;
        }
        let Some(page) = self.view.as_ref().map(|v| v.current_page()) else {
            // Bild noch ohne Ansicht: trotzdem ganz kopieren.
            self.copy_page(0, None, false);
            return;
        };
        self.copy_page(page, None, false);
    }

    /// Seite bzw. Bild in die Zwischenablage; `crop` (Anteile) nur ein Ausschnitt davon.
    /// `ocr`: der Ausschnitt geht an die Texterkennung statt in die Zwischenablage.
    pub(super) fn copy_page(&mut self, page: usize, crop: Option<[f32; 4]>, ocr: bool) {
        self.set_ocr_copy(ocr);
        let Some(d) = self.cur() else { return };
        let (id, path, kind) = (d.id, d.path.clone(), d.kind);
        match kind {
            Kind::Image => self.images.push(id, ImageJob::Copy { path, max_px: COPY_MAX_PX }),
            _ => {
                let Some(&(pw, ph)) = self.cur().and_then(|d| d.pts.get(page)) else { return };
                // Rasterseiten in Originalgröße, Vektorseiten mit 200 dpi; ein Ausschnitt einer
                // Vektorseite so fein, als wäre er die ganze Seite.
                let mut s = if kind.is_vector() { COPY_DPI / 72.0 } else { 96.0 / 72.0 };
                let mut limit = PDF_MAX_PX as f32;
                if let (true, Some(f)) = (kind.is_vector(), crop) {
                    s /= f[2].max(f[3]).max(0.05);
                    limit *= 2.0;
                }
                let longest = pw.max(ph) * s;
                if longest > limit {
                    s *= limit / longest;
                }
                let area = pw * ph * s * s;
                if area > COPY_MAX_PX as f32 {
                    s *= (COPY_MAX_PX as f32 / area).sqrt();
                }
                let (w, h) = (((pw * s) as u32).max(1), ((ph * s) as u32).max(1));
                self.pdf.push(id, DocJob::Copy { page, w, h });
            }
        }
    }

    pub(super) fn copy_ready(&mut self, doc: DocId, w: u32, h: u32, data: Vec<u8>) {
        let ocr = self.take_ocr_copy();
        let Some(p) = self.docs.iter().find(|d| d.id == doc).map(|d| d.path.clone()) else { return };
        let (w, h, data, cropped) = self.crop_copy(w, h, data);
        // Texterkennung im Rahmen: der Text kommt als CopyText und wird dann kopiert.
        if ocr {
            if data.is_empty() {
                self.toast_error(t("Texterkennung fehlgeschlagen", "Text recognition failed"));
            } else {
                crate::ocr::spawn_copy(self.sink.clone(), doc, w, h, data);
            }
            return;
        }
        // Leere Pixel: Dekodieren ist fehlgeschlagen. Ein Ausschnitt kommt ohne die Datei.
        let file = (!cropped).then_some(p.as_path());
        let ok = !data.is_empty() && actions::copy_to_clipboard(self.hwnd, file, Some((w, h, &data)));
        if ok {
            self.copied(if cropped { t("Ausschnitt kopiert", "Section copied") } else { t("Kopiert", "Copied") });
        } else {
            self.toast_error(t("Kopieren fehlgeschlagen", "Copying failed"));
        }
    }

    /// Nach der Texterkennung ohne Rahmen: Hinweis, dass der ganze Text der Seite kopiert wurde
    /// (abschaltbar im Dialog und unter Menü › Einstellungen).
    pub(super) fn ocr_hint(&mut self) {
        if crate::setup::setting_dword(OCR_HINT_SETTING) == Some(0) {
            return;
        }
        self.dirty = true;
        if actions::hint_dialog(
            self.hwnd,
            t("Ganzer Text kopiert", "Whole text copied"),
            t(
                "Es war kein Bereich markiert: Der gesamte Text der Seite ist jetzt in der Zwischenablage.\n\n\
                 Nur einen Teil erkennen: vorher mit der Maus einen Rahmen um den Bereich ziehen, dann Strg+Umschalt+T.",
                "No area was selected: the whole text of the page is now in the clipboard.\n\n\
                 To recognize only a part, first draw a frame around it with the mouse, then press Ctrl+Shift+T.",
            ),
        ) {
            let _ = crate::setup::set_setting_dword(OCR_HINT_SETTING, 0);
        }
    }

    /// Strg+N: weiteres Fenster (eigener Prozess, Startfenster).
    pub(super) fn new_window(&mut self) {
        if let Ok(exe) = std::env::current_exe() {
            if let Err(e) = std::process::Command::new(exe).spawn() {
                self.toast_error(tr!("Neues Fenster: {e}", "New window: {e}"));
            }
        }
    }

    pub(super) fn copy_path(&mut self) {
        if let Some(p) = self.cur_path() {
            actions::copy_text(self.hwnd, &p.to_string_lossy());
            self.copied(tr!("Dateipfad kopiert: {}", "File path copied: {}", p.display()));
        }
    }

    // -----------------------------------------------------------------------
    // PDF-Suche

    pub(super) fn start_search(&mut self) {
        if self.cur().is_some_and(|d| d.kind == Kind::Pdf) {
            if self.search.is_none() {
                self.search = Some(Search { text: String::new(), hit: None, busy: false, status: String::new() });
            }
            self.dirty = true;
        } else {
            self.toast_info(t("Suche gibt es nur in PDFs", "Search is only available in PDFs"));
        }
    }

    /// Tasten während der Suche. true = verbraucht.
    pub(super) fn search_key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let Some(s) = self.search.as_mut() else { return false };
        match vk {
            VK_ESCAPE => self.search = None,
            VK_RETURN => self.find(!shift),
            VK_BACK => {
                s.text.pop();
                s.hit = None;
                s.status.clear();
            }
            // Blättern bleibt möglich.
            VK_NEXT | VK_PRIOR | VK_UP | VK_DOWN | VK_F3 | VK_F11 => return false,
            // Strg+V fügt in das Suchfeld ein (statt die Zwischenablage als Datei zu öffnen).
            VK_V if ctrl => {
                let add: String = crate::paste::text().unwrap_or_default().chars().filter(|c| !c.is_control()).collect();
                let room = 200usize.saturating_sub(s.text.chars().count());
                s.text.extend(add.chars().take(room));
                s.hit = None;
                s.status.clear();
            }
            _ if ctrl => return false,
            // Alles andere kommt als WM_CHAR.
            _ => {}
        }
        self.dirty = true;
        true
    }

    pub(super) fn search_char(&mut self, c: char) {
        if let Some(s) = self.search.as_mut() {
            if !c.is_control() && s.text.chars().count() < 200 {
                s.text.push(c);
                s.hit = None;
                s.status.clear();
                self.dirty = true;
            }
        }
    }

    pub(super) fn find(&mut self, forward: bool) {
        let page = self.view.as_ref().map_or(0, |v| v.current_page());
        let Some(id) = self.current else { return };
        let Some(s) = self.search.as_mut() else { return };
        if s.text.is_empty() || s.busy {
            return;
        }
        let (page, index) = match &s.hit {
            Some(h) => (h.page, h.index),
            None => (page, -1),
        };
        s.busy = true;
        s.status = t("Suche …", "Searching…").into();
        self.pdf.push(id, DocJob::Find { query: s.text.clone(), page, index, forward });
        self.dirty = true;
    }

    pub(super) fn found(&mut self, doc: DocId, hit: Option<Hit>) {
        if Some(doc) != self.current {
            return;
        }
        let Some(s) = self.search.as_mut() else { return };
        s.busy = false;
        match hit {
            Some(h) => {
                s.status.clear();
                let pts = self.cur().and_then(|d| d.pts.get(h.page).copied());
                if let (Some(v), Some((_, ph)), Some(r)) = (self.view.as_mut(), pts, h.rects.first()) {
                    let frac = (r[1] + r[3] / 2.0) / ph;
                    let zoom = v.zoom;
                    v.goto(h.page, frac, zoom);
                }
                if let Some(s) = self.search.as_mut() {
                    s.hit = Some(h);
                }
                self.view_changed();
            }
            None => s.status = t("Nicht gefunden", "Not found").into(),
        }
        self.dirty = true;
    }

    // -----------------------------------------------------------------------
    // Kontextmenü

    /// Kontextmenü (Rechtsklick, Menütaste mit `keyboard`, Knopf „Menü“ der Statuszeile).
    pub(super) fn show_menu(&mut self, at: crate::menu::Anchor, keyboard: bool) {
        use crate::menu::Item;
        if self.start_screen() {
            return;
        }
        // Das Eingabefeld läge sonst über der Hilfe.
        if !self.info_end_edit(true) {
            return;
        }
        self.press_settle();
        self.tips.dismiss(self.hwnd);
        let has = self.cur().is_some();
        // Verschwundene Datei: Änderungen sind gesperrt, mit Grund.
        let gone = self.cur().filter(|d| d.missing).map_or("", Self::info_lock);
        let ext = self.cur_path().and_then(|p| p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())).unwrap_or_default();
        let mut open_in = self.open_in();
        let with = std::mem::take(&mut open_in.items);
        let can_grid = self.cur().is_some_and(|d| d.kind.can_grid());
        let grid: Vec<Item> = GRID_MENU
            .iter()
            .map(|&(key, text, short)| {
                Item::new(CMD_GRID + key as usize, text, short)
                    .checked(afv_core::grid::layout(key) == self.grid)
                    .enabled(can_grid || key == 1)
            })
            .collect();
        let zoom = vec![
            Item::new(CMD_ZOOM_IN, t("Vergrößern", "Zoom in"), &key(CMD_ZOOM_IN)),
            Item::new(CMD_ZOOM_OUT, t("Verkleinern", "Zoom out"), &key(CMD_ZOOM_OUT)),
            Item::new(CMD_FIT, t("Einpassen", "Fit"), &key(CMD_FIT)),
            Item::new(CMD_ACTUAL, t("Originalgröße", "Actual size"), &key(CMD_ACTUAL)),
            Item::new(CMD_WIDTH, t("Seitenbreite", "Page width"), &key(CMD_WIDTH)),
        ];
        let texty = self.cur().is_some_and(|d| super::select::texty(d.kind));
        let mut settings = vec![
            Item::new(CMD_INFO, t("Dateiinformationen", "File information"), &key(CMD_INFO)).checked(self.show_info).enabled(has),
            Item::new(CMD_NAV, t("Navigationszeile", "Navigation bar"), &key(CMD_NAV)).checked(self.show_nav),
            Item::new(CMD_STRIP, t("Filmstreifen", "Filmstrip"), &key(CMD_STRIP)).checked(self.show_strip),
            Item::new(CMD_CODE, t("Code gliedern", "Structure code"), &key(CMD_CODE)).checked(code_structure()),
            Item::sep(),
            // In beiden Sprachen lesbar, damit man aus der falschen zurückfindet.
            choice(t("Sprache (Language)", "Language (Sprache)"), crate::setup::LANG_SETTING, 0, CMD_LANG, [
                (0, "System"),
                (1, "Deutsch"),
                (2, "English"),
            ]),
            choice(t("Darstellung", "Appearance"), crate::setup::THEME_SETTING, 0, CMD_THEME, [
                (1, t("Hell", "Light")),
                (0, t("Dunkel", "Dark")),
                (2, "System"),
            ]),
            Item::sep(),
            Item::new(CMD_OCR_HINT, t("Hinweis bei Texterkennung ohne Rahmen", "Hint when recognizing text without a frame"), "").checked(crate::setup::setting_dword(OCR_HINT_SETTING) != Some(0)),
        ];
        if crate::cleanup::has_backup() {
            settings.push(Item::sep());
            settings.push(Item::new(CMD_UNDO_CLEAN, t("Bereinigung rückgängig machen …", "Undo cleanup…"), ""));
        }
        // Gruppen: Öffnen, Ansicht, Datei, Standardviewer, Hilfe.
        let mut items = vec![
            Item::new(CMD_NEW_WINDOW, t("Neues Fenster", "New window"), &key(CMD_NEW_WINDOW)),
            Item::new(CMD_EDIT, t("Im Standardprogramm öffnen", "Open in default app"), &key(CMD_EDIT)).enabled(has),
            Item::sub(t("Öffnen in", "Open in"), with).enabled(has),
            Item::sep(),
            Item::sub(t("Rasteransicht", "Grid view"), grid).enabled(has),
            Item::sub("Zoom", zoom).enabled(self.view.is_some()),
            Item::new(CMD_FULL, t("Vollbild", "Full screen"), &key(CMD_FULL)).checked(self.fullscreen.is_some()),
            Item::new(CMD_ROT_LEFT, t("Links drehen", "Rotate left"), &key(CMD_ROT_LEFT)).enabled(has),
            Item::new(CMD_ROT_RIGHT, t("Rechts drehen", "Rotate right"), &key(CMD_ROT_RIGHT)).enabled(has),
            Item::sep(),
            Item::new(CMD_EXPLORER, t("Im Explorer anzeigen", "Show in Explorer"), &key(CMD_EXPLORER)).enabled(has),
            Item::new(CMD_COPY_PATH, t("Dateipfad kopieren", "Copy file path"), &key(CMD_COPY_PATH)).enabled(has),
            Item::new(CMD_PROPS, t("Eigenschaften", "Properties"), &key(CMD_PROPS)).enabled(has),
            Item::sep(),
            Item::new(CMD_COPY, t("Kopieren", "Copy"), &key(CMD_COPY)).enabled(has),
            Item::new(CMD_EXTRACT, t("Text erkennen und kopieren", "Recognize and copy text"), &key(CMD_EXTRACT)).enabled(texty),
            Item::new(CMD_PASTE, t("Aus Zwischenablage öffnen", "Open from clipboard"), &key(CMD_PASTE)).enabled(crate::paste::available()),
            Item::new(CMD_EVENT_QR, t("Termin als QR-Code", "Event as QR code"), &key(CMD_EVENT_QR)).locked_if(self.no_event()),
            Item::new(CMD_NAME, t("Bearbeiten", "Edit"), &key(CMD_NAME)).enabled(has).locked_if(gone),
            Item::new(CMD_RECYCLE, t("Löschen", "Delete"), &key(CMD_RECYCLE)).enabled(has).locked_if(gone),
            Item::sep(),
            Item::new(CMD_DEFAULT, if ext.is_empty() { t("Als Standard-App festlegen …", "Set as default app…").to_string() } else { tr!("Als Standard-App für .{ext} festlegen …", "Set as default app for .{ext}…") }, &key(CMD_DEFAULT)),
            Item::sep(),
            Item::sub(
                t("Einstellungen", "Settings"),
                settings,
            ),
            Item::new(CMD_UPDATE, t("Nach Updates suchen", "Check for updates"), &key(CMD_UPDATE)),
            Item::new(CMD_HELP, t("Hilfe …", "Help…"), &key(CMD_HELP)),
        ];
        // Nur bei Kalenderdateien.
        items.retain(|i| i.id != CMD_EVENT_QR || self.is_calendar());
        let d3d = self.gpu.as_ref().map(|g| g.d3d.clone());
        let cmd = crate::menu::popup(self.hwnd, d3d, items, at, keyboard);
        self.dirty = true;
        if self.open_in_run(cmd, open_in) {
            return;
        }
        let Some(cmd) = cmd else { return };
        match cmd {
            CMD_EDIT => self.edit(),
            CMD_NEW_WINDOW => self.new_window(),
            CMD_EXTRACT => self.extract_text(),
            CMD_OCR_HINT => {
                let on = crate::setup::setting_dword(OCR_HINT_SETTING) != Some(0);
                let _ = crate::setup::set_setting_dword(OCR_HINT_SETTING, u32::from(!on));
            }
            CMD_OPEN_WITH => self.open_with(),
            CMD_DEFAULT => self.make_default(),
            CMD_HELP => self.toggle_help(),
            CMD_PASTE => self.paste(),
            CMD_UPDATE => self.start_update(),
            CMD_EXPLORER => self.show_in_explorer(),
            CMD_COPY => self.copy(),
            CMD_COPY_PATH => self.copy_path(),
            CMD_ROT_RIGHT => self.rotate(1),
            CMD_ROT_LEFT => self.rotate(-1),
            CMD_RECYCLE => self.recycle_current(),
            CMD_PROPS => self.properties(),
            CMD_INFO => self.toggle_info(),
            CMD_NAV => self.toggle_nav(),
            CMD_STRIP => self.toggle_strip(),
            CMD_CODE => self.toggle_code(),
            CMD_UNDO_CLEAN => self.undo_dialog(),
            CMD_NAME => self.edit_name(),
            CMD_EVENT_QR => self.event_qr(),
            c if (CMD_THEME..CMD_THEME + 3).contains(&c) => {
                let _ = crate::setup::set_setting_dword(crate::setup::THEME_SETTING, (c - CMD_THEME) as u32);
                self.apply_theme();
            }
            c if (CMD_LANG..CMD_LANG + 3).contains(&c) => {
                let _ = crate::setup::set_setting_dword(crate::setup::LANG_SETTING, (c - CMD_LANG) as u32);
                self.apply_language();
            }
            CMD_FULL => self.toggle_fullscreen(),
            CMD_ZOOM_IN => self.zoom_center(1.25),
            CMD_ZOOM_OUT => self.zoom_center(0.8),
            CMD_FIT => self.with_view(|v| v.set_zoom(Zoom::Fit)),
            CMD_ACTUAL => self.with_view(|v| v.set_zoom(Zoom::Scale(1.0))),
            CMD_WIDTH => self.with_view(|v| v.set_zoom(Zoom::FitWidth)),
            c if c > CMD_GRID && c <= CMD_GRID + 16 => self.set_grid((c - CMD_GRID) as u32),
            _ => {}
        }
    }

    /// Umschalt+Enter: Windows-Dialog „Öffnen mit“.
    pub(super) fn open_with(&mut self) {
        if self.cur_path().is_some_and(|p| !actions::open_with(self.hwnd, &p)) {
            self.toast_error(t("Windows hat die App-Auswahl nicht geöffnet.", "Windows did not open the app selection."));
        }
    }

    /// E: Explorer mit markierter Datei.
    pub(super) fn show_in_explorer(&self) {
        if let Some(p) = self.cur_path() {
            actions::show_in_explorer(self.hwnd, &p);
        }
    }

    /// Alt+Enter: Windows-Eigenschaftendialog der Datei.
    pub(super) fn properties(&self) {
        if let Some(p) = self.cur_path() {
            actions::properties(self.hwnd, &p);
        }
    }

    pub(super) fn toggle_info(&mut self) {
        if self.start_screen() {
            return;
        }
        self.show_info = !self.show_info;
        self.views_changed();
    }

    /// N: Navigationszeile (Statuszeile unten) ein- und ausblenden.
    pub(super) fn toggle_nav(&mut self) {
        self.show_nav = !self.show_nav;
        self.views_changed();
    }

    /// Fenster mit dem Termin der Kalenderdatei als QR-Code.
    pub(super) fn event_qr(&mut self) {
        let Some(p) = self.cur_path() else { return };
        self.press_settle();
        self.tips.dismiss(self.hwnd);
        match crate::eventdlg::load(&p) {
            Ok((events, _)) if events.is_empty() => self.toast_info(t("Diese Datei enthält keinen Termin.", "This file contains no event.")),
            Ok((events, more)) => crate::eventdlg::show(self.hwnd, events, more),
            Err(e) => self.toast_error(e),
        }
    }

    /// G: Code gliedern (JSON und gepresstes XML eingerückt) oder wie in der Datei zeigen. Textdateien
    /// werden neu geladen, auch die vorgeladenen.
    pub(super) fn toggle_code(&mut self) {
        let on = !code_structure();
        let _ = crate::setup::set_setting_dword(crate::textdoc::STRUCTURE_SETTING, u32::from(on));
        let msg = if on { t("Code gegliedert", "Code structured") } else { t("Code wie in der Datei", "Code as in the file") }.to_string();
        let others: Vec<DocId> = self.docs.iter().filter(|d| d.kind == Kind::Text && Some(d.id) != self.current).map(|d| d.id).collect();
        self.drop_docs(&others);
        match self.cur().filter(|d| d.kind == Kind::Text).map(|d| d.path.clone()) {
            Some(p) => self.show_changed(&p, p.clone(), msg),
            None => self.toast(msg),
        }
    }

    /// Sprache nach der Einstellung setzen. Die Dateien werden neu geladen: ihre Angaben und Hinweise
    /// stehen noch in der alten Sprache.
    fn apply_language(&mut self) {
        let before = afv_core::lang::english();
        crate::setup::apply_language();
        if afv_core::lang::english() == before {
            return;
        }
        let others: Vec<DocId> = self.docs.iter().filter(|d| Some(d.id) != self.current).map(|d| d.id).collect();
        self.drop_docs(&others);
        if let Some(p) = self.cur_path() {
            self.show_changed(&p, p.clone(), t("Sprache: Deutsch", "Language: English").into());
        }
    }

    /// Vorgeladene Dokumente verwerfen.
    pub(super) fn drop_docs(&mut self, ids: &[DocId]) {
        self.docs.retain(|d| !ids.contains(&d.id));
        self.images.retain(|d, _| !ids.contains(&d));
        self.pdf.retain(|d, _| !ids.contains(&d));
        for &id in ids {
            self.pdf.push(id, DocJob::Close);
        }
    }

    /// Darstellung nach der Einstellung setzen: Farben, Titelleiste, neu zeichnen.
    pub(super) fn apply_theme(&mut self) {
        let light = crate::setup::light_theme();
        if light == crate::gpu::theme::is_light() {
            return;
        }
        crate::gpu::theme::set_light(light);
        crate::theme_frame(self.hwnd);
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, true);
        }
        self.dirty = true;
    }

    pub(super) fn toggle_strip(&mut self) {
        if self.start_screen() {
            return;
        }
        self.show_strip = !self.show_strip;
        self.views_changed();
    }

    /// Leisten ein- oder ausgeblendet: gleich merken, der nächste Start zeigt dieselben.
    fn views_changed(&mut self) {
        let v = u32::from(self.show_info) | u32::from(self.show_nav) << 1 | u32::from(self.show_strip) << 2;
        let _ = crate::setup::set_setting_dword(crate::setup::VIEWS_SETTING, v);
        self.fit_view();
    }

    /// Dokumentfläche ohne Dateiinformationen und Filmstreifen: das Bild bleibt ganz sichtbar.
    fn fit_view(&mut self) {
        let (vw, vh) = (self.view_w(), self.view_h());
        if let Some(v) = self.view.as_mut() {
            v.resize(vw, vh);
        }
        self.dirty = true;
    }

    /// Datei-Öffnen-Dialog (Strg+O, Startfenster).
    pub(super) fn pick_and_open(&mut self) {
        self.press_settle();
        if let Some(p) = shell::pick_file() {
            self.open(p, None);
            self.dirty = true;
        }
    }

    /// Ziehen aus dem Fenster (Titelleistensymbol, Alt+Ziehen): erst ab der System-Ziehschwelle, sonst false.
    pub(super) fn drag_out(&mut self, screen: POINT) -> bool {
        let Some(path) = self.cur().map(|d| d.path.clone()).filter(|p| p.is_file()) else { return false };
        if !unsafe { DragDetect(self.hwnd, screen) }.as_bool() {
            return false;
        }
        crate::actions::drag_file(self.hwnd, &path);
        true
    }

    /// Strg+V: Datei, Bild oder Text aus der Zwischenablage anzeigen.
    pub(super) fn paste(&mut self) {
        match crate::paste::take() {
            Ok(p) => self.open(p, None),
            Err(e) => self.toast_error(e),
        }
        self.dirty = true;
    }

    /// Startfenster: die zuletzt angezeigte Datei mit Seite und Zoom wieder öffnen.
    pub(super) fn open_last(&mut self) {
        if let Some(pos) = self.store.current().filter(|c| c.path.exists()).cloned() {
            self.open(pos.path.clone(), Some(pos));
            self.dirty = true;
        }
    }

    /// Portable-Start: sich für diesen Benutzer installieren; die installierte Fassung startet neu.
    pub(super) fn install_self(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        match std::process::Command::new(exe).arg("--install").spawn() {
            Ok(_) => self.quit = true,
            Err(e) => self.toast_error(&tr!("Installation nicht möglich: {e}", "Installation not possible: {e}")),
        }
    }

    /// Fehlender Codec: Store-Seite öffnen (Knopf erscheint nur bei der ersten solchen Datei).
    pub(super) fn open_store(&mut self) {
        if let Some(link) = self.cur_path().as_deref().and_then(actions::store_link) {
            actions::open_url(self.hwnd, link);
        }
    }
}

// ---------------------------------------------------------------------------
// Zielordner in `ziele.txt`: eine Zeile je Taste, leer = nicht belegt.

fn targets_file() -> PathBuf {
    shell::data_dir().join("ziele.txt")
}

pub fn load_targets() -> [Option<PathBuf>; 9] {
    let mut t: [Option<PathBuf>; 9] = Default::default();
    if let Ok(s) = std::fs::read_to_string(targets_file()) {
        // Mit Editor gespeicherte Dateien können ein BOM tragen.
        for (slot, line) in t.iter_mut().zip(s.trim_start_matches('\u{feff}').lines()) {
            let line = line.trim();
            if !line.is_empty() {
                *slot = Some(PathBuf::from(line));
            }
        }
    }
    t
}

fn save_targets(t: &[Option<PathBuf>; 9]) {
    let text: String = t
        .iter()
        .map(|p| p.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() + "\n")
        .collect();
    let _ = std::fs::create_dir_all(shell::data_dir());
    let _ = afv_core::state::write_atomic(&targets_file(), &text);
}

// ---------------------------------------------------------------------------
// Dateiangaben für die Dateiinformationen

/// Größe und Änderungszeit (Ortszeit) einer Datei.
pub fn file_facts(path: &Path) -> (u64, String, Option<SystemTime>) {
    let Ok(m) = std::fs::metadata(path) else { return (0, String::new(), None) };
    let time = m.modified().ok();
    (m.len(), time.map(local_time).unwrap_or_default(), time)
}

pub(crate) fn local_time(t: SystemTime) -> String {
    let Ok(d) = t.duration_since(UNIX_EPOCH) else { return String::new() };
    filetime_local(d.as_secs() * 10_000_000 + d.subsec_nanos() as u64 / 100 + 116_444_736_000_000_000)
}

/// Ortszeit im Format der Windows-Region (Uhrzeit darf fehlen) als Zeitpunkt.
pub(crate) fn parse_local(s: &str) -> Option<SystemTime> {
    use windows::Win32::System::{Ole::VarDateFromStr, Variant::VariantTimeToSystemTime};
    const USER_DEFAULT: u32 = 0x0400;
    let mut local = SYSTEMTIME::default();
    let (mut utc, mut ft) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        let d = VarDateFromStr(&HSTRING::from(s.trim()), USER_DEFAULT, 0).ok()?;
        // Kleiner als 1: nur eine Uhrzeit.
        if d.abs() < 1.0 || VariantTimeToSystemTime(d, &mut local) == 0 {
            return None;
        }
        TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut ft).ok()?;
    }
    let ticks = ((ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64).checked_sub(116_444_736_000_000_000)?;
    Some(UNIX_EPOCH + Duration::from_nanos(ticks * 100))
}

/// Weltzeit als Ortszeit (Jahr, Monat, Tag, Stunde, Minute).
pub(crate) fn utc_to_local(utc: [u16; 5]) -> Option<[u16; 5]> {
    let [year, month, day, hour, minute] = utc;
    let utc = SYSTEMTIME { wYear: year, wMonth: month, wDay: day, wHour: hour, wMinute: minute, ..Default::default() };
    let mut l = SYSTEMTIME::default();
    unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut l).ok()? };
    Some([l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute])
}

/// FILETIME (UTC) als Ortszeit im Format der Windows-Region.
pub fn filetime_local(ticks: u64) -> String {
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            return String::new();
        }
    }
    use windows::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
    let (mut d, mut h) = ([0u16; 80], [0u16; 80]);
    // Zählt das Endzeichen mit; 0 = Fehler.
    let (n, m) = unsafe {
        (
            GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, Some(&local), PCWSTR::null(), Some(&mut d), PCWSTR::null()),
            GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&local), PCWSTR::null(), Some(&mut h)),
        )
    };
    let text = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
    format!("{} {}", text(&d, n), text(&h, m))
}

