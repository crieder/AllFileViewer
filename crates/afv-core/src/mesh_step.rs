//! STEP (ISO 10303-21, AP203/AP214/AP242) über truck: Flächen der Bauteile in Dreiecke zerlegt,
//! Baugruppen mit ihren Lagen. truck kann bei fehlerhaften Dateien abstürzen; der Viewer ruft das
//! deshalb in einem eigenen Prozess auf (siehe `mesh::load_isolated`).

use truck_assembly::assy::*;
use truck_meshalgo::prelude::*;
use truck_stepio::r#in::{convert::*, *};

use crate::mesh::{Tri, MAX_TRIS};

pub fn load(path: &std::path::Path) -> Result<Vec<Tri>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let table = Table::from_step(&text).ok_or("STEP nicht lesbar")?;
    let mut tris = match table.step_assy() {
        Ok(assy) => from_assembly(&assy)?,
        Err(_) => Vec::new(),
    };
    // Ohne Produktstruktur (oder wenn sie nichts liefert): alle Schalen direkt, ohne Lage.
    if tris.is_empty() {
        for shell in table.shell.values() {
            let Ok(cs) = table.to_compressed_shell(shell) else { continue };
            add(&mut tris, &mesh(&cs), &Matrix4::identity())?;
        }
    }
    if tris.is_empty() {
        return Err("Die STEP-Datei enthält keine darstellbaren Körper".into());
    }
    Ok(tris)
}

/// Grob zerlegen, um die Größe zu kennen, dann mit 1/1000 der Diagonale als Toleranz.
fn mesh<S: RobustMeshableShape>(shell: &S) -> PolygonMesh
where
    S::MeshedShape: MeshedShape,
{
    let pre = shell.robust_triangulation(0.01).to_polygon();
    shell.robust_triangulation(pre.bounding_box().diameter() * 0.001).to_polygon()
}

fn add(tris: &mut Vec<Tri>, poly: &PolygonMesh, m: &Matrix4) -> Result<(), String> {
    let pos = poly.positions();
    for t in poly.faces().triangle_iter() {
        if tris.len() >= MAX_TRIS {
            return Err("Modell zu groß".into());
        }
        let q = |i: usize| {
            let v = m.transform_point(pos[t[i].pos]);
            [v.x as f32, v.y as f32, v.z as f32]
        };
        tris.push([q(0), q(1), q(2)]);
    }
    Ok(())
}

fn from_assembly(assy: &StepAssembly) -> Result<Vec<Tri>, String> {
    let node_map = |ProductEntity { shape, attrs }: &ProductEntity| {
        let shape = shape
            .iter()
            .filter_map(|shape| {
                let shells = match shape {
                    ProductShape::Solid(solid) => &solid.boundaries,
                    ProductShape::Shells(shells) => shells,
                    _ => return None,
                };
                let meshed: Vec<_> = shells.iter().map(mesh).collect();
                Some(meshed)
            })
            .collect::<Vec<_>>();
        NodeEntity { shape, attrs: attrs.clone() }
    };
    let edge_map = |EdgeEntity { matrix, .. }: &AssembleEntity| EdgeEntity { matrix: Matrix4::try_from(matrix).unwrap_or(Matrix4::identity()), attrs: () };
    let meshed = assy.par_map(node_map, edge_map);
    let mut tris: Vec<Tri> = Vec::new();
    for top in meshed.top_nodes() {
        for p in meshed.paths_iter(top.index()) {
            let m = p.matrix();
            for poly in p.terminal_node().shape().iter().flatten() {
                add(&mut tris, poly, &m)?;
            }
        }
    }
    Ok(tris)
}
