use super::{Layers, invalid};
use crate::budget::product;
use crate::csg::CsgControl;
use crate::math::{Vec3D, length, sub};
use crate::mesh::{FaceId, HalfEdgeId, PolyMesh};
use crate::ops::planar_face;
use crate::{ModelError, ModelLedger};

pub(super) struct Openings {
    pub(super) normals: Vec<Option<Vec3D>>,
    outgoing: Vec<Option<HalfEdgeId>>,
    pub(super) edges: usize,
}

impl Openings {
    pub(super) fn new(
        source: &PolyMesh,
        selection: &[FaceId],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        ledger.charge_buffer(source.faces.len(), size_of::<Option<Vec3D>>())?;
        let mut normals = vec![None; source.faces.len()];
        if selection.is_empty() {
            return Ok(Self {
                normals,
                outgoing: Vec::new(),
                edges: 0,
            });
        }
        for &id in selection {
            control.check()?;
            ledger.charge_work(product(2, source.faces[id.0 as usize].corners.len())?)?;
            let (normal, _) = planar_face(source, id, control)?
                .ok_or_else(|| invalid("shell openings require planar faces"))?;
            normals[id.0 as usize] = Some(normal);
        }
        require_retained_faces(source, &normals, ledger, control)?;
        let half_edges = source.half_edges();
        ledger.charge_buffer(
            source.positions.len(),
            size_of::<Option<HalfEdgeId>>() + size_of::<bool>(),
        )?;
        ledger.charge_work(half_edges.len())?;
        let mut outgoing = vec![None; source.positions.len()];
        let mut incoming = vec![false; source.positions.len()];
        let mut edges = 0;
        for (i, h) in half_edges.iter().enumerate() {
            control.check()?;
            let Some(normal) = normals[h.face.0 as usize] else {
                continue;
            };
            let opposite = half_edges[h.twin.expect("closed edge").0 as usize];
            if let Some(neighbor) = normals[opposite.face.0 as usize] {
                // The shared edge fixes the plane origin, so matching normals certify coplanarity.
                if length(sub(normal, neighbor)) > 1e-10 {
                    return Err(invalid("opening faces may only share coplanar edges"));
                }
                continue;
            }
            if outgoing[h.origin.0 as usize]
                .replace(HalfEdgeId(i as u32))
                .is_some()
                || std::mem::replace(&mut incoming[h.destination.0 as usize], true)
            {
                return Err(invalid("opening boundaries touch at a vertex"));
            }
            edges += 1;
        }
        for (out, enters) in outgoing.iter().zip(incoming) {
            control.check()?;
            if out.is_some() != enters {
                return Err(invalid("opening boundary must form a closed loop"));
            }
        }
        Ok(Self {
            normals,
            outgoing,
            edges,
        })
    }

    pub(super) fn arcs(
        &self,
        source: &PolyMesh,
        layers: &Layers,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<Option<f64>>, ModelError> {
        if self.edges == 0 {
            return Ok(Vec::new());
        }
        let edges = source.half_edges();
        ledger.charge_buffer(edges.len(), size_of::<Option<f64>>())?;
        ledger.charge_work(edges.len())?;
        ledger.charge_work(self.edges)?;
        let mut arcs = vec![None; edges.len()];
        for (index, h) in edges.iter().enumerate() {
            control.check()?;
            let start = HalfEdgeId(index as u32);
            if self.outgoing[h.origin.0 as usize] != Some(start) || arcs[index].is_some() {
                continue;
            }
            // Start each perimeter at its first source half-edge to keep the UV seam stable.
            let mut arc = 0.;
            let mut current = start;
            loop {
                control.check()?;
                let h = edges[current.0 as usize];
                arcs[current.0 as usize] = Some(arc);
                let [a, b] =
                    [h.origin, h.destination].map(|v| layers.point(layers.vertex(v, false)));
                arc += length(sub(b, a));
                current = self.outgoing[h.destination.0 as usize].expect("closed rim loop");
                if current == start {
                    break;
                }
            }
        }
        Ok(arcs)
    }
}

fn require_retained_faces(
    source: &PolyMesh,
    removed: &[Option<Vec3D>],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let edges = source.half_edges();
    ledger.charge_buffer(removed.len(), size_of::<bool>() + size_of::<FaceId>())?;
    ledger.charge_work(edges.len())?;
    ledger.charge_work(product(
        removed.len(),
        1 + edges.len().checked_ilog2().unwrap_or(0) as usize,
    )?)?;
    let mut seen = vec![false; removed.len()];
    let mut stack = Vec::with_capacity(removed.len());
    for i in 0..removed.len() {
        control.check()?;
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let mut retained = false;
        stack.push(FaceId(i as u32));
        while let Some(id) = stack.pop() {
            control.check()?;
            retained |= removed[id.0 as usize].is_none();
            let start = edges.partition_point(|h| h.face < id);
            for h in &edges[start..start + source.faces[id.0 as usize].corners.len()] {
                control.check()?;
                let neighbor = edges[h.twin.expect("closed edge").0 as usize].face;
                if !std::mem::replace(&mut seen[neighbor.0 as usize], true) {
                    stack.push(neighbor);
                }
            }
        }
        if !retained {
            return Err(invalid("shell cannot remove all faces of a component"));
        }
    }
    Ok(())
}
