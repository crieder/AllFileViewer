//! Beobachtet die angezeigte Datei: Einmal je Sekunde werden nur Größe, Zeit und Kennung gefragt. Das geht auch
//! auf Netzlaufwerken und bei Programmen, die beim Speichern die Datei ersetzen.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use crate::decode::{Output, Sink};

const STEP: Duration = Duration::from_secs(1);
/// So oft hintereinander fehlt die Datei, bis sie als verschwunden gilt (beim Speichern fehlt sie oft kurz).
const GONE: u8 = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Saved,
    Renamed(PathBuf),
    Missing,
    /// Wieder da.
    Back,
}

/// Größe und Änderungszeit.
type Stat = (u64, Option<SystemTime>);

fn stat(path: &Path) -> std::io::Result<Stat> {
    std::fs::metadata(path).map(|m| (m.len(), m.modified().ok()))
}

/// Kennung der Datei auf ihrem Laufwerk; sie bleibt beim Umbenennen gleich.
fn file_id(path: &Path) -> Option<(u32, u64)> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    // Ohne Zugriffsrechte geöffnet: hält niemanden beim Speichern auf.
    let f = std::fs::OpenOptions::new().access_mode(0).open(path).ok()?;
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut i) }.ok()?;
    let id = (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64;
    (id != 0).then_some((i.dwVolumeSerialNumber, id))
}

/// Stand einer beobachteten Datei zwischen zwei Abfragen.
struct Track {
    path: PathBuf,
    base: Option<Stat>,
    id: Option<(u32, u64)>,
    /// Neuer Stand, der noch einmal gleich sein muss, bevor er gilt (es wird noch geschrieben).
    next: Option<Stat>,
    gone: u8,
}

impl Track {
    fn new(path: PathBuf) -> Track {
        Track { base: stat(&path).ok(), id: file_id(&path), path, next: None, gone: 0 }
    }

    fn poll(&mut self) -> Option<Change> {
        match stat(&self.path) {
            Ok(s) => {
                if std::mem::take(&mut self.gone) >= GONE {
                    return Some(Change::Back);
                }
                if Some(s) == self.base {
                    self.next = None;
                } else if self.next != Some(s) {
                    self.next = Some(s);
                } else if std::fs::File::open(&self.path).is_ok() {
                    (self.base, self.next, self.id) = (Some(s), None, file_id(&self.path));
                    return Some(Change::Saved);
                }
                None
            }
            // Andere Fehler (Netz kurz weg) sagen nichts über die Datei.
            Err(e) if e.kind() == ErrorKind::NotFound && self.gone < GONE => {
                self.gone += 1;
                (self.gone == GONE).then(|| self.renamed().map_or(Change::Missing, Change::Renamed))
            }
            Err(_) => None,
        }
    }

    /// Dieselbe Datei unter neuem Namen im selben Ordner.
    fn renamed(&self) -> Option<PathBuf> {
        let (base, id) = (self.base?, self.id?);
        let dir = std::fs::read_dir(self.path.parent()?).ok()?;
        dir.flatten()
            .filter(|e| e.metadata().is_ok_and(|m| m.is_file() && (m.len(), m.modified().ok()) == base))
            .map(|e| e.path())
            .find(|p| file_id(p) == Some(id))
    }
}

#[derive(Default)]
struct State {
    path: Option<PathBuf>,
    /// Zählt jeden Aufruf von `set`; Meldungen zu einem älteren Stand gelten nicht mehr.
    turn: u64,
    stop: bool,
}

pub struct Watch(Arc<(Mutex<State>, Condvar)>);

impl Watch {
    pub fn start(sink: Sink) -> Watch {
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let own = shared.clone();
        let _ = std::thread::Builder::new().name("datei".into()).spawn(move || {
            let (state, wake) = &*own;
            let (mut turn, mut track): (u64, Option<Track>) = (0, None);
            loop {
                let path = {
                    let s = state.lock().unwrap();
                    // Ohne Datei schläft der Thread, bis eine kommt.
                    let idle = track.is_none();
                    let same = |s: &mut State| !s.stop && s.turn == turn;
                    let s = if idle { wake.wait_while(s, same).unwrap() } else { wake.wait_timeout_while(s, STEP, same).unwrap().0 };
                    if s.stop {
                        return;
                    }
                    (s.turn != turn).then(|| (s.turn, s.path.clone()))
                };
                if let Some((n, p)) = path {
                    turn = n;
                    track = p.map(Track::new);
                } else if let Some(what) = track.as_mut().and_then(Track::poll) {
                    sink.send(Output::Changed { turn, what });
                }
            }
        });
        Watch(shared)
    }

    /// Ab jetzt diese Datei in ihrem jetzigen Stand beobachten, auch nach eigenen Änderungen daran.
    pub fn set(&self, path: Option<PathBuf>) {
        let mut s = self.0.0.lock().unwrap();
        s.path = path;
        s.turn += 1;
        self.0.1.notify_one();
    }

    /// Gehört die Meldung noch zur beobachteten Datei?
    pub fn is_now(&self, turn: u64) -> bool {
        self.0.0.lock().unwrap().turn == turn
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().stop = true;
        self.0.1.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_saving_renaming_and_deleting() {
        let dir = std::env::temp_dir().join(format!("afv-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, tmp) = (dir.join("a.txt"), dir.join("b.txt"), dir.join("tmp"));
        std::fs::write(&a, "eins").unwrap();
        let mut w = Track::new(a.clone());
        assert_eq!(w.poll(), None);
        // Speichern durch Ersetzen: erst wenn der Stand zweimal gleich ist.
        std::fs::write(&tmp, "zwei!").unwrap();
        std::fs::rename(&tmp, &a).unwrap();
        assert_eq!([w.poll(), w.poll(), w.poll()], [None, Some(Change::Saved), None]);
        std::fs::rename(&a, &b).unwrap();
        assert_eq!([w.poll(), w.poll()], [None, Some(Change::Renamed(b.clone()))]);
        let mut w = Track::new(b.clone());
        std::fs::remove_file(&b).unwrap();
        assert_eq!([w.poll(), w.poll(), w.poll()], [None, Some(Change::Missing), None]);
        std::fs::write(&b, "da").unwrap();
        assert_eq!([w.poll(), w.poll(), w.poll()], [Some(Change::Back), None, Some(Change::Saved)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
