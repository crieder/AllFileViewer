//! Umwandeln in andere Dateitypen: welche Ziele eine Datei hat und die Arbeit im Hintergrund. PDF läuft
//! seitenweise im Dokument-Thread (`Extract`), damit das Blättern dabei nicht stockt.

use std::path::{Path, PathBuf};

use afv_core::export::{self, To};
use afv_core::formats::Kind;
use afv_core::lang::t;

use crate::decode::{Output, Sink};
use crate::imgedit;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    Image,
    Text(To),
    /// Text aller Seiten.
    Pdf,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Target {
    pub name: &'static str,
    pub ext: &'static str,
    pub how: How,
    /// Was dabei verloren geht (deutsch, englisch).
    pub note: (&'static str, &'static str),
}

const LOSSLESS: (&str, &str) = ("", "");
const TEXT_ONLY: (&str, &str) = ("nur Text", "text only");
const PLAIN: (&str, &str) = ("ohne Formatierung", "no formatting");

const fn text(name: &'static str, ext: &'static str, to: To, note: (&'static str, &'static str)) -> Target {
    Target { name, ext, how: How::Text(to), note }
}

const TXT: Target = text("TXT", "txt", To::Text, PLAIN);
const HTML: Target = text("HTML", "html", To::Html, LOSSLESS);

/// Typen, in die sich die Datei umwandeln lässt, ohne ihren eigenen (`ext` in Kleinbuchstaben).
pub fn targets(kind: Kind, ext: &str) -> Vec<Target> {
    match (kind, ext) {
        (Kind::Image, _) => {
            let own = imgedit::container(ext);
            let other = imgedit::FORMATS.iter().filter(|(_, e)| own.is_none() || imgedit::container(e) != own);
            other.map(|&(name, ext)| Target { name, ext, how: How::Image, note: LOSSLESS }).collect()
        }
        (Kind::Pdf, _) => vec![Target { how: How::Pdf, note: TEXT_ONLY, ..TXT }],
        (Kind::Markdown, _) => vec![HTML, TXT],
        (Kind::Text, "csv" | "tsv") => vec![HTML, text("Markdown", "md", To::Markdown, LOSSLESS)],
        (Kind::Text, "html" | "htm" | "xhtml") => vec![Target { note: TEXT_ONLY, ..TXT }],
        (Kind::Text, _) => vec![HTML],
        (Kind::Preview, "rtf") => vec![TXT],
        _ => Vec::new(),
    }
}

/// Was beim Umwandeln eines Bilds verloren geht; GIF und Transparenz: der Encoder schreibt keine.
pub fn image_note(ext: &str, alpha: bool) -> &'static str {
    match (ext, alpha) {
        ("gif", false) => t("256 Farben", "256 colors"),
        ("gif", true) => t("256 Farben, ohne Transparenz", "256 colors, no transparency"),
        ("jpg" | "bmp", true) => t("ohne Transparenz", "no transparency"),
        _ => "",
    }
}

/// Ist `name` ein Dateityp, den AFV beim Umwandeln in Klammern anhängt?
pub fn is_type_name(name: &str) -> bool {
    imgedit::FORMATS.iter().any(|f| f.0 == name) || ["TXT", "HTML", "Markdown"].contains(&name)
}

#[derive(Debug)]
pub enum Failure {
    /// PDF aus Bildern: Es steckt kein Text darin.
    NoText,
    Error(String),
}

/// Umwandeln in einem eigenen Thread; das Ergebnis kommt als `Output::Converted`.
pub fn start(sink: Sink, src: PathBuf, target: Target) {
    std::thread::spawn(move || {
        let res = crate::cleanup::with_com(|| run(&src, &target)).and_then(|b| save(&b, &src, &target)).map_err(Failure::Error);
        sink.send(Output::Converted { src, res });
    });
}

fn run(src: &Path, target: &Target) -> Result<Vec<u8>, String> {
    let to = match target.how {
        How::Image => return imgedit::encode(src, target.ext, &imgedit::Edit::default()),
        How::Text(to) => to,
        How::Pdf => To::Text,
    };
    let part = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
    export::convert(&part(src.extension()).to_ascii_lowercase(), &part(src.file_stem()), &bytes, to)
        .map(String::into_bytes)
        .ok_or_else(|| t("Bei diesem Dateityp nicht möglich.", "Not possible for this file type.").into())
}

/// Neben dem Original speichern, nie über eine vorhandene Datei.
fn save(bytes: &[u8], src: &Path, target: &Target) -> Result<PathBuf, String> {
    let dst = imgedit::sibling(src, target.name, target.ext);
    imgedit::save(bytes, &dst).map(|()| dst)
}

/// Text eines PDF, Seite für Seite gesammelt.
pub struct Extract {
    pub path: PathBuf,
    /// Seiten ohne Text mit der Texterkennung lesen.
    pub ocr: bool,
    pub page: usize,
    pub text: String,
}

impl Extract {
    pub fn new(path: PathBuf, ocr: bool) -> Extract {
        Extract { path, ocr, page: 0, text: String::new() }
    }

    /// Text der Seite `page` anhängen und zur nächsten gehen.
    pub fn add(&mut self, text: &str) {
        afv_core::select::append_page(&mut self.text, text);
        self.page += 1;
    }

    /// Alle Seiten gelesen: speichern und melden.
    pub fn finish(self, sink: &Sink) {
        let res = if self.text.trim().is_empty() {
            Err(Failure::NoText)
        } else {
            save(self.text.as_bytes(), &self.path, &TXT).map_err(Failure::Error)
        };
        sink.send(Output::Converted { src: self.path, res });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_leave_out_the_own_type() {
        let names = |k, e| targets(k, e).iter().map(|t| t.name).collect::<Vec<_>>();
        assert!(!names(Kind::Image, "jpeg").contains(&"JPEG"));
        assert_eq!(names(Kind::Image, "heic").len(), imgedit::FORMATS.len());
        assert_eq!(names(Kind::Pdf, "pdf"), ["TXT"]);
        assert_eq!(names(Kind::Preview, "rtf"), ["TXT"]);
        assert!(names(Kind::Preview, "docx").is_empty() && names(Kind::Video, "mp4").is_empty());
        assert!(targets(Kind::Markdown, "md").iter().all(|t| is_type_name(t.name)));
    }
}
