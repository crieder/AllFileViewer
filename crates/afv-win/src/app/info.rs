//! Seitenleiste „Dateiinformationen“: Gruppen mit Werten, Eingabefelder, Symbolleiste und Tastatur.

use afv_core::formats::human_size;

use super::fileinfo::{self, ToolBtn, Unit};
use super::press::inside;
use super::*;
use crate::gpu::Font;
use crate::props::{Field, Group, Prop};

const INFO_W: f32 = 340.0;
/// Mindesthöhe neben einem flachen Bild.
const INFO_MIN_H: f32 = 560.0;
/// Höhe der Symbolleiste, eines Eingabefelds und einer leeren Zeile.
const TOOLS_H: f32 = 48.0;
const FIELD_H: f32 = 28.0;
const EMPTY_H: f32 = 26.0;
/// Zugeklappte Gruppen, ein Bit je Gruppe.
const CLOSED_SETTING: &str = "InfoZu";

fn group_title(g: Group, image: bool) -> &'static str {
    match g {
        Group::File => t("Datei", "File"),
        Group::Content if image => t("Bild", "Image"),
        Group::Content => t("Inhalt", "Content"),
        Group::Description => t("Beschreibung", "Description"),
        Group::Origin => t("Herkunft", "Origin"),
        Group::Camera => t("Kamera", "Camera"),
        Group::Photo => t("Erweiterte Fotoeigenschaften", "Advanced photo"),
        Group::System => "System",
    }
}

struct InfoRow {
    group: Group,
    name: String,
    value: String,
    /// Was ein Klick auf den Wert tut.
    act: Option<InfoAct>,
    /// Ohne `act`: warum sich der Wert nicht ändern lässt.
    why: &'static str,
}

/// Ein Eingabefeld (Windows-Steuerelement) mit seinem Rahmen im Fenster.
pub(crate) struct EditBox {
    hwnd: HWND,
    font: windows::Win32::Graphics::Gdi::HFONT,
    pub rect: [f32; 4],
    /// Zu markieren, sobald das Feld an seinem Platz ist.
    select: Option<isize>,
}

/// Offene Eingabe: ein Feld oder zwei (Breite und Höhe).
pub(crate) struct InfoEdit {
    pub act: InfoAct,
    pub doc: DocId,
    /// Eigenschaft, falls `act` eine ändert (die Liste kann inzwischen neu gelesen sein).
    pub prop: Option<Prop>,
    pub boxes: Vec<EditBox>,
    /// Startwerte: unverändert = nichts tun.
    pub start: Vec<String>,
    pub unit: Unit,
    /// Seitenverhältnis bleibt.
    pub chain: bool,
    /// Genaue Pixel; Umschalten der Einheit rundet nichts weg.
    pub px: [f64; 2],
    /// Ungültige Eingabe: was erwartet wird.
    error: Option<String>,
    /// Die Datei wurde inzwischen von außen geändert.
    pub outdated: bool,
}

impl InfoEdit {
    pub fn texts(&self) -> Vec<String> {
        self.boxes.iter().map(|b| window_text(b.hwnd)).collect()
    }

    /// Text eines Felds setzen, ohne es als Eingabe zu werten.
    pub fn set(&self, i: usize, text: &str) {
        unsafe {
            let _ = SetWindowTextW(self.boxes[i].hwnd, &HSTRING::from(text));
        }
    }

    /// Den Inhalt aller Felder markieren, damit Tippen ihn ersetzt.
    pub fn select_all(&self) {
        for b in &self.boxes {
            unsafe {
                SendMessageW(b.hwnd, 0x00B1, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
        }
    }

    fn focus(&self) {
        if let Some(b) = self.boxes.first() {
            unsafe {
                let _ = SetFocus(Some(b.hwnd));
            }
        }
    }

    /// Zeile unter den Feldern; `true` = Fehler.
    fn note(&self) -> Option<(String, bool)> {
        if let Some(e) = &self.error {
            return Some((e.clone(), true));
        }
        if self.outdated {
            return Some((t("Die Datei wurde inzwischen geändert, Deine Eingabe ist noch da.", "The file has changed in the meantime, your input is still here.").into(), false));
        }
        let date = self.act == InfoAct::Created || self.prop.as_ref().is_some_and(|p| p.field == Field::Date);
        let multi = self.prop.as_ref().is_some_and(|p| p.field == Field::Text(true));
        date.then(crate::props::date_hint).or(multi.then(|| t("Mehrere Werte mit ; trennen", "Separate several values with ;").into())).map(|s| (s, false))
    }
}

/// Zeile mit ihrer Lage im rollenden Inhalt.
struct Placed {
    row: InfoRow,
    /// Lage der Gruppenüberschrift davor.
    title: Option<f32>,
    y: f32,
    /// Höhe des Werts bzw. der Eingabe.
    h: f32,
    hidden: bool,
}

impl App {
    /// Die Ansichten sind gemerkt, im Startfenster gehören sie aber zu keiner Datei.
    pub(super) fn info_open(&self) -> bool {
        self.show_info && !self.start_screen()
    }

    pub(super) fn info_w(&self) -> f32 {
        INFO_W * self.ui()
    }

    /// Rechts über die volle Höhe; bei einem einzelnen Bild so hoch wie dieses, mindestens aber
    /// `INFO_MIN_H` (mittig zum Bild), damit genug Zeilen Platz haben.
    fn info_rect(&self) -> [f32; 4] {
        let (iw, vh) = (self.info_w(), self.view_h());
        let (mut y0, mut y1) = (0.0, vh);
        let image = self.cur().is_some_and(|d| d.kind == Kind::Image) && self.grid_mode().is_none();
        if let Some(v) = self.view.as_ref().filter(|v| image && v.page_count() == 1) {
            let r = v.page_rect(v.current_page());
            let (t, b) = (r.y.max(0.0), (r.y + r.h).min(vh));
            let min = (INFO_MIN_H * self.ui()).min(vh);
            if b - t >= min {
                (y0, y1) = (t, b);
            } else {
                let top = ((t + b) / 2.0 - min / 2.0).clamp(0.0, vh - min);
                (y0, y1) = (top, top + min);
            }
        }
        [self.vw - iw, y0, iw, y1 - y0]
    }

    pub(super) fn closed_groups() -> u32 {
        crate::setup::setting_dword(CLOSED_SETTING).unwrap_or(0)
    }

    /// Warum sich an der Datei nichts ändern lässt (leer = geht).
    pub(super) fn info_lock(d: &Doc) -> &'static str {
        if d.missing {
            t("Die Datei ist nicht mehr vorhanden.", "The file no longer exists.")
        } else if d.attrs & 1 != 0 {
            t("Die Datei ist schreibgeschützt.", "The file is read-only.")
        } else {
            ""
        }
    }

    /// Zeilen, nach Gruppen geordnet; in jeder Gruppe erst die ausgefüllten, dann die leeren.
    fn info_rows(&mut self) -> Vec<InfoRow> {
        let mut rows: Vec<InfoRow> = Vec::new();
        let size = self.size_text();
        // Die Zeile der offenen Eingabe bleibt, auch wenn die Datei inzwischen fehlt oder schreibgeschützt ist.
        let open = self.info_edit.as_ref().map(|e| (e.act, e.prop.as_ref().map(|p| (p.group, p.name.clone()))));
        let editing = open.as_ref().map(|o| o.0);
        let (sink, view_info) = (self.sink.clone(), self.view.as_ref().map(|v| (v.current_page(), v.page_count())));
        let Some(d) = self.current.and_then(|id| self.docs.iter_mut().find(|d| d.id == id)) else { return rows };
        // Erst beim Öffnen der Dateiinformationen lesen (eigener Thread).
        if d.props.is_none() || std::mem::take(&mut d.props_stale) {
            d.props.get_or_insert_default();
            crate::props::load(sink, d.id, d.path.clone(), d.kind == Kind::Image);
        }
        let lock = Self::info_lock(d);
        let fixed = if lock.is_empty() { t("Diesen Wert legt Windows oder die Kamera fest.", "This value is set by Windows or the camera.") } else { lock };
        let no_type = if !lock.is_empty() {
            lock
        } else if d.facts.several {
            fileinfo::several()
        } else {
            t("Bei diesem Dateityp nicht möglich.", "Not possible for this file type.")
        };
        let mut add = |group: Group, name: &str, value: String, act: Option<InfoAct>, why: &'static str| {
            match rows.iter_mut().find(|r| r.name == name) {
                None => rows.push(InfoRow { group, name: name.into(), value, act, why }),
                // Dieselbe Angabe aus zwei Quellen (Titel eines PDF): die änderbare Zeile gewinnt.
                Some(r) if r.act.is_none() && matches!(act, Some(InfoAct::Prop(_))) => {
                    let value = if value.is_empty() { std::mem::take(&mut r.value) } else { value };
                    *r = InfoRow { group, name: name.into(), value, act, why };
                }
                Some(_) => {}
            }
        };
        let ext = crate::shell::ext(&d.path);
        // Bild in einem Format, das Windows auch schreiben kann.
        let img = d.kind == Kind::Image && !d.facts.several && crate::imgedit::editable(&d.path);
        let on = |yes: bool, act: InfoAct| (yes && lock.is_empty() || Some(act) == editing).then_some(act);
        // Umbenennen und Verschieben gehen auch mit Schreibschutz.
        let here = |act: InfoAct| (!d.missing || Some(act) == editing).then_some(act);
        let name = crate::shell::name(&d.path);
        use Group::*;
        add(File, t("Name", "Name"), name, here(InfoAct::Rename), lock);
        if !ext.is_empty() {
            let act = here(InfoAct::Type).filter(|_| !d.facts.several && !crate::convert::targets(d.kind, &ext).is_empty());
            add(File, t("Dateityp", "File type"), format!(".{ext}"), act, no_type);
        }
        if let Some(dir) = d.path.parent() {
            add(File, t("Ordner", "Folder"), dir.to_string_lossy().into_owned(), here(InfoAct::Folder), lock);
        }
        add(File, t("Dateigröße", "File size"), human_size(d.file_size), on(img, InfoAct::Shrink), no_type);
        if !d.modified.is_empty() {
            add(File, t("Geändert", "Modified"), d.modified.clone(), None, fixed);
        }
        if let (Some((page, count)), Some(sizes)) = (view_info, &d.sizes) {
            match d.kind {
                Kind::Image => add(Content, t("Größe", "Size"), size.unwrap_or_else(|| format!("{} × {} px", sizes[0].0, sizes[0].1)), on(img, InfoAct::Resize), no_type),
                _ if count > 1 => add(Content, t("Seiten", "Pages"), tr!("{} von {count}", "{} of {count}", page + 1), None, fixed),
                _ => {}
            }
        }
        let props = d.props.as_deref().unwrap_or_default();
        for (k, v) in &d.info {
            // EXIF-Angaben eines Bilds nennt Windows meist auch, dann mit änderbarem Wert.
            let twice = d.kind == Kind::Image && props.iter().any(|p| p.value.len() > 2 && (v.contains(&p.value) || p.value.contains(v)));
            if !twice {
                add(Content, k, v.clone(), None, fixed);
            }
        }
        let depth = img && !crate::imgedit::depths(&ext).is_empty();
        for (i, p) in props.iter().enumerate() {
            let edit = on(p.writable, InfoAct::Prop(i));
            let v = p.value.clone();
            match p.canon.as_str() {
                "System.DateCreated" => add(File, t("Erstellt", "Created"), v, on(true, InfoAct::Created), lock),
                "System.FileAttributes" => add(File, t("Attribute", "Attributes"), fileinfo::attr_text(d.attrs), here(InfoAct::Attr), lock),
                // In Bildern ist das Aufnahme- und Bearbeitungszeit; gleiche Namen erscheinen nur einmal.
                "System.Photo.DateTaken" | "System.Document.DateCreated" if d.kind == Kind::Image => add(p.group, t("Aufgenommen", "Date taken"), v, edit, fixed),
                "System.Document.DateSaved" if d.kind == Kind::Image => add(p.group, t("Bearbeitet", "Date edited"), v, edit, fixed),
                "System.Image.BitDepth" => add(Content, t("Farbtiefe", "Color depth"), tr!("{} Bit", "{}-bit", v), on(depth, InfoAct::Depth), no_type),
                "System.Image.HorizontalResolution" => {
                    add(Content, t("Auflösung", "Resolution"), v, on(img && crate::imgedit::dpi_editable(&d.path), InfoAct::Dpi), no_type);
                }
                _ => add(p.group, &p.name, v, edit, fixed),
            }
        }
        if let Some((act, Some((group, name)))) = open.filter(|o| !rows.iter().any(|r| r.act == Some(o.0))) {
            rows.push(InfoRow { group, name, value: String::new(), act: Some(act), why: "" });
        }
        // Leer und nicht (mehr) änderbar: weglassen.
        rows.retain(|r| r.act.is_some() || !r.value.is_empty());
        // Unter „Datei“ zuletzt: Erstellt, Geändert, Attribute (die Eigenschaften kommen erst nach dem Lesen dazu).
        let last = [t("Erstellt", "Created"), t("Geändert", "Modified"), t("Attribute", "Attributes")];
        rows.sort_by_key(|r| {
            let rank = if r.group == File { last.iter().position(|n| *n == r.name).map_or(0, |i| i + 1) } else { 0 };
            (r.group, r.value.is_empty(), rank)
        });
        rows
    }

    /// Titel oben und Symbolleiste unten bleiben stehen, dazwischen rollen die Gruppen.
    pub(super) fn draw_info(&mut self, gpu: &mut Gpu) {
        self.info_hits.clear();
        self.info_fixed.clear();
        self.info_order.clear();
        // `open` schließt das Eingabefeld schon; zur Sicherheit nie das einer anderen Datei zeigen.
        if self.info_edit.as_ref().is_some_and(|e| Some(e.doc) != self.current) {
            self.info_end_edit(false);
        }
        if self.info_doc != self.current {
            self.info_doc = self.current;
            self.info_scroll = 0.0;
        }
        let rows = self.info_rows();
        let u = self.ui();
        let [x, y, w, h] = self.info_rect();
        let p = 16.0 * u;
        gpu.fill(rect(x, y, w, h), SURFACE(), 0.94);
        gpu.fill(rect(x, y, 1.0 * u, h), LINE(), 1.0);
        let inner = w - 2.0 * p;
        gpu.label(t("Dateiinformationen", "File information"), rect(x + p, y + p, inner, 20.0 * u), TEXT(), 1.0, Font::new(14.0 * u).bold());
        let (head, body) = (Font::new(12.0 * u), Font::new(13.0 * u).wrap());
        // Erst messen und den Bildlauf begrenzen, dann zeichnen: sonst steht am Ende ein leerer Rand.
        let (top, view) = (y + p + 28.0 * u, (h - p - (28.0 + TOOLS_H) * u).max(0.0));
        let closed = self.info_closed;
        let (mut cy, mut group) = (0.0, None);
        let mut placed = Vec::with_capacity(rows.len());
        for row in rows {
            let mut title = None;
            if group != Some(row.group) {
                cy += if group.is_some() { 12.0 * u } else { 0.0 };
                title = Some(cy);
                self.info_order.push((InfoAct::Group(row.group), [cy, 26.0 * u]));
                cy += 26.0 * u;
                group = Some(row.group);
            }
            let hidden = closed & 1 << row.group as u32 != 0;
            let editing = self.info_edit.as_ref().filter(|e| Some(e.act) == row.act);
            let at = cy;
            let vh = if hidden {
                0.0
            } else if let Some(e) = editing {
                let labels = if e.boxes.len() > 1 { 18.0 } else { 0.0 };
                let note = e.note().map_or(0.0, |n| gpu.measure(&n.0, head.wrap(), inner).1 + 4.0 * u);
                let vh = (labels + FIELD_H) * u + note;
                cy += 18.0 * u + vh + 12.0 * u;
                vh
            } else if row.value.is_empty() && !self.is_rating(row.act) {
                cy += EMPTY_H * u;
                EMPTY_H * u
            } else {
                let vh = gpu.measure(&row.value, body, inner - 20.0 * u).1.max(18.0 * u);
                cy += 18.0 * u + vh + 10.0 * u;
                vh
            };
            if let (false, Some(a)) = (hidden, row.act) {
                self.info_order.push((a, [at, cy - at]));
            }
            placed.push(Placed { row, title, y: at, h: vh, hidden });
        }
        let max = (cy + 6.0 * u - view).max(0.0);
        // Gewähltes oder geöffnetes Element in den sichtbaren Teil rollen.
        if let Some(&(_, [ay, ah])) = self.info_reveal.take().and_then(|a| self.info_order.iter().find(|o| o.0 == a)) {
            self.info_scroll = self.info_scroll.min(ay).max(ay + ah + 8.0 * u - view);
        }
        self.info_scroll = self.info_scroll.clamp(0.0, max);
        let image = self.cur().is_some_and(|d| matches!(d.kind, Kind::Image | Kind::Jxl));
        let editing = self.info_edit.as_ref().map(|e| e.act);
        // Nur der sichtbare Teil einer Zeile nimmt Klicks an, darunter liegt die Symbolleiste.
        let part = |r: &[f32; 4]| {
            let (a, b) = (r[1].max(top), (r[1] + r[3]).min(top + view));
            (b > a).then(|| [r[0], a, r[2], b - a])
        };
        // Etwas Luft oben für den Fokusrahmen der ersten Überschrift.
        gpu.clip(rect(x, top - 5.0 * u, w, view + 5.0 * u));
        for Placed { row, title, y: at, h: vh, hidden } in placed {
            if let Some(ty) = title {
                let b = [x + p - 6.0 * u, top + ty - self.info_scroll - 3.0 * u, inner + 12.0 * u, 24.0 * u];
                let act = InfoAct::Group(row.group);
                self.row_face(gpu, act, &b, part(&b), self.info_hot == Some(act));
                gpu.label(group_title(row.group, image), rect(x + p, b[1] + 3.0 * u, inner - 20.0 * u, 18.0 * u), ACCENT(), 1.0, head.bold());
                let arrow = if hidden { "\u{E70D}" } else { "\u{E70E}" };
                gpu.label(arrow, rect(x + w - p - 14.0 * u, b[1] + 3.0 * u, 14.0 * u, 18.0 * u), MUTED(), 1.0, Font::new(10.0 * u).icons().center());
                self.info_hits.extend(part(&b).map(|b| (act, b)));
            }
            if hidden {
                continue;
            }
            let cy = top + at - self.info_scroll;
            let hot = |a: InfoAct| if editing.is_some() { false } else { self.info_hot == Some(a) };
            if row.act.is_some() && row.act == editing {
                gpu.label(&row.name, rect(x + p, cy, inner, 18.0 * u), MUTED(), 1.0, head);
                self.draw_edit(gpu, [x + p, cy + 18.0 * u, inner, vh]);
                continue;
            }
            if row.value.is_empty() && !self.is_rating(row.act) {
                // Leeres Feld in einer Zeile: links der Name, rechts die Aufforderung.
                let Some(a) = row.act else { continue };
                let b = [x + p - 6.0 * u, cy, inner + 12.0 * u, vh - 2.0 * u];
                self.row_face(gpu, a, &b, part(&b), hot(a));
                let ask = if self.info_edits(a) { t("Hinzufügen …", "Add…") } else { t("Auswählen …", "Choose…") };
                let aw = gpu.measure(ask, head, 0.0).0;
                gpu.label(&row.name, rect(x + p, cy, inner - aw - 12.0 * u, b[3]), MUTED(), 1.0, head);
                gpu.label(ask, rect(x + p + inner - aw, cy, aw, b[3]), if hot(a) { ACCENT() } else { MUTED() }, 1.0, head);
                self.info_hits.extend(part(&b).map(|b| (a, b)));
                continue;
            }
            gpu.label(&row.name, rect(x + p, cy, inner, 18.0 * u), MUTED(), 1.0, head);
            let cy = cy + 18.0 * u;
            let b = [x + p - 6.0 * u, cy - 2.0 * u, inner + 12.0 * u, vh + 4.0 * u];
            match row.act {
                Some(InfoAct::Prop(i)) if self.is_rating(row.act) => {
                    let set = self.info_prop(i).map_or(0, |p| fileinfo::stars(p.number));
                    for n in 1..=5u8 {
                        let r = [x + p + (n - 1) as f32 * 24.0 * u - 3.0 * u, cy - 2.0 * u, 24.0 * u, vh + 4.0 * u];
                        let act = InfoAct::Star(i, n);
                        self.row_face(gpu, act, &r, part(&r), hot(act));
                        let on = n <= set;
                        gpu.label(if on { "\u{E735}" } else { "\u{E734}" }, rect(r[0], r[1], r[2], r[3]), if on { ACCENT() } else { MUTED() }, 1.0, Font::new(15.0 * u).icons().center());
                        self.info_hits.extend(part(&r).map(|r| (act, r)));
                    }
                    continue;
                }
                Some(a) => {
                    self.row_face(gpu, a, &b, part(&b), hot(a));
                    // Stift: Wert lässt sich eingeben; Pfeil: Menü oder Dialog.
                    let icon = if self.info_edits(a) { "\u{E70F}" } else { "\u{E76C}" };
                    gpu.label(icon, rect(x + w - p - 14.0 * u, cy, 14.0 * u, 18.0 * u), if hot(a) { ACCENT() } else { MUTED() }, 1.0, Font::new(11.0 * u).icons());
                    self.info_hits.extend(part(&b).map(|b| (a, b)));
                }
                None => self.info_fixed.extend(part(&b).map(|b| (b, row.name.clone(), row.why))),
            }
            gpu.label(&row.value, rect(x + p, cy, inner - 20.0 * u, vh + 2.0 * u), TEXT(), 1.0, body);
        }
        gpu.unclip();
        if max > 0.0 {
            // Oben und unten 12 px ausblenden, dazu ein schmaler Rollbalken.
            let (fx, fw) = (x + 1.0 * u, w - 1.0 * u);
            if self.info_scroll > 0.5 {
                gpu.vgradient(rect(fx, top, fw, 12.0 * u), &[(0.0, SURFACE(), 1.0), (1.0, SURFACE(), 0.0)]);
            }
            if self.info_scroll < max - 0.5 {
                gpu.vgradient(rect(fx, top + view - 12.0 * u, fw, 12.0 * u), &[(0.0, SURFACE(), 0.0), (1.0, SURFACE(), 1.0)]);
            }
            let thumb = (view * view / (view + max)).max(24.0 * u);
            gpu.round(rect(x + w - 7.0 * u, top + (view - thumb) * self.info_scroll / max, 3.0 * u, thumb), 1.5 * u, MUTED(), 0.6);
        }
        self.draw_tools(gpu, [x, y + h - TOOLS_H * u, w, TOOLS_H * u]);
        // Das gewählte Element gibt es nicht mehr (andere Datei).
        if let Some(Focus::Info(a)) = self.focus {
            if !matches!(a, InfoAct::Tool(_)) && !self.info_stops(false).contains(&a) {
                self.focus = None;
            }
        }
    }

    /// Liegt `y` in der Symbolleiste?
    pub(super) fn on_tools(&self, y: f32) -> bool {
        let r = self.info_rect();
        y >= r[1] + r[3] - TOOLS_H * self.ui()
    }

    /// Fläche einer Zeile: Hervorhebung, gedrückt, Tastaturfokus; `hit` = ihr anklickbarer Teil.
    fn row_face(&self, gpu: &Gpu, act: InfoAct, b: &[f32; 4], hit: Option<[f32; 4]>, hot: bool) {
        let (u, r) = (self.ui(), rect(b[0], b[1], b[2], b[3]));
        if hot {
            gpu.round(r, 4.0 * u, HOVER(), 1.0);
        }
        gpu.press(r, 4.0 * u, Face::Row, hit.map_or(0.0, |h| self.press.amount(&h)), u);
        if self.focus == Some(Focus::Info(act)) {
            gpu.round_line(r, 4.0 * u, ACCENT(), 1.0, 2.0 * u);
        }
    }

    /// Symbolleiste unten in der Seitenleiste.
    fn draw_tools(&mut self, gpu: &mut Gpu, r: [f32; 4]) {
        let u = self.ui();
        gpu.fill(rect(r[0], r[1], r[2], 1.0 * u), LINE(), 1.0);
        for (i, b) in ToolBtn::ALL.into_iter().enumerate() {
            // „Löschen“ steht allein am rechten Rand.
            let x = if b == ToolBtn::Delete { r[0] + r[2] - 48.0 * u } else { r[0] + (12.0 + i as f32 * 44.0) * u };
            let a = [x, r[1] + 8.0 * u, 36.0 * u, 32.0 * u];
            let (act, rr) = (InfoAct::Tool(b), rect(a[0], a[1], a[2], a[3]));
            let off = !self.tool_lock(b).is_empty();
            let hot = self.info_hot == Some(act) && !off;
            if hot {
                gpu.round(rr, 6.0 * u, HOVER(), 1.0);
            }
            if !off {
                gpu.press(rr, 6.0 * u, Face::Neutral, self.press.amount(&a), u);
            }
            let ink = match b {
                ToolBtn::Delete => DANGER(),
                _ if hot => ACCENT(),
                _ => TEXT(),
            };
            gpu.label(b.icon(), rr, if off { MUTED() } else { ink }, if off { 0.5 } else { 1.0 }, Font::new(16.0 * u).icons().center());
            if self.focus == Some(Focus::Info(act)) {
                gpu.round_line(rr, 6.0 * u, ACCENT(), 1.0, 2.0 * u);
            }
            self.info_hits.push((act, a));
        }
    }

    /// Eingabefelder mit Rahmen, Kette, Einheit und der Zeile darunter; `r` = Platz unter dem Namen.
    fn draw_edit(&mut self, gpu: &mut Gpu, r: [f32; 4]) {
        let (u, hot) = (self.ui(), self.info_hot);
        let (down, focused) = (self.press, unsafe { GetFocus() });
        let Some(e) = &mut self.info_edit else { return };
        let small = Font::new(12.0 * u);
        let two = e.boxes.len() > 1;
        let y = r[1] + if two { 18.0 * u } else { 0.0 };
        let (fh, gap) = (FIELD_H * u, 6.0 * u);
        let mut buttons = Vec::new();
        let mut frames = Vec::new();
        if two {
            let bw = 88.0 * u;
            for (i, name) in [t("Breite", "Width"), t("Höhe", "Height")].into_iter().enumerate() {
                let x = r[0] + i as f32 * (bw + 28.0 * u + 2.0 * gap);
                gpu.label(name, rect(x, r[1], bw, 16.0 * u), MUTED(), 1.0, Font::new(11.0 * u));
                frames.push([x, y, bw, fh]);
            }
            buttons.push((InfoAct::Chain, [r[0] + bw + gap, y, 28.0 * u, fh]));
        }
        let left = frames.last().map_or(r[0], |f| f[0] + f[2] + gap);
        // Einheit: umschaltbar als Knopf, sonst als Text rechts im Feld.
        let fixed = match &e.prop {
            Some(Prop { field: Field::Number(s), .. }) if !s.is_empty() => Some(*s),
            _ => None,
        };
        if e.unit != Unit::None {
            let bw = if two { r[0] + r[2] - left } else { 64.0 * u };
            buttons.push((InfoAct::Unit, [r[0] + r[2] - bw, y, bw, fh]));
        }
        if !two {
            let w = r[2] - if e.unit != Unit::None { 64.0 * u + gap } else { 0.0 };
            frames.push([r[0], y, w, fh]);
        }
        for (b, f) in e.boxes.iter_mut().zip(&frames) {
            let f = f.map(f32::round);
            let rr = rect(f[0], f[1], f[2], f[3]);
            let on = focused == b.hwnd;
            gpu.round(rr, 4.0 * u, HOVER(), 1.0);
            let line = if e.error.is_some() { WARN() } else if on { ACCENT() } else { FIELD() };
            gpu.round_line(rr, 4.0 * u, line, 1.0, if on { 2.0 } else { 1.0 } * u);
            let mut inner = f;
            if let Some(s) = fixed {
                let sw = gpu.measure(s, small, 0.0).0;
                gpu.label(s, rect(f[0] + f[2] - sw - 8.0 * u, f[1], sw, f[3]), MUTED(), 1.0, small);
                inner[2] -= sw + 6.0 * u;
            }
            if b.rect != inner {
                b.rect = inner;
                place(b, (8.0 * u).round() as i32, (13.0 * u) as i32);
            }
        }
        for &(act, b) in &buttons {
            let rr = rect(b[0], b[1], b[2], b[3]);
            let over = hot == Some(act);
            gpu.round(rr, 4.0 * u, HOVER(), if over { 1.0 } else { 0.6 });
            gpu.press(rr, 4.0 * u, Face::Neutral, down.amount(&b), u);
            let ink = if over { ACCENT() } else { TEXT() };
            if act == InfoAct::Unit {
                gpu.label(e.unit.label(), rr, ink, 1.0, small.center());
            } else {
                gpu.label("\u{E71B}", rr, if e.chain { ink } else { MUTED() }, 1.0, Font::new(14.0 * u).icons().center());
                if !e.chain {
                    // Offen: durchgestrichen.
                    let (cx, cy, k) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0, 8.0 * u);
                    gpu.line([cx - k, cy + k], [cx + k, cy - k], MUTED(), 1.5 * u);
                }
            }
        }
        if let Some((note, bad)) = e.note() {
            gpu.label(&note, rect(r[0], y + fh + 4.0 * u, r[2], r[1] + r[3] - y - fh), if bad { WARN() } else { MUTED() }, 1.0, small.wrap());
        }
        self.info_hits.extend(buttons);
    }

    fn is_rating(&self, act: Option<InfoAct>) -> bool {
        matches!(act, Some(InfoAct::Prop(i)) if self.info_prop(i).is_some_and(|p| p.field == Field::Rating))
    }

    pub(super) fn group_name(&self, g: Group) -> &'static str {
        group_title(g, self.cur().is_some_and(|d| matches!(d.kind, Kind::Image | Kind::Jxl)))
    }

    pub(super) fn info_prop(&self, i: usize) -> Option<&Prop> {
        self.cur()?.props.as_ref()?.get(i)
    }

    /// Öffnet ein Eingabefeld (sonst ein Menü, einen Dialog oder nichts davon)?
    pub(super) fn info_edits(&self, act: InfoAct) -> bool {
        match act {
            InfoAct::Prop(i) => self.info_prop(i).is_some_and(|p| matches!(p.field, Field::Text(_) | Field::Number(_) | Field::Date)),
            InfoAct::Rename | InfoAct::Shrink | InfoAct::Resize | InfoAct::Dpi | InfoAct::Created => true,
            _ => false,
        }
    }

    pub(super) fn over_info(&self, x: f32, y: f32) -> bool {
        self.info_open() && self.help.is_none() && inside(&self.info_rect(), x, y)
    }

    /// Maus über den Dateiinformationen: neu zeichnen, wenn ein anderer Wert darunter liegt.
    pub(super) fn info_mouse(&mut self, x: f32, y: f32) {
        let hot = if self.over_info(x, y) { self.info_hits.iter().find(|(_, r)| inside(r, x, y)).map(|h| h.0) } else { None };
        if hot != self.info_hot {
            self.info_hot = hot;
            self.dirty = true;
        }
    }

    /// Mausrad über den Dateiinformationen: blättern. true = verbraucht.
    pub(super) fn info_wheel(&mut self, x: f32, y: f32, delta: f32) -> bool {
        if !self.over_info(x, y) {
            return false;
        }
        if self.info_end_edit(true) {
            self.info_scroll = (self.info_scroll - delta / 120.0 * 48.0 * self.ui()).max(0.0);
            self.dirty = true;
        }
        true
    }

    /// Klick auf Kette, Einheit oder den Rand der offenen Eingabe: Sie bleibt offen. true = verbraucht.
    pub(super) fn info_in_edit(&mut self, x: f32, y: f32) -> bool {
        let Some(e) = &self.info_edit else { return false };
        if let Some(&(act, _)) = self.info_hits.iter().find(|(a, r)| matches!(a, InfoAct::Chain | InfoAct::Unit) && inside(r, x, y)) {
            self.edit_switch(act);
            return true;
        }
        let Some(b) = e.boxes.iter().find(|b| inside(&b.rect, x, y)) else { return false };
        unsafe {
            let _ = SetFocus(Some(b.hwnd));
        }
        true
    }

    /// Klick in die Dateiinformationen: änderbaren Wert bearbeiten. true = verbraucht.
    pub(super) fn info_click(&mut self, x: f32, y: f32) -> bool {
        if !self.over_info(x, y) {
            return false;
        }
        if let Some(&(act, r)) = self.info_hits.iter().find(|(_, r)| inside(r, x, y)) {
            self.info_do(act, r, false);
        }
        true
    }

    /// Element der Seitenleiste auslösen.
    fn info_do(&mut self, act: InfoAct, r: [f32; 4], keyboard: bool) {
        match act {
            InfoAct::Group(g) => {
                self.info_closed ^= 1 << g as u32;
                let _ = crate::setup::set_setting_dword(CLOSED_SETTING, self.info_closed);
                self.dirty = true;
            }
            a if self.info_edits(a) => self.info_begin_edit(a),
            a => self.info_run(a, r, keyboard),
        }
    }

    /// B bzw. „Bearbeiten“: Seitenleiste öffnen und den Namen bearbeiten.
    pub(super) fn edit_name(&mut self) {
        let Some(d) = self.cur() else { return };
        if d.missing {
            return self.toast_error(Self::info_lock(d));
        }
        if !self.show_info {
            self.toggle_info();
        }
        self.info_closed &= !(1 << Group::File as u32);
        let _ = crate::setup::set_setting_dword(CLOSED_SETTING, self.info_closed);
        self.info_begin_edit(InfoAct::Rename);
    }

    /// Eingabefeld öffnen (Enter übernimmt, Esc verwirft).
    fn info_begin_edit(&mut self, act: InfoAct) {
        if self.info_edit.is_some() {
            return;
        }
        let Some(doc) = self.current else { return };
        let Some((start, unit, px)) = self.info_edit_start(act) else { return };
        // Beim Umbenennen nur den Namen ohne Endung markieren.
        let sel = match act {
            InfoAct::Rename => start[0].rfind('.').filter(|&i| i > 0).map_or(-1, |i| start[0][..i].encode_utf16().count() as isize),
            _ => -1,
        };
        let px13 = (13.0 * self.ui()) as i32;
        let boxes: Vec<EditBox> = start.iter().filter_map(|s| edit_box(self.hwnd, s, px13, sel)).collect();
        if boxes.len() != start.len() {
            return;
        }
        let prop = if let InfoAct::Prop(i) = act { self.info_prop(i).cloned() } else { None };
        let e = InfoEdit { act, doc, prop, boxes, start, unit, chain: true, px, error: None, outdated: false };
        e.focus();
        self.info_edit = Some(e);
        // Das Feld erscheint unter der ruhenden Maus: Auch dann seine Erklärung zeigen.
        self.mouse_at = None;
        self.info_reveal = Some(act);
        self.dirty = true;
    }

    /// Steht die Maus über einem offenen Eingabefeld?
    pub(super) fn over_edit(&self) -> bool {
        let mut p = POINT::default();
        let under = unsafe { GetCursorPos(&mut p) }.is_ok().then(|| unsafe { WindowFromPoint(p) });
        self.info_edit.as_ref().is_some_and(|e| e.boxes.iter().any(|b| Some(b.hwnd) == under))
    }

    /// Meldung eines Eingabefelds; eine verspätete Meldung eines schon geschlossenen Felds zählt nicht.
    pub(super) fn info_edit_msg(&mut self, wp: WPARAM, lp: LPARAM) {
        if !self.info_edit.as_ref().is_some_and(|e| e.boxes.iter().any(|b| b.hwnd.0 as isize == lp.0)) {
            return;
        }
        match wp.0 {
            KEEP => unsafe {
                let _ = SetFocus(Some(HWND(lp.0 as *mut _)));
            },
            HOVER_ON => {
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                    let _ = ScreenToClient(self.hwnd, &mut p);
                }
                if self.mouse_at.replace((p.x, p.y)) != Some((p.x, p.y)) {
                    if self.dirty {
                        // Erst nach dem Zeichnen liegt ein neues Feld an seinem Platz.
                        self.render();
                    }
                    self.tip_over(Some((p.x as f32, p.y as f32)));
                }
            }
            HOVER_OFF => self.tip_over(None),
            how => {
                self.info_end_edit(how == SAVE);
            }
        }
    }

    /// Getippt: Fehler zurücknehmen und bei geschlossener Kette den anderen Wert mitrechnen.
    pub(super) fn info_typed(&mut self, hwnd: HWND) {
        let Some(e) = &mut self.info_edit else { return };
        let Some(i) = e.boxes.iter().position(|b| b.hwnd == hwnd) else { return };
        self.dirty |= e.error.take().is_some();
        self.edit_calc(i);
    }

    /// Eingabe beenden; `save`: prüfen und übernehmen. false = ungültig oder abgebrochen, das Feld bleibt offen.
    pub(super) fn info_end_edit(&mut self, save: bool) -> bool {
        let Some(e) = &self.info_edit else { return true };
        let texts = e.texts();
        let job = if save && texts != e.start { self.info_parse(&texts) } else { Ok(None) };
        self.dirty = true;
        // Die Frage „Ersetzen oder Kopie“ kommt noch bei offenem Feld: „Abbrechen“ führt dorthin zurück.
        let job = match job.map(|j| j.map(|j| self.info_confirm(j))) {
            Ok(None) => None,
            Ok(Some(Some(j))) => Some(j),
            stay => {
                if let Some(e) = &mut self.info_edit {
                    e.error = stay.err();
                    e.focus();
                }
                return false;
            }
        };
        let Some(e) = self.info_edit.take() else { return true };
        unsafe {
            for b in &e.boxes {
                let _ = DestroyWindow(b.hwnd);
                let _ = windows::Win32::Graphics::Gdi::DeleteObject(b.font.into());
            }
            let _ = SetFocus(Some(self.hwnd));
        }
        if let Some(j) = job {
            self.info_apply(e.doc, j);
        }
        true
    }

    // -----------------------------------------------------------------------
    // Tastatur

    /// Elemente der Seitenleiste (`tools` = der Symbolleiste) in ihrer Reihenfolge.
    fn info_stops(&self, tools: bool) -> Vec<InfoAct> {
        if !self.info_open() {
            return Vec::new();
        }
        if tools {
            return ToolBtn::ALL.map(InfoAct::Tool).into();
        }
        let stars = |a: InfoAct| match a {
            InfoAct::Prop(i) if self.is_rating(Some(a)) => (1..=5).map(|n| InfoAct::Star(i, n)).collect(),
            a => vec![a],
        };
        self.info_order.iter().flat_map(|o| stars(o.0)).collect()
    }

    pub(super) fn set_focus(&mut self, f: Option<Focus>) {
        self.focus = f;
        self.dirty = true;
        if let Some(Focus::Info(a)) = f {
            self.info_reveal = Some(match a {
                InfoAct::Star(i, _) => InfoAct::Prop(i),
                a => a,
            });
        }
    }

    /// Tab: Dokument → Seitenleiste → Symbolleiste → Knopf der Meldung; Pfeile innerhalb eines Bereichs, Enter
    /// und Leertaste lösen aus, Esc führt zurück zum Dokument. true = verbraucht.
    pub(super) fn focus_key(&mut self, vk: VIRTUAL_KEY, shift: bool, ctrl: bool, repeat: bool) -> bool {
        if self.help.is_some() || self.start_screen() || ctrl || key_down(VK_MENU) {
            return false;
        }
        let tool = |f: Focus| matches!(f, Focus::Info(InfoAct::Tool(_)));
        if vk == VK_TAB {
            // Bereiche mit ihrem ersten Element; 0 = Dokument.
            let areas = [
                Some(None),
                self.info_stops(false).first().map(|a| Some(Focus::Info(*a))),
                self.info_stops(true).first().map(|a| Some(Focus::Info(*a))),
                self.notice.as_ref().map(|_| Some(Focus::Notice)),
            ];
            let now = match self.focus {
                None => 0,
                Some(Focus::Notice) => 3,
                Some(f) => 1 + usize::from(tool(f)),
            };
            let next = (1..=4).map(|i| (now + if shift { 4 - i } else { i }) % 4).find_map(|i| areas[i]);
            self.set_focus(next.flatten());
            self.tip_focus();
            return true;
        }
        let Some(f) = self.focus else { return false };
        // Alles jenseits des Rands bleibt am letzten bzw. ersten Element stehen.
        let step = match vk {
            VK_DOWN | VK_RIGHT => 1isize,
            VK_UP | VK_LEFT => -1,
            VK_END => 1 << 20,
            VK_HOME => -(1 << 20),
            VK_ESCAPE => {
                // Zuerst nur die Mouse-Over-Information, dann eine Meldung mit Knopf, dann zurück zum Dokument.
                if !self.tips.dismiss(self.hwnd) {
                    if f == Focus::Notice {
                        self.toast_expired();
                    }
                    self.set_focus(None);
                }
                return true;
            }
            VK_RETURN | VK_SPACE => {
                self.tips.dismiss(self.hwnd);
                match f {
                    _ if repeat => {}
                    Focus::Notice => self.notice_run(),
                    Focus::Info(a) => {
                        let r = self.info_hits.iter().find(|h| h.0 == a).map(|h| h.1).unwrap_or_default();
                        self.info_do(a, r, true);
                    }
                }
                return true;
            }
            _ => return false,
        };
        if let Focus::Info(a) = f {
            let stops = self.info_stops(tool(f));
            let i = stops.iter().position(|s| *s == a).unwrap_or(0) as isize + step;
            if let Some(&a) = stops.get(i.clamp(0, stops.len().max(1) as isize - 1) as usize) {
                self.set_focus(Some(Focus::Info(a)));
                self.tip_focus();
            }
        }
        true
    }
}

/// Nachricht eines Eingabefelds an das Hauptfenster; wParam ist eine der Zahlen darunter.
pub const WM_INFO_EDIT: u32 = WM_APP + 41;
const DISCARD: usize = 0;
const SAVE: usize = 1;
/// Die Vorschau von Windows hat sich beim Laden den Fokus genommen: zurück ins Feld.
const KEEP: usize = 2;
/// Maus über dem Feld bzw. nicht mehr.
const HOVER_ON: usize = 3;
const HOVER_OFF: usize = 4;
/// Kennung der Eingabefelder: Der Wechsel zwischen Breite und Höhe übernimmt nichts.
const EDIT_ID: isize = 4711;

/// Einzeiliges Eingabefeld (Windows-Steuerelement); seinen Platz bekommt es beim Zeichnen (`place`).
fn edit_box(parent: HWND, text: &str, px: i32, sel: isize) -> Option<EditBox> {
    use windows::Win32::Graphics::Gdi::{CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, FW_NORMAL, OUT_DEFAULT_PRECIS};
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::core::w;
    unsafe {
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            &HSTRING::from(text),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0080), // ES_AUTOHSCROLL
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(EDIT_ID as *mut _)),
            None,
            None,
        )
        .ok()?;
        let font = CreateFontW(-px, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        SendMessageW(hwnd, 0x00D3, Some(WPARAM(3)), Some(LPARAM(0))); // EM_SETMARGINS: keine Ränder
        let _ = SetWindowSubclass(hwnd, Some(edit_proc), 1, 0);
        Some(EditBox { hwnd, font, rect: [0.0; 4], select: Some(sel) })
    }
}

/// Feld in seinen Rahmen setzen: seitlich um `pad` eingerückt, in der Höhe mittig.
fn place(b: &mut EditBox, pad: i32, px: i32) {
    let r = b.rect.map(|v| v as i32);
    let h = (px * 4 / 3 + 1).min(r[3]);
    unsafe {
        let _ = SetWindowPos(b.hwnd, None, r[0] + pad, r[1] + (r[3] - h) / 2, (r[2] - 2 * pad).max(1), h, SWP_NOZORDER | SWP_NOACTIVATE);
        if let Some(sel) = b.select.take() {
            // EM_SETSEL: erst an den Anfang rollen, dann alles oder bis `sel` markieren.
            SendMessageW(b.hwnd, 0x00B1, Some(WPARAM(0)), Some(LPARAM(0)));
            SendMessageW(b.hwnd, 0x00B1, Some(WPARAM(0)), Some(LPARAM(sel)));
        }
    }
}

/// Farben des Eingabefelds (WM_CTLCOLOREDIT): heller Text auf dunklem Grund wie die Leiste.
pub(crate) fn edit_colors(hdc: WPARAM) -> LRESULT {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, HDC, SetBkColor, SetTextColor};
    // COLORREF ist 0x00BBGGRR: Grund wie die Hervorhebung (#2a2f4a bzw. #e6e8f2), Text wie TEXT.
    static BRUSHES: std::sync::OnceLock<[isize; 2]> = std::sync::OnceLock::new();
    let light = crate::gpu::theme::is_light();
    let (bg, ink) = if light { (0x00f2_e8e6, 0x0030_140d) } else { (0x004a_2f2a, 0x00ff_f1ee) };
    let brushes = BRUSHES.get_or_init(|| unsafe { [CreateSolidBrush(COLORREF(0x004a_2f2a)).0 as isize, CreateSolidBrush(COLORREF(0x00f2_e8e6)).0 as isize] });
    let dc = HDC(hdc.0 as *mut _);
    unsafe {
        SetTextColor(dc, COLORREF(ink));
        SetBkColor(dc, COLORREF(bg));
    }
    LRESULT(brushes[usize::from(light)])
}

/// Enter übernimmt, Esc verwirft, Tab wechselt zwischen Breite und Höhe, Fokus weg übernimmt.
unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    use windows::Win32::UI::Shell::DefSubclassProc;
    let parent = unsafe { GetParent(hwnd) }.unwrap_or_default();
    let ours = |h: HWND| !h.is_invalid() && unsafe { GetDlgCtrlID(h) } as isize == EDIT_ID;
    let tell = |what: usize| unsafe {
        let _ = PostMessageW(Some(parent), WM_INFO_EDIT, WPARAM(what), LPARAM(hwnd.0 as isize));
    };
    match msg {
        WM_MOUSEMOVE if wp.0 == 0 => unsafe {
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut track);
            tell(HOVER_ON);
        },
        windows::Win32::UI::Controls::WM_MOUSELEAVE => tell(HOVER_OFF),
        WM_KEYDOWN if wp.0 as u16 == VK_RETURN.0 || wp.0 as u16 == VK_ESCAPE.0 => {
            tell(if wp.0 as u16 == VK_RETURN.0 { SAVE } else { DISCARD });
            return LRESULT(0);
        }
        WM_KEYDOWN if wp.0 as u16 == VK_TAB.0 => unsafe {
            let other = [GW_HWNDNEXT, GW_HWNDPREV].into_iter().filter_map(|d| GetWindow(hwnd, d).ok()).find(|h| ours(*h));
            if let Some(h) = other {
                let _ = SetFocus(Some(h));
                SendMessageW(h, 0x00B1, Some(WPARAM(0)), Some(LPARAM(-1)));
                // Der Rahmen folgt dem Fokus.
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(parent), None, false);
            }
            return LRESULT(0);
        },
        // Enter, Esc und Tab nicht als Zeichen (sonst piept das Feld).
        WM_CHAR if matches!(wp.0, 9 | 13 | 27) => return LRESULT(0),
        // Schreibmarke 2 Pixel breit, damit sie auf der dunklen Fläche auffällt.
        WM_SETFOCUS => unsafe {
            let r = DefSubclassProc(hwnd, msg, wp, lp);
            let k = GetDpiForWindow(hwnd).max(96) as i32;
            if CreateCaret(hwnd, None, 2 * k / 96, 18 * k / 96).is_ok() {
                let _ = ShowCaret(Some(hwnd));
            }
            return r;
        },
        WM_KILLFOCUS if !ours(HWND(wp.0 as *mut _)) => {
            // Eine neu geladene Vorschau nimmt sich den Fokus ohne Mausklick; ihr Fenster liegt im
            // Hauptfenster oder gehört einem anderen Prozess (dann nennt Windows keins).
            let to = HWND(wp.0 as *mut _);
            let stolen = unsafe {
                let inside = if to.is_invalid() { GetForegroundWindow() == parent } else { IsChild(parent, to).as_bool() };
                inside && [VK_LBUTTON, VK_RBUTTON].iter().all(|k| GetAsyncKeyState(k.0 as i32) >= 0)
            };
            tell(if stolen { KEEP } else { SAVE });
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

fn window_text(hwnd: HWND) -> String {
    let mut buf = vec![0u16; 4096];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}
