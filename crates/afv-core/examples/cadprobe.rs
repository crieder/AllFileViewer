//! Prüfwerkzeug für CAD-Dateien (nur Entwicklung, nicht im Paket):
//! `cargo run --release -p afv-core --example cadprobe -- <Ausgabeordner> <Dateien oder Ordner…>`
//! Zeichnet jede DWG/DXF in 1600 px als BMP, schreibt eingebettete Vorschaubilder heraus
//! und meldet Zeiten und Fehler je Datei.

use std::path::PathBuf;
use std::time::Instant;

use afv_core::cad::Cad;

fn bmp(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let size = 54 + bgra.len() as u32;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(-(h as i32)).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(&[0; 24]);
    b.extend_from_slice(bgra);
    b
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().expect("Ausgabeordner"));
    std::fs::create_dir_all(&out).unwrap();
    // Ordner werden aufgelöst (cmd erweitert keine Platzhalter).
    let mut files: Vec<PathBuf> = Vec::new();
    for a in args {
        let p = PathBuf::from(a);
        match std::fs::read_dir(&p) {
            Ok(rd) => files.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_file())),
            Err(_) => files.push(p),
        }
    }
    files.sort();
    for f in &files {
        let p = f.as_path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let data = std::fs::read(p).unwrap_or_default();
        match afv_core::thumb::extract(&ext, &data) {
            Some(img) => {
                let kind = if img.starts_with(b"\x89PNG") { "png" } else if img.starts_with(b"BM") { "bmp" } else { "jpg" };
                std::fs::write(out.join(format!("{name}.vorschau.{kind}")), &img).unwrap();
                println!("{name}\tvorschau\t{kind}\t{} B", img.len());
            }
            None => println!("{name}\tvorschau\tkeine"),
        }
        if !matches!(ext.as_str(), "dwg" | "dxf") {
            continue;
        }
        let t = Instant::now();
        let c = match Cad::open(p) {
            Ok(c) => c,
            Err(e) => {
                println!("{name}\tFEHLER\t{e}");
                continue;
            }
        };
        let open_ms = t.elapsed().as_secs_f64() * 1000.0;
        let names = c.page_names().join("|");
        for page in 0..c.page_count() {
            let (w, h) = c.size(page);
            let (w, h) = (w.round() as u32, h.round() as u32);
            let t = Instant::now();
            match c.render(page, w, h) {
                Ok(px) => {
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    std::fs::write(out.join(format!("{name}.{page}.bmp")), bmp(w, h, &px)).unwrap();
                    if page > 0 {
                        // Ohne Modell-Definitionen, nur Ansichtsfenster und Papierbereich.
                        let svg = c.svg(page, w);
                        let cut = svg.find("<clipPath").map(|i| svg[..80.min(i)].to_string() + &svg[i..]).unwrap_or(svg);
                        std::fs::write(out.join(format!("{name}.{page}.svg")), cut).unwrap();
                    }
                    let ink = px.chunks_exact(4).filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200).count();
                    println!("{name}\tok\t{}\tSeite {page} von [{names}]\t{w}x{h}\toeffnen {open_ms:.0} ms\tzeichnen {ms:.0} ms\tdeckung {:.2} %", c.version, 100.0 * ink as f64 / (w * h) as f64);
                }
                Err(e) => println!("{name}\tFEHLER-ZEICHNEN\tSeite {page}\t{e}"),
            }
        }
    }
}
