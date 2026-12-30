//! Mouse-Over-Informationen im Hauptfenster: was unter der Maus oder dem Tastaturfokus liegt und was es tut.

use afv_core::formats::human_size;
use afv_core::keys;

use super::fileinfo::{ToolBtn, Unit};
use super::mail::MailHit;
use super::overlay::StartAction;
use super::press::inside;
use super::status::{NoticeAct, StatusBtn};
use super::*;
use crate::props::Field;
use crate::tip::Tip;

type Target = ([f32; 4], Tip);

fn tip(title: (&'static str, &'static str), de: &'static str, en: &'static str) -> Tip {
    Tip::new(t(title.0, title.1), t(de, en))
}

impl App {
    /// Maus bewegt: Information zum Element darunter.
    pub(super) fn tip_over(&mut self, at: Option<(f32, f32)>) {
        let target = at.and_then(|(x, y)| self.tip_at(x, y));
        self.tips.over(self.hwnd, self.gpu.as_ref().map(|g| &g.d3d), target);
    }

    /// Information zum Element mit dem Tastaturfokus.
    pub(super) fn tip_focus(&mut self) {
        // Neu zeichnen: Erst dann liegt das Element an seinem Platz.
        self.render();
        let target = match self.focus {
            Some(Focus::Info(a)) => self.info_hits.iter().find(|h| h.0 == a).copied().map(|(_, r)| (r, self.info_tip(a))),
            Some(Focus::Notice) => self.status.hits.iter().find(|h| h.0 == StatusBtn::Notice).copied().and_then(|(b, r)| Some((r, self.status_tip(b)?))),
            None => None,
        };
        self.tips.focus(self.hwnd, self.gpu.as_ref().map(|g| &g.d3d), target);
    }

    fn tip_at(&self, x: f32, y: f32) -> Option<Target> {
        if self.over_info(x, y) {
            if let Some((i, b)) = self.info_edit.as_ref().and_then(|e| e.boxes.iter().enumerate().find(|(_, b)| inside(&b.rect, x, y))) {
                return Some((b.rect, self.field_tip(i)));
            }
            if let Some(&(a, r)) = self.info_hits.iter().find(|(_, r)| inside(r, x, y)) {
                return Some((r, self.info_tip(a)));
            }
            return self.info_fixed.iter().find(|f| inside(&f.0, x, y)).map(|(r, name, why)| (*r, Tip::new(name.as_str(), *why)));
        }
        if self.on_status(y) {
            if let Some(&(b, r)) = self.status.hits.iter().find(|(_, r)| inside(r, x, y)) {
                return Some((r, self.status_tip(b)?));
            }
            // Gekürzte Meldung: der volle Satz.
            let full = self.toast.as_ref().filter(|_| self.status.short && inside(&self.status.msg, x, y))?;
            return Some((self.status.msg, Tip::new(full.0.as_str(), "").above()));
        }
        if let Some(h) = &self.help {
            return h.tip_at(x, y);
        }
        if let Some(&(a, r)) = self.start_btns.iter().find(|(_, r)| inside(r, x, y)) {
            return Some((r, start_tip(a)));
        }
        if let Some(r) = self.missing_close.filter(|r| inside(r, x, y)) {
            return Some((r, tip(("Schließen", "Close"), "Blendet die Leiste aus. Der Inhalt bleibt zu sehen.", "Hides the bar. The content stays visible.")));
        }
        if let Some(&(h, r)) = self.mail_hits.iter().find(|(_, r)| inside(r, x, y)) {
            return Some((r, mail_tip(h)));
        }
        let &(i, r) = self.strip_hits.iter().find(|(_, r)| inside(r, x, y))?;
        let p = self.files.get(i)?;
        let name = p.file_name()?.to_string_lossy().into_owned();
        let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase()));
        // Größe aus der Ordnerliste, ohne Zugriff auf das Laufwerk.
        let facts: Vec<String> = ext.into_iter().chain(self.sizes.get(p).map(|n| human_size(*n))).collect();
        Some((r, Tip::new(name, facts.join(" · ")).above()))
    }

    /// Offenes Eingabefeld; bei zwei Feldern (Breite und Höhe) das `i`-te.
    fn field_tip(&self, i: usize) -> Tip {
        let Some(e) = &self.info_edit else { return Tip::default() };
        if e.boxes.len() < 2 {
            return self.info_tip(e.act).above();
        }
        let title = if i == 0 { ("Breite", "Width") } else { ("Höhe", "Height") };
        tip(title, "Enter speichert, Esc verwirft, TAB wechselt das Feld.", "Enter saves, Esc cancels, TAB switches the field.").above()
    }

    fn info_tip(&self, a: InfoAct) -> Tip {
        match a {
            InfoAct::Tool(b) => {
                let (title, de, en, key) = match b {
                    ToolBtn::OpenIn => (("Öffnen in", "Open in"), "Öffnet die Datei in einem anderen Programm.", "Opens the file in another app.", keys::OPEN_WITH),
                    ToolBtn::Move => (("Verschieben", "Move"), "Wählt einen anderen Ordner für diese Datei.", "Choose another folder for this file.", ""),
                    ToolBtn::Convert => (("Umwandeln", "Convert"), "Speichert eine Kopie in einem anderen Dateityp. Das Original bleibt.", "Saves a copy as another file type. The original is kept.", ""),
                    ToolBtn::Explorer => (("Im Explorer anzeigen", "Show in Explorer"), "Öffnet den Ordner und markiert die Datei.", "Opens the folder and selects the file.", keys::EXPLORER),
                    ToolBtn::CopyPath => (("Dateipfad kopieren", "Copy file path"), "Kopiert Ordner und Dateinamen in die Zwischenablage.", "Copies the folder and file name to the clipboard.", keys::COPY_PATH),
                    ToolBtn::Delete if self.no_bin => (("Löschen", "Delete"), "Löscht die Datei endgültig, hier gibt es keinen Papierkorb.", "Permanently deletes the file, there is no Recycle Bin here.", keys::RECYCLE),
                    ToolBtn::Delete => (("Löschen", "Delete"), "Verschiebt die Datei in den Papierkorb.", "Moves the file to the Recycle Bin.", keys::RECYCLE),
                };
                let lock = self.tool_lock(b);
                Tip::new(t(title.0, title.1), if lock.is_empty() { t(de, en) } else { lock }).key(key).above()
            }
            InfoAct::Rename => tip(("Name", "Name"), "Klick zum Umbenennen. Enter speichert, Esc verwirft.", "Click to rename. Enter saves, Esc cancels.").key(keys::RENAME),
            InfoAct::Type => tip(("Dateityp", "File type"), "Klick zeigt die Typen, in die sich die Datei umwandeln lässt.", "Click to see the types this file can be converted to."),
            InfoAct::Folder => tip(("Ordner", "Folder"), "Klick verschiebt die Datei in einen anderen Ordner.", "Click to move the file to another folder."),
            InfoAct::Shrink => tip(("Dateigröße", "File size"), "Verkleinert das Bild auf die Größe, die Du eingibst.", "Shrinks the image to the size you enter."),
            InfoAct::Resize => tip(("Größe", "Size"), "Breite und Höhe ändern, in px, cm, mm oder %.", "Change width and height in px, in, cm or %."),
            InfoAct::Dpi => tip(("Auflösung", "Resolution"), "Ändert nur die Angabe für den Druck, nicht die Pixel.", "Changes only the print information, not the pixels."),
            InfoAct::Depth => tip(("Farbtiefe", "Color depth"), "Weniger Farben machen die Datei kleiner.", "Fewer colors make the file smaller."),
            InfoAct::Attr => tip(("Attribute", "Attributes"), "Schreibgeschützt, Versteckt und Archiv ein- und ausschalten.", "Turn Read-only, Hidden and Archive on or off."),
            InfoAct::Created => tip(("Erstellt", "Created"), "Klick zum Ändern. Enter speichert, Esc verwirft.", "Click to change. Enter saves, Esc cancels."),
            InfoAct::Group(g) => {
                let closed = self.info_closed & 1 << g as u32 != 0;
                let text = if closed { t("Klick klappt die Gruppe auf.", "Click to expand the group.") } else { t("Klick klappt die Gruppe zu.", "Click to collapse the group.") };
                Tip::new(self.group_name(g), text)
            }
            InfoAct::Chain if self.info_edit.as_ref().is_some_and(|e| e.chain) => {
                tip(("Seitenverhältnis", "Aspect ratio"), "Das Seitenverhältnis bleibt. Klick ändert Breite und Höhe getrennt.", "Keeps the aspect ratio. Click to change width and height separately.")
            }
            InfoAct::Chain => tip(("Seitenverhältnis", "Aspect ratio"), "Breite und Höhe sind unabhängig, das Bild kann verzerrt werden.", "Width and height are independent, the image may be distorted."),
            InfoAct::Unit => self.unit_tip(),
            InfoAct::Star(i, _) => Tip::new(self.info_prop(i).map(|p| p.name.clone()).unwrap_or_default(), t("Klick setzt die Bewertung, Klick auf denselben Stern leert sie.", "Click to rate, click the same star to clear.")),
            InfoAct::Prop(i) => {
                let Some(p) = self.info_prop(i) else { return Tip::default() };
                let choice = matches!(p.field, Field::Choice(_));
                let text = match (p.value.is_empty(), choice) {
                    (true, true) => t("Noch leer. Klick öffnet die Auswahl.", "Still empty. Click to choose."),
                    (true, false) => t("Noch leer. Klick zum Ausfüllen.", "Still empty. Click to fill in."),
                    (false, true) => t("Klick öffnet die Auswahl.", "Click to choose."),
                    (false, false) => t("Klick zum Ändern. Enter speichert, Esc verwirft.", "Click to change. Enter saves, Esc cancels."),
                };
                Tip::new(p.name.as_str(), text)
            }
        }
    }

    fn unit_tip(&self) -> Tip {
        let unit = self.info_edit.as_ref().map_or(Unit::None, |e| e.unit);
        let title = ("Einheit wechseln", "Change unit");
        match unit {
            Unit::Kb | Unit::Mb => tip(title, "Klick wechselt zwischen KB und MB. Der Wert wird umgerechnet.", "Click to switch between KB and MB. The value is converted."),
            Unit::Dpi | Unit::PerCm => tip(title, "Klick wechselt zwischen dpi und px/cm. Der Wert wird umgerechnet.", "Click to switch between dpi and px/cm. The value is converted."),
            // Ohne Auflösung im Bild sind cm, mm und in nur gerechnet.
            Unit::Cm | Unit::Mm | Unit::Inch if self.image_dpi().is_none() => tip(title, "Gerechnet mit 96 dpi, das Bild nennt keine Auflösung.", "Calculated at 96 dpi, the image states no resolution."),
            _ => tip(title, "Klick wechselt zwischen px, cm, mm und %. Die Werte werden umgerechnet, das Bild bleibt gleich.", "Click to switch between px, in, cm and %. Values are converted, the image stays the same."),
        }
    }

    fn status_tip(&self, b: StatusBtn) -> Option<Tip> {
        let tip = match b {
            StatusBtn::Prev => tip(("Vorige Datei", "Previous file"), "Zeigt die Datei davor in diesem Ordner.", "Shows the file before this one in the folder.").key("←"),
            StatusBtn::Next => tip(("Nächste Datei", "Next file"), "Zeigt die Datei danach in diesem Ordner.", "Shows the file after this one in the folder.").key("→"),
            StatusBtn::Help => tip(("Hilfe", "Help"), "Zeigt alle Tastenkürzel und was neu ist.", "Shows all shortcuts and what is new.").key(keys::HELP),
            StatusBtn::Menu => tip(("Menü", "Menu"), "Zeigt alle Funktionen und die Einstellungen.", "Shows all functions and the settings."),
            StatusBtn::ZoomIn => tip(("Vergrößern", "Zoom in"), "Strg und Mausrad zoomen dorthin, wo die Maus steht.", "Ctrl and the mouse wheel zoom to the mouse position.").key(keys::ZOOM_IN),
            StatusBtn::ZoomOut => tip(("Verkleinern", "Zoom out"), "Strg+0 passt die Seite wieder ins Fenster ein.", "Ctrl+0 fits the page into the window again.").key(keys::ZOOM_OUT),
            StatusBtn::Calendar => tip(("In Kalender übernehmen", "Add to calendar"), "Öffnet den Termin in Deinem Kalenderprogramm.", "Opens the event in your calendar app."),
            StatusBtn::EventQr if !self.no_event().is_empty() => Tip::new(t("Termin als QR-Code", "Event as QR code"), self.no_event()),
            StatusBtn::EventQr => tip(("Termin als QR-Code", "Event as QR code"), "Zeigt den Termin zum Scannen mit dem Handy.", "Shows the event for scanning with your phone.").key(keys::EVENT_QR),
            StatusBtn::Notice => match self.notice.as_ref()?.act {
                NoticeAct::Review(_) => tip(("Ansehen …", "Review…"), "Zeigt, was defekt ist. Geändert wird noch nichts.", "Shows what is broken. Nothing is changed yet."),
                NoticeAct::Undo(_) => {
                    tip(("Rückgängig", "Undo"), "Stellt die entfernten Einträge wieder her. Später geht das im Menü „Einstellungen“.", "Restores the removed entries. Later, use the “Settings” menu.")
                }
            },
        };
        Some(tip.above())
    }
}

fn start_tip(a: StartAction) -> Tip {
    match a {
        StartAction::Open => tip(("Datei öffnen", "Open file"), "Wählt eine Datei und zeigt sie an.", "Choose a file to view."),
        StartAction::Last => tip(("Zuletzt", "Last"), "Öffnet die Datei an der Stelle, an der Du aufgehört hast.", "Opens the file where you left off."),
        StartAction::Paste => tip(("Aus der Zwischenablage", "From the clipboard"), "Zeigt das kopierte Bild, den Text oder die Datei.", "Shows the copied image, text or file."),
        StartAction::DefaultApps => tip(("Als Standard-App", "Default app"), "Windows öffnet solche Dateien dann mit AllroundFileViewer.", "Windows then opens such files with AllroundFileViewer."),
        StartAction::Install => tip(("Installieren", "Install"), "Nur für Dein Benutzerkonto, ohne Administratorrechte.", "Only for your user account, no administrator rights needed."),
    }
}

fn mail_tip(h: MailHit) -> Tip {
    match h {
        MailHit::Open(_) => tip(("Anhang öffnen", "Open attachment"), "Zeigt den Anhang. Die Rücktaste führt zurück zur Nachricht.", "Shows the attachment. Backspace returns to the message."),
        MailHit::Save(_) => tip(("Anhang speichern", "Save attachment"), "Wählt, wohin der Anhang gespeichert wird.", "Choose where to save the attachment."),
        MailHit::SaveAll => tip(("Alle Anhänge speichern", "Save all attachments"), "Wählt einen Ordner für alle Anhänge.", "Choose a folder for all attachments.").key("Strg+S"),
    }
    .above()
}
