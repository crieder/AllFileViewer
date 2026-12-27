//! afv-cad <eingabe> <ausgabe>: STEP- oder IFC-Datei in Dreiecke zerlegen und als Folge von
//! f32 (je Dreieck 9 Werte, little endian) in die Ausgabedatei schreiben. Fehlertext auf stderr,
//! Rückgabewert 1. Ohne Fenster und ohne Konsole.
#![windows_subsystem = "windows"]

use afv_core::tr;

fn main() {
    afv_core::lang::set_english(std::env::var(afv_core::lang::ENV).is_ok_and(|v| v == "en"));
    // Ein Panic beendet das Programm geordnet mit Meldung, statt über abort einen Fehlerbericht
    // von Windows auszulösen.
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{}", tr!("interner Fehler beim Zerlegen ({info})", "internal error during tessellation ({info})"));
        std::process::exit(3);
    }));
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [input, output] = &args[..] else {
        eprintln!("Aufruf: afv-cad <eingabe> <ausgabe>");
        std::process::exit(2);
    };
    let result = afv_core::mesh::load_tris(std::path::Path::new(input)).and_then(|tris| {
        let mut bytes = Vec::with_capacity(tris.len() * 36);
        for v in tris.iter().flatten().flatten() {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(output, bytes).map_err(|e| e.to_string())
    });
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
