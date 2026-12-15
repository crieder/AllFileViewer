//! Entwicklungswerkzeug: 3D-Dateien laden, Dreiecke und Zeit ausgeben. Ein Prozess je Datei
//! (Aufruf mit einer Datei), damit Abstürze einzelner Dateien sichtbar werden.
use std::time::Instant;

fn main() {
    for a in std::env::args().skip(1) {
        let t = Instant::now();
        match afv_core::mesh::load(std::path::Path::new(&a)) {
            Ok(m) => println!("{a}\tok\t{} Dreiecke\t{:.0} ms\t{:?}", m.triangles, t.elapsed().as_secs_f64() * 1000.0, m.size),
            Err(e) => println!("{a}\tFEHLER\t{e}\t{:.0} ms", t.elapsed().as_secs_f64() * 1000.0),
        }
    }
}
