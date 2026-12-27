//! IFC (IFC2X3, IFC4, IFC4X3) über ifc-lite: alle Bauteile mit Geometrie, Öffnungen abgezogen.
//! Räume (IfcSpace) und Öffnungskörper selbst werden nicht gezeichnet.

use crate::lang::t;
use ifc_lite_core::{has_geometry_by_name, EntityDecoder, EntityScanner};
use ifc_lite_geometry::GeometryRouter;
use rustc_hash::FxHashMap;

use crate::mesh::{Tri, MAX_TRIS};

pub fn load(path: &std::path::Path) -> Result<Vec<Tri>, String> {
    let content = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut decoder = EntityDecoder::new(&content);
    // Öffnungen je Bauteil (IfcRelVoidsElement: 4 = Bauteil, 5 = Öffnung).
    let mut voids: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    let mut products = Vec::new();
    let mut scanner = EntityScanner::new(&content);
    while let Some((id, ty, start, end)) = scanner.next_entity() {
        if ty == "IFCRELVOIDSELEMENT" {
            if let Ok(e) = decoder.decode_at_with_id(id, start, end) {
                if let (Some(h), Some(o)) = (e.get_ref(4), e.get_ref(5)) {
                    voids.entry(h).or_default().push(o);
                }
            }
        } else if has_geometry_by_name(ty) && !matches!(ty, "IFCOPENINGELEMENT" | "IFCSPACE" | "IFCOPENINGSTANDARDCASE") {
            products.push((id, start, end));
        }
    }
    let router = GeometryRouter::with_units(&content, &mut decoder);
    let mut tris: Vec<Tri> = Vec::new();
    for (id, start, end) in products {
        let Ok(e) = decoder.decode_at_with_id(id, start, end) else { continue };
        let Ok(mesh) = router.process_element_with_voids(&e, &mut decoder, &voids) else { continue };
        let p = &mesh.positions;
        let at = |i: u32| -> Option<[f32; 3]> {
            let i = i as usize * 3;
            Some([*p.get(i)?, *p.get(i + 1)?, *p.get(i + 2)?])
        };
        for f in mesh.indices.chunks_exact(3) {
            if tris.len() >= MAX_TRIS {
                return Err(crate::lang::t("Modell zu groß", "Model too large").into());
            }
            if let (Some(a), Some(b), Some(c)) = (at(f[0]), at(f[1]), at(f[2])) {
                tris.push([a, b, c]);
            }
        }
    }
    if tris.is_empty() {
        return Err(t("Die IFC-Datei enthält keine darstellbaren Bauteile", "The IFC file contains no components that can be displayed").into());
    }
    Ok(tris)
}
