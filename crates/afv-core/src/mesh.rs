//! 3D-Modelle (STL binär und ASCII, 3MF, OBJ) als Dreiecksliste für die GPU.
//!
//! Ergebnis: je Ecke Position und Flächennormale (6 × f32), auf eine Einheitskugel um den
//! Ursprung normiert, damit die Ansicht ohne weitere Angaben passt.

use crate::lang::t;
use crate::tr;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

/// Höchstens so viele Dreiecke (10 Mio. ≈ 720 MB in der GPU).
pub(crate) const MAX_TRIS: usize = 10_000_000;

pub struct Mesh {
    /// Je Ecke: x, y, z, nx, ny, nz.
    pub verts: Vec<f32>,
    pub triangles: usize,
    /// Abmessungen vor dem Normieren (Einheiten der Datei, meist mm).
    pub size: [f32; 3],
}

pub type Tri = [[f32; 3]; 3];

pub fn load(path: &Path) -> Result<Mesh, String> {
    build(load_tris(path)?)
}

/// Dreiecke einer Datei, noch nicht normiert. STEP und IFC nur mit den Features `step` und `ifc`
/// (im Hilfsprogramm afv-cad); der Viewer selbst holt sie über `read_tris` aus dessen Ausgabe.
pub fn load_tris(path: &Path) -> Result<Vec<Tri>, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "3mf" => load_3mf(path),
        "obj" => load_obj(path),
        #[cfg(feature = "step")]
        "stp" | "step" => crate::mesh_step::load(path),
        #[cfg(feature = "ifc")]
        "ifc" => crate::mesh_ifc::load(path),
        #[cfg(not(feature = "step"))]
        "stp" | "step" => Err(t("Dieses Format liest das Hilfsprogramm afv-cad", "This format is read by the helper program afv-cad").into()),
        #[cfg(not(feature = "ifc"))]
        "ifc" => Err(t("Dieses Format liest das Hilfsprogramm afv-cad", "This format is read by the helper program afv-cad").into()),
        _ => parse_stl(&std::fs::read(path).map_err(|e| e.to_string())?),
    }
}

/// STEP und IFC liest das Hilfsprogramm afv-cad in einem eigenen Prozess.
pub fn needs_helper(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["stp", "step", "ifc"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Ausgabe von afv-cad (je Dreieck 9 × f32, little endian) als fertiges Modell.
pub fn read_tris(data: &[u8]) -> Result<Mesh, String> {
    if data.is_empty() || data.len() % 36 != 0 || data.len() / 36 > MAX_TRIS {
        return Err(t("Ausgabe des Hilfsprogramms unbrauchbar", "Unusable output of the helper program").into());
    }
    let f = |i: usize| f32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
    let tris = data.chunks_exact(36).enumerate().map(|(k, _)| {
        let b = k * 36;
        [[f(b), f(b + 4), f(b + 8)], [f(b + 12), f(b + 16), f(b + 20)], [f(b + 24), f(b + 28), f(b + 32)]]
    });
    build(tris.collect())
}

/// OBJ über tobj, in Dreiecke zerlegt; Materialien und Texturen bleiben außen vor.
fn load_obj(path: &Path) -> Result<Vec<Tri>, String> {
    let opt = tobj::LoadOptions { triangulate: true, ignore_points: true, ignore_lines: true, ..Default::default() };
    let (models, _) = tobj::load_obj(path, &opt).map_err(|e| tr!("OBJ nicht lesbar: {e}", "OBJ not readable: {e}"))?;
    let mut tris = Vec::new();
    for m in &models {
        let p = &m.mesh.positions;
        let at = |i: u32| -> Option<[f32; 3]> {
            let i = i as usize * 3;
            // OBJ hat üblicherweise y oben (Blender, Maya, 3ds-Max-Export); die Ansicht erwartet z oben.
            Some([*p.get(i)?, -*p.get(i + 2)?, *p.get(i + 1)?])
        };
        for f in m.mesh.indices.chunks_exact(3) {
            if tris.len() >= MAX_TRIS {
                return Err(crate::lang::t("Modell zu groß", "Model too large").into());
            }
            if let (Some(a), Some(b), Some(c)) = (at(f[0]), at(f[1]), at(f[2])) {
                tris.push([a, b, c]);
            }
        }
    }
    Ok(tris)
}

/// STL: binär, wenn die Länge zur Dreieckszahl im Kopf passt, sonst ASCII.
pub fn parse_stl(data: &[u8]) -> Result<Vec<Tri>, String> {
    if data.len() >= 84 {
        let n = u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize;
        if data.len() == 84 + n * 50 {
            if n > MAX_TRIS {
                return Err(crate::lang::t("Modell zu groß", "Model too large").into());
            }
            let f = |o: usize| f32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
            return Ok((0..n)
                .map(|i| {
                    let b = 84 + i * 50 + 12;
                    let v = |k: usize| [f(b + k * 12), f(b + k * 12 + 4), f(b + k * 12 + 8)];
                    [v(0), v(1), v(2)]
                })
                .collect());
        }
    }
    let text = String::from_utf8_lossy(data);
    if !text.trim_start().starts_with("solid") {
        return Err(t("Keine gültige STL-Datei", "Not a valid STL file").into());
    }
    let mut tris = Vec::new();
    let mut cur: Vec<[f32; 3]> = Vec::with_capacity(3);
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if it.next() != Some("vertex") {
            continue;
        }
        let v: Vec<f32> = it.filter_map(|s| s.parse().ok()).collect();
        if v.len() == 3 {
            cur.push([v[0], v[1], v[2]]);
        }
        if cur.len() == 3 {
            tris.push([cur[0], cur[1], cur[2]]);
            cur.clear();
            if tris.len() > MAX_TRIS {
                return Err(crate::lang::t("Modell zu groß", "Model too large").into());
            }
        }
    }
    if tris.is_empty() { Err(t("STL ohne Dreiecke", "STL without triangles").into()) } else { Ok(tris) }
}

// ---------------------------------------------------------------------------
// 3MF: ZIP mit XML-Modellen; Objekte aus Netzen oder Komponenten (auch in anderen Dateien).

/// Affine Abbildung 3×4 (Zeilen m00 m01 m02 / m10 … / m30 m31 m32 wie in 3MF).
type Affine = [f32; 12];
const IDENTITY: Affine = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

fn parse_affine(s: &str) -> Affine {
    let v: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    v.try_into().unwrap_or(IDENTITY)
}

/// a dann b (3MF: Punkt als Zeilenvektor, p' = p · M).
fn then(a: &Affine, b: &Affine) -> Affine {
    let mut r = [0.0; 12];
    for row in 0..4 {
        for col in 0..3 {
            let mut s = if row == 3 { b[9 + col] } else { 0.0 };
            for k in 0..3 {
                s += a[row * 3 + k] * b[k * 3 + col];
            }
            r[row * 3 + col] = s;
        }
    }
    r
}

fn apply(m: &Affine, p: [f32; 3]) -> [f32; 3] {
    let c = |col: usize| p[0] * m[col] + p[1] * m[3 + col] + p[2] * m[6 + col] + m[9 + col];
    [c(0), c(1), c(2)]
}

enum Object {
    Mesh(Vec<Tri>),
    /// Komponenten: (Datei, Objekt-ID, Lage).
    Parts(Vec<(String, String, Affine)>),
}

#[derive(Default)]
struct ModelFile {
    objects: HashMap<String, Object>,
    /// Bauplatte: (Objekt-ID, Lage).
    build: Vec<(String, Affine)>,
}

fn parse_model(xml: &str, this: &str) -> Result<ModelFile, String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = ModelFile::default();
    let mut id = String::new();
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut tris: Vec<Tri> = Vec::new();
    let mut parts: Vec<(String, String, Affine)> = Vec::new();
    loop {
        let ev = r.read_event().map_err(|e| format!("3MF: {e}"))?;
        let (e, empty) = match &ev {
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            Event::End(e) if e.local_name().as_ref() == "object" => {
                let obj = if parts.is_empty() { Object::Mesh(std::mem::take(&mut tris)) } else { Object::Parts(std::mem::take(&mut parts)) };
                out.objects.insert(std::mem::take(&mut id), obj);
                verts.clear();
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let attr = |name: &str| e.attributes().flatten().find(|a| a.key.local_name().as_ref() == name).map(|a| a.value);
        let num = |name: &str| attr(name).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(0.0);
        match e.local_name().as_ref() {
            "object" => {
                id = attr("id").map(|v| v.into_owned()).unwrap_or_default();
                if empty {
                    out.objects.insert(std::mem::take(&mut id), Object::Mesh(Vec::new()));
                }
            }
            "vertex" => verts.push([num("x"), num("y"), num("z")]),
            "triangle" => {
                let ix = |n: &str| attr(n).and_then(|v| v.parse::<usize>().ok());
                if let (Some(a), Some(b), Some(c)) = (ix("v1"), ix("v2"), ix("v3")) {
                    if let (Some(&a), Some(&b), Some(&c)) = (verts.get(a), verts.get(b), verts.get(c)) {
                        tris.push([a, b, c]);
                    }
                }
            }
            "component" => {
                let file = attr("path").map(|p| p.trim_start_matches('/').to_string()).unwrap_or_else(|| this.to_string());
                let m = attr("transform").map(|t| parse_affine(&t)).unwrap_or(IDENTITY);
                parts.push((file, attr("objectid").map(|v| v.into_owned()).unwrap_or_default(), m));
            }
            "item" => {
                let m = attr("transform").map(|t| parse_affine(&t)).unwrap_or(IDENTITY);
                out.build.push((attr("objectid").map(|v| v.into_owned()).unwrap_or_default(), m));
            }
            _ => {}
        }
    }
    Ok(out)
}

fn load_3mf(path: &Path) -> Result<Vec<Tri>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| tr!("Kein lesbares 3MF: {e}", "Not a readable 3MF: {e}"))?;
    let mut files: HashMap<String, ModelFile> = HashMap::new();
    let mut root = None;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().map(|n| n.trim_start_matches('/').to_string()).unwrap_or_default();
        if !name.to_ascii_lowercase().ends_with(".model") {
            continue;
        }
        let mut xml = String::new();
        f.read_to_string(&mut xml).map_err(|e| format!("{name}: {e}"))?;
        let m = parse_model(&xml, &name)?;
        if !m.build.is_empty() && (root.is_none() || name.eq_ignore_ascii_case("3D/3dmodel.model")) {
            root = Some(name.clone());
        }
        files.insert(name, m);
    }
    let root = root.ok_or(t("3MF ohne Modell", "3MF without a model"))?;
    let mut out = Vec::new();
    for (obj, m) in &files[&root].build {
        collect(&files, &root, obj, m, &mut out, 0)?;
    }
    if out.is_empty() { Err(t("3MF ohne Dreiecke", "3MF without triangles").into()) } else { Ok(out) }
}

fn collect(files: &HashMap<String, ModelFile>, file: &str, obj: &str, m: &Affine, out: &mut Vec<Tri>, depth: u32) -> Result<(), String> {
    if depth > 16 {
        return Err(t("3MF: Komponenten zu tief verschachtelt", "3MF: components nested too deeply").into());
    }
    let Some(o) = files.get(file).and_then(|f| f.objects.get(obj)) else { return Ok(()) };
    match o {
        Object::Mesh(tris) => {
            if out.len() + tris.len() > MAX_TRIS {
                return Err(crate::lang::t("Modell zu groß", "Model too large").into());
            }
            out.extend(tris.iter().map(|t| [apply(m, t[0]), apply(m, t[1]), apply(m, t[2])]));
        }
        Object::Parts(parts) => {
            for (f, id, pm) in parts {
                collect(files, f, id, &then(pm, m), out, depth + 1)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------

/// Normalen berechnen und auf die Einheitskugel um den Ursprung normieren.
fn build(tris: Vec<Tri>) -> Result<Mesh, String> {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in tris.iter().flatten() {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let center = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let radius = (size[0] * size[0] + size[1] * size[1] + size[2] * size[2]).sqrt() / 2.0;
    if !radius.is_finite() || radius <= 0.0 {
        return Err(t("Modell ohne Ausdehnung", "Model without extent").into());
    }
    let mut verts = Vec::with_capacity(tris.len() * 18);
    for t in &tris {
        let (a, b, c) = (t[0], t[1], t[2]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let mut n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 {
            n = [n[0] / len, n[1] / len, n[2] / len];
        }
        for p in [a, b, c] {
            verts.extend((0..3).map(|k| (p[k] - center[k]) / radius));
            verts.extend(n);
        }
    }
    Ok(Mesh { triangles: tris.len(), verts, size })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binary_stl(tris: &[Tri]) -> Vec<u8> {
        let mut d = vec![0u8; 80];
        d.extend((tris.len() as u32).to_le_bytes());
        for t in tris {
            d.extend([0u8; 12]);
            for p in t {
                for c in p {
                    d.extend(c.to_le_bytes());
                }
            }
            d.extend([0u8; 2]);
        }
        d
    }

    const T: Tri = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 20.0, 0.0]];

    #[test]
    fn helper_output_roundtrip() {
        let mut b = Vec::new();
        for v in T.iter().flatten() {
            b.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(read_tris(&b).unwrap().triangles, 1);
        assert!(read_tris(&b[..35]).is_err() && read_tris(&[]).is_err());
        assert!(needs_helper(Path::new("a.STEP")) && !needs_helper(Path::new("a.stl")));
    }

    #[test]
    fn obj_quad_becomes_two_triangles() {
        let dir = std::env::temp_dir().join(format!("afv-obj-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("q.obj");
        std::fs::write(&p, "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n").unwrap();
        let m = load(&p);
        let _ = std::fs::remove_dir_all(&dir);
        let m = m.unwrap();
        assert_eq!(m.triangles, 2);
        // y oben in OBJ wird z oben: Die Fläche steht senkrecht, 1 breit und 1 hoch.
        assert_eq!(m.size, [1.0, 0.0, 1.0]);
    }

    #[test]
    fn stl_binary_and_ascii() {
        assert_eq!(parse_stl(&binary_stl(&[T, T])).unwrap().len(), 2);
        let ascii = "solid x\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   vertex 10 0 0\n   vertex 0 20 0\n  endloop\n endfacet\nendsolid x\n";
        assert_eq!(parse_stl(ascii.as_bytes()).unwrap(), vec![T]);
        assert!(parse_stl(b"murks").is_err());
    }

    #[test]
    fn normalized_with_normals() {
        let m = build(vec![T]).unwrap();
        assert_eq!(m.triangles, 1);
        assert_eq!(m.verts.len(), 18);
        assert_eq!(m.size, [10.0, 20.0, 0.0]);
        // Normale zeigt nach +z, alle Punkte in der Einheitskugel.
        assert_eq!(&m.verts[3..6], &[0.0, 0.0, 1.0]);
        assert!(m.verts.chunks(6).all(|v| v[0] * v[0] + v[1] * v[1] + v[2] * v[2] <= 1.0001));
    }

    #[test]
    fn model_with_components_and_transform() {
        let part = r#"<model><resources><object id="1"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object></resources></model>"#;
        let root = r#"<model xmlns:p="x"><resources><object id="5"><components><component p:path="/3D/Objects/teil.model" objectid="1" transform="1 0 0 0 1 0 0 0 1 5 0 0"/></components></object></resources><build><item objectid="5" transform="1 0 0 0 1 0 0 0 1 0 0 7"/></build></model>"#;
        let mut files = HashMap::new();
        files.insert("3D/3dmodel.model".to_string(), parse_model(root, "3D/3dmodel.model").unwrap());
        files.insert("3D/Objects/teil.model".to_string(), parse_model(part, "3D/Objects/teil.model").unwrap());
        let mut out = Vec::new();
        let (obj, m) = &files["3D/3dmodel.model"].build[0];
        collect(&files, "3D/3dmodel.model", obj, m, &mut out, 0).unwrap();
        // Komponente um x+5, Bauplatz um z+7 verschoben.
        assert_eq!(out, vec![[[5.0, 0.0, 7.0], [6.0, 0.0, 7.0], [5.0, 1.0, 7.0]]]);
    }
}
