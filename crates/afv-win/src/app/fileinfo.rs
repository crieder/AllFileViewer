//! Aktionen in den Dateiinformationen: umbenennen, verschieben, Bild- und Dateigröße, Dateityp,
//! Farbtiefe, Auflösung, Attribute und Erstelldatum.

use std::os::windows::fs::FileTimesExt;

use afv_core::formats::human_size;

use super::*;
use crate::actions;
use crate::imgedit::{self, Depth, Edit};
use crate::menu::{Anchor, Item};

/// Was ein Klick auf einen Wert der Dateiinformationen tut.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InfoAct {
    /// Änderbare Eigenschaft (Index in `Doc::props`).
    Prop(usize),
    Rename,
    Move,
    Shrink,
    Resize,
    Convert,
    Depth,
    Dpi,
    Attr,
    Created,
}

impl InfoAct {
    /// Öffnet ein Eingabefeld (sonst ein Menü oder einen Dialog).
    pub(super) fn edits(self) -> bool {
        matches!(self, InfoAct::Prop(_) | InfoAct::Rename | InfoAct::Shrink | InfoAct::Resize | InfoAct::Dpi | InfoAct::Created)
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

/// Attribute als Text („Schreibgeschützt, Archiv“).
pub(super) fn attr_text(a: u32) -> String {
    let names: Vec<&str> = ATTRS.iter().filter(|(bit, ..)| a & bit != 0).map(|(_, de, en)| t(de, en)).collect();
    if names.is_empty() { t("Keine", "None").into() } else { names.join(", ") }
}

impl App {
    /// Startwert des Eingabefelds.
    pub(super) fn info_edit_text(&self, act: InfoAct) -> Option<String> {
        let d = self.cur()?;
        Some(match act {
            InfoAct::Prop(i) => d.props.as_ref()?.get(i)?.value.clone(),
            InfoAct::Rename => d.path.file_name()?.to_string_lossy().into_owned(),
            InfoAct::Shrink => human_size(d.file_size / 2),
            InfoAct::Resize => d.sizes.as_ref().and_then(|s| s.first()).map(|s| format!("{} × {}", s.0, s.1))?,
            InfoAct::Dpi => self.info_prop("System.Image.HorizontalResolution").map(|v| v.chars().filter(char::is_ascii_digit).collect()).unwrap_or_else(|| "96".into()),
            InfoAct::Created => std::fs::metadata(&d.path).ok()?.created().ok().map(features::local_time)?,
            _ => return None,
        })
    }

    fn info_prop(&self, canon: &str) -> Option<String> {
        self.cur()?.props.as_ref()?.iter().find(|p| p.canon == canon).map(|p| p.value.clone())
    }

    /// Menü- und Dialogaktionen (ohne Eingabefeld); `at` = linke untere Ecke des Werts.
    pub(super) fn info_run(&mut self, act: InfoAct, at: [f32; 4]) {
        let Some(path) = self.cur_path() else { return };
        let mut pt = POINT { x: at[0] as i32, y: (at[1] + at[3]) as i32 };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut pt);
        }
        let anchor = Anchor::Point(pt.x, pt.y);
        match act {
            InfoAct::Move => {
                self.press_settle();
                let Some(dir) = actions::pick_folder(self.hwnd, t("Datei verschieben nach", "Move file to")) else { return };
                self.close_previews();
                if actions::move_to(self.hwnd, &path, &dir) {
                    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.remove_current(&path, tr!("Verschoben nach „{name}“", "Moved to “{name}”"));
                } else {
                    self.toast_error(t("Verschieben fehlgeschlagen (Ziel nicht erreichbar oder Datei geöffnet?)", "Moving failed (target not reachable or file open?)"));
                }
            }
            InfoAct::Attr => {
                // Nur Attribute, die sich setzen lassen (ohne Komprimiert, Verschlüsselt …).
                let Some(a) = actions::attributes(&path).map(|a| a & SETTABLE) else { return };
                let items = ATTRS[..SWITCHABLE].iter().enumerate().map(|(i, (bit, de, en))| Item::new(i + 1, t(de, en), "").checked(a & bit != 0)).collect();
                let Some(pick) = self.popup(items, anchor) else { return };
                let bit = ATTRS[pick - 1].0;
                let new = if a ^ bit == 0 { 0x80 } else { a ^ bit }; // 0x80 = FILE_ATTRIBUTE_NORMAL
                if actions::set_attributes(&path, new) {
                    self.info_changed(tr!("Attribute: {}", "Attributes: {}", attr_text(a ^ bit)));
                } else {
                    self.toast_error(t("Attribut ließ sich nicht ändern (keine Berechtigung?)", "The attribute could not be changed (no permission?)"));
                }
            }
            InfoAct::Convert => {
                let cur = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                let same = imgedit::container(&cur);
                let items = imgedit::FORMATS
                    .iter()
                    .enumerate()
                    .map(|(i, (n, e))| Item::new(i + 1, format!("{n} (.{e})"), "").enabled(imgedit::container(e) != same))
                    .collect();
                let Some(pick) = self.popup(items, anchor) else { return };
                let (name, ext) = imgedit::FORMATS[pick - 1];
                let dst = imgedit::sibling(&path, name, ext);
                self.info_write(&path, imgedit::encode(&path, ext, &Edit::default()), Some(dst), tr!("Als {name} gespeichert", "Saved as {name}"));
            }
            InfoAct::Depth => {
                let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                let list = imgedit::depths(&ext);
                let items = list.iter().enumerate().map(|(i, d)| Item::new(i + 1, d.label(), "")).collect();
                let Some(pick) = self.popup(items, anchor) else { return };
                let depth: Depth = list[pick - 1];
                self.info_image(&path, t("Farbtiefe ändern", "Change color depth"), &Edit { depth: Some(depth), ..Default::default() }, tr!("Farbtiefe: {}", "Color depth: {}", depth.label()));
            }
            _ => {}
        }
    }

    fn popup(&mut self, items: Vec<Item>, at: Anchor) -> Option<usize> {
        let d3d = self.gpu.as_ref().map(|g| g.d3d.clone());
        let pick = crate::menu::popup(self.hwnd, d3d, items, at, false);
        self.dirty = true;
        pick
    }

    /// Eingabe aus dem Feld übernehmen (außer Eigenschaften, die schreibt `info_end_edit`).
    pub(super) fn info_apply(&mut self, act: InfoAct, text: &str) {
        let Some(path) = self.cur_path() else { return };
        let text = text.trim();
        match act {
            InfoAct::Rename => {
                let old = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if text.is_empty() || text == old {
                    return;
                }
                if text.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
                    self.toast_error(t("Ein Dateiname darf \\ / : * ? \" < > | nicht enthalten.", "A file name must not contain \\ / : * ? \" < > |."));
                    return;
                }
                let dst = path.with_file_name(text);
                if dst.exists() && !shell::same_file(&dst, &path) {
                    self.toast_error(tr!("„{text}“ gibt es in diesem Ordner schon.", "“{text}” already exists in this folder."));
                    return;
                }
                self.close_previews();
                match std::fs::rename(&path, &dst) {
                    Ok(()) => self.show_changed(&path, dst, tr!("Umbenannt in „{text}“", "Renamed to “{text}”")),
                    Err(e) => self.toast_error(tr!("Umbenennen fehlgeschlagen: {e}", "Renaming failed: {e}")),
                }
            }
            InfoAct::Created => {
                let Some(t) = features::parse_local(text) else {
                    self.toast_error(t("Datum bitte als TT.MM.JJJJ hh:mm eingeben.", "Please enter the date as DD.MM.YYYY hh:mm."));
                    return;
                };
                let res = std::fs::File::options().write(true).open(&path).and_then(|f| f.set_times(std::fs::FileTimes::new().set_created(t)));
                match res {
                    Ok(()) => self.info_changed(tr!("Erstelldatum: {text}", "Date created: {text}")),
                    Err(e) => self.toast_error(tr!("Erstelldatum ließ sich nicht ändern: {e}", "The creation date could not be changed: {e}")),
                }
            }
            InfoAct::Dpi => {
                let Some(dpi) = text.trim_end_matches("dpi").trim().parse::<u16>().ok().filter(|d| (1..=10000).contains(d)) else {
                    self.toast_error(t("Auflösung bitte als Zahl in dpi eingeben (z. B. 300).", "Please enter the resolution as a number in dpi (e.g. 300)."));
                    return;
                };
                self.info_write(&path, imgedit::with_dpi(&path, dpi), None, tr!("Auflösung: {dpi} dpi", "Resolution: {dpi} dpi"));
            }
            InfoAct::Resize => {
                let Some(cur) = self.cur().and_then(|d| d.sizes.as_ref()).and_then(|s| s.first()).map(|s| (s.0 as u32, s.1 as u32)) else { return };
                let Some(size) = parse_size(text, cur) else {
                    self.toast_error(t("Größe bitte als „Breite × Höhe“, nur Breite oder in Prozent eingeben (z. B. 1920, 1920 × 1080, 50 %).", "Please enter the size as “width × height”, width only or in percent (e.g. 1920, 1920 × 1080, 50 %)."));
                    return;
                };
                if size == cur {
                    return;
                }
                let msg = tr!("Bildgröße: {} × {} px", "Image size: {} × {} px", size.0, size.1);
                self.info_image(&path, t("Bildgröße ändern", "Change image size"), &Edit { size: Some(size), quality: Some(0.92), ..Default::default() }, msg);
            }
            InfoAct::Shrink => {
                let Some(target) = parse_bytes(text) else {
                    self.toast_error(t("Dateigröße bitte mit Einheit eingeben (z. B. 500 KB oder 2 MB).", "Please enter the file size with a unit (e.g. 500 KB or 2 MB)."));
                    return;
                };
                let Some(d) = self.cur() else { return };
                if target >= d.file_size {
                    self.toast_error(t("Die Datei ist schon kleiner.", "The file is already smaller."));
                    return;
                }
                let Some(shown) = d.sizes.as_ref().and_then(|s| s.first()).map(|s| (s.0 as u32, s.1 as u32)).filter(|s| s.0 > 0 && s.1 > 0) else {
                    self.toast_error(t("Das Bild ist noch nicht geladen.", "The image has not loaded yet."));
                    return;
                };
                let Some(replace) = actions::ask_replace(self.hwnd, t("Dateigröße verkleinern", "Reduce file size")) else { return };
                let res = imgedit::shrink(&path, target, shown);
                self.info_save(&path, res, replace, t("kleiner", "smaller"), tr!("Auf höchstens {} verkleinert", "Reduced to {} or less", human_size(target)));
            }
            _ => {}
        }
    }

    /// Bild neu kodieren, vorher nach Ersetzen oder Kopie fragen.
    fn info_image(&mut self, path: &Path, title: &str, edit: &Edit, msg: String) {
        let Some(replace) = actions::ask_replace(self.hwnd, title) else { return };
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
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
    fn info_write(&mut self, path: &Path, res: Result<Vec<u8>, String>, dst: Option<PathBuf>, msg: String) {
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
            d.modified = features::file_facts(&d.path).1;
        }
        self.toast(msg);
        self.dirty = true;
    }

    /// Datei umbenannt, ersetzt oder als neue Datei daneben gespeichert: neu laden und zeigen.
    pub(super) fn show_changed(&mut self, old: &Path, new: PathBuf, msg: String) {
        if let Some(id) = self.docs.iter().find(|d| shell::same_file(&d.path, old)).map(|d| d.id) {
            self.docs.retain(|d| d.id != id);
            self.images.retain(|d, _| d != id);
            self.pdf.retain(|d, _| d != id);
            self.pdf.push(id, DocJob::Close);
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

    fn cur_mut(&mut self) -> Option<&mut Doc> {
        let id = self.current?;
        self.docs.iter_mut().find(|d| d.id == id)
    }
}

/// „1920 × 1080“, „1920x1080“, „1920“ (Breite, Seitenverhältnis bleibt), „x 1080“ (Höhe) oder „50 %“.
fn parse_size(s: &str, cur: (u32, u32)) -> Option<(u32, u32)> {
    let s = s.trim().trim_end_matches("px").trim();
    let ratio = cur.1 as f64 / cur.0.max(1) as f64;
    let fit = |w: f64, h: f64| Some(((w.round() as u32).clamp(1, 65535), (h.round() as u32).clamp(1, 65535)));
    if let Some(p) = s.strip_suffix('%') {
        let k = p.trim().replace(',', ".").parse::<f64>().ok().filter(|k| *k > 0.0 && *k <= 1000.0)? / 100.0;
        return fit(cur.0 as f64 * k, cur.1 as f64 * k);
    }
    let parts: Vec<&str> = s.split(['×', 'x', 'X', '*']).map(str::trim).collect();
    let num = |t: &str| t.parse::<f64>().ok().filter(|v| *v >= 1.0);
    match parts.as_slice() {
        [w] => num(w).and_then(|w| fit(w, w * ratio)),
        ["", h] => num(h).and_then(|h| fit(h / ratio, h)),
        [w, ""] => num(w).and_then(|w| fit(w, w * ratio)),
        [w, h] => fit(num(w)?, num(h)?),
        _ => None,
    }
}

/// „500 KB“, „1,5 MB“, „800000“ (Bytes) in Bytes; KB = 1024 Bytes wie in der Anzeige.
fn parse_bytes(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_uppercase().replace(',', ".");
    let (num, unit) = s.split_at(s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len()));
    let v = num.trim().parse::<f64>().ok().filter(|v| *v > 0.0)?;
    let k = match unit.trim() {
        "" | "B" | "BYTE" | "BYTES" => 1.0,
        "K" | "KB" | "KIB" => 1024.0,
        "M" | "MB" | "MIB" => 1024.0 * 1024.0,
        "G" | "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((v * k) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(parse_size("1920 × 1080", (4000, 3000)), Some((1920, 1080)));
        assert_eq!(parse_size("2000", (4000, 3000)), Some((2000, 1500)));
        assert_eq!(parse_size("x 300", (4000, 3000)), Some((400, 300)));
        assert_eq!(parse_size("50 %", (4000, 3000)), Some((2000, 1500)));
        assert_eq!(parse_size("abc", (4000, 3000)), None);
    }

    #[test]
    fn bytes() {
        assert_eq!(parse_bytes("500 KB"), Some(512_000));
        assert_eq!(parse_bytes("1,5 MB"), Some(1_572_864));
        assert_eq!(parse_bytes("800000"), Some(800_000));
        assert_eq!(parse_bytes("5 Äpfel"), None);
    }

    #[test]
    fn attribute_names() {
        assert_eq!(attr_text(0x21), "Schreibgeschützt, Archiv");
        assert_eq!(attr_text(0x820), "Archiv, Komprimiert");
        assert_eq!(attr_text(0), "Keine");
    }
}
