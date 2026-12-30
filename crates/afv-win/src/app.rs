//! Fensterzustand: Dokumente, Vorladen, Eingaben, Zeichnen, letzte Position.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use afv_core::formats::{Kind, codec_hint, detect, kind_of};
use afv_core::lang::t;
use afv_core::tr;
use afv_core::state::{Position, StateStore, Zoom};
use afv_core::view::{Edge, View};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient, ValidateRect,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

use crate::decode::{DocId, ImageJob, JobQueue, Output, Sink};
use crate::paged::DocJob;
use crate::gpu::{Bitmap, Face, Gpu, Rgb, accent_ink, mix, rect};
use crate::model::{ModelGpu, Pose};
use crate::shell;

/// Zeichen vor einer Meldung.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Done,
    Info,
    Warn,
}

/// Mit der Tabulatortaste gewähltes Element außerhalb des Dokuments.
#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Info(InfoAct),
    /// Knopf der Meldung in der Statuszeile.
    Notice,
}

/// Vorschauhandler starten (nachdem „wird geladen“ gezeichnet ist).
pub(crate) const WM_PREVIEW: u32 = crate::decode::WM_RESULTS + 1;

mod clean;
mod features;
pub(crate) use features::{local_time, parse_local, utc_to_local};
mod fileinfo;
use fileinfo::InfoAct;
mod grid;
mod help;
mod info;
pub(crate) use info::edit_colors;
mod mail;
mod outside;
mod overlay;
mod press;
mod select;
mod status;
mod tips;

use crate::gpu::theme::*;
const PAPER_PENDING: Rgb = Rgb(0.85, 0.85, 0.85);
/// So viele Windows-Vorschauen (Office, E-Mail) bleiben nach dem Weiterblättern geladen.
const PREVIEW_CACHE: usize = 3;
/// Auftragskennung für Filmstreifen-Vorschaubilder (kein Dokument).
const THUMB_DOC: DocId = 0;

const TIMER_STATE: usize = 1;
const STATE_INTERVAL: Duration = Duration::from_millis(250);
/// Schwelle für eine Wischgeste links/rechts (Summe der Rad-Einheiten).
const SWIPE_THRESHOLD: f32 = 150.0;
const SWIPE_PAUSE: Duration = Duration::from_millis(350);
/// Größte Kantenlänge einer gerenderten PDF-Seite.
const PDF_MAX_PX: u32 = 8192;
/// Dauer des Aufblitzens nach dem Kopieren.
const FLASH_SECS: f32 = 0.18;
/// Größere Nachbardateien werden nicht vorgeladen.
const PRELOAD_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Zweites ESC innerhalb dieser Zeit beendet.
const ESC_AGAIN: Duration = Duration::from_millis(2500);

struct PageBmp {
    bmp: Bitmap,
    w: u32,
}

struct Doc {
    id: DocId,
    path: PathBuf,
    kind: Kind,
    /// PDF: Seitengrößen in Punkt.
    pts: Vec<(f32, f32)>,
    /// Seitengrößen in Dokument-Einheiten (Pixel bei 100 %), sobald bekannt.
    sizes: Option<Vec<(f32, f32)>>,
    error: Option<String>,
    pages: HashMap<usize, PageBmp>,
    /// Gewünschte Breite je Seite (PDF), verhindert doppelte Aufträge.
    want: HashMap<usize, u32>,
    tiles: Vec<([u32; 4], Bitmap)>,
    tiles_requested: bool,
    /// Bild: bildschirmgroße Fassung ist da (nicht nur das EXIF-Vorschaubild).
    preview_ready: bool,
    /// Angaben für die Dateiinformationen (EXIF bzw. PDF-Metadaten).
    info: Vec<(String, String)>,
    /// Windows-Eigenschaften (erst geladen, wenn die Dateiinformationen offen sind).
    props: Option<Vec<crate::props::Prop>>,
    /// Bild: mehrere Bilder, Transparenz (kommt mit `props`).
    facts: crate::imgedit::Facts,
    /// Eigenschaften geändert: neu lesen, bis dahin bleiben die alten Zeilen stehen.
    props_stale: bool,
    /// Dateiattribute, gelesen zusammen mit `props` (nicht bei jedem Zeichnen).
    attrs: u32,
    /// Von außen gelöscht oder verschoben; der Inhalt bleibt zu sehen, Änderungen sind gesperrt.
    missing: bool,
    /// 3D-Modell in der GPU und seine Lage.
    model: Option<Box<ModelGpu>>,
    pose: Pose,
    file_size: u64,
    modified: String,
    /// Dieselbe Zeit genau, zum Vergleichen.
    stamp: Option<std::time::SystemTime>,
    /// winmail.dat: Nachricht, Anzeigedatei und Anhänge.
    mail: Option<Box<mail::MailDoc>>,
    /// Kalenderdatei: Steht ein Termin darin? Erst gelesen, wenn es jemand wissen will.
    has_event: std::cell::Cell<Option<bool>>,
}

pub struct App {
    hwnd: HWND,
    gpu: Option<Gpu>,
    rx: Receiver<Output>,
    sink: Sink,
    images: Arc<JobQueue<ImageJob>>,
    pdf: Arc<JobQueue<DocJob>>,
    store: StateStore,
    screen: (u32, u32),
    dpi: f32,
    vw: f32,
    vh: f32,

    files: Vec<PathBuf>,
    /// Dateigrößen aus der Ordnerliste (Vorladen ohne Dateizugriff im UI-Thread)
    sizes: std::collections::HashMap<PathBuf, u64>,
    folder_for: Option<PathBuf>,
    index: usize,
    docs: Vec<Doc>,
    next_id: DocId,
    current: Option<DocId>,
    view: Option<View>,
    restore: Option<Position>,

    dirty: bool,
    last_frame: Instant,
    saved_page: Option<(PathBuf, usize)>,
    state_due: Option<Instant>,
    swipe_acc: f32,
    swipe_last: Instant,
    swipe_done: bool,
    drag: Option<(i32, i32)>,
    fullscreen: Option<(isize, WINDOWPLACEMENT)>,
    first_shown: bool,
    sharp_shown: bool,
    show_info: bool,
    /// Navigationszeile (Statuszeile unten) sichtbar (N).
    show_nav: bool,
    /// Dateiinformationen: Klickflächen, Bildlauf, offenes Eingabefeld.
    info_hits: Vec<(InfoAct, [f32; 4])>,
    /// Nicht änderbare Werte: Fläche, Name und der Grund.
    info_fixed: Vec<([f32; 4], String, &'static str)>,
    /// Alle Elemente in ihrer Reihenfolge mit Lage und Höhe im rollenden Inhalt.
    info_order: Vec<(InfoAct, [f32; 2])>,
    /// Beim nächsten Zeichnen in den sichtbaren Teil rollen.
    info_reveal: Option<InfoAct>,
    /// Zugeklappte Gruppen, ein Bit je Gruppe.
    info_closed: u32,
    info_scroll: f32,
    /// Dokument, für das `info_scroll` gilt; Element unter der Maus.
    info_doc: Option<DocId>,
    info_hot: Option<InfoAct>,
    info_edit: Option<info::InfoEdit>,
    /// Am Ort der angezeigten Datei gibt es keinen Papierkorb.
    no_bin: bool,
    /// Beobachtet die angezeigte Datei auf Änderungen von außen.
    watch: crate::watch::Watch,
    /// Neue Fassung der angezeigten Datei, die noch lädt.
    reloading: Option<outside::Reload>,
    /// Letzter Hinweis „Datei wurde aktualisiert“.
    updated_at: Option<Instant>,
    /// Leiste „nicht mehr vorhanden“: Schließen-Knopf, ausgeblendet.
    missing_close: Option<[f32; 4]>,
    missing_hidden: bool,
    /// Letzte Mausposition im Fenster.
    mouse_at: Option<(i32, i32)>,
    converting: Option<outside::Converting>,
    /// Rechte Taste gedrückt (Startpunkt): Ziehen nimmt die Datei mit.
    rdrag: Option<(i32, i32)>,
    /// Strg+U läuft: Ergebnis als Fenster zeigen.
    update_manual: bool,
    /// Aufblitzen nach dem Kopieren (Beginn).
    flash: Option<Instant>,
    show_strip: bool,
    /// Filmstreifen: Vorschaubild je Datei (`None` = angefordert).
    thumbs: HashMap<PathBuf, Option<(Bitmap, u32, u32)>>,
    /// Klickflächen des Filmstreifens (Dateiindex, x/y/b/h).
    strip_hits: Vec<(usize, [f32; 4])>,
    search: Option<features::Search>,
    /// Hinweis im Fenster; eine Warnung bleibt länger, ESC schließt sie.
    toast: Option<(String, Sign)>,
    /// Knopf zur Meldung.
    notice: Option<status::Notice>,
    /// Mit der Tabulatortaste gewählter Bereich (None = Dokument).
    focus: Option<Focus>,
    tips: crate::tip::Tips,
    /// Bereinigung wird gerade zurückgenommen.
    undoing: bool,
    targets: [Option<PathBuf>; 9],
    store_btn: Option<[f32; 4]>,
    /// Windows-Vorschauhandler (Office, E-Mail) des aktuellen Dokuments.
    preview: Option<(DocId, crate::preview::PreviewHost)>,
    preview_pending: bool,
    /// Zuletzt gezeigte Vorschauen (ausgeblendet, Pfad und Änderungszeit): Office-Dateien öffnen beim
    /// Zurückblättern sofort. Neueste zuletzt.
    preview_cache: Vec<(PathBuf, crate::preview::PreviewHost)>,
    /// Startfenster: installiert und registriert (einmal ermittelt).
    start_installed: Option<bool>,
    /// Startfenster: gibt es die zuletzt angesehene Datei noch?
    start_last: Option<bool>,
    /// Mehrfachansicht: Spalten × Zeilen (Tasten 2–9), `None` = eine Seite.
    grid: Option<(usize, usize)>,
    grid_hits: Vec<(grid::Cell, afv_core::view::Rect)>,
    grid_wheel_acc: f32,
    /// Zeitpunkt des letzten Klicks auf eine Zelle (der Doppelklick danach öffnet keinen Editor).
    grid_click_at: Option<Instant>,
    /// Mauszeiger über der Mehrfachansicht (für den Rahmen der Kachel darunter).
    grid_hover: Option<(f32, f32)>,
    /// Wiedergabe von Video bzw. Audio des aktuellen Dokuments; `Err` = nicht möglich (kein neuer Versuch).
    player: Option<(DocId, Result<crate::media::Player, ()>)>,
    /// Geladenes Update (Release, neue Exe): Strg+U installiert gleich, sonst Frage beim Beenden.
    update: Option<(afv_core::update::Release, PathBuf)>,
    /// Update-Suche wartet, bis nach dem Start alles geladen ist (siehe `update_idle`).
    update_due: bool,
    /// Nutzungsstatistik heute noch zu senden (wartet wie die Update-Suche auf Ruhe)
    usage_due: bool,
    /// Erster Start nach einem Update: Vorversion für den Hinweis „Update installiert“.
    installed_from: Option<String>,
    /// Letzte Update-Prüfung beim Öffnen einer Datei (höchstens einmal je Intervall).
    update_checked: Option<Instant>,
    /// Zeitpunkt der letzten Ausgabe der Dekoder (Ruhe = alles geladen).
    last_output: Instant,
    /// Beim Beenden: Update installieren (main startet die Installation nach dem Abbau).
    pub install_on_exit: Option<PathBuf>,
    /// Gedrückter Knopf: ausgelöst wird erst beim Loslassen auf demselben Knopf (kein Auslösen durch
    /// Doppelklick-Reste aus dem Dateidialog oder durchgezogene Klicks).
    press: press::Press,
    /// Knöpfe des Startfensters (ohne Datei).
    start_btns: Vec<(overlay::StartAction, [f32; 4])>,
    /// Datei, bei der der Store-Hinweis erschienen ist (höchstens eine je Sitzung).
    store_for: Option<PathBuf>,
    /// Klickflächen der Anhangleiste.
    mail_hits: Vec<(mail::MailHit, [f32; 4])>,
    /// Nachricht, aus der der angezeigte Anhang stammt (Rücktaste).
    mail_back: Option<PathBuf>,
    /// Markierung (Text oder Rahmen) im aktuellen Dokument.
    sel: select::Selection,
    /// Statuszeile unten.
    status: status::Status,
    /// Hilfe (F1), über dem Dokument.
    help: Option<help::Help>,
    /// Knopf des Startfensters unter der Maus.
    start_hover: Option<overlay::StartAction>,
    /// Mit der Tabulatortaste gewählter Knopf im Startfenster
    start_focus: Option<overlay::StartAction>,
    /// Wiedergabeleiste: Klickflächen (beim Zeichnen gesetzt) und Ziehen am Fortschrittsbalken.
    media_hits: std::cell::Cell<Option<MediaHits>>,
    media_drag: bool,
    /// Assistent „Standard-App“: Endung und Beginn des Wartens.
    default_wait: Option<(String, Instant)>,
    /// Erstes ESC: Zeitpunkt (ein zweites ESC kurz danach beendet).
    esc_armed: Option<Instant>,
    pub quit: bool,
}

impl App {
    pub fn new(
        rx: Receiver<Output>,
        sink: Sink,
        images: Arc<JobQueue<ImageJob>>,
        pdf: Arc<JobQueue<DocJob>>,
        store: StateStore,
        screen: (u32, u32),
    ) -> App {
        // Leisten wie zuletzt; beim ersten Start nur die Navigationszeile.
        let views = crate::setup::setting_dword(crate::setup::VIEWS_SETTING).unwrap_or(2);
        let watch = crate::watch::Watch::start(sink.clone());
        App {
            hwnd: HWND::default(),
            gpu: None,
            rx,
            sink,
            images,
            pdf,
            store,
            screen,
            dpi: 96.0,
            vw: screen.0 as f32,
            vh: screen.1 as f32,
            files: Vec::new(),
            sizes: Default::default(),
            folder_for: None,
            index: 0,
            docs: Vec::new(),
            next_id: 1,
            current: None,
            view: None,
            restore: None,
            dirty: true,
            last_frame: Instant::now(),
            saved_page: None,
            state_due: None,
            swipe_acc: 0.0,
            swipe_last: Instant::now(),
            swipe_done: false,
            drag: None,
            fullscreen: None,
            first_shown: false,
            sharp_shown: false,
            show_info: views & 1 != 0,
            show_nav: views & 2 != 0,
            flash: None,
            update_manual: false,
            rdrag: None,
            info_hits: Vec::new(),
            info_fixed: Vec::new(),
            info_order: Vec::new(),
            info_reveal: None,
            info_closed: Self::closed_groups(),
            info_scroll: 0.0,
            info_doc: None,
            info_hot: None,
            info_edit: None,
            no_bin: false,
            watch,
            reloading: None,
            updated_at: None,
            missing_close: None,
            missing_hidden: false,
            mouse_at: None,
            converting: None,
            show_strip: views & 4 != 0,
            thumbs: HashMap::new(),
            strip_hits: Vec::new(),
            search: None,
            sel: Default::default(),
            toast: None,
            notice: None,
            focus: None,
            tips: Default::default(),
            undoing: false,
            targets: features::load_targets(),
            store_btn: None,
            start_btns: Vec::new(),
            status: status::Status::default(),
            help: None,
            start_hover: None,
            start_focus: None,
            start_installed: None,
            start_last: None,
            update: None,
            update_due: false,
            usage_due: false,
            installed_from: None,
            update_checked: None,
            last_output: Instant::now(),
            install_on_exit: None,
            player: None,
            // Messung der Mehrfachansicht: AFV_RASTER=4 startet im Raster 2 × 2.
            grid: std::env::var("AFV_RASTER").ok().and_then(|v| v.parse().ok()).and_then(afv_core::grid::layout),
            grid_hits: Vec::new(),
            grid_wheel_acc: 0.0,
            grid_click_at: None,
            grid_hover: None,
            press: Default::default(),
            preview: None,
            preview_pending: false,
            preview_cache: Vec::new(),
            store_for: None,
            mail_hits: Vec::new(),
            mail_back: None,
            media_hits: std::cell::Cell::new(None),
            media_drag: false,
            default_wait: None,
            esc_armed: None,
            quit: false,
        }
    }

    /// Fenster ist da: GPU anlegen, Größe übernehmen.
    pub fn attach(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        self.sink.set_window(hwnd);
        self.dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
        let (w, h) = client_size(hwnd);
        self.vw = w as f32;
        self.vh = h as f32;
        self.gpu = Gpu::new(hwnd, w, h).ok();
        unsafe {
            windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
            // Startfenster: Knopf „Aus der Zwischenablage“ nur, wenn dort etwas liegt.
            let _ = windows::Win32::System::DataExchange::AddClipboardFormatListener(hwnd);
        }
        self.rescale_pdfs();
        self.update_title();
        self.dirty = true;
    }

    // -----------------------------------------------------------------------
    // Dateien und Dokumente

    fn cur(&self) -> Option<&Doc> {
        let id = self.current?;
        self.docs.iter().find(|d| d.id == id)
    }

    /// Ist das Dokument zu sehen (aktuell oder Zelle der Mehrfachansicht)? Dann neu zeichnen.
    fn is_shown(&self, id: DocId) -> bool {
        Some(id) == self.current || self.grid.is_some()
    }

    fn doc_mut(&mut self, id: DocId) -> Option<&mut Doc> {
        self.docs.iter_mut().find(|d| d.id == id)
    }

    /// Öffnet eine Datei; `pos` stellt Seite und Zoom wieder her.
    pub fn open(&mut self, path: PathBuf, pos: Option<Position>) {
        let path = std::path::absolute(&path).unwrap_or(path);
        // Eine offene Eingabe gehört zur bisherigen Datei: übernehmen, Ungültiges verwerfen.
        if !self.info_end_edit(true) {
            self.info_end_edit(false);
        }
        self.drop_reload();
        self.missing_hidden = false;
        // Ein Fehlerhinweis gehört zur vorigen Datei.
        if self.toast.as_ref().is_some_and(|t| t.1 == Sign::Warn) {
            self.toast_expired();
        }
        // Rücktaste zur Nachricht gilt nur, solange Anhänge angezeigt werden.
        if !mail::is_temp(&path) {
            self.mail_back = None;
        }
        self.restore = pos.filter(|p| shell::same_file(&p.path, &path));
        self.drop_outdated(&path);
        let id = self.ensure_doc(&path);
        self.current = Some(id);
        self.no_bin = !crate::actions::has_recycle_bin(&path);
        self.images.set_current(id);
        self.pdf.set_current(id);
        self.view = None;
        self.search = None;
        self.sel = Default::default();
        self.make_view();

        // Ordnerliste: vorhandene nutzen, sonst im Hintergrund lesen.
        if let Some(i) = self.files.iter().position(|p| shell::same_file(p, &path)) {
            self.index = i;
        } else if !self.folder_for.as_ref().is_some_and(|f| shell::same_file(f, &path)) {
            self.list_folder(path.clone());
        }
        self.preload();
        self.update_title();
        self.save_state(true);
        self.watch_current();
        // Läuft das Fenster lange, sucht es beim Öffnen einer Datei wieder nach Updates (wenn fällig).
        if self.update.is_none() && !self.update_due && !self.usage_due && self.update_checked.is_none_or(|t| t.elapsed() >= crate::update::INTERVAL) {
            self.update_checked = Some(Instant::now());
            self.check_update();
        }
        self.dirty = true;
    }

    /// Ordner der Datei `anchor` im Hintergrund lesen und sortieren.
    fn list_folder(&mut self, anchor: PathBuf) {
        self.files.clear();
        self.thumbs.clear();
        self.folder_for = Some(anchor.clone());
        let sink = self.sink.clone();
        let _ = std::thread::Builder::new().name("folder".into()).spawn(move || {
            let (files, sizes) = shell::folder_files(&anchor);
            sink.send(Output::Folder { anchor, files, sizes });
        });
    }

    fn ensure_doc(&mut self, path: &Path) -> DocId {
        if let Some(d) = self.docs.iter().find(|d| shell::same_file(&d.path, path)) {
            return d.id;
        }
        self.load_doc(path)
    }

    /// Vorgeladene Fassung verwerfen, wenn sich die Datei seither geändert hat.
    fn drop_outdated(&mut self, path: &Path) {
        let old = self.docs.iter().find(|d| shell::same_file(&d.path, path) && Some(d.id) != self.current);
        let changed = |d: &&Doc| {
            let now = features::file_facts(path);
            now.0 != 0 && (d.missing || (now.0, now.2) != (d.file_size, d.stamp))
        };
        if let Some(id) = old.filter(changed).map(|d| d.id) {
            self.drop_docs(&[id]);
        }
    }

    /// Datei als neues Dokument laden, auch wenn sie schon offen ist.
    fn load_doc(&mut self, path: &Path) -> DocId {
        let id = self.next_id;
        self.next_id += 1;
        let mut kind = detect(path, true).unwrap_or(Kind::Image);
        let (mut mail, mut error, mut info) = (None, None, Vec::new());
        if kind == Kind::Mail {
            match mail::load(path, id) {
                Ok((m, k, i)) => {
                    // Ohne MHT-Vorschau: die Nachricht als Textseite.
                    if k == Kind::Text {
                        self.pdf.push(id, DocJob::Open { path: m.shown.clone(), kind: k });
                    }
                    (kind, mail, info) = (k, Some(Box::new(m)), i);
                }
                Err(e) => error = Some(e),
            }
        }
        match kind {
            Kind::Image => {
                let (max_w, max_h) = self.screen;
                self.images.push(id, ImageJob::Preview { path: path.to_path_buf(), max_w, max_h });
            }
            // Der Vorschauhandler startet erst, wenn die Datei angezeigt wird (sync_preview).
            Kind::Preview | Kind::Mail => {}
            _ if mail.is_some() => {}
            _ => self.pdf.push(id, DocJob::Open { path: path.to_path_buf(), kind }),
        }
        let (file_size, modified, stamp) = features::file_facts(path);
        self.docs.push(Doc {
            mail,
            has_event: Default::default(),
            info,
            file_size,
            modified,
            stamp,
            id,
            path: path.to_path_buf(),
            kind,
            pts: Vec::new(),
            sizes: None,
            error,
            pages: HashMap::new(),
            want: HashMap::new(),
            tiles: Vec::new(),
            tiles_requested: false,
            preview_ready: false,
            props: None,
            facts: Default::default(),
            props_stale: false,
            attrs: 0,
            missing: false,
            model: None,
            pose: Pose::default(),
        });
        id
    }

    /// Je zwei Nachbardateien davor und danach vordekodieren (die nächste zuerst), alles andere
    /// freigeben. Sehr große Dateien werden erst beim Anzeigen geladen (Speicher bleibt begrenzt).
    fn preload(&mut self) {
        let mut keep: Vec<DocId> = self.current.into_iter().chain(self.reloading.map(|r| r.new)).collect();
        if !self.files.is_empty() {
            let i = self.index;
            for j in [i + 1, i.wrapping_sub(1), i + 2, i.wrapping_sub(2)] {
                let Some(p) = self.files.get(j).cloned() else { continue };
                let loaded = self.docs.iter().any(|d| shell::same_file(&d.path, &p));
                // Größe aus der Ordnerliste; nur später hinzugekommene Dateien fragen das Dateisystem.
                let size = || self.sizes.get(&p).copied().or_else(|| std::fs::metadata(&p).ok().map(|m| m.len()));
                if loaded || size().is_some_and(|n| n <= PRELOAD_MAX_BYTES) {
                    keep.push(self.ensure_doc(&p));
                }
            }
        }
        // Mehrfachansicht mit Dateien: vorige, diese und nächste Ansicht. Steht noch nicht fest, ob
        // das Dokument Seiten oder Dateien zeigt (Seitenzahl unbekannt), bleibt alles geladen.
        if self.grid.is_some() && self.grid_mode().is_none() && self.cur().is_some_and(|d| d.kind.can_grid()) {
            keep.extend(self.docs.iter().map(|d| d.id));
        }
        for p in self.grid_preload() {
            keep.push(self.ensure_doc(&p));
        }
        let gone: Vec<(DocId, Kind)> =
            self.docs.iter().filter(|d| !keep.contains(&d.id)).map(|d| (d.id, d.kind)).collect();
        self.docs.retain(|d| keep.contains(&d.id));
        self.images.retain(|d, j| keep.contains(&d) || matches!(j, ImageJob::Thumb { .. }));
        self.pdf.retain(|d, j| keep.contains(&d) || matches!(j, DocJob::Close | DocJob::Extract(_)));
        for (id, kind) in gone {
            if kind.is_paged() {
                self.pdf.push(id, DocJob::Close);
            }
        }
    }

    fn step_file(&mut self, delta: isize) {
        if self.files.is_empty() {
            return;
        }
        let i = self.index as isize + delta;
        if i < 0 || i >= self.files.len() as isize {
            return;
        }
        self.index = i as usize;
        let path = self.files[self.index].clone();
        // Rückwärts blättern landet auf der letzten Seite.
        let pos = (delta < 0).then(|| Position { path: path.clone(), page: u32::MAX, frac: 1.0, zoom: Zoom::Fit });
        self.open(path, pos);
    }

    fn jump_to_previous_session(&mut self) {
        if let Some(target) = self.store.swap_previous() {
            if target.path.exists() {
                self.open(target.path.clone(), Some(target));
            }
        }
    }

    /// Ansicht anlegen, sobald die Seitengrößen des aktuellen Dokuments bekannt sind.
    fn make_view(&mut self) {
        if self.view.is_some() {
            return;
        }
        let Some(doc) = self.cur() else { return };
        let Some(sizes) = doc.sizes.clone() else { return };
        let text = matches!(doc.kind, Kind::Text | Kind::Markdown);
        let mut v = View::new(sizes, doc.kind.upscales() && !text, self.view_w(), self.view_h());
        let fresh = Position::new(doc.path.clone());
        let p = self.restore.take().unwrap_or(fresh);
        let page = (p.page as usize).min(v.page_count() - 1);
        // Text liest sich in voller Breite (höchstens 100 %), nicht seitenweise eingepasst.
        let zoom = if text && p.zoom == Zoom::Fit { Zoom::FitWidth } else { p.zoom };
        v.goto(page, p.frac, zoom);
        // Rückwärts in der Mehrfachansicht: auf der letzten ganzen Ansicht landen.
        if self.grid.is_some() && p.page == u32::MAX && v.page_count() > 1 {
            v.goto(afv_core::grid::last_first(self.grid_n(), v.page_count()), 0.0, Zoom::Fit);
        }
        self.view = Some(v);
        match self.grid_mode() {
            Some(mode) => self.request_grid(mode),
            None => self.request_pages(),
        }
        self.dirty = true;
    }

    /// PDF-Seiten in Dokument-Einheiten: Punkt → Pixel bei 100 % für die aktuelle DPI.
    fn rescale_pdfs(&mut self) {
        let k = self.dpi / 72.0;
        let mut cur_changed = false;
        for d in self.docs.iter_mut().filter(|d| d.kind.is_paged() && !d.pts.is_empty()) {
            d.sizes = Some(d.pts.iter().map(|&(w, h)| (w * k, h * k)).collect());
            cur_changed |= Some(d.id) == self.current;
        }
        if cur_changed {
            if let Some(v) = self.view.take() {
                let path = self.cur().map(|d| d.path.clone()).unwrap_or_default();
                self.restore = Some(Position { path, page: v.current_page() as u32, frac: v.frac(), zoom: v.zoom });
            }
            self.make_view();
        }
    }

    // -----------------------------------------------------------------------
    // Ergebnisse der Hintergrund-Threads

    pub fn drain(&mut self) {
        while let Ok(out) = self.rx.try_recv() {
            self.last_output = Instant::now();
            self.on_output(out);
            self.reload_check();
        }
    }

    fn on_output(&mut self, out: Output) {
        let dpi = self.dpi;
        match out {
            Output::ImageInfo { doc, w, h } => {
                if let Some(d) = self.doc_mut(doc) {
                    d.sizes = Some(vec![(w as f32, h as f32)]);
                }
                if Some(doc) == self.current {
                    self.make_view();
                }
                self.dirty |= self.grid.is_some();
            }
            Output::Opened { doc, sizes } => {
                let k = dpi / 72.0;
                if let Some(d) = self.doc_mut(doc) {
                    d.sizes = Some(sizes.iter().map(|&(w, h)| (w * k, h * k)).collect());
                    d.pts = sizes;
                }
                if Some(doc) == self.current {
                    self.make_view();
                    // Erst jetzt steht fest, ob die Mehrfachansicht Seiten oder Dateien zeigt.
                    if self.grid.is_some() {
                        self.preload();
                    }
                } else if !self.reload_opened(doc) {
                    self.prefetch_pdf(doc);
                    self.dirty |= self.grid.is_some();
                }
            }
            Output::Thumb { doc, w, h, data } => {
                let Some(gpu) = &self.gpu else { return };
                let Ok(bmp) = gpu.bitmap(w, h, &data) else { return };
                let is_cur = self.is_shown(doc);
                if let Some(d) = self.doc_mut(doc) {
                    if d.pages.is_empty() {
                        d.pages.insert(0, PageBmp { bmp, w });
                        self.dirty |= is_cur;
                    }
                }
            }
            Output::Pixels { doc, page, region, w, h, data } => {
                let Some(gpu) = &self.gpu else { return };
                let Ok(bmp) = gpu.bitmap(w, h, &data) else { return };
                let is_cur = self.is_shown(doc);
                let Some(d) = self.doc_mut(doc) else { return };
                match region {
                    Some(r) => d.tiles.push((r, bmp)),
                    None => {
                        if d.kind == Kind::Image {
                            d.preview_ready = true;
                            d.pages.remove(&page);
                        }
                        let want = d.want.get(&page).copied().unwrap_or(w);
                        let better = d.pages.get(&page).is_none_or(|old| old.w.abs_diff(want) >= w.abs_diff(want));
                        if better {
                            d.pages.insert(page, PageBmp { bmp, w });
                        }
                    }
                }
                self.dirty |= is_cur;
            }
            Output::Props { doc, props } => {
                self.edit_follow(doc, &props);
                if let Some(d) = self.doc_mut(doc) {
                    d.props = Some(props);
                    d.attrs = crate::actions::attributes(&d.path).unwrap_or_default();
                }
                self.dirty |= self.show_info;
            }
            Output::Facts { doc, facts } => {
                if let Some(d) = self.doc_mut(doc) {
                    d.facts = facts;
                }
                self.dirty |= self.show_info;
            }
            Output::Info { doc, lines } => {
                if let Some(d) = self.doc_mut(doc) {
                    d.info = lines;
                }
                self.dirty |= self.show_info;
            }
            Output::FileThumb { path, w, h, data } => {
                let bmp = self.gpu.as_ref().and_then(|g| g.bitmap(w, h, &data).ok());
                if self.thumbs.contains_key(&path) {
                    self.thumbs.insert(path, bmp.map(|b| (b, w, h)));
                    self.dirty |= self.show_strip;
                }
            }
            Output::CopyPixels { doc, w, h, data } => self.copy_ready(doc, w, h, data),
            Output::Found { doc, hit } => self.found(doc, hit),
            Output::Layer { doc, page, layer } => self.layer_ready(doc, page, layer),
            Output::CopyText { doc, text } => self.copy_text_ready(doc, text),
            Output::Model { doc, verts } => {
                let Some(gpu) = &self.gpu else { return };
                let res = ModelGpu::new(gpu, &verts);
                drop(verts);
                let is_cur = self.is_shown(doc);
                if let Some(d) = self.doc_mut(doc) {
                    match res {
                        Ok(m) => d.model = Some(Box::new(m)),
                        Err(e) => d.error = Some(e),
                    }
                }
                self.dirty |= is_cur;
            }
            Output::Refresh { doc } => {
                let is_cur = self.is_shown(doc);
                if let Some(d) = self.doc_mut(doc) {
                    // Vorhandene Seiten gelten als veraltet und werden ersetzt, ohne zu flackern.
                    d.want.clear();
                    d.pages.values_mut().for_each(|b| b.w = 0);
                }
                self.dirty |= is_cur;
            }
            Output::Media { doc } => {
                self.dirty |= self.is_shown(doc);
                if let Some(e) = self.playing_doc(doc).and_then(|p| p.error()) {
                    self.player = Some((doc, Err(())));
                    self.toast_error(e);
                }
            }
            Output::UpdateReady(r, exe) => {
                // Strg+U: gleich fragen; sonst still ein Hinweis, gefragt wird beim Beenden.
                if std::mem::take(&mut self.update_manual) {
                    self.toast_expired();
                    if crate::update::ask(self.hwnd, &r) == Some(true) {
                        self.install_now(&r, &exe);
                    }
                } else if self.update.as_ref().is_none_or(|(u, _)| u.version != r.version) {
                    self.toast(tr!("Update {} ist geladen – es wird beim Beenden installiert (Strg+U: jetzt).", "Update {} is ready – it will be installed on exit (Ctrl+U: now).", r.version));
                }
                self.update = Some((r, exe));
            }
            Output::Undone { outcome, names } => self.undo_done(outcome, names),
            Output::Ready { doc } => {
                if self.reloading.is_some_and(|r| r.new == doc) {
                    self.reload_done();
                }
            }
            Output::Converting { page, count } => self.convert_progress(page, count),
            Output::Converted { src, res } => self.converted(src, res),
            Output::Changed { turn, what } => self.changed_outside(turn, what),
            Output::Notice { text, error, popup } => {
                if popup {
                    self.update_manual = false;
                    self.toast_expired();
                    crate::update::inform(self.hwnd, &text, error, false);
                } else if error {
                    self.toast_error(text);
                } else {
                    self.toast(text);
                }
            }
            Output::Failed { doc, error } => {
                let Some(d) = self.doc_mut(doc) else { return };
                // Unbekannte Endung und kein Bild (.bin, .dat …): als Text bzw. Hexansicht zeigen.
                if d.kind == Kind::Image && kind_of(&d.path).is_none() {
                    d.kind = Kind::Text;
                    let path = d.path.clone();
                    self.pdf.push(doc, DocJob::Open { path, kind: Kind::Text });
                    return;
                }
                d.error = Some(afv_core::lang::file_error(&error));
                self.dirty |= self.is_shown(doc);
            }
            Output::Folder { anchor, files, sizes } => {
                if !self.folder_for.as_ref().is_some_and(|f| shell::same_file(f, &anchor)) {
                    return;
                }
                let cur = self.cur().map(|d| d.path.clone());
                self.files = files;
                self.sizes = sizes;
                self.index = cur
                    .and_then(|c| self.files.iter().position(|p| shell::same_file(p, &c)))
                    .unwrap_or(0);
                if self.current.is_none() {
                    // Die angezeigte Datei war weg (verschoben/gelöscht): erste der Liste.
                    if let Some(first) = self.files.first().cloned() {
                        self.open(first, None);
                    }
                }
                self.preload();
                self.update_title();
                self.dirty = true;
            }
        }
    }

    /// Erste Seite eines vorgeladenen PDFs in Einpassgröße rendern.
    fn prefetch_pdf(&mut self, doc: DocId) {
        let (vw, vh) = (self.view_w(), self.view_h());
        let max = self.max_px();
        let Some(d) = self.doc_mut(doc) else { return };
        let Some(sizes) = d.sizes.clone() else { return };
        let v = View::new(sizes, d.kind.upscales(), vw, vh);
        let (w, h) = page_px(&v, 0, max);
        d.want.insert(0, w);
        self.pdf.push(doc, DocJob::Render { page: 0, w, h });
    }

    fn max_px(&self) -> u32 {
        self.gpu.as_ref().map_or(4096, |g| g.max_bitmap()).min(PDF_MAX_PX)
    }

    /// Fehlende oder unscharfe Seiten bzw. Kacheln des aktuellen Dokuments anfordern.
    fn request_pages(&mut self) {
        let max = self.max_px();
        let Some(id) = self.current else { return };
        let Some(v) = self.view.as_ref() else { return };
        let visible = v.visible_pages(1);
        let scale = v.scale();
        let wanted: Vec<(usize, u32, u32)> = visible.clone().map(|p| {
            let (w, h) = page_px(v, p, max);
            (p, w, h)
        }).collect();
        let Some(d) = self.docs.iter_mut().find(|d| d.id == id) else { return };
        match d.kind {
            Kind::Image => {
                let (Some(sizes), Some(pre)) = (&d.sizes, d.pages.get(&0).filter(|_| d.preview_ready)) else { return };
                let full_w = sizes[0].0;
                let pre_scale = pre.w as f32 / full_w;
                // Volle Auflösung nur bis 250 MP (1 GB Grafikspeicher); darüber bleibt die Vorschau.
                let pixels = full_w as u64 * sizes[0].1 as u64;
                if !d.tiles_requested && pre.w < full_w as u32 && scale > pre_scale * 1.05 && pixels <= 250_000_000 {
                    d.tiles_requested = true;
                    self.images.push(id, ImageJob::Tiles { path: d.path.clone() });
                }
            }
            _ => {
                // Seiten weit außerhalb der Sicht freigeben.
                let keep = visible.start.saturating_sub(2)..visible.end + 2;
                request_paged(d, &self.pdf, wanted, keep);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Zeichnen

    /// Startfenster: Logo bis in die Titelzeile (eigene Fensterknöpfe). Außerhalb des App-Borrows
    /// umschalten, damit das WM_SIZE aus SetWindowPos sofort ankommt.
    pub fn own_caption(&self) -> bool {
        self.start_screen() && self.fullscreen.is_none()
    }

    pub fn needs_frame(&self) -> bool {
        self.dirty
            || self.flash.is_some()
            || self.press.is_fading()
            || self.view.as_ref().is_some_and(|v| v.is_animating())
            || self.cur_player().is_some_and(|p| p.playing())
    }

    /// Wiedergabe des aktuellen Dokuments, falls sie läuft oder angehalten ist.
    fn cur_player(&self) -> Option<&crate::media::Player> {
        self.current.and_then(|id| self.playing_doc(id))
    }

    fn playing_doc(&self, doc: DocId) -> Option<&crate::media::Player> {
        match &self.player {
            Some((id, Ok(p))) if *id == doc => Some(p),
            _ => None,
        }
    }

    /// Video und Audio starten von selbst, sobald das erste Bild bzw. die Wellenform steht;
    /// beim Dateiwechsel endet die Wiedergabe.
    fn sync_player(&mut self) {
        let want = self.cur().filter(|d| matches!(d.kind, Kind::Video | Kind::Audio) && d.error.is_none() && !d.pages.is_empty());
        let Some(d) = want else {
            self.player = None;
            return;
        };
        if self.player.as_ref().is_some_and(|(id, _)| *id == d.id) {
            return;
        }
        let (id, path, video) = (d.id, d.path.clone(), d.kind == Kind::Video);
        let device = self.gpu.as_ref().map(|g| g.d3d.clone());
        let started = crate::media::Player::start(&path, if video { device.as_ref() } else { None }, id, self.sink.clone());
        match started {
            Ok(p) => self.player = Some((id, Ok(p))),
            Err(e) => {
                self.player = Some((id, Err(())));
                crate::timing::event(&format!("wiedergabe {e}"));
                self.toast_error(crate::media::failed());
            }
        }
        self.dirty = true;
    }

    pub fn frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(0.05);
        self.last_frame = now;
        if let Some(v) = self.view.as_mut() {
            if v.is_animating() {
                v.animate(dt);
                self.dirty = true;
            }
        }
        if let Some(due) = self.state_due {
            if now >= due {
                self.save_state(true);
            }
        }
        // Laufende Wiedergabe: jedes Bild zeichnen (Present wartet auf VSync).
        self.dirty |= self.cur_player().is_some_and(|p| p.playing());
        // Aufblitzen nach dem Kopieren: bis es abgeklungen ist, jedes Bild zeichnen.
        self.dirty |= self.flash.is_some();
        self.dirty |= self.press.fading();
        if !self.dirty {
            return;
        }
        self.dirty = false;
        match self.grid_mode() {
            Some(mode) => self.request_grid(mode),
            None => self.request_pages(),
        }
        self.render();
        self.sync_preview();
        self.sync_player();
    }

    /// Vorschauhandler zum aktuellen Dokument: anlegen (nach dem ersten Bild, damit „wird geladen“
    /// sichtbar ist), an die Fläche anpassen oder beim Dateiwechsel schließen.
    fn sync_preview(&mut self) {
        let want = self.preview_doc().map(|d| d.id);
        if self.preview.as_ref().is_some_and(|(id, _)| Some(*id) != want) {
            // Nicht schließen, sondern ausgeblendet aufheben.
            if let Some((id, mut host)) = self.preview.take() {
                match self.docs.iter().find(|d| d.id == id).map(|d| d.mail.as_ref().map_or_else(|| d.path.clone(), |m| m.shown.clone())) {
                    Some(path) => {
                        host.show(false);
                        self.preview_cache.retain(|(p, _)| !shell::same_file(p, &path));
                        self.preview_cache.push((path, host));
                        if self.preview_cache.len() > PREVIEW_CACHE {
                            self.preview_cache.remove(0);
                        }
                    }
                    None => drop(host),
                }
            }
        }
        let r = self.preview_rect();
        match (&mut self.preview, want) {
            (Some((_, host)), _) => host.place(r),
            (None, Some(_)) if !self.preview_pending => {
                self.preview_pending = true;
                unsafe {
                    let _ = PostMessageW(Some(self.hwnd), WM_PREVIEW, WPARAM(0), LPARAM(0));
                }
            }
            _ => {}
        }
    }

    /// Aktuelles Dokument, wenn es über einen Vorschauhandler angezeigt wird.
    fn preview_doc(&self) -> Option<&Doc> {
        self.cur().filter(|d| matches!(d.kind, Kind::Preview | Kind::Mail) && d.error.is_none())
    }

    fn preview_rect(&self) -> RECT {
        // Das Fenster der Vorschau läge sonst über der Leiste „nicht mehr vorhanden“.
        RECT { left: 0, top: self.missing_bar_h().ceil() as i32, right: self.view_w() as i32, bottom: self.view_h() as i32 }
    }

    fn start_preview(&mut self) {
        self.preview_pending = false;
        let Some(d) = self.preview_doc() else { return };
        if self.preview.as_ref().is_some_and(|(id, _)| *id == d.id) {
            return;
        }
        let (id, path) = (d.id, d.mail.as_ref().map_or_else(|| d.path.clone(), |m| m.shown.clone()));
        // Schon einmal geladen und unverändert: aus dem Zwischenspeicher.
        let cached = self.preview_cache.iter().position(|(p, _)| shell::same_file(p, &path)).map(|i| self.preview_cache.remove(i));
        let opened = match cached {
            Some((_, mut host)) if host.modified == std::fs::metadata(&path).and_then(|m| m.modified()).ok() => {
                host.show(true);
                host.place(self.preview_rect());
                Ok(host)
            }
            _ => crate::preview::PreviewHost::open(self.hwnd, &path, self.preview_rect()),
        };
        match opened {
            Ok(host) => {
                self.preview = Some((id, host));
                if !self.sharp_shown {
                    self.first_shown = true;
                    self.sharp_shown = true;
                    crate::timing::event("erstes");
                    crate::timing::event("scharf");
                    self.quit |= crate::timing::quit_after_sharp();
                }
            }
            Err(e) => {
                if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
                    d.error = Some(afv_core::lang::file_error(&e));
                }
            }
        }
        self.dirty = true;
    }

    fn render(&mut self) {
        let Some(mut gpu) = self.gpu.take() else { return };
        // 3D-Modell vor dem Direct2D-Zeichnen in seine Textur rendern (gleiches Gerät).
        let (vw, vh) = (self.view_w(), self.view_h());
        let model = self.current.and_then(|id| {
            let d = self.docs.iter_mut().find(|d| d.id == id)?;
            let pose = d.pose;
            match d.model.as_mut()?.render(&gpu, vw as u32, vh as u32, pose, BG()) {
                Ok(b) => Some(b.clone()),
                Err(e) => {
                    d.model = None;
                    d.error = Some(e);
                    None
                }
            }
        });
        let video = match (&mut self.player, self.current) {
            (Some((id, Ok(p))), Some(cur)) if *id == cur => p.frame(&gpu),
            _ => None,
        };
        gpu.set_ui_scale(self.ui());
        gpu.begin(CANVAS());
        self.start_btns.clear();
        let grid = self.grid_mode();
        let mut grid_seen = (false, false);
        let mut missing_layers = Vec::new();
        if let Some(mode) = grid {
            grid_seen = self.draw_grid(&mut gpu, mode);
        } else if let Some(bmp) = &model {
            gpu.draw(bmp, rect(0.0, 0.0, vw.floor(), vh.floor()), None, false);
        } else if let Some(doc) = self.cur() {
            match (&self.view, &doc.error) {
                (Some(v), _) => {
                    draw_doc(&mut gpu, doc, v, video.as_ref());
                    if let Some(p) = self.cur_player() {
                        draw_media(&mut gpu, doc, v, p, self.dpi / 96.0, &self.media_hits, &self.press);
                    }
                    if let Some(hit) = self.search.as_ref().and_then(|s| s.hit.as_ref()) {
                        overlay::highlight(&gpu, v, hit, self.dpi / 72.0);
                    }
                    missing_layers = self.draw_selection(&mut gpu, v);
                }
                (None, Some(e)) => {
                    let hint = codec_hint(&doc.path).unwrap_or("");
                    let name = crate::shell::name(&doc.path);
                    if hint.is_empty() && matches!(doc.kind, Kind::Image) {
                        // Bilddecoder (kennt das Format) scheitert: kurzer Grund, darunter klein der
                        // Windows-Text für Rückfragen (GUI-Vorgabe).
                        let (u, cy) = (self.ui(), self.view_h() / 2.0);
                        let center = |px: f32| crate::gpu::Font::new(px * u).center();
                        gpu.label(&name, rect(0.0, cy - 44.0 * u, self.vw, 22.0 * u), TEXT(), 1.0, center(14.0));
                        gpu.label(t("Beschädigt oder unvollständig.", "Damaged or incomplete."), rect(0.0, cy - 10.0 * u, self.vw, 22.0 * u), TEXT(), 1.0, center(14.0));
                        gpu.label(&format!("Windows: {e}"), rect(0.0, cy + 20.0 * u, self.vw, 18.0 * u), MUTED(), 1.0, center(12.0));
                    } else {
                        gpu.text(&format!("{name}\n\n{e}\n{hint}"), rect(0.0, 0.0, self.vw, self.view_h()), TEXT());
                    }
                }
                (None, None) if matches!(doc.kind, Kind::Preview | Kind::Mail) && self.preview.is_none() => {
                    gpu.text(t("Vorschau wird geladen …", "Loading preview…"), rect(0.0, 0.0, self.view_w(), self.view_h()), TEXT());
                }
                _ => {}
            }
        } else if self.current.is_none() && self.files.is_empty() {
            if self.next_id == 1 {
                self.draw_start(&mut gpu);
            } else {
                gpu.text(t("Keine Dateien mehr in diesem Ordner.", "No more files in this folder."), rect(0.0, 0.0, self.vw, self.view_h()), TEXT());
            }
        }
        // Nach dem Kopieren blitzt die Dokumentfläche kurz auf (wie beim Snipping Tool).
        if let Some(t) = self.flash {
            let k = t.elapsed().as_secs_f32() / FLASH_SECS;
            if k >= 1.0 {
                self.flash = None;
            } else {
                gpu.fill(rect(0.0, 0.0, self.view_w(), self.view_h()), Rgb(1.0, 1.0, 1.0), 0.35 * (1.0 - k));
            }
        }
        self.draw_missing(&mut gpu);
        self.draw_overlays(&mut gpu);
        self.request_layers(missing_layers);
        let shown = grid_seen.0 || model.is_some() || self.cur().is_some_and(|d| !d.pages.is_empty() || d.error.is_some());
        let sharp = if grid.is_some() { grid_seen.1 } else { model.is_some() || self.cur().is_some_and(|d| {
            d.error.is_some()
                || d.preview_ready
                || self.view.as_ref().is_some_and(|v| {
                    let p = v.current_page();
                    d.kind.is_paged() && d.pages.get(&p).zip(d.want.get(&p)).is_some_and(|(b, w)| b.w <= *w && b.w * 4 > *w)
                })
        }) };
        if gpu.end().is_err() {
            // Gerät verloren (Treiberwechsel o. Ä.): neu anlegen, Bitmaps neu anfordern.
            drop(gpu);
            self.reset_gpu();
            return;
        }
        self.gpu = Some(gpu);
        if shown && !self.first_shown {
            self.first_shown = true;
            crate::timing::event("erstes");
        }
        if sharp && !self.sharp_shown {
            self.sharp_shown = true;
            crate::timing::event("scharf");
            self.quit |= crate::timing::quit_after_sharp();
        }
    }

    fn reset_gpu(&mut self) {
        self.thumbs.clear();
        // Die Videotextur lag im alten Gerät.
        self.player = None;
        let (w, h) = client_size(self.hwnd);
        self.gpu = Gpu::new(self.hwnd, w, h).ok();
        let (max_w, max_h) = self.screen;
        for d in &mut self.docs {
            d.pages.clear();
            d.want.clear();
            d.tiles.clear();
            d.tiles_requested = false;
            d.preview_ready = false;
            if d.kind == Kind::Image {
                self.images.push(d.id, ImageJob::Preview { path: d.path.clone(), max_w, max_h });
            }
            if d.model.take().is_some() {
                // Netz lag im alten Gerät: neu lesen.
                self.pdf.push(d.id, DocJob::Open { path: d.path.clone(), kind: Kind::Model });
            }
        }
        let others: Vec<DocId> = self.docs.iter().filter(|d| d.kind.is_paged()).map(|d| d.id).collect();
        for id in others {
            if Some(id) != self.current {
                self.prefetch_pdf(id);
            }
        }
        self.dirty = true;
    }

    // -----------------------------------------------------------------------
    // Eingaben

    /// Fensternachricht verarbeiten; `None` = Standardbehandlung.
    pub fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PAINT => {
                unsafe {
                    let _ = ValidateRect(Some(self.hwnd), None);
                }
                self.dirty = true;
                self.frame();
            }
            // Ausgeblendete Vorschauen halten ihre Dateien offen: sobald der Benutzer zu einem anderen
            // Programm wechselt (z. B. um die Datei zu bearbeiten oder zu löschen), freigeben.
            WM_ACTIVATEAPP if wp.0 == 0 => {
                self.tips.dismiss(self.hwnd);
                self.preview_cache.clear();
                return None;
            }
            WM_SIZE => {
                if wp.0 as u32 == SIZE_MINIMIZED {
                    self.preview_cache.clear();
                }
                let (w, h) = ((lp.0 & 0xFFFF) as u32, ((lp.0 >> 16) & 0xFFFF) as u32);
                if w == 0 || h == 0 {
                    return Some(LRESULT(0));
                }
                self.vw = w as f32;
                self.vh = h as f32;
                self.update_title();
                self.tips.dismiss(self.hwnd);
                if let Some(g) = self.gpu.as_mut() {
                    if g.resize(w, h).is_err() {
                        self.reset_gpu();
                    }
                }
                let (vw, vh) = (self.view_w(), self.view_h());
                if let Some(v) = self.view.as_mut() {
                    v.resize(vw, vh);
                }
                self.dirty = true;
                self.frame();
            }
            // Windows wechselt zwischen hell und dunkel: bei „System“ mitgehen.
            WM_SETTINGCHANGE if crate::setup::setting_dword(crate::setup::THEME_SETTING) == Some(2) => {
                self.apply_theme();
                return None;
            }
            WM_DPICHANGED => {
                self.dpi = ((wp.0 & 0xFFFF) as f32).max(96.0);
                let r = unsafe { &*(lp.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.update_title();
                self.rescale_pdfs();
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let ctrl = key_down(VK_CONTROL);
                let shift = key_down(VK_SHIFT);
                let vk = VIRTUAL_KEY(wp.0 as u16);
                // Alt-Kombinationen (Alt+F4) gehen an Windows, auch während der Suche.
                let searching = msg == WM_KEYDOWN && self.search_key(vk, ctrl, shift);
                let focused = !searching && self.focus_key(vk, shift, ctrl, lp.0 & (1 << 30) != 0);
                if !focused {
                    self.tips.dismiss(self.hwnd);
                }
                if !searching && !focused && !self.on_key(vk, ctrl, shift) {
                    return None;
                }
            }
            // Alt allein antippen öffnet kein Menü: sonst wartet das Fenster im Menümodus und das
            // nächste ESC beendet nur diesen statt den Viewer. Alt+Leertaste (Systemmenü) bleibt.
            WM_SYSCOMMAND if (wp.0 & 0xFFF0) == SC_KEYMENU as usize && lp.0 == 0 => return Some(LRESULT(0)),
            // Alt+Ziffer (Verschieben) und Alt+Enter (Eigenschaften) ohne Warnton für eine fehlende Menü-Kurztaste.
            WM_SYSCHAR if (0x31..=0x39).contains(&wp.0) || wp.0 == 0x0D => {}
            WM_CHAR if self.search.is_some() => {
                if let Some(c) = char::from_u32(wp.0 as u32) {
                    self.search_char(c);
                }
            }
            WM_LBUTTONDBLCLK => {
                let (x, y) = mouse_pos(lp);
                // Klick auf Knopf oder Filmstreifen hat schon WM_LBUTTONDOWN erledigt. Eine Kachel der
                // Mehrfachansicht hat der erste Klick schon einzeln gezeigt: der Doppelklick öffnet
                // diese Datei im Standardprogramm, ohne die Ansicht noch einmal zu wechseln.
                let grid_click = self.grid_click_at.take().is_some_and(|t| t.elapsed() < Duration::from_millis(unsafe { GetDoubleClickTime() } as u64));
                // Hilfe und Statuszeile: Doppelklick ist dort ein zweiter Klick (schnell blättern);
                // im Startfenster nichts.
                let (fx, fy) = (x as f32, y as f32);
                if self.help.is_some() || self.on_status(fy) || self.start_screen() {
                    if !self.start_screen() {
                        self.press_down(fx, fy);
                    }
                    return Some(LRESULT(0));
                }
                // Auf Text markiert der Doppelklick ein Wort (wie in der Vorschau), sonst Standardprogramm.
                if !grid_click && !self.hit_overlay(x, y) && self.sel_word(x, y) {
                    return Some(LRESULT(0));
                }
                if grid_click || !self.hit_overlay(x, y) {
                    self.edit();
                }
            }
            WM_CONTEXTMENU => {
                let (mut x, mut y) = mouse_pos(lp);
                let keyboard = x == -1 && y == -1;
                if keyboard {
                    // Über die Tastatur (Menütaste): Fenstermitte.
                    let mut pt = POINT { x: (self.vw / 2.0) as i32, y: (self.vh / 2.0) as i32 };
                    unsafe {
                        let _ = ClientToScreen(self.hwnd, &mut pt);
                    }
                    (x, y) = (pt.x, pt.y);
                }
                self.show_menu(crate::menu::Anchor::Point(x, y), keyboard);
            }
            WM_PREVIEW => {
                self.start_preview();
                self.frame();
                return Some(LRESULT(0));
            }
            WM_CLIPBOARDUPDATE => {
                if self.current.is_none() {
                    self.dirty = true;
                }
                return Some(LRESULT(0));
            }
            WM_DROPFILES => {
                use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
                let drop = HDROP(wp.0 as *mut _);
                let mut buf = [0u16; 32768];
                let n = unsafe { DragQueryFileW(drop, 0, Some(&mut buf)) } as usize;
                unsafe { DragFinish(drop) };
                if n > 0 {
                    use std::os::windows::ffi::OsStringExt;
                    let p = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]));
                    self.open(p, None);
                    self.dirty = true;
                }
                return Some(LRESULT(0));
            }
            WM_COPYDATA => {
                let Some(path) = crate::instance::received_path(lp) else { return None };
                if let Some(p) = path {
                    if !self.cur().is_some_and(|d| shell::same_file(&d.path, &p)) {
                        self.open(p, None);
                    }
                }
                crate::instance::bring_to_front(self.hwnd);
                return Some(LRESULT(1));
            }
            WM_TIMER if wp.0 == features::TIMER_TOAST => self.toast_tick(),
            WM_TIMER if wp.0 == outside::TIMER_CONVERT => self.convert_tick(),
            WM_TIMER if wp.0 == crate::tip::TIMER_TIP => self.tips.tick(self.hwnd, self.gpu.as_ref().map(|g| &g.d3d)),
            WM_MOUSEWHEEL => {
                self.tips.dismiss(self.hwnd);
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
                // Spreizgeste des Touchpads kommt als Rad mit gesetztem MK_CONTROL.
                let ctrl = (wp.0 & 0x0008) != 0 || key_down(VK_CONTROL);
                let mut pt = POINT { x: (lp.0 & 0xFFFF) as u16 as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32 };
                unsafe {
                    let _ = ScreenToClient(self.hwnd, &mut pt);
                }
                if self.help_wheel(delta) || self.info_wheel(pt.x as f32, pt.y as f32, delta) {
                    return Some(LRESULT(0));
                }
                let vh = self.view_h();
                // Mehrfachansicht: Rad blättert, Zoom gibt es dort nicht.
                if self.grid_mode().is_some() {
                    if !ctrl {
                        self.grid_wheel(delta);
                    }
                    return Some(LRESULT(0));
                }
                if self.model_zoom(1.0015f32.powf(delta)) {
                    return Some(LRESULT(0));
                }
                if let Some(v) = self.view.as_mut() {
                    if ctrl {
                        v.zoom_at(1.0015f32.powf(delta), pt.x as f32, pt.y as f32);
                    } else {
                        v.scroll_by(0.0, -delta / 120.0 * vh * 0.15, true);
                    }
                    self.view_changed();
                }
            }
            WM_MOUSEHWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
                self.on_hwheel(delta);
            }
            // Symbol links in der Titelleiste ziehen = Datei ziehen (wie das Symbol in der Vorschau am Mac);
            // nur geklickt öffnet es wie gewohnt das Fenstermenü.
            WM_NCLBUTTONDOWN if wp.0 as u32 == HTSYSMENU => {
                let (x, y) = mouse_pos(lp);
                if self.drag_out(POINT { x, y }) {
                    return Some(LRESULT(0));
                }
                return None;
            }
            info::WM_INFO_EDIT => {
                self.info_edit_msg(wp, lp);
                return Some(LRESULT(0));
            }
            // Eingabefeld der Dateiinformationen: Es wurde getippt.
            WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => self.info_typed(HWND(lp.0 as *mut _)),
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_pos(lp);
                let (fx, fy) = (x as f32, y as f32);
                self.tips.dismiss(self.hwnd);
                if self.focus.is_some() {
                    self.set_focus(None);
                }
                // Offenes Eingabefeld der Dateiinformationen: Klick daneben speichert. Bei ungültiger Eingabe
                // geschieht nichts, das Feld bleibt offen.
                let editing = self.info_edit.is_some();
                if self.info_in_edit(fx, fy) || !self.info_end_edit(true) {
                    return Some(LRESULT(0));
                }
                // Eine Rückfrage dazwischen hat das Loslassen schon bekommen.
                if editing && !key_down(VK_LBUTTON) {
                    return Some(LRESULT(0));
                }
                let alt = key_down(VK_MENU) && self.cur().is_some();
                if (!alt || self.over_info(fx, fy)) && self.press_down(fx, fy) || self.info_click(fx, fy) {
                    return Some(LRESULT(0));
                }
                // Alt+Ziehen: die angezeigte Datei hinausziehen. DragDetect hat das Loslassen schon
                // verbraucht; ein bloßer Alt+Klick tut deshalb nichts weiter.
                if alt {
                    let mut pt = POINT { x, y };
                    unsafe {
                        let _ = ClientToScreen(self.hwnd, &mut pt);
                    }
                    self.drag_out(pt);
                    return Some(LRESULT(0));
                }
                // Neben den Knöpfen: Leisten schlucken den Klick, der Fortschrittsbalken wird gezogen.
                if self.tap(fx, fy) {
                    if self.media_drag {
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    }
                    return Some(LRESULT(0));
                }
                self.sel.drag = Some(self.sel_down(x, y, key_down(VK_SHIFT), key_down(VK_CONTROL)));
                self.drag = Some((x, y));
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            // Mittlere Taste: immer verschieben.
            WM_MBUTTONDOWN => {
                self.sel.drag = Some(select::Drag::Pan);
                self.drag = Some(mouse_pos(lp));
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            WM_MBUTTONUP => {
                self.sel.drag = None;
                self.drag = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    let _ = ScreenToClient(self.hwnd, &mut pt);
                }
                if self.help.is_some() || self.on_status(pt.y as f32) {
                    return None;
                }
                let c = self.sel_cursor(pt.x as f32, pt.y as f32)?;
                unsafe {
                    if let Ok(h) = LoadCursorW(None, c) {
                        let _ = SetCursor(Some(h));
                    }
                }
                return Some(LRESULT(1));
            }
            // Rechte Taste ziehen: Datei hinausziehen (z. B. nach Edge); nur geklickt bleibt es das Menü.
            WM_RBUTTONDOWN => {
                self.tips.dismiss(self.hwnd);
                let (x, y) = mouse_pos(lp);
                let free = self.help.is_none() && !self.on_status(y as f32) && !self.start_screen();
                self.rdrag = (free && self.cur().is_some()).then_some((x, y));
                return None;
            }
            WM_RBUTTONUP => {
                self.rdrag = None;
                return None;
            }
            WM_MOUSEMOVE if self.rdrag.is_some() && (wp.0 & 0x0002) != 0 => {
                let (x, y) = mouse_pos(lp);
                let (x0, y0) = self.rdrag.unwrap_or((x, y));
                let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
                if (x - x0).abs() > dx || (y - y0).abs() > dy {
                    self.rdrag = None;
                    if let Some(path) = self.cur().map(|d| d.path.clone()).filter(|p| p.is_file()) {
                        crate::actions::drag_file(self.hwnd, &path);
                    }
                }
            }
            WM_MOUSEMOVE if self.press.holding() => {
                let (x, y) = mouse_pos(lp);
                // Taste schon oben: ein Menü oder Dialog hat das Loslassen bekommen.
                if wp.0 & 0x0001 == 0 { self.press_cancel() } else { self.press_move(x as f32, y as f32) }
            }
            WM_MOUSEMOVE if self.media_drag => {
                let (x, _) = mouse_pos(lp);
                self.media_seek_to(x as f32);
            }
            WM_MOUSEMOVE => {
                if self.drag.is_none() {
                    let (x, y) = mouse_pos(lp);
                    let (fx, fy) = (x as f32, y as f32);
                    self.grid_hover_at(Some((fx, fy)));
                    self.status_mouse(fx, fy);
                    self.info_mouse(fx, fy);
                    // Windows meldet auch ohne Bewegung, wenn ein Fenster erscheint.
                    if self.mouse_at.replace((x, y)) != Some((x, y)) {
                        self.tip_over(Some((fx, fy)));
                    }
                    if self.help.is_some() {
                        self.help_mouse(fx, fy);
                    } else if self.start_screen() {
                        self.start_mouse(fx, fy);
                    } else {
                        self.sel_hover(fx, fy);
                    }
                }
                if let Some((x0, y0)) = self.drag {
                    let (x, y) = mouse_pos(lp);
                    self.drag = Some((x, y));
                    self.sel.moved |= (x, y) != (x0, y0);
                    if matches!(self.sel.drag, Some(select::Drag::Text | select::Drag::Rect)) {
                        self.sel_move(x, y);
                    } else if let Some(p) = self.model_pose() {
                        // Ziehen dreht: waagrecht um die Hochachse, senkrecht kippen.
                        p.yaw += (x - x0) as f32 * 0.01;
                        p.pitch = (p.pitch + (y - y0) as f32 * 0.01).clamp(-1.55, 1.55);
                        self.dirty = true;
                    } else if let Some(v) = self.view.as_mut() {
                        v.scroll_by((x0 - x) as f32, (y0 - y) as f32, false);
                        self.view_changed();
                    }
                }
            }
            // Mit Pfad: ohne Import wäre der Name eine Bindung, die jede Nachricht fängt.
            windows::Win32::UI::Controls::WM_MOUSELEAVE => {
                self.grid_hover_at(None);
                self.status_leave();
                // Beim Wechsel in ein Eingabefeld meldet dieses selbst, wo die Maus steht.
                if !self.over_edit() {
                    self.tip_over(None);
                }
                self.info_mouse(-1.0, -1.0);
                if self.start_hover.take().is_some() {
                    self.dirty = true;
                }
            }
            WM_TIMER if wp.0 == status::TIMER_STATUS => self.status_timer(),
            WM_LBUTTONUP if self.press.holding() => {
                let (x, y) = mouse_pos(lp);
                self.press_up(x as f32, y as f32);
            }
            WM_CAPTURECHANGED => {
                self.press_cancel();
                return None;
            }
            WM_LBUTTONUP if self.media_drag => {
                self.media_drag = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_LBUTTONUP => {
                self.sel_up();
                self.drag = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_TIMER if wp.0 == features::TIMER_UPDATE => self.update_idle(),
            WM_TIMER if wp.0 == features::TIMER_USAGE => self.usage_poll(),
            WM_TIMER if wp.0 == features::TIMER_DEFAULT => self.default_tick(),
            // Beenden über Fenster schließen (X, Alt+F4): vorher nach einem geladenen Update fragen.
            // Schließt die Installation das Fenster (Marker in WPARAM), nicht fragen.
            WM_CLOSE if wp.0 != crate::instance::CLOSE_FOR_INSTALL => {
                self.confirm_exit();
                return None;
            }
            WM_TIMER if wp.0 == TIMER_STATE => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_STATE);
                }
                self.save_state(true);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// Gibt false zurück, wenn die Taste nicht behandelt wurde.
    fn on_key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        if self.help.is_some() && self.help_key(vk, ctrl, shift) {
            return true;
        }
        match vk {
            // Ein Fehlerhinweis geht mit ESC weg; sonst beendet ESC sofort.
            VK_ESCAPE if self.notice.is_some() || self.toast.as_ref().is_some_and(|t| t.1 == Sign::Warn) => self.toast_expired(),
            // ESC hebt zuerst eine Markierung auf.
            VK_ESCAPE if self.sel_clear() => {}
            // Mehrfachansicht: Blättern um eine ganze Ansicht, ESC zurück zu einer Seite.
            _ if !ctrl && self.grid_key(vk, shift) => {}
            _ if !ctrl && self.start_key(vk, shift) => {}
            VK_BACK | VK_LEFT if (vk == VK_BACK || key_down(VK_MENU)) && self.mail_return() => {}
            _ if ctrl && vk == VK_S => self.save_attachments(),
            // Beenden erst mit dem zweiten ESC kurz hintereinander; das erste zeigt einen Hinweis.
            VK_ESCAPE if !self.esc_armed.is_some_and(|t| t.elapsed() < ESC_AGAIN) => {
                self.esc_armed = Some(Instant::now());
                self.toast(t("Zum Beenden noch einmal Esc drücken", "Press Esc again to exit"));
            }
            VK_ESCAPE => {
                self.esc_armed = None;
                self.save_state(true);
                self.confirm_exit();
                self.quit = true;
            }
            // 3D-Modell: Pfeile drehen (Shift+←/→, ↑/↓), Pos1 oder 0 stellt die Ansicht zurück.
            VK_HOME | VK_0 | VK_NUMPAD0 if self.model_pose().is_some() => {
                if let Some(p) = self.model_pose() {
                    *p = Pose::default();
                }
                self.dirty = true;
            }
            VK_LEFT | VK_RIGHT if shift && self.model_pose().is_some() => {
                self.model_turn(if vk == VK_LEFT { -0.26 } else { 0.26 }, 0.0)
            }
            VK_UP | VK_DOWN if self.model_pose().is_some() => self.model_turn(0.0, if vk == VK_UP { -0.26 } else { 0.26 }),
            // Alt+Enter: Eigenschaften, Umschalt+Enter: „Öffnen mit“, Enter: Standardprogramm.
            VK_RETURN if key_down(VK_MENU) => self.properties(),
            VK_RETURN if shift => self.open_with(),
            VK_RETURN => self.edit(),
            VK_DELETE => self.recycle_current(),
            VK_F3 => {
                if self.search.as_ref().is_some_and(|s| !s.text.is_empty()) {
                    self.find(!shift);
                } else {
                    self.start_search();
                }
            }
            // Strg+Umschalt+T: Text erkennen und kopieren.
            _ if ctrl && shift && vk == VK_T => self.extract_text(),
            _ if ctrl && vk == VK_N => self.new_window(),
            _ if ctrl && vk == VK_O => self.pick_and_open(),
            _ if ctrl && vk == VK_V => self.paste(),
            _ if ctrl && vk == VK_U => self.start_update(),
            _ if ctrl && vk == VK_D => self.make_default(),
            _ if ctrl && vk == VK_F => self.start_search(),
            _ if ctrl && shift && vk == VK_C => self.copy_path(),
            _ if ctrl && vk == VK_C => self.copy(),
            _ if ctrl && vk == VK_A => self.select_all(),
            _ if !ctrl && !shift && vk == VK_R => self.rotate(1),
            _ if !ctrl && !shift && !key_down(VK_MENU) && vk == VK_B => self.edit_name(),
            _ if !ctrl && vk == VK_I => self.toggle_info(),
            _ if !ctrl && vk == VK_N => self.toggle_nav(),
            _ if !ctrl && !shift && vk == VK_L => self.rotate(-1),
            _ if !ctrl && !shift && !key_down(VK_MENU) && vk == VK_E => self.show_in_explorer(),
            _ if !ctrl && vk == VK_F => self.toggle_strip(),
            _ if !ctrl && !shift && vk == VK_G => self.toggle_code(),
            _ if !ctrl && !shift && vk == VK_Q && self.is_calendar() => self.event_qr(),
            // Ziffern: Umschalt wählt den Zielordner, Alt verschiebt dorthin, allein = Mehrfachansicht.
            _ if !ctrl && digit(vk).is_some() => {
                let n = digit(vk).unwrap_or(1);
                let slot = n as usize - 1;
                if shift {
                    self.choose_target(slot);
                } else if key_down(VK_MENU) {
                    self.move_current(slot);
                } else {
                    self.set_grid(n);
                }
            }
            VK_RIGHT => self.step_file(1),
            VK_LEFT => self.step_file(-1),
            VK_NEXT => self.with_view(|v| {
                v.page_down();
            }),
            VK_PRIOR => self.with_view(|v| {
                v.page_up();
            }),
            // Video und Audio: Leertaste hält an bzw. spielt weiter; am Ende geht es zur nächsten Datei.
            VK_SPACE if self.cur_player().is_some() => {
                let ended = self.cur_player().is_some_and(|p| p.ended());
                if shift || ended {
                    self.step_file(if shift { -1 } else { 1 });
                } else {
                    if let Some(p) = self.cur_player() {
                        p.toggle();
                    }
                    self.dirty = true;
                }
            }
            VK_SPACE => {
                let edge = self.view.as_mut().map(|v| if shift { v.page_up() } else { v.page_down() });
                match edge {
                    Some(Edge::AtEdge) | None => self.step_file(if shift { -1 } else { 1 }),
                    Some(Edge::Moved) => self.view_changed(),
                }
            }
            VK_DOWN | VK_UP => {
                let step = self.view_h() * 0.1 * if vk == VK_DOWN { 1.0 } else { -1.0 };
                self.with_view(|v| {
                    v.scroll_by(0.0, step, true);
                });
            }
            VK_HOME => self.with_view(|v| v.home()),
            VK_END => self.with_view(|v| v.end()),
            VK_F11 => self.toggle_fullscreen(),
            VK_F1 => self.toggle_help(),
            VK_ADD | VK_OEM_PLUS => self.zoom_center(1.25),
            VK_SUBTRACT | VK_OEM_MINUS => self.zoom_center(0.8),
            _ if ctrl && vk == VK_0 || ctrl && vk == VK_NUMPAD0 => self.with_view(|v| v.set_zoom(Zoom::Fit)),
            _ if ctrl && vk == VK_1 || ctrl && vk == VK_NUMPAD1 => self.with_view(|v| v.set_zoom(Zoom::Scale(1.0))),
            _ if ctrl && vk == VK_2 || ctrl && vk == VK_NUMPAD2 => self.with_view(|v| v.set_zoom(Zoom::FitWidth)),
            // Im Startfenster wie der Knopf „Zuletzt“.
            _ if ctrl && vk == VK_L && self.start_screen() => self.open_last(),
            _ if ctrl && vk == VK_L => self.jump_to_previous_session(),
            _ => return false,
        }
        true
    }

    /// Klick auf die Wiedergabeleiste bzw. die Wellenform. true = verbraucht.
    fn media_click(&mut self, x: f32, y: f32) -> bool {
        let Some(h) = self.media_hits.get().filter(|_| self.cur_player().is_some()) else { return false };
        let inside = |r: [f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        if inside(h.play) {
            if let Some(p) = self.cur_player() {
                p.toggle();
            }
        } else if inside(h.speed) {
            if let Some(p) = self.cur_player() {
                let now = p.rate();
                let next = SPEEDS.iter().copied().find(|s| *s > now + 0.01).unwrap_or(SPEEDS[0]);
                p.set_rate(next);
                let label = speed_label(next);
                self.toast(tr!("Geschwindigkeit {label}", "Speed {label}"));
            }
        } else if inside(h.bar) {
            self.media_drag = true;
            self.media_seek_to(x);
        } else if let Some(w) = h.wave.filter(|w| inside(*w) && y < h.bar[1]) {
            self.media_seek_frac((x - w[0]) / w[2].max(1.0));
        } else {
            return false;
        }
        self.dirty = true;
        true
    }

    /// Fortschrittsbalken gezogen bzw. geklickt: an diese Stelle springen.
    fn media_seek_to(&mut self, x: f32) {
        let Some(h) = self.media_hits.get() else { return };
        let [x0, x1] = h.track;
        if x1 > x0 {
            self.media_seek_frac((x - x0) / (x1 - x0));
        }
    }

    fn media_seek_frac(&mut self, f: f32) {
        if let Some(p) = self.cur_player() {
            if let (_, Some(d)) = p.position() {
                p.seek(d * f.clamp(0.0, 1.0) as f64);
            }
        }
        self.dirty = true;
    }

    fn with_view(&mut self, f: impl FnOnce(&mut View)) {
        if let Some(v) = self.view.as_mut() {
            f(v);
            self.view_changed();
        }
    }

    /// Lage des aktuellen 3D-Modells, wenn eines angezeigt wird.
    fn model_pose(&mut self) -> Option<&mut Pose> {
        let id = self.current?;
        self.docs.iter_mut().find(|d| d.id == id).filter(|d| d.model.is_some()).map(|d| &mut d.pose)
    }

    fn model_zoom(&mut self, k: f32) -> bool {
        let Some(p) = self.model_pose() else { return false };
        p.zoom = (p.zoom * k).clamp(0.2, 20.0);
        self.dirty = true;
        true
    }

    fn model_turn(&mut self, yaw: f32, pitch: f32) {
        if let Some(p) = self.model_pose() {
            p.yaw += yaw;
            p.pitch = (p.pitch + pitch).clamp(-1.55, 1.55);
            self.dirty = true;
        }
    }

    fn zoom_center(&mut self, k: f32) {
        if self.model_zoom(k) {
            return;
        }
        let (x, y) = (self.view_w() / 2.0, self.view_h() / 2.0);
        self.with_view(|v| v.zoom_at(k, x, y));
    }

    fn on_hwheel(&mut self, delta: f32) {
        let now = Instant::now();
        if now - self.swipe_last > SWIPE_PAUSE {
            self.swipe_acc = 0.0;
            self.swipe_done = false;
        }
        self.swipe_last = now;
        let wide = self.view.as_ref().is_some_and(|v| {
            let r = v.page_rect(v.current_page());
            r.w > self.view_w() + 1.0
        });
        if wide {
            // Breiter Inhalt: waagrecht scrollen statt blättern.
            let vw = self.view_w();
            self.with_view(|v| {
                v.scroll_by(delta / 120.0 * vw * 0.15, 0.0, true);
            });
            return;
        }
        if self.swipe_done {
            return;
        }
        self.swipe_acc += delta;
        if self.swipe_acc.abs() >= SWIPE_THRESHOLD {
            self.swipe_done = true;
            self.step_file(if self.swipe_acc > 0.0 { 1 } else { -1 });
        }
    }

    fn view_changed(&mut self) {
        self.dirty = true;
        self.save_state(false);
    }

    fn toggle_fullscreen(&mut self) {
        self.status.peek = false;
        self.status.shown = false;
        unsafe {
            if let Some((style, wp)) = self.fullscreen.take() {
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, style);
                let _ = SetWindowPlacement(self.hwnd, &wp);
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                );
            } else {
                let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
                let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                if GetWindowPlacement(self.hwnd, &mut wp).is_ok() && GetMonitorInfoW(mon, &mut mi).as_bool() {
                    SetWindowLongPtrW(self.hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
                    let r = mi.rcMonitor;
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOP),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                    );
                    self.fullscreen = Some((style, wp));
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Letzte Position

    /// Speichert die Position: sofort bei Datei- oder Seitenwechsel, sonst höchstens alle 250 ms.
    fn save_state(&mut self, urgent: bool) {
        let Some(path) = self.cur().map(|d| d.path.clone()) else { return };
        // Temp-Dateien (Anhänge, Zwischenablage) verschwinden beim Beenden: nicht als letzte Datei merken.
        if mail::is_temp(&path) || crate::paste::is_temp(&path) {
            return;
        }
        let (page, frac, zoom) = match &self.view {
            Some(v) => (v.current_page(), v.frac(), v.zoom),
            None => match &self.restore {
                Some(r) => (r.page as usize, r.frac, r.zoom),
                None => (0, 0.0, Zoom::Fit),
            },
        };
        let key = (path.clone(), page);
        let page_changed = self.saved_page.as_ref() != Some(&key);
        if !(urgent || page_changed) {
            if self.state_due.is_none() {
                self.state_due = Some(Instant::now() + STATE_INTERVAL);
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_STATE, STATE_INTERVAL.as_millis() as u32, None);
                }
            }
            return;
        }
        self.state_due = None;
        self.saved_page = Some(key);
        self.store.set_current(Position { path, page: page as u32, frac, zoom });
    }

    /// Vorschauhandler halten Dateien offen: vor Löschen, Verschieben, Umbenennen und Ersetzen alle
    /// schließen, auch die zwischengespeicherten.
    pub(super) fn close_previews(&mut self) {
        self.preview = None;
        self.preview_cache.clear();
    }

    pub fn shutdown(&mut self) {
        self.close_previews();
        mail::cleanup();
        crate::paste::cleanup();
        self.player = None;
        self.store.close();
        self.images.stop();
        self.pdf.stop();
    }

    fn update_title(&self) {
        if self.hwnd.is_invalid() {
            return;
        }
        let name = self
            .cur()
            .and_then(|d| d.path.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let pos = if self.files.len() > 1 { format!(" ({}/{})", self.index + 1, self.files.len()) } else { String::new() };
        // Ohne Datei (Startfenster) nur der Produktname, ohne führenden Strich.
        // Windows kürzte sonst hinten, also den Programmnamen: lieber den Dateinamen in der Mitte.
        let title = if name.is_empty() {
            afv_core::PRODUCT_NAME.to_string()
        } else {
            let tail = format!("{pos} – {}", afv_core::PRODUCT_NAME);
            // Neben dem Text stehen Symbol und drei Knöpfe.
            let room = self.vw - 184.0 * self.ui();
            let caption = CaptionFont::new(self.dpi as u32);
            format!("{}{tail}", shorten_middle(&name, |n| caption.width(&format!("{n}{tail}")) <= room))
        };
        unsafe {
            let mut old = [0u16; 1024];
            let n = GetWindowTextW(self.hwnd, &mut old) as usize;
            if String::from_utf16_lossy(&old[..n]) != title {
                let _ = SetWindowTextW(self.hwnd, &HSTRING::from(title));
            }
        }
    }
}

/// Schrift der Titelleiste, nur zum Messen.
struct CaptionFont(windows::Win32::Graphics::Gdi::HDC, windows::Win32::Graphics::Gdi::HFONT);

impl CaptionFont {
    fn new(dpi: u32) -> CaptionFont {
        use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, CreateFontIndirectW, SelectObject};
        let size = size_of::<NONCLIENTMETRICSW>() as u32;
        let mut m = NONCLIENTMETRICSW { cbSize: size, ..Default::default() };
        unsafe {
            let _ = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, size, Some((&mut m as *mut NONCLIENTMETRICSW).cast()), 0, dpi);
            let (dc, font) = (CreateCompatibleDC(None), CreateFontIndirectW(&m.lfCaptionFont));
            SelectObject(dc, font.into());
            CaptionFont(dc, font)
        }
    }

    fn width(&self, s: &str) -> f32 {
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut size = windows::Win32::Foundation::SIZE::default();
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::GetTextExtentPoint32W(self.0, &wide, &mut size);
        }
        size.cx as f32
    }
}

impl Drop for CaptionFont {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::DeleteDC(self.0);
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(self.1.into());
        }
    }
}

/// `s` in der Mitte mit „…“ kürzen, bis es passt (Anfang und Dateityp bleiben lesbar).
fn shorten_middle(s: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    if fits(s) {
        return s.to_string();
    }
    let c: Vec<char> = s.chars().collect();
    let cut = |keep: usize| -> String {
        c[..keep.div_ceil(2)].iter().chain(&['…']).chain(&c[c.len() - keep / 2..]).collect()
    };
    let (mut lo, mut hi) = (0, c.len().saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&cut(mid)) { lo = mid } else { hi = mid - 1 }
    }
    cut(lo)
}

#[cfg(test)]
mod tests {
    use super::shorten_middle;

    #[test]
    fn file_name_is_cut_in_the_middle() {
        let fit = |n: usize| move |s: &str| s.chars().count() <= n;
        assert_eq!(shorten_middle("kurz.jpg", fit(8)), "kurz.jpg");
        assert_eq!(shorten_middle("Ein sehr langer Name.jpg", fit(11)), "Ein s…e.jpg");
        assert_eq!(shorten_middle("Größe.png", fit(1)), "…");
        assert_eq!(shorten_middle("", fit(0)), "");
    }
}

/// Seiten eines seitenweisen Dokuments in Pixelgröße anfordern, soweit sie fehlen oder unscharf
/// sind; Seiten außerhalb von `keep` freigeben und ihre Aufträge verwerfen.
fn request_paged(d: &mut Doc, q: &JobQueue<DocJob>, wanted: Vec<(usize, u32, u32)>, keep: std::ops::Range<usize>) {
    let id = d.id;
    // Grob zuerst (nicht bei der Wellenform: die ist ohnehin schnell gezeichnet).
    let coarse = (d.kind.is_vector() && d.kind != Kind::Audio) || d.kind == Kind::Jxl;
    d.pages.retain(|p, _| keep.contains(p));
    d.want.retain(|p, _| keep.contains(p));
    q.retain(|doc, j| doc != id || !matches!(j, DocJob::Render { page, .. } if !keep.contains(page)));
    for (p, w, h) in wanted {
        let have = d.pages.get(&p).map(|b| b.w);
        let sharp = have.is_some_and(|hw| (hw as f32 - w as f32).abs() <= w as f32 * 0.15);
        if sharp || d.want.get(&p) == Some(&w) {
            continue;
        }
        // Ältere Aufträge derselben Seite (z. B. beim Zoomen) sind überholt.
        q.retain(|doc, j| doc != id || !matches!(j, DocJob::Render { page, .. } if *page == p));
        if coarse && have.is_none() && w > 256 {
            // Grob zuerst, damit sofort etwas zu sehen ist.
            q.push(id, DocJob::Render { page: p, w: (w / 4).max(1), h: (h / 4).max(1) });
        }
        d.want.insert(p, w);
        q.push(id, DocJob::Render { page: p, w, h });
    }
}

/// Pixelgröße einer Seite beim aktuellen Maßstab, begrenzt auf `max`.
fn page_px(v: &View, page: usize, max: u32) -> (u32, u32) {
    let (w, h) = v.raw_page_size(page);
    let mut s = v.scale();
    let longest = w.max(h) * s;
    if longest > max as f32 {
        s *= max as f32 / longest;
    }
    (((w * s).round() as u32).max(1), ((h * s).round() as u32).max(1))
}

/// `video`: aktuelles Videobild statt des ersten Bildes.
fn draw_doc(gpu: &mut Gpu, doc: &Doc, v: &View, video: Option<&Bitmap>) {
    let scale = v.scale();
    let rot = v.rotation();
    for p in v.visible_pages(0) {
        // Ungedrehtes Rechteck um dieselbe Mitte; die Drehung übernimmt die GPU.
        let rr = v.page_rect(p);
        let (cx, cy) = (rr.x + rr.w / 2.0, rr.y + rr.h / 2.0);
        let (uw, uh) = if rot % 2 == 1 { (rr.h, rr.w) } else { (rr.w, rr.h) };
        let r = afv_core::view::Rect { x: cx - uw / 2.0, y: cy - uh / 2.0, w: uw, h: uh };
        gpu.rotate(rot, cx, cy);
        let dest = rect(r.x, r.y, r.w, r.h);
        match (video, doc.pages.get(&p)) {
            (Some(bmp), _) => gpu.draw(bmp, dest, None, true),
            (None, Some(b)) => gpu.draw(&b.bmp, dest, None, true),
            (None, None) if doc.kind.is_paged() => gpu.fill(dest, PAPER_PENDING, 1.0),
            (None, None) => {}
        }
        // Hell: weiße Seiten mit feiner Kante vom grauen Canvas absetzen (Bilder ohne Kante).
        if let Some(edge) = page_edge().filter(|_| video.is_none() && matches!(doc.kind, Kind::Pdf | Kind::Text | Kind::Markdown | Kind::Archive)) {
            gpu.outline(rect(r.x - 0.5, r.y - 0.5, r.w + 1.0, r.h + 1.0), edge, 1.0);
        }
        if doc.kind == Kind::Image && p == 0 {
            let pre_scale = doc.pages.get(&0).map_or(0.0, |b| b.w as f32 / v.raw_page_size(0).0);
            if scale > pre_scale * 1.05 {
                for (t, bmp) in &doc.tiles {
                    let d = rect(r.x + t[0] as f32 * scale, r.y + t[1] as f32 * scale, t[2] as f32 * scale, t[3] as f32 * scale);
                    gpu.draw(bmp, d, None, scale < 1.0);
                }
            }
        }
    }
    gpu.rotate(0, 0.0, 0.0);
    let (vw, vh) = v.viewport();
    if v.page_count() > 1 {
        let label = format!("{} / {}", v.current_page() + 1, v.page_count());
        let box_r = rect(vw / 2.0 - 60.0, vh - 44.0, 120.0, 28.0);
        gpu.fill(box_r, SURFACE(), 0.85);
        gpu.text(&label, box_r, TEXT());
    }
}

/// Klickflächen der Wiedergabeleiste (Bildschirmkoordinaten `[x, y, b, h]`).
#[derive(Clone, Copy, Default)]
pub(crate) struct MediaHits {
    pub play: [f32; 4],
    /// Fortschrittsbalken: ganze Höhe der Leiste zum Treffen; `track` ist die Linie selbst.
    pub bar: [f32; 4],
    pub track: [f32; 2],
    pub speed: [f32; 4],
    /// Audio: Wellenform (Klick springt an die Stelle).
    pub wave: Option<[f32; 4]>,
}

/// Wiedergabegeschwindigkeiten (Knopf schaltet weiter).
pub(crate) const SPEEDS: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

/// „1,5×“
fn speed_label(r: f64) -> String {
    afv_core::lang::decimal(format!("{r}×"))
}

/// Wiedergabe: Abspielmarke in der Wellenform und unten eine Leiste mit Abspielen/Anhalten,
/// Zeit, ziehbarem Fortschrittsbalken und Geschwindigkeit.
fn draw_media(gpu: &mut Gpu, doc: &Doc, v: &View, p: &crate::media::Player, u: f32, hits: &std::cell::Cell<Option<MediaHits>>, press: &press::Press) {
    let (pos, dur) = p.position();
    let r = v.page_rect(0);
    let frac = dur.map_or(0.0, |d| (pos / d).clamp(0.0, 1.0) as f32);
    let mut out = MediaHits::default();
    if doc.kind == Kind::Audio && v.rotation() == 0 {
        gpu.fill(rect(r.x + r.w * frac - u, r.y, 2.0 * u, r.h), ACCENT(), 1.0);
        out.wave = Some([r.x, r.y, r.w, r.h]);
    }
    let (vw, vh) = v.viewport();
    let w = (vw - 24.0 * u).min(760.0 * u).max(240.0 * u);
    let (bx, by, bh) = ((vw - w) / 2.0, vh - 56.0 * u, 44.0 * u);
    gpu.round(rect(bx, by, w, bh), 10.0 * u, SURFACE(), 0.92);
    let glyph = crate::gpu::Font::new(16.0 * u).icons().center();
    let small = crate::gpu::Font::new(12.0 * u).center();
    // Abspielen / Anhalten
    out.play = [bx + 6.0 * u, by + 4.0 * u, 36.0 * u, 36.0 * u];
    let pr = out.play;
    let pk = press.amount(&pr);
    gpu.round(rect(pr[0], pr[1], pr[2], pr[3]), 18.0 * u, ACCENT(), 1.0);
    gpu.press(rect(pr[0], pr[1], pr[2], pr[3]), 18.0 * u, Face::Accent, pk, u);
    gpu.label(if p.playing() { "\u{E769}" } else { "\u{E768}" }, rect(pr[0], pr[1], pr[2], pr[3]), accent_ink(pk), 1.0, glyph);
    // Zeit links und rechts vom Balken
    let tw = 64.0 * u;
    let t0 = bx + 48.0 * u;
    gpu.label(&crate::media::clock(pos), rect(t0, by, tw, bh), TEXT(), 1.0, small);
    // Geschwindigkeit ganz rechts
    out.speed = [bx + w - 56.0 * u, by + 8.0 * u, 48.0 * u, 28.0 * u];
    let sr = out.speed;
    gpu.round(rect(sr[0], sr[1], sr[2], sr[3]), 6.0 * u, HOVER(), 1.0);
    gpu.press(rect(sr[0], sr[1], sr[2], sr[3]), 6.0 * u, Face::Neutral, press.amount(&sr), u);
    gpu.label(&speed_label(p.rate()), rect(sr[0], sr[1], sr[2], sr[3]), TEXT(), 1.0, small);
    let t1 = sr[0] - 4.0 * u - tw;
    gpu.label(&dur.map_or_else(|| "–:––".into(), crate::media::clock), rect(t1, by, tw, bh), MUTED(), 1.0, small);
    // Balken mit Knopf an der Stelle
    let (x0, x1) = (t0 + tw + 4.0 * u, t1 - 4.0 * u);
    let ty = by + bh / 2.0;
    if x1 > x0 {
        gpu.round(rect(x0, ty - 2.0 * u, x1 - x0, 4.0 * u), 2.0 * u, LINE(), 1.0);
        let xp = x0 + (x1 - x0) * frac;
        gpu.round(rect(x0, ty - 2.0 * u, xp - x0, 4.0 * u), 2.0 * u, ACCENT(), 1.0);
        gpu.round(rect(xp - 7.0 * u, ty - 7.0 * u, 14.0 * u, 14.0 * u), 7.0 * u, TEXT(), 1.0);
        out.bar = [x0 - 8.0 * u, by, x1 - x0 + 16.0 * u, bh];
        out.track = [x0, x1];
    }
    hits.set(Some(out));
}

/// Ziffer 1–9 der Haupttastatur oder des Ziffernblocks.
fn digit(vk: VIRTUAL_KEY) -> Option<u32> {
    if (VK_1.0..=VK_9.0).contains(&vk.0) {
        Some((vk.0 - VK_0.0) as u32)
    } else if (VK_NUMPAD1.0..=VK_NUMPAD9.0).contains(&vk.0) {
        Some((vk.0 - VK_NUMPAD0.0) as u32)
    } else {
        None
    }
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

fn mouse_pos(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as u16 as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32)
}

pub fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    ((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32)
}
