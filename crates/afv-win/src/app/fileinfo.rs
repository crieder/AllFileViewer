//! Aktionen in den Dateiinformationen: umbenennen, Bild- und Dateigröße, Farbtiefe, Auflösung,
//! Attribute, Erstelldatum, Eigenschaften und die Knöpfe der Symbolleiste.

use std::os::windows::fs::FileTimesExt;

use afv_core::formats::human_size;

use super::*;
use crate::actions;
use crate::imgedit::{self, Depth, Edit};
use crate::menu::{Anchor, Item};
use crate::props::{Field, Group, Prop, Value, decimal, number};

/// Was ein Klick in der Seitenleiste tut.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InfoAct {
    /// Änderbare Eigenschaft (Index in `Doc::props`).
    Prop(usize),
    /// Bewertung: Eigenschaft und Stern.
    Star(usize, u8),
    Rename,
    /// Zeilen „Dateityp“ und „Ordner“.
    Type,
    Folder,
    Shrink,
    Resize,
    Depth,
    Dpi,
    Attr,
    Created,
    /// Gruppe auf- und zuklappen.
    Group(Group),
    /// Seitenverhältnis bzw. Einheit der offenen Eingabe.
    Chain,
    Unit,
    Tool(ToolBtn),
}

/// Knöpfe der Symbolleiste in ihrer Reihenfolge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ToolBtn {
    OpenIn,
    Move,
    Convert,
    Explorer,
    CopyPath,
    Delete,
}

impl ToolBtn {
    pub const ALL: [ToolBtn; 6] = [ToolBtn::OpenIn, ToolBtn::Move, ToolBtn::Convert, ToolBtn::Explorer, ToolBtn::CopyPath, ToolBtn::Delete];

    pub fn icon(self) -> &'static str {
        match self {
            ToolBtn::OpenIn => "\u{E7AC}",
            ToolBtn::Move => "\u{E8DE}",
            ToolBtn::Convert => "\u{E8AB}",
            ToolBtn::Explorer => "\u{E838}",
            ToolBtn::CopyPath => "\u{E8C8}",
            ToolBtn::Delete => "\u{E74D}",
        }
    }
}

/// Einheit der offenen Eingabe.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Unit {
    None,
    Px,
    Cm,
    Mm,
    Inch,
    Percent,
    Kb,
    Mb,
    Dpi,
    /// Pixel je Zentimeter.
    PerCm,
}

/// Gemerkte Einheit der Größe.
const UNIT_SETTING: &str = "Groesseneinheit";

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Unit::None => "",
            Unit::Px => "px",
            Unit::Cm => "cm",
            Unit::Mm => "mm",
            Unit::Inch => "in",
            Unit::Percent => "%",
            Unit::Kb => "KB",
            Unit::Mb => "MB",
            Unit::Dpi => "dpi",
            Unit::PerCm => "px/cm",
        }
    }

    /// Einheiten der Größe in ihrer Reihenfolge.
    fn sizes() -> [Unit; 4] {
        if afv_core::lang::english() { [Unit::Px, Unit::Inch, Unit::Cm, Unit::Percent] } else { [Unit::Px, Unit::Cm, Unit::Mm, Unit::Percent] }
    }

    fn next(self) -> Unit {
        match self {
            Unit::Kb => Unit::Mb,
            Unit::Mb => Unit::Kb,
            Unit::Dpi => Unit::PerCm,
            Unit::PerCm => Unit::Dpi,
            Unit::None => Unit::None,
            u => {
                let all = Unit::sizes();
                all[all.iter().position(|a| *a == u).map_or(0, |i| (i + 1) % all.len())]
            }
        }
    }

    /// Gemerkte Einheit der Größe; eine der anderen Sprache gilt als px.
    fn saved() -> Unit {
        match crate::setup::setting_str(UNIT_SETTING).as_deref() {
            Some("cm") => Unit::Cm,
            Some("mm") if Unit::sizes().contains(&Unit::Mm) => Unit::Mm,
            Some("in") if Unit::sizes().contains(&Unit::Inch) => Unit::Inch,
            _ => Unit::Px,
        }
    }

    /// So viele Pixel sind eine Einheit; `full` = Pixel der Seite.
    fn pixels(self, dpi: f64, full: f64) -> f64 {
        match self {
            Unit::Cm => dpi / 2.54,
            Unit::Mm => dpi / 25.4,
            Unit::Inch => dpi,
            Unit::Percent => full / 100.0,
            _ => 1.0,
        }
    }

    fn places(self) -> usize {
        match self {
            Unit::Cm | Unit::Inch | Unit::Mb => 2,
            Unit::Mm | Unit::Percent | Unit::Kb | Unit::PerCm => 1,
            _ => 0,
        }
    }
}

const MAX_SIDE: f64 = 65535.0;

/// Geprüfte Eingabe.
pub(crate) enum Job {
    Rename(PathBuf),
    Created(std::time::SystemTime, String),
    Dpi(u16),
    /// Neue Größe; true = Original ersetzen.
    Resize((u32, u32), bool),
    Shrink(u64, bool),
    Prop(Box<Prop>, Value),
}

/// Sterne (0 bis 5) zu einer Bewertung von Windows (0 bis 99).
pub(super) fn stars(rating: Option<i64>) -> u8 {
    match rating.unwrap_or(0) {
        ..=0 => 0,
        1..=12 => 1,
        13..=37 => 2,
        38..=62 => 3,
        63..=87 => 4,
        _ => 5,
    }
}

/// Mit SetFileAttributesW setzbar: schreibgeschützt, versteckt, System, Archiv, temporär, offline, nicht indiziert.
const SETTABLE: u32 = 0x1 | 0x2 | 0x4 | 0x20 | 0x100 | 0x1000 | 0x2000;

/// Attribute mit Namen; die ersten drei lassen sich umschalten.
const ATTRS: [(u32, &str, &str); 6] = [
    (0x1, "Schreibgeschützt", "Read-only"),
    (0x2, "Versteckt", "Hidden"),
    (0x20, "Archiv", "Archive"),
    (0x4, "System", "System"),
    (0x800, "Komprimiert", "Compressed"),
    (0x4000, "Verschlüsselt", "Encrypted"),
];
const SWITCHABLE: usize = 3;

/// Grund, warum sich eine Animation oder ein mehrseitiges TIFF nicht ändern lässt.
pub(super) fn several() -> &'static str {
    t("Die Datei enthält mehrere Bilder.", "The file contains several images.")
}

/// Attribute als Text („Schreibgeschützt, Archiv“).
pub(super) fn attr_text(a: u32) -> String {
    let names: Vec<&str> = ATTRS.iter().filter(|(bit, ..)| a & bit != 0).map(|(_, de, en)| t(de, en)).collect();
    if names.is_empty() { t("Keine", "None").into() } else { names.join(", ") }
}

impl App {
    /// Pixel des angezeigten Bilds.
    fn image_px(&self) -> Option<[f64; 2]> {
        self.cur()?.sizes.as_ref()?.first().map(|s| [s.0 as f64, s.1 as f64]).filter(|s| s[0] >= 1.0 && s[1] >= 1.0)
    }

    /// Auflösung des Bilds; None = es nennt keine.
    pub(super) fn image_dpi(&self) -> Option<f64> {
        let p = self.cur()?.props.as_ref()?.iter().find(|p| p.canon == "System.Image.HorizontalResolution")?;
        p.value.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok().filter(|d| *d > 0.0)
    }

    /// Größe des Bilds in der gemerkten Einheit.
    pub(super) fn size_text(&self) -> Option<String> {
        let (px, u) = (self.image_px()?, Unit::saved());
        let k = u.pixels(self.image_dpi().unwrap_or(96.0), 0.0);
        Some(format!("{} × {} {}", crate::props::fixed(px[0] / k, u.places()), crate::props::fixed(px[1] / k, u.places()), u.label()))
    }

    /// Startwerte der Eingabe, ihre Einheit und die genauen Pixel.
    pub(super) fn info_edit_start(&self, act: InfoAct) -> Option<(Vec<String>, Unit, [f64; 2])> {
        let d = self.cur()?;
        let one = |s: String, u: Unit| Some((vec![s], u, [0.0; 2]));
        match act {
            InfoAct::Prop(i) => one(self.info_prop(i)?.edit.clone(), Unit::None),
            InfoAct::Rename => one(d.path.file_name()?.to_string_lossy().into_owned(), Unit::None),
            InfoAct::Created => one(features::local_time(std::fs::metadata(&d.path).ok()?.created().ok()?), Unit::None),
            InfoAct::Dpi => one(self.image_dpi().map(|v| decimal(v, 0)).unwrap_or_default(), Unit::Dpi),
            InfoAct::Shrink => {
                let u = if d.file_size >= 1 << 20 { Unit::Mb } else { Unit::Kb };
                one(decimal(d.file_size as f64 / bytes(u), u.places()), u)
            }
            InfoAct::Resize => {
                let (px, u) = (self.image_px()?, Unit::saved());
                Some((self.side_texts(px, u), u, px))
            }
            _ => None,
        }
    }

    fn side_texts(&self, px: [f64; 2], u: Unit) -> Vec<String> {
        let (dpi, full) = (self.image_dpi().unwrap_or(96.0), self.image_px().unwrap_or(px));
        (0..2).map(|i| decimal(px[i] / u.pixels(dpi, full[i]), u.places())).collect()
    }

    /// Kette bzw. Einheit der offenen Eingabe umschalten. Die Einheit allein ändert nichts am Bild.
    pub(super) fn edit_switch(&mut self, act: InfoAct) {
        self.dirty = true;
        let Some(e) = &mut self.info_edit else { return };
        if act == InfoAct::Chain {
            e.chain = !e.chain;
            if e.chain {
                self.edit_calc(0);
            }
            return;
        }
        let (old, new) = (e.unit, e.unit.next());
        e.unit = new;
        if e.act == InfoAct::Resize {
            let px = e.px;
            let texts = self.side_texts(px, new);
            let own = self.image_px();
            let Some(e) = &mut self.info_edit else { return };
            texts.iter().enumerate().for_each(|(i, s)| e.set(i, s));
            e.select_all();
            // Noch die Größe des Bilds: Das gilt weiter als unverändert.
            if own == Some(px) {
                e.start = texts;
            }
            if new != Unit::Percent {
                let _ = crate::setup::set_setting_str(UNIT_SETTING, new.label());
            }
            return;
        }
        let texts = e.texts();
        let same = texts == e.start;
        let k = |u: Unit| if u == Unit::PerCm { 2.54 } else { bytes(u) };
        if let Some(v) = number(&texts[0], old.label()) {
            let s = decimal(v * k(old) / k(new), new.places());
            e.set(0, &s);
            e.select_all();
            if same {
                e.start = vec![s];
            }
        }
    }

    /// Feld `i` der Größe wurde getippt: genaue Pixel merken, bei geschlossener Kette die andere Seite mitrechnen.
    pub(super) fn edit_calc(&mut self, i: usize) {
        let (dpi, full) = (self.image_dpi().unwrap_or(96.0), self.image_px());
        let Some(e) = self.info_edit.as_mut().filter(|e| e.act == InfoAct::Resize) else { return };
        let Some(full) = full else { return };
        let Some(v) = number(&e.texts()[i], e.unit.label()).filter(|v| *v > 0.0) else { return };
        e.px[i] = v * e.unit.pixels(dpi, full[i]);
        if e.chain {
            let j = 1 - i;
            e.px[j] = e.px[i] * full[j] / full[i];
            e.set(j, &decimal(e.px[j] / e.unit.pixels(dpi, full[j]), e.unit.places()));
        }
    }

    /// Eingabe prüfen. Err = Zeile unter dem Feld, None = nichts zu tun.
    pub(super) fn info_parse(&self, texts: &[String]) -> Result<Option<Job>, String> {
        let (Some(e), Some(d)) = (&self.info_edit, self.cur()) else { return Ok(None) };
        let text = texts[0].trim();
        let lock = match e.act {
            InfoAct::Rename => if d.missing { Self::info_lock(d) } else { "" },
            _ => Self::info_lock(d),
        };
        if !lock.is_empty() {
            return Err(lock.into());
        }
        Ok(Some(match e.act {
            InfoAct::Prop(_) => {
                let Some(p) = &e.prop else { return Ok(None) };
                Job::Prop(Box::new(p.clone()), crate::props::parse(p, text)?)
            }
            InfoAct::Rename => {
                if text.is_empty() {
                    return Err(t("Die Datei braucht einen Namen.", "The file needs a name.").into());
                }
                if text.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
                    return Err(t("Nicht erlaubt: \\ / : * ? \" < > |", "Not allowed: \\ / : * ? \" < > |").into());
                }
                let dst = d.path.with_file_name(text);
                if dst.exists() && !shell::same_file(&dst, &d.path) {
                    return Err(t("Diesen Namen gibt es hier schon.", "This name already exists here.").into());
                }
                Job::Rename(dst)
            }
            InfoAct::Created => Job::Created(features::parse_local(text).ok_or_else(crate::props::date_hint)?, text.into()),
            InfoAct::Dpi => {
                let k = if e.unit == Unit::PerCm { 2.54 } else { 1.0 };
                let dpi = number(text, e.unit.label()).map(|v| (v * k).round()).filter(|d| (1.0..=10000.0).contains(d));
                Job::Dpi(dpi.ok_or_else(|| tr!("1 bis {} {}", "1 to {} {}", decimal(10000.0 / k, 0), e.unit.label()))? as u16)
            }
            InfoAct::Shrink => {
                let most = decimal(d.file_size as f64 / bytes(e.unit), e.unit.places());
                let target = number(text, e.unit.label()).map(|v| v * bytes(e.unit)).filter(|v| *v >= 1.0 && *v < d.file_size as f64);
                Job::Shrink(target.ok_or_else(|| tr!("Weniger als {most} {}", "Less than {most} {}", e.unit.label()))? as u64, false)
            }
            InfoAct::Resize => {
                let Some(full) = self.image_px() else { return Err(t("Das Bild ist noch nicht geladen.", "The image has not loaded yet.").into()) };
                let dpi = self.image_dpi().unwrap_or(96.0);
                for (s, side) in texts.iter().zip(full) {
                    let k = e.unit.pixels(dpi, side);
                    if !number(s, e.unit.label()).is_some_and(|v| (1.0..=MAX_SIDE).contains(&(v * k).round())) {
                        let least = decimal((1.0 / k).max(0.1f64.powi(e.unit.places() as i32)), e.unit.places());
                        return Err(tr!("{least} bis {} {}", "{least} to {} {}", decimal((MAX_SIDE / k).floor(), 0), e.unit.label()));
                    }
                }
                let new = e.px.map(|v| v.round().clamp(1.0, MAX_SIDE));
                if new == full {
                    return Ok(None);
                }
                Job::Resize((new[0] as u32, new[1] as u32), false)
            }
            _ => return Ok(None),
        }))
    }

    /// Vor dem Ändern des Bilds fragen, ob Kopie oder Original. None = abgebrochen.
    pub(super) fn info_confirm(&self, job: Job) -> Option<Job> {
        Some(match job {
            Job::Resize(s, _) => Job::Resize(s, actions::ask_replace(self.hwnd, t("Bildgröße ändern", "Change image size"))?),
            Job::Shrink(n, _) => Job::Shrink(n, actions::ask_replace(self.hwnd, t("Dateigröße verkleinern", "Reduce file size"))?),
            j => j,
        })
    }

    /// Warum ein Knopf der Symbolleiste gesperrt ist (leer = er geht).
    pub(super) fn tool_lock(&self, b: ToolBtn) -> &'static str {
        let Some(d) = self.cur() else { return "" };
        if d.missing && b != ToolBtn::CopyPath {
            return Self::info_lock(d);
        }
        if b == ToolBtn::Convert && d.facts.several {
            return several();
        }
        let ext = crate::shell::ext(&d.path);
        if b == ToolBtn::Convert && crate::convert::targets(d.kind, &ext).is_empty() {
            return t("Bei diesem Dateityp nicht möglich.", "Not possible for this file type.");
        }
        ""
    }

    /// Menü-, Dialog- und Knopfaktionen (ohne Eingabefeld); `at` = Fläche des Elements.
    pub(super) fn info_run(&mut self, act: InfoAct, at: [f32; 4], keyboard: bool) {
        let Some(path) = self.cur_path() else { return };
        let screen = |x: f32, y: f32| {
            let mut pt = POINT { x: x as i32, y: y as i32 };
            unsafe {
                let _ = ClientToScreen(self.hwnd, &mut pt);
            }
            pt
        };
        let (low, high) = (screen(at[0], at[1] + at[3]), screen(at[0] + at[2], at[1]));
        // In der Symbolleiste öffnen Menüs nach oben.
        let tool = self.on_tools(at[1]);
        let anchor = if tool { Anchor::Above { right: high.x, bottom: high.y } } else { Anchor::Point(low.x, low.y) };
        if let InfoAct::Tool(b) = act {
            if !self.tool_lock(b).is_empty() {
                return;
            }
        }
        match act {
            InfoAct::Tool(ToolBtn::OpenIn) => {
                let mut open_in = self.open_in();
                let items = std::mem::take(&mut open_in.items);
                let cmd = self.popup(items, anchor, keyboard);
                if !self.open_in_run(cmd, open_in) && cmd == Some(super::clean::CMD_OPEN_WITH) {
                    self.open_with();
                }
            }
            InfoAct::Tool(ToolBtn::Explorer) => self.show_in_explorer(),
            InfoAct::Tool(ToolBtn::CopyPath) => self.copy_path(),
            InfoAct::Tool(ToolBtn::Delete) => {
                // Sonst löschte die nächste Eingabetaste schon die nächste Datei.
                self.set_focus(None);
                self.recycle_current();
            }
            InfoAct::Tool(ToolBtn::Move) | InfoAct::Folder => {
                self.press_settle();
                let Some(dir) = actions::pick_folder(self.hwnd, t("Datei verschieben nach", "Move file to")) else { return };
                self.move_to_dir(&path, &dir);
            }
            InfoAct::Tool(ToolBtn::Convert) | InfoAct::Type => self.convert_menu(&path, anchor, keyboard),
            InfoAct::Star(i, n) => {
                let Some(p) = self.info_prop(i).cloned() else { return };
                // Klick auf denselben Stern leert.
                let value = if stars(p.number) == n { Value::Empty } else { Value::Number([1.0, 25.0, 50.0, 75.0, 99.0][n as usize - 1]) };
                self.write_prop(&path, &p, &value);
            }
            InfoAct::Prop(i) => {
                let Some(p) = self.info_prop(i).cloned() else { return };
                let Field::Choice(list) = &p.field else { return };
                let mut items: Vec<Item> = list.iter().enumerate().map(|(k, (v, name))| Item::new(k + 1, name.as_str(), "").checked(p.number == Some(*v))).collect();
                items.push(Item::sep());
                items.push(Item::new(list.len() + 1, t("Leeren", "Clear"), "").enabled(p.number.is_some()));
                let Some(pick) = self.popup(items, anchor, keyboard) else { return };
                let value = list.get(pick - 1).map_or(Value::Empty, |(v, _)| Value::Number(*v as f64));
                self.write_prop(&path, &p, &value);
            }
            InfoAct::Attr => {
                // Nur Attribute, die sich setzen lassen (ohne Komprimiert, Verschlüsselt …).
                let Some(a) = actions::attributes(&path).map(|a| a & SETTABLE) else { return };
                let items = ATTRS[..SWITCHABLE].iter().enumerate().map(|(i, (bit, de, en))| Item::new(i + 1, t(de, en), "").checked(a & bit != 0)).collect();
                let Some(pick) = self.popup(items, anchor, keyboard) else { return };
                let bit = ATTRS[pick - 1].0;
                let new = if a ^ bit == 0 { 0x80 } else { a ^ bit }; // 0x80 = FILE_ATTRIBUTE_NORMAL
                if actions::set_attributes(&path, new) {
                    self.info_changed(tr!("Attribute: {}", "Attributes: {}", attr_text(a ^ bit)));
                } else {
                    self.toast_error(t("Attribut ließ sich nicht ändern (keine Berechtigung?)", "The attribute could not be changed (no permission?)"));
                }
            }
            InfoAct::Depth => {
                let ext = crate::shell::ext(&path);
                let list = imgedit::depths(&ext);
                let items = list.iter().enumerate().map(|(i, d)| Item::new(i + 1, d.label(), "")).collect();
                let Some(pick) = self.popup(items, anchor, keyboard) else { return };
                let depth: Depth = list[pick - 1];
                self.info_image(&path, t("Farbtiefe ändern", "Change color depth"), &Edit { depth: Some(depth), ..Default::default() }, tr!("Farbtiefe: {}", "Color depth: {}", depth.label()));
            }
            _ => {}
        }
    }

    pub(super) fn popup(&mut self, items: Vec<Item>, at: Anchor, keyboard: bool) -> Option<usize> {
        self.press_settle();
        let d3d = self.gpu.as_ref().map(|g| g.d3d.clone());
        let pick = crate::menu::popup(self.hwnd, d3d, items, at, keyboard);
        self.dirty = true;
        pick
    }

    /// Geprüfte Eingabe an der Datei `doc` ausführen.
    pub(super) fn info_apply(&mut self, doc: DocId, job: Job) {
        let Some(path) = self.docs.iter().find(|d| d.id == doc).map(|d| d.path.clone()) else { return };
        let ext = crate::shell::ext(&path);
        match job {
            Job::Rename(dst) => {
                let name = crate::shell::name(&dst);
                self.close_previews();
                match std::fs::rename(&path, &dst) {
                    Ok(()) => self.show_changed(&path, dst, tr!("Umbenannt in „{name}“", "Renamed to “{name}”")),
                    Err(e) => self.toast_error(tr!("Umbenennen fehlgeschlagen: {e}", "Renaming failed: {e}")),
                }
            }
            Job::Created(time, text) => {
                let res = std::fs::File::options().write(true).open(&path).and_then(|f| f.set_times(std::fs::FileTimes::new().set_created(time)));
                match res {
                    Ok(()) => self.info_changed(tr!("Erstelldatum: {text}", "Date created: {text}")),
                    Err(e) => self.toast_error(tr!("Erstelldatum ließ sich nicht ändern: {e}", "The creation date could not be changed: {e}")),
                }
            }
            Job::Dpi(dpi) => self.info_write(&path, imgedit::with_dpi(&path, dpi), None, tr!("Auflösung: {dpi} dpi", "Resolution: {dpi} dpi")),
            Job::Resize(size, replace) => {
                let msg = tr!("Bildgröße: {} × {} px", "Image size: {} × {} px", size.0, size.1);
                let res = imgedit::encode(&path, &ext, &Edit { size: Some(size), quality: Some(0.92), ..Default::default() });
                self.info_save(&path, res, replace, t("bearbeitet", "edited"), msg);
            }
            Job::Shrink(target, replace) => {
                let Some(px) = self.image_px() else { return };
                let res = imgedit::shrink(&path, target, (px[0] as u32, px[1] as u32));
                self.info_save(&path, res, replace, t("kleiner", "smaller"), tr!("Auf höchstens {} verkleinert", "Reduced to {} or less", human_size(target)));
            }
            Job::Prop(p, value) => self.write_prop(&path, &p, &value),
        }
        self.dirty = true;
    }

    fn write_prop(&mut self, path: &Path, p: &Prop, value: &Value) {
        self.close_previews();
        match crate::props::write(path, p, value) {
            Ok(()) => self.info_changed(if *value == Value::Empty { tr!("{} geleert", "{} cleared", p.name) } else { tr!("{} gespeichert", "{} saved", p.name) }),
            Err(err) => self.toast_error(tr!("{} ließ sich nicht speichern: {err}", "{} could not be saved: {err}", p.name)),
        }
    }

    /// Bild neu kodieren, vorher nach Ersetzen oder Kopie fragen.
    fn info_image(&mut self, path: &Path, title: &str, edit: &Edit, msg: String) {
        let Some(replace) = actions::ask_replace(self.hwnd, title) else { return };
        let ext = crate::shell::ext(path);
        let res = imgedit::encode(path, &ext, edit);
        self.info_save(path, res, replace, t("bearbeitet", "edited"), msg);
    }

    fn info_save(&mut self, path: &Path, res: Result<Vec<u8>, String>, replace: bool, note: &str, msg: String) {
        let dst = (!replace).then(|| {
            let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
            imgedit::sibling(path, note, &ext)
        });
        self.info_write(path, res, dst, msg);
    }

    /// Bytes schreiben: nach `dst` (neue Datei) oder über das Original.
    pub(super) fn info_write(&mut self, path: &Path, res: Result<Vec<u8>, String>, dst: Option<PathBuf>, msg: String) {
        let bytes = match res {
            Ok(b) => b,
            Err(e) => {
                self.toast_error(tr!("Bild ließ sich nicht ändern: {e}", "The image could not be changed: {e}"));
                return;
            }
        };
        let target = dst.unwrap_or_else(|| path.to_path_buf());
        // Der Vorschauhandler und der Decoder halten die Datei nicht offen, aber eine Vorschau schon.
        self.close_previews();
        match imgedit::save(&bytes, &target) {
            Ok(()) => self.show_changed(path, target, msg),
            Err(e) => self.toast_error(tr!("Speichern fehlgeschlagen: {e}", "Saving failed: {e}")),
        }
    }

    /// Nur Dateisystemangaben geändert: Eigenschaften neu lesen.
    fn info_changed(&mut self, msg: String) {
        if let Some(d) = self.cur_mut() {
            d.props_stale = true;
            (d.file_size, d.modified, d.stamp) = features::file_facts(&d.path);
        }
        self.watch_current();
        self.toast(msg);
        self.dirty = true;
    }

    /// Datei umbenannt, ersetzt oder als neue Datei daneben gespeichert: neu laden und zeigen.
    pub(super) fn show_changed(&mut self, old: &Path, new: PathBuf, msg: String) {
        self.drop_reload();
        if let Some(id) = self.docs.iter().find(|d| shell::same_file(&d.path, old)).map(|d| d.id) {
            self.drop_docs(&[id]);
            if self.current == Some(id) {
                self.current = None;
            }
        }
        self.view = None;
        self.thumbs.remove(old);
        self.thumbs.remove(&new);
        match self.files.iter().position(|f| shell::same_file(f, old)) {
            // Umbenannt oder ersetzt: gleiche Stelle in der Liste.
            Some(i) if !old.exists() || shell::same_file(old, &new) => self.files[i] = new.clone(),
            // Neue Datei daneben.
            Some(i) => self.files.insert(i + 1, new.clone()),
            None => {}
        }
        self.open(new, None);
        self.update_title();
        self.toast(msg);
    }

    pub(super) fn cur_mut(&mut self) -> Option<&mut Doc> {
        let id = self.current?;
        self.docs.iter_mut().find(|d| d.id == id)
    }
}

/// Bytes je Einheit; 1 KB = 1024 Bytes wie in der Anzeige.
fn bytes(u: Unit) -> f64 {
    match u {
        Unit::Kb => 1024.0,
        Unit::Mb => 1024.0 * 1024.0,
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units() {
        assert_eq!(Unit::Cm.pixels(254.0, 0.0), 100.0);
        assert_eq!(Unit::Percent.pixels(96.0, 4000.0), 40.0);
        assert_eq!(Unit::Px.next().next().next().next(), Unit::Px);
        assert_eq!(Unit::Kb.next().next(), Unit::Kb);
        assert_eq!([0, 1, 25, 50, 75, 99].map(|v| stars(Some(v))), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn attribute_names() {
        assert_eq!(attr_text(0x21), "Schreibgeschützt, Archiv");
        assert_eq!(attr_text(0x820), "Archiv, Komprimiert");
        assert_eq!(attr_text(0), "Keine");
    }
}
