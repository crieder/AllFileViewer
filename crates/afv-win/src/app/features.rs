//! Aktionen auf der aktuellen Datei: Editor, Papierkorb, Zielordner, Kopieren,
//! PDF-Suche, Kontextmenü, Hinweise.

use std::time::{SystemTime, UNIX_EPOCH};

use afv_core::pdf::Hit;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::PCWSTR;

use super::*;
use crate::actions;

pub const TIMER_TOAST: usize = 2;
const TOAST_TIME: u32 = 2500;
const ERROR_TIME: u32 = 6000;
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
const CMD_OPEN_WITH: usize = 2;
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
const CMD_ABOUT: usize = 14;
const CMD_ZOOM_IN: usize = 15;
const CMD_ZOOM_OUT: usize = 16;
const CMD_FIT: usize = 17;
const CMD_ACTUAL: usize = 18;
const CMD_WIDTH: usize = 19;
const CMD_PASTE: usize = 20;
const CMD_UPDATE: usize = 21;
/// Rasteransicht: `CMD_GRID + Taste` (1 = Einzelansicht, 16 = 4 × 4 ohne eigene Taste).
const CMD_GRID: usize = 100;
/// Untermenü Rasteransicht: Taste, Beschriftung (Zeilen × Spalten), Kürzel.
const GRID_MENU: [(u32, &str); 7] =
    [(1, "1\t1"), (2, "1 × 2\t2"), (3, "1 × 3\t3"), (4, "2 × 2\t4"), (6, "2 × 3\t6"), (9, "3 × 3\t9"), (16, "4 × 4")];

impl App {
    pub(super) fn cur_path(&self) -> Option<PathBuf> {
        self.cur().map(|d| d.path.clone())
    }

    /// Nach dem Start im Hintergrund nach Updates sehen (siehe `update`).
    pub(crate) fn check_update(&mut self) {
        crate::update::check_later(self.sink.clone());
    }

    /// Strg+U: gefundenes Update laden und installieren (das Fenster schließt die Installation),
    /// sonst sofort nachsehen.
    pub(super) fn start_update(&mut self) {
        // Bleibt gemerkt: schlägt der Download fehl, kann Strg+U es noch einmal versuchen.
        match self.update.clone() {
            Some(r) => {
                self.toast(format!("Version {} wird geladen …", r.version));
                crate::update::install(r, self.sink.clone());
            }
            None if crate::update::installed() => {
                self.toast("Suche nach Updates …");
                crate::update::check_now(self.sink.clone());
            }
            None => self.toast("Updates kommen in der installierten Fassung von selbst (Startfenster: Installieren)."),
        }
    }

    pub(super) fn toast(&mut self, msg: impl Into<String>) {
        self.show_toast(msg.into(), false, TOAST_TIME);
    }

    /// Fehler nie als Dialog: Hinweis im Fenster, verschwindet von selbst oder mit ESC.
    pub(crate) fn toast_error(&mut self, msg: impl Into<String>) {
        self.show_toast(msg.into(), true, ERROR_TIME);
    }

    fn show_toast(&mut self, msg: String, error: bool, ms: u32) {
        self.toast = Some((msg, error));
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
        self.dirty = true;
    }

    pub(super) fn edit(&self) {
        if let Some(p) = self.cur_path() {
            actions::open_in_editor(self.hwnd, &p);
        }
    }

    /// Über-Fenster; danach auf Wunsch die Drittlizenzen aus dem Programmordner zeigen.
    pub(super) fn about(&mut self) {
        let file = match crate::about::show(self.hwnd) {
            Ok(Some(crate::about::Open::Notices)) => "THIRD-PARTY-NOTICES.txt",
            Ok(None) => return,
            Err(e) => return self.toast_error(format!("Über-Fenster: {e}")),
        };
        let path = shell::exe_dir().join(file);
        if path.exists() {
            self.open(path, None);
        } else {
            self.toast_error(format!("{file} fehlt im Programmordner."));
        }
    }

    /// Strg+D: Viewer als Kandidat für die Endung der aktuellen Datei bereitstellen (nur HKCU) und
    /// die Seite „Standard-Apps → AllFileViewer“ öffnen. Windows 10/11 lassen den Standard nur dort
    /// ändern; der Auswahldialog (SHOpenWithDialog) setzt ihn nicht mehr.
    pub(super) fn make_default(&mut self) {
        let Some(p) = self.cur_path() else { return };
        let Some(ext) = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).filter(|e| kind_of(Path::new(&format!("a.{e}"))).is_some()) else {
            self.toast("Für diesen Dateityp nicht möglich.");
            return;
        };
        if let Err(e) = crate::setup::prepare_default(&ext) {
            self.toast_error(format!("Registrierung fehlgeschlagen: {e}"));
            return;
        }
        if crate::setup::is_default_for(&ext) {
            self.toast(format!("{} ist schon Standard für .{ext}.", afv_core::PRODUCT_NAME));
            return;
        }
        crate::setup::open_default_apps();
        self.toast(format!("In den Einstellungen bei .{ext} {} wählen.", afv_core::PRODUCT_NAME));
    }

    pub(super) fn rotate(&mut self, quarter: i32) {
        self.with_view(|v| v.rotate(quarter));
    }

    // -----------------------------------------------------------------------
    // Papierkorb und Zielordner

    pub(super) fn recycle_current(&mut self) {
        let Some(p) = self.cur_path() else { return };
        // Der Vorschauhandler hält die Datei offen: vorher freigeben (startet bei Fehlschlag neu).
        self.preview = None;
        if actions::recycle(self.hwnd, &p) {
            self.remove_current(&p, "In den Papierkorb verschoben".into());
        } else {
            self.toast_error("Löschen fehlgeschlagen (Datei geöffnet oder schreibgeschützt?)");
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
        // Der Vorschauhandler hält die Datei offen: vorher freigeben (startet bei Fehlschlag neu).
        self.preview = None;
        if actions::move_to(self.hwnd, &p, &target) {
            let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.remove_current(&p, format!("Verschoben nach „{name}“"));
        } else {
            self.toast_error("Verschieben fehlgeschlagen (Ziel nicht erreichbar oder Datei geöffnet?)");
        }
    }

    /// Umschalt+Ziffer: Zielordner festlegen.
    pub(super) fn choose_target(&mut self, slot: usize) -> Option<PathBuf> {
        let title = format!("Zielordner für Taste {}", slot + 1);
        let dir = actions::pick_folder(self.hwnd, &title)?;
        self.targets[slot] = Some(dir.clone());
        save_targets(&self.targets);
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.toast(format!("Taste {}: „{name}“", slot + 1));
        Some(dir)
    }

    /// Die Datei ist weg (Papierkorb, verschoben): Nachbarin zeigen.
    fn remove_current(&mut self, path: &Path, msg: String) {
        if let Some(id) = self.current.take() {
            self.docs.retain(|d| d.id != id);
            self.images.retain(|d, _| d != id);
            self.pdf.retain(|d, _| d != id);
            self.pdf.push(id, DocJob::Close);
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
            self.copy_page(0, None);
            return;
        };
        self.copy_page(page, None);
    }

    /// Seite bzw. Bild in die Zwischenablage; `crop` (Anteile) nur ein Ausschnitt davon.
    pub(super) fn copy_page(&mut self, page: usize, crop: Option<[f32; 4]>) {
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
        let Some(p) = self.docs.iter().find(|d| d.id == doc).map(|d| d.path.clone()) else { return };
        let (w, h, data, cropped) = self.crop_copy(w, h, data);
        // Leere Pixel: Dekodieren ist fehlgeschlagen. Ein Ausschnitt kommt ohne die Datei.
        let file = (!cropped).then_some(p.as_path());
        let ok = !data.is_empty() && actions::copy_to_clipboard(self.hwnd, file, Some((w, h, &data)));
        if ok {
            self.toast(if cropped { "Ausschnitt kopiert" } else { "Kopiert" });
        } else {
            self.toast_error("Kopieren fehlgeschlagen");
        }
    }

    pub(super) fn copy_path(&mut self) {
        if let Some(p) = self.cur_path() {
            actions::copy_text(self.hwnd, &p.to_string_lossy());
            self.toast("Pfad kopiert");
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
            self.toast("Suche gibt es nur in PDFs");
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
        s.status = "Suche …".into();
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
            None => s.status = "Nicht gefunden".into(),
        }
        self.dirty = true;
    }

    // -----------------------------------------------------------------------
    // Kontextmenü

    pub(super) fn context_menu(&mut self, x: i32, y: i32) {
        if self.cur().is_none() {
            return;
        }
        let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
        let ext = self.cur_path().and_then(|p| p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())).unwrap_or_default();
        let default_label = format!("Für .{ext} als Standard festlegen …\tStrg+D");
        // Gruppen: Öffnen, Ansicht, Datei, Standardviewer, Hilfe.
        const SEP: usize = 0;
        const GRID_SUB: usize = usize::MAX;
        const ZOOM_SUB: usize = usize::MAX - 1;
        let items: [(usize, &str, MENU_ITEM_FLAGS); 22] = [
            (CMD_EDIT, "Im Standardprogramm öffnen\tEnter", MF_STRING),
            (CMD_OPEN_WITH, "Öffnen mit …\tUmschalt+Enter", MF_STRING),
            (SEP, "", MF_SEPARATOR),
            (GRID_SUB, "Rasteransicht", MF_POPUP),
            (ZOOM_SUB, "Zoom", MF_POPUP),
            (CMD_FULL, "Vollbild\tF11", check(self.fullscreen.is_some())),
            (CMD_INFO, "Infoleiste\tI", check(self.show_info)),
            (CMD_STRIP, "Filmstreifen\tF", check(self.show_strip)),
            (CMD_ROT_RIGHT, "Rechts drehen\tR", MF_STRING),
            (CMD_ROT_LEFT, "Links drehen\tUmschalt+R", MF_STRING),
            (SEP, "", MF_SEPARATOR),
            (CMD_EXPLORER, "Im Explorer anzeigen\tE", MF_STRING),
            (CMD_COPY, "Kopieren\tStrg+C", MF_STRING),
            (CMD_COPY_PATH, "Pfad kopieren\tStrg+Umschalt+C", MF_STRING),
            (CMD_PASTE, "Aus der Zwischenablage öffnen\tStrg+V", if crate::paste::available() { MF_STRING } else { MF_GRAYED }),
            (CMD_RECYCLE, "In den Papierkorb\tEntf", MF_STRING),
            (CMD_PROPS, "Eigenschaften\tAlt+Enter", MF_STRING),
            (SEP, "", MF_SEPARATOR),
            (CMD_DEFAULT, &default_label, MF_STRING),
            (SEP, "", MF_SEPARATOR),
            (CMD_UPDATE, "Nach Updates suchen\tStrg+U", MF_STRING),
            (CMD_ABOUT, concat!("Über ", afv_core::product_name!(), " …\tF1"), MF_STRING),
        ];
        let zoom: [(usize, &str); 5] = [
            (CMD_ZOOM_IN, "Vergrößern\t+"),
            (CMD_ZOOM_OUT, "Verkleinern\t−"),
            (CMD_FIT, "Einpassen\tStrg+0"),
            (CMD_ACTUAL, "Originalgröße\tStrg+1"),
            (CMD_WIDTH, "Seitenbreite\tStrg+2"),
        ];
        let can_grid = self.cur().is_some_and(|d| d.kind.can_grid());
        let cmd = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            for (id, label, flags) in items {
                let label = HSTRING::from(label);
                if flags == MF_SEPARATOR {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                } else if flags == MF_POPUP {
                    let Ok(sub) = CreatePopupMenu() else { continue };
                    if id == GRID_SUB {
                        for (key, text) in GRID_MENU {
                            let on = afv_core::grid::layout(key) == self.grid;
                            let f = check(on) | if can_grid || key == 1 { MF_STRING } else { MF_GRAYED };
                            let _ = AppendMenuW(sub, f, CMD_GRID + key as usize, &HSTRING::from(text));
                        }
                    } else {
                        for (zid, text) in zoom {
                            let _ = AppendMenuW(sub, MF_STRING, zid, &HSTRING::from(text));
                        }
                    }
                    // Das Untermenü gehört danach zum Menü und wird mit ihm zerstört.
                    let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &label);
                } else {
                    let _ = AppendMenuW(menu, flags, id, &label);
                }
            }
            let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, None, self.hwnd, None).0 as usize;
            let _ = DestroyMenu(menu);
            cmd
        };
        match cmd {
            CMD_EDIT => self.edit(),
            CMD_OPEN_WITH => self.open_with(),
            CMD_DEFAULT => self.make_default(),
            CMD_ABOUT => self.about(),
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
            CMD_STRIP => self.toggle_strip(),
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
    pub(super) fn open_with(&self) {
        if let Some(p) = self.cur_path() {
            actions::open_with(self.hwnd, &p);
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
        self.show_info = !self.show_info;
        self.fit_view();
    }

    pub(super) fn toggle_strip(&mut self) {
        self.show_strip = !self.show_strip;
        self.fit_view();
    }

    /// Dokumentfläche ohne Infoleiste und Filmstreifen: das Bild bleibt ganz sichtbar.
    fn fit_view(&mut self) {
        let (vw, vh) = (self.view_w(), self.view_h());
        if let Some(v) = self.view.as_mut() {
            v.resize(vw, vh);
        }
        self.dirty = true;
    }

    /// Datei-Öffnen-Dialog (Strg+O, Startfenster).
    pub(super) fn pick_and_open(&mut self) {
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
            Err(e) => self.toast_error(&format!("Installation nicht möglich: {e}")),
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
// Dateiangaben für die Infoleiste

/// Größe und Änderungszeit (Ortszeit) einer Datei.
pub fn file_facts(path: &Path) -> (u64, String) {
    let Ok(m) = std::fs::metadata(path) else { return (0, String::new()) };
    (m.len(), m.modified().ok().map(local_time).unwrap_or_default())
}

fn local_time(t: SystemTime) -> String {
    let Ok(d) = t.duration_since(UNIX_EPOCH) else { return String::new() };
    filetime_local(d.as_secs() * 10_000_000 + d.subsec_nanos() as u64 / 100 + 116_444_736_000_000_000)
}

/// FILETIME (UTC) als Ortszeit „TT.MM.JJJJ hh:mm“.
pub fn filetime_local(ticks: u64) -> String {
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            return String::new();
        }
    }
    format!("{:02}.{:02}.{} {:02}:{:02}", local.wDay, local.wMonth, local.wYear, local.wHour, local.wMinute)
}

