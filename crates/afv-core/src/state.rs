//! Letzte Position: laufend und atomar gespeichert, übersteht Abstürze.
//!
//! Format (UTF-8, eine Angabe pro Zeile):
//! ```text
//! [current]
//! path=C:\Bilder\a.jpg
//! page=3
//! frac=0.25
//! zoom=fit
//! [previous]
//! ...
//! ```
//! Geschrieben wird in einem eigenen Thread: Temp-Datei, `sync_all`, Umbenennen.
//! Der UI-Thread wartet nie auf die Platte.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// Ganze Seite einpassen.
    Fit,
    /// Breite einpassen.
    FitWidth,
    /// Fester Faktor, 1.0 = 100 %.
    Scale(f32),
}

impl Zoom {
    fn encode(self) -> String {
        match self {
            Zoom::Fit => "fit".into(),
            Zoom::FitWidth => "width".into(),
            Zoom::Scale(s) => format!("{s}"),
        }
    }
    fn decode(s: &str) -> Option<Zoom> {
        match s {
            "fit" => Some(Zoom::Fit),
            "width" => Some(Zoom::FitWidth),
            _ => s.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0).map(Zoom::Scale),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub path: PathBuf,
    /// Seite (0-basiert), auf der die Mitte der Ansicht liegt.
    pub page: u32,
    /// Lage der Ansichtsmitte innerhalb der Seite, 0..1 von oben.
    pub frac: f32,
    pub zoom: Zoom,
}

impl Position {
    pub fn new(path: PathBuf) -> Self {
        Position { path, page: 0, frac: 0.0, zoom: Zoom::Fit }
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub current: Option<Position>,
    pub previous: Option<Position>,
}

impl Snapshot {
    pub fn encode(&self) -> String {
        let mut out = String::new();
        for (name, pos) in [("current", &self.current), ("previous", &self.previous)] {
            if let Some(p) = pos {
                out.push_str(&format!(
                    "[{name}]\npath={}\npage={}\nfrac={}\nzoom={}\n",
                    p.path.display(),
                    p.page,
                    p.frac,
                    p.zoom.encode()
                ));
            }
        }
        out
    }

    pub fn decode(text: &str) -> Snapshot {
        let mut snap = Snapshot::default();
        let mut slot: Option<&mut Option<Position>> = None;
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            match line {
                "[current]" => slot = Some(&mut snap.current),
                "[previous]" => slot = Some(&mut snap.previous),
                _ => {
                    let (Some(s), Some((k, v))) = (slot.as_mut(), line.split_once('=')) else { continue };
                    if k == "path" {
                        **s = Some(Position::new(PathBuf::from(v)));
                        continue;
                    }
                    let Some(p) = s.as_mut() else { continue };
                    match k {
                        "page" => p.page = v.parse().unwrap_or(0),
                        "frac" => p.frac = v.parse::<f32>().unwrap_or(0.0).clamp(0.0, 1.0),
                        "zoom" => p.zoom = Zoom::decode(v).unwrap_or(Zoom::Fit),
                        _ => {}
                    }
                }
            }
        }
        snap
    }
}

/// Schreibt `text` atomar nach `path`: Temp-Datei daneben, auf die Platte zwingen, umbenennen.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// Gespeicherter Zustand plus Schreib-Thread.
pub struct StateStore {
    file: PathBuf,
    snap: Snapshot,
    tx: Option<Sender<String>>,
    writer: Option<JoinHandle<()>>,
}

impl StateStore {
    /// Lädt den Zustand. Die Endposition der vorigen Sitzung wird zu `previous`.
    pub fn open(dir: &Path) -> StateStore {
        let file = dir.join("state.txt");
        let loaded = fs::read_to_string(&file).map(|t| Snapshot::decode(&t)).unwrap_or_default();
        let snap = Snapshot {
            previous: loaded.current.clone().or(loaded.previous),
            current: loaded.current,
        };
        let (tx, rx) = mpsc::channel::<String>();
        let dir = dir.to_path_buf();
        let target = file.clone();
        let writer = std::thread::Builder::new()
            .name("state-writer".into())
            .spawn(move || writer_loop(&dir, &target, rx))
            .ok();
        StateStore { file, snap, tx: Some(tx), writer }
    }

    pub fn current(&self) -> Option<&Position> {
        self.snap.current.as_ref()
    }

    /// Position am Ende der vorigen Sitzung (Ziel von Strg+L).
    pub fn previous(&self) -> Option<&Position> {
        self.snap.previous.as_ref()
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    /// Neue aktuelle Position, wird sofort an den Schreib-Thread gegeben.
    pub fn set_current(&mut self, pos: Position) {
        if self.snap.current.as_ref() == Some(&pos) {
            return;
        }
        self.snap.current = Some(pos);
        self.send();
    }

    /// Strg+L: zur gemerkten Position springen; die jetzige wird zur gemerkten.
    pub fn swap_previous(&mut self) -> Option<Position> {
        let target = self.snap.previous.take()?;
        self.snap.previous = self.snap.current.take();
        self.snap.current = Some(target.clone());
        self.send();
        Some(target)
    }

    fn send(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(self.snap.encode());
        }
    }

    /// Ausstehende Schreibvorgänge abschließen (vor dem Beenden).
    pub fn close(&mut self) {
        self.tx = None;
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}

impl Drop for StateStore {
    fn drop(&mut self) {
        self.close();
    }
}

fn writer_loop(dir: &Path, target: &Path, rx: Receiver<String>) {
    let _ = fs::create_dir_all(dir);
    while let Ok(mut text) = rx.recv() {
        // Nur der jüngste Stand zählt.
        while let Ok(newer) = rx.try_recv() {
            text = newer;
        }
        let _ = write_atomic(target, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let snap = Snapshot {
            current: Some(Position { path: "C:\\x y\\ä.pdf".into(), page: 7, frac: 0.5, zoom: Zoom::Scale(1.5) }),
            previous: Some(Position { path: "/a.jpg".into(), page: 0, frac: 0.0, zoom: Zoom::FitWidth }),
        };
        assert_eq!(Snapshot::decode(&snap.encode()), snap);
        assert_eq!(Snapshot::decode("murks\n[current]\npage=3\n"), Snapshot::default());
    }

    #[test]
    fn store_persists_and_rotates() {
        let dir = std::env::temp_dir().join(format!("afv-state-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        {
            let mut s = StateStore::open(&dir);
            assert!(s.current().is_none());
            s.set_current(Position::new("a.pdf".into()));
            s.close();
        }
        let mut s = StateStore::open(&dir);
        assert_eq!(s.previous().unwrap().path, PathBuf::from("a.pdf"));
        s.set_current(Position::new("b.pdf".into()));
        assert_eq!(s.swap_previous().unwrap().path, PathBuf::from("a.pdf"));
        assert_eq!(s.previous().unwrap().path, PathBuf::from("b.pdf"));
        s.close();
        let _ = fs::remove_dir_all(&dir);
    }
}
