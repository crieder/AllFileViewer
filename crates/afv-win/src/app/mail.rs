//! winmail.dat: die Nachricht als MHT (Kopf, formatierter Text, Bilder) im Windows-Vorschauhandler,
//! ohne den als Textseite. Darunter eine Leiste mit den Anhängen: Klick öffnet in AFV, ⤓ speichert,
//! „Alle speichern“ (Strg+S) legt alle in einem Ordner ab. Rücktaste führt vom Anhang zurück.

use afv_core::formats::human_size;
use afv_core::tnef::{self, Mail};

use super::features::filetime_local;
use super::*;
use crate::actions;

/// Höhe der Anhangleiste bei 96 dpi.
const BAR_H: f32 = 44.0;

pub(super) struct MailDoc {
    pub mail: Mail,
    /// Ordner dieser Nachricht im Temp-Verzeichnis.
    dir: PathBuf,
    /// Angezeigte Datei: MHT (Vorschau) oder Text (Rückfall).
    pub shown: PathBuf,
    /// Anhänge schon entpackt (Pfad je Anhang; Bilder im Text bleiben weg).
    files: Option<Vec<Option<PathBuf>>>,
}

#[derive(Clone, Copy)]
pub(super) enum MailHit {
    Open(usize),
    Save(usize),
    SaveAll,
}

fn temp_root() -> PathBuf {
    std::env::temp_dir().join(format!("{}-mail-{}", afv_core::product_file!(), std::process::id()))
}

/// Liegt die Datei im Temp-Ordner der Nachrichten (ein geöffneter Anhang)?
pub(super) fn is_temp(p: &Path) -> bool {
    p.starts_with(temp_root())
}

/// Temporäre Dateien dieser Sitzung löschen (beim Beenden).
pub fn cleanup() {
    let _ = std::fs::remove_dir_all(temp_root());
}

/// Nachricht lesen und die Anzeigedatei schreiben; Kind::Text, wenn es keine MHT-Vorschau gibt.
pub(super) fn load(path: &Path, id: DocId) -> Result<(MailDoc, Kind, Vec<(String, String)>), String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let mail = tnef::parse(&data)?;
    let dir = temp_root().join(id.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let date = mail.sent.map(filetime_local).unwrap_or_default();
    let (shown, kind) = if crate::preview::has_handler("mht") {
        let p = dir.join("nachricht.mht");
        std::fs::write(&p, mail.to_mht(&date)).map_err(|e| e.to_string())?;
        (p, Kind::Mail)
    } else {
        let p = dir.join("nachricht.txt");
        std::fs::write(&p, mail.to_text(&date)).map_err(|e| e.to_string())?;
        (p, Kind::Text)
    };
    let info = [(t("Betreff", "Subject"), mail.subject.clone()), (t("Von", "From"), mail.from.clone()), (t("Gesendet", "Sent"), date), (t("Anhänge", "Attachments"), mail.listed().count().to_string())]
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    Ok((MailDoc { mail, dir, shown, files: None }, kind, info))
}

/// Als Dateiname gültig: ohne verbotene Zeichen und reservierte Namen.
fn clean_name(name: &str) -> String {
    let mut clean: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    clean = clean.trim_end_matches(['.', ' ']).trim().to_string();
    let stem_upper = clean.split('.').next().unwrap_or_default().to_ascii_uppercase();
    if clean.is_empty() || ["CON", "PRN", "AUX", "NUL"].contains(&stem_upper.as_str()) || (stem_upper.len() == 4 && (stem_upper.starts_with("COM") || stem_upper.starts_with("LPT"))) {
        clean = format!("_{clean}");
    }
    clean
}

/// Gültiger, eindeutiger Dateiname in `dir`.
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let clean = clean_name(name);
    let p = dir.join(&clean);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (clean.clone(), String::new()),
    };
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(p)
}

impl App {
    fn mail_doc(&self) -> Option<&MailDoc> {
        self.cur()?.mail.as_deref()
    }

    /// Leiste sichtbar: aktuelle Nachricht hat Anhänge (nicht in der Mehrfachansicht).
    pub(super) fn mail_bar_h(&self) -> f32 {
        let has = self.grid.is_none() && self.mail_doc().is_some_and(|m| m.mail.listed().next().is_some());
        if has { BAR_H * self.ui() } else { 0.0 }
    }

    pub(super) fn draw_mail_bar(&mut self, gpu: &mut Gpu) {
        self.mail_hits.clear();
        let h = self.mail_bar_h();
        if h == 0.0 {
            return;
        }
        let u = self.ui();
        let y = self.view_h();
        let w = self.view_w();
        gpu.fill(rect(0.0, y, w, h), SURFACE(), 1.0);
        let pad = 6.0 * u;
        let all_w = 150.0 * u;
        let all = [w - all_w - pad, y + pad, all_w, h - 2.0 * pad];
        let (ar, ak) = (rect(all[0], all[1], all[2], all[3]), self.press.amount(&all));
        gpu.fill(ar, ACCENT(), 1.0);
        gpu.press(ar, 0.0, Face::Accent, ak, u);
        gpu.text(t("Alle speichern …", "Save all…"), ar, accent_ink(ak));
        self.mail_hits.push((MailHit::SaveAll, all));
        let Some(m) = self.mail_doc() else { return };
        let items: Vec<(usize, String)> = m
            .mail
            .listed()
            .map(|(i, a)| (i, format!("{} · {}", a.name, human_size(a.data.len() as u64))))
            .collect();
        let avail = all[0] - 2.0 * pad;
        let n = items.len() as f32;
        let chip_w = (avail / n - pad).clamp(150.0 * u, 280.0 * u);
        let save_w = 30.0 * u;
        let mut x = pad;
        let mut hits = Vec::new();
        for (k, (i, label)) in items.iter().enumerate() {
            let rest = items.len() - k;
            // Kein Platz mehr: „+N“ öffnet den ersten nicht gezeigten Anhang (dort blättern ←/→).
            if x + chip_w > avail && rest > 0 {
                let r = [x, y + pad, (avail - x).max(48.0 * u), h - 2.0 * pad];
                gpu.press(rect(r[0], r[1], r[2], r[3]), 0.0, Face::Plain, self.press.amount(&r), u);
                gpu.outline(rect(r[0], r[1], r[2], r[3]), ACCENT(), 1.0 * u);
                gpu.text(&format!("+{rest}"), rect(r[0], r[1], r[2], r[3]), TEXT());
                hits.push((MailHit::Open(*i), r));
                break;
            }
            let r = [x, y + pad, chip_w - save_w, h - 2.0 * pad];
            let s = [x + chip_w - save_w, y + pad, save_w, h - 2.0 * pad];
            for b in [r, s] {
                gpu.press(rect(b[0], b[1], b[2], b[3]), 0.0, Face::Plain, self.press.amount(&b), u);
            }
            gpu.outline(rect(x, y + pad, chip_w, h - 2.0 * pad), ACCENT(), 1.0 * u);
            // Etwa 8,5 px je Zeichen bei 15 px Segoe UI (Ziffern breiter); zu lange Namen in der Mitte kürzen.
            let max = ((r[2] - 12.0 * u) / (8.5 * u)) as usize;
            gpu.text(&shorten(label, max), rect(r[0], r[1], r[2], r[3]), TEXT());
            gpu.fill(rect(s[0], s[1], 1.0 * u, s[3]), ACCENT(), 0.6);
            gpu.text("⤓", rect(s[0], s[1], s[2], s[3]), TEXT());
            hits.push((MailHit::Open(*i), r));
            hits.push((MailHit::Save(*i), s));
            x += chip_w + pad;
        }
        self.mail_hits.extend(hits);
    }

    pub(super) fn mail_click(&mut self, x: f32, y: f32) -> bool {
        let Some(&(hit, _)) = self.mail_hits.iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]) else {
            return self.mail_bar_h() > 0.0 && y >= self.view_h() && y < self.view_h() + self.mail_bar_h();
        };
        match hit {
            MailHit::Open(i) => self.open_attachment(i),
            MailHit::Save(i) => self.save_attachment(i),
            MailHit::SaveAll => self.save_attachments(),
        }
        true
    }

    /// Anhang in AFV öffnen: alle Anhänge in den Temp-Ordner, damit ←/→ zwischen ihnen blättert.
    fn open_attachment(&mut self, i: usize) {
        let Some(id) = self.current else { return };
        let Some(d) = self.doc_mut(id) else { return };
        let mail_path = d.path.clone();
        let Some(md) = d.mail.as_deref_mut() else { return };
        if md.files.is_none() {
            let dir = md.dir.join("anhaenge");
            let _ = std::fs::create_dir_all(&dir);
            let listed: Vec<usize> = md.mail.listed().map(|(k, _)| k).collect();
            let files = md
                .mail
                .attachments
                .iter()
                .enumerate()
                .map(|(k, a)| {
                    if !listed.contains(&k) {
                        return Ok(None);
                    }
                    let p = free_name(&dir, &a.name);
                    std::fs::write(&p, &a.data).map(|_| Some(p))
                })
                .collect::<Result<Vec<_>, _>>();
            match files {
                Ok(f) => md.files = Some(f),
                Err(e) => return self.toast_error(tr!("Anhang nicht entpackt: {e}", "Attachment not extracted: {e}")),
            }
        }
        let Some(p) = md.files.as_ref().and_then(|f| f.get(i).cloned().flatten()) else { return };
        if detect(&p, true).is_none() {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return self.toast(tr!("„{name}“ zeigt {} nicht an. ⤓ speichert den Anhang.", "“{name}” cannot be shown by {}. ⤓ saves the attachment.", afv_core::PRODUCT_NAME));
        }
        self.mail_back = Some(mail_path);
        self.open(p, None);
        self.toast(t("Rücktaste: zurück zur Nachricht", "Backspace: back to the message"));
    }

    fn save_attachment(&mut self, i: usize) {
        let Some(name) = self.mail_doc().and_then(|m| m.mail.attachments.get(i)).map(|a| clean_name(&a.name)) else { return };
        self.press_settle();
        let Some(target) = actions::pick_save(self.hwnd, &name) else { return };
        let Some(a) = self.mail_doc().and_then(|m| m.mail.attachments.get(i)) else { return };
        match std::fs::write(&target, &a.data) {
            Ok(()) => self.toast(tr!("Gespeichert: {}", "Saved: {}", target.display())),
            Err(e) => self.toast_error(tr!("Speichern fehlgeschlagen: {e}", "Saving failed: {e}")),
        }
    }

    /// Strg+S: alle Anhänge in einen Ordner; vorhandene Dateien bleiben, neue bekommen „(2)“.
    pub(super) fn save_attachments(&mut self) {
        if !self.mail_doc().is_some_and(|m| !m.mail.attachments.is_empty()) {
            return;
        }
        self.press_settle();
        let Some(dir) = actions::pick_folder(self.hwnd, t("Anhänge speichern in", "Save attachments to")) else { return };
        let Some(m) = self.mail_doc() else { return };
        let result: Result<usize, std::io::Error> =
            m.mail.listed().try_fold(0, |n, (_, a)| std::fs::write(free_name(&dir, &a.name), &a.data).map(|_| n + 1));
        match result {
            Ok(n) => self.toast(tr!("{n} Anhänge gespeichert in {}", "{n} attachments saved to {}", dir.display())),
            Err(e) => self.toast_error(tr!("Speichern fehlgeschlagen: {e}", "Saving failed: {e}")),
        }
    }

    /// Rücktaste: vom geöffneten Anhang zurück zur Nachricht.
    pub(super) fn mail_return(&mut self) -> bool {
        let Some(p) = self.mail_back.take() else { return false };
        self.open(p, None);
        true
    }
}

/// Text auf höchstens `max` Zeichen, mit „…“ in der Mitte (Endung bleibt sichtbar).
fn shorten(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max || max < 8 {
        return s.to_string();
    }
    let head = (max - 1) * 2 / 3;
    let tail = max - 1 - head;
    let a: String = s.chars().take(head).collect();
    let b: String = s.chars().skip(n - tail).collect();
    format!("{a}…{b}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let dir = std::env::temp_dir().join(format!("afv-mailtest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_name(&dir, "a/b:c?.pdf").file_name().unwrap(), "a_b_c_.pdf");
        assert_eq!(free_name(&dir, "CON.txt").file_name().unwrap(), "_CON.txt");
        assert_eq!(free_name(&dir, "x. ").file_name().unwrap(), "x");
        std::fs::write(dir.join("r.pdf"), b"").unwrap();
        assert_eq!(free_name(&dir, "r.pdf").file_name().unwrap(), "r (2).pdf");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(shorten("abc", 10), "abc");
        let s = shorten("ein sehr langer Anhangname.pdf · 1,2 MB", 20);
        assert_eq!(s.chars().count(), 20);
        assert!(s.ends_with("1,2 MB"));
    }
}
