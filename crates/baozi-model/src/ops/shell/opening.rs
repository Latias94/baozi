use super::{Layers, invalid};
use crate::budget::product;
use crate::csg::CsgControl;
use crate::math::{Vec3D, dot, length, sub};
use crate::mesh::{FaceId, HalfEdgeId, PolyMesh};
use crate::ops::planar_face;
use crate::{ModelError, ModelLedger};

const PLANE_EPS: f64 = 1e-10;

pub(super) struct Openings {
    normals: Vec<Option<Vec3D>>,
    outgoing: Vec<Option<HalfEdgeId>>,
    pub(super) edges: usize,
}

impl Openings {
    pub(super) fn normal(&self, index: usize) -> Option<Vec3D> {
        self.normals.get(index).copied().flatten()
    }

    pub(super) fn new(
        source: &PolyMesh,
        selection: &[FaceId],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        if selection.is_empty() {
            return Ok(Self {
                normals: Vec::new(),
                outgoing: Vec::new(),
                edges: 0,
            });
        }
        ledger.charge_buffer(source.faces.len(), size_of::<Option<Vec3D>>())?;
        let mut normals = vec![None; source.faces.len()];
        for &id in selection {
            control.check()?;
            ledger.charge_work(product(2, source.faces[id.0 as usize].corners.len())?)?;
            let (normal, _) = planar_face(source, id, control)?
                .ok_or_else(|| invalid("shell openings require planar faces"))?;
            normals[id.0 as usize] = Some(normal);
        }
        require_retained_faces(source, &normals, ledger, control)?;
        fix_planes(source, selection, &mut normals, ledger, control)?;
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
            if normals[h.face.0 as usize].is_none() {
                continue;
            }
            let opposite = half_edges[h.twin.expect("closed edge").0 as usize];
            if normals[opposite.face.0 as usize].is_some() {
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

fn fix_planes(
    source: &PolyMesh,
    selection: &[FaceId],
    normals: &mut [Option<Vec3D>],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let edges = source.half_edges();
    ledger.charge_buffer(normals.len(), size_of::<bool>())?;
    ledger.charge_buffer(selection.len(), size_of::<FaceId>())?;
    ledger.charge_work(product(selection.len(), 2 + edges.len().ilog2() as usize)?)?;
    let mut seen = vec![false; normals.len()];
    let mut stack = Vec::with_capacity(selection.len());
    let non_coplanar = || invalid("connected shell opening faces must be coplanar");
    for &seed in selection {
        control.check()?;
        let i = seed.0 as usize;
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let normal = normals[i].expect("selected opening");
        let origin = source.positions[source.faces[i].corners[0].vertex.0 as usize];
        stack.push(seed);
        while let Some(id) = stack.pop() {
            control.check()?;
            let i = id.0 as usize;
            let face = &source.faces[i];
            let start = edges.partition_point(|h| h.face < id);
            ledger.charge_work(face.corners.len())?;
            for h in &edges[start..start + face.corners.len()] {
                control.check()?;
                let delta = sub(source.positions[h.origin.0 as usize], origin);
                if dot(delta, normal).abs() > length(delta) * PLANE_EPS {
                    return Err(non_coplanar());
                }
                let neighbor = edges[h.twin.expect("closed edge").0 as usize].face;
                let j = neighbor.0 as usize;
                if let Some(other) = normals[j]
                    && !std::mem::replace(&mut seen[j], true)
                {
                    if length(sub(other, normal)) > PLANE_EPS {
                        return Err(non_coplanar());
                    }
                    normals[j] = Some(normal);
                    stack.push(neighbor);
                }
            }
        }
    }
    Ok(())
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
