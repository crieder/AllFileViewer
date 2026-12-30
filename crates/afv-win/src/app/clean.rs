//! Menü „Öffnen in“ und defekte Programmeinträge: Hinweis in der Statuszeile, Fenster zum Bereinigen,
//! Ergebnis und Rückgängig.

use windows::Win32::UI::Shell::IAssocHandler;

use super::status::{Notice, NoticeAct};
use super::*;
use crate::cleandlg::{self, shown};
use crate::cleanup::{self, Found, Outcome, Saved};
use crate::menu::Item;
use crate::actions;

/// „Öffnen in“: Programme ab hier (Index in der Liste).
const CMD_HANDLER: usize = 200;
const CMD_CLEAN: usize = 199;
/// Wie im Kontextmenü (`features`).
pub(super) const CMD_OPEN_WITH: usize = 2;
/// Präfix der Werte in den Einstellungen: Programme, die schon gemeldet wurden.
const TOLD: &str = "Gemeldet ";

/// Hinweis zu diesem Programm nicht noch einmal zeigen.
pub(super) fn mark_told(key: &str) {
    let _ = crate::setup::set_setting_dword(&format!("{TOLD}{key}"), 1);
}

fn told(key: &str) -> bool {
    crate::setup::setting_dword(&format!("{TOLD}{key}")).is_some()
}

/// Inhalt von „Öffnen in“ für die angezeigte Datei.
pub(super) struct OpenIn {
    pub items: Vec<Item>,
    handlers: Vec<(String, IAssocHandler)>,
    found: Found,
}

impl App {
    /// Programme für die angezeigte Datei, wie im Explorer unter „Öffnen mit“; erst beim Öffnen des Menüs gesucht.
    pub(super) fn open_in(&self) -> OpenIn {
        let Some(p) = self.cur_path() else { return OpenIn { items: Vec::new(), handlers: Vec::new(), found: Found::default() } };
        let list = actions::handlers(&p);
        let ext = p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let found = cleanup::find(&ext, list.no_name, &list.missing);
        let mut items: Vec<Item> = list.apps.iter().enumerate().map(|(i, (name, _))| Item::new(CMD_HANDLER + i, name.as_str(), "")).collect();
        if !items.is_empty() {
            items.push(Item::sep());
        }
        items.push(Item::new(CMD_OPEN_WITH, t("Andere App auswählen …", "Choose another app…"), &afv_core::keys::label(afv_core::keys::OPEN_WITH)));
        if !found.programs.is_empty() {
            items.push(Item::new(CMD_CLEAN, t("Defekte Einträge bereinigen …", "Clean up broken entries…"), "").warn());
        }
        OpenIn { items, handlers: list.apps, found }
    }

    /// Wahl aus „Öffnen in“ ausführen. true = verbraucht. Danach kommt einmal je Programm der Hinweis auf
    /// defekte Einträge, außer es wurde gerade ein Programm oder das Bereinigen gewählt.
    pub(super) fn open_in_run(&mut self, cmd: Option<usize>, o: OpenIn) -> bool {
        match cmd {
            Some(CMD_CLEAN) => self.clean_dialog(o.found),
            Some(c) if (CMD_HANDLER..CMD_HANDLER + o.handlers.len()).contains(&c) => {
                if self.cur_path().is_some_and(|p| !actions::open_with_handler(&o.handlers[c - CMD_HANDLER].1, &p)) {
                    self.toast_error(t("Das Programm ließ sich nicht starten.", "The program could not be started."));
                }
            }
            _ => {
                if cmd.is_none() && self.toast.is_none() && o.found.programs.iter().any(|p| !told(&p.key)) {
                    self.report_broken(o.found);
                }
                return false;
            }
        }
        true
    }

    fn report_broken(&mut self, found: Found) {
        let (msg, name, short) = match found.programs.as_slice() {
            [p] => {
                let name = shown(p.name.as_deref());
                (tr!("„{name}“ ist in Windows fehlerhaft eingetragen.", "“{name}” is not registered correctly in Windows."), Some(name), t("Programmeintrag defekt.", "App entry is broken."))
            }
            l => (
                tr!("{} Programme sind in Windows fehlerhaft eingetragen.", "{} apps are not registered correctly in Windows.", l.len()),
                None,
                t("Programmeinträge defekt.", "App entries are broken."),
            ),
        };
        self.show_notice(msg, true, Notice::new(NoticeAct::Review(found), name, short));
    }

    /// Knopf der Meldung.
    pub(super) fn notice_run(&mut self) {
        let Some(n) = self.notice.take() else { return };
        self.toast_expired();
        self.set_focus(None);
        match n.act {
            NoticeAct::Review(found) => self.clean_dialog(found),
            NoticeAct::Undo(saved) => self.undo_clean(saved),
        }
    }

    fn clean_dialog(&mut self, found: Found) {
        self.press_settle();
        let own = found.rest;
        found.programs.iter().for_each(|p| mark_told(&p.key));
        let Some((outcome, names)) = cleandlg::clean(self.hwnd, found) else { return };
        let one = (names.len() == 1).then(|| names[0].clone());
        let (n, name) = (names.len(), one.clone().unwrap_or_default());
        let (msg, warn, short, backup) = match outcome {
            Outcome::Cleaned { done, all, backup } if done == all => {
                let msg = match (own, &one) {
                    (false, Some(_)) => tr!("Defekte Einträge von „{name}“ entfernt.", "Broken entries of “{name}” removed."),
                    (false, None) => tr!("Defekte Einträge von {n} Programmen entfernt.", "Broken entries of {n} apps removed."),
                    (true, Some(_)) => tr!("Deine defekten Einträge von „{name}“ entfernt.", "Your broken entries of “{name}” removed."),
                    (true, None) => tr!("Deine defekten Einträge von {n} Programmen entfernt.", "Your broken entries of {n} apps removed."),
                };
                (msg, false, if own { t("Deine Einträge entfernt.", "Your entries removed.") } else { t("Einträge entfernt.", "Entries removed.") }.to_string(), backup)
            }
            Outcome::Cleaned { done, all, backup } => {
                let msg = match all - done {
                    1 => tr!("{done} von {all} Dateitypen bereinigt, 1 ließ sich nicht ändern.", "{done} of {all} file types cleaned up, 1 could not be changed."),
                    k => tr!("{done} von {all} Dateitypen bereinigt, {k} ließen sich nicht ändern.", "{done} of {all} file types cleaned up, {k} could not be changed."),
                };
                (msg, true, tr!("{done} von {all} bereinigt.", "{done} of {all} cleaned up."), backup)
            }
            Outcome::Nothing => return self.toast_info(t("Es gibt nichts mehr zu bereinigen.", "There is nothing left to clean up.")),
            Outcome::Canceled => return,
            Outcome::Failed | Outcome::Restored { .. } => {
                return self.toast_error(t("Bereinigen nicht möglich, es wurde nichts geändert.", "Cleanup not possible, nothing was changed."));
            }
        };
        match cleanup::last_backup().filter(|s| Some(&s.id) == backup.as_ref()) {
            Some(saved) => self.show_notice(msg, warn, Notice::new(NoticeAct::Undo(saved), one, short)),
            None if warn => self.toast_error(msg),
            None => self.toast(msg),
        }
    }

    /// Menü „Einstellungen“: Fenster mit der letzten Bereinigung.
    pub(super) fn undo_dialog(&mut self) {
        if let Some(saved) = cleanup::last_backup() {
            if let Some((outcome, names)) = cleandlg::undo(self.hwnd, saved) {
                self.undo_done(outcome, names);
            }
        }
    }

    /// Ohne Fenster zurücknehmen; das Ergebnis kommt als `Output::Undone`.
    fn undo_clean(&mut self, saved: Saved) {
        if std::mem::replace(&mut self.undoing, true) {
            return;
        }
        let (sink, hwnd) = (self.sink.clone(), self.hwnd.0 as isize);
        self.show_toast(t("Wird wiederhergestellt …", "Restoring…").into(), Sign::Done, 30_000);
        std::thread::spawn(move || {
            let outcome = cleanup::with_com(|| cleanup::undo(HWND(hwnd as _), &saved, &Default::default()));
            sink.send(Output::Undone { outcome, names: saved.programs.iter().map(|p| shown(Some(&p.0))).collect() });
        });
    }

    pub(super) fn undo_done(&mut self, outcome: Outcome, names: Vec<String>) {
        self.undoing = false;
        match outcome {
            Outcome::Restored { kept: 0 } => self.toast(match names.as_slice() {
                [name] => tr!("Einträge von „{name}“ wiederhergestellt.", "Entries of “{name}” restored."),
                l => tr!("Einträge von {} Programmen wiederhergestellt.", "Entries of {} apps restored.", l.len()),
            }),
            Outcome::Restored { kept: 1 } => self.toast(t("Wiederhergestellt. 1 neuerer Eintrag wurde behalten.", "Restored. 1 newer entry was kept.")),
            Outcome::Restored { kept } => self.toast(tr!("Wiederhergestellt. {kept} neuere Einträge wurden behalten.", "Restored. {kept} newer entries were kept.")),
            Outcome::Canceled => self.toast_info(t("Abgebrochen, es wurde nichts geändert.", "Canceled, nothing was changed.")),
            _ => self.toast_error(t("Wiederherstellen nicht möglich.", "Restoring not possible.")),
        }
    }
}
