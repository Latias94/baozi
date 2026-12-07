use super::super::motion_swept::Trajectory;
use super::{ModelError, PolyMesh, UNSELECTED, VertId, Work, geometry::Regions, point, twin};

pub(super) struct Layout {
    pub labels: Vec<usize>,
    pub vertices: Vec<Trajectory>,
    pub corners: Vec<VertId>,
    pub successor: Vec<Option<usize>>,
}

impl Layout {
    pub(super) fn new(
        mesh: &PolyMesh,
        regions: Regions,
        count: usize,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let Regions {
            labels, motions, ..
        } = regions;
        let edges = mesh.half_edges();
        let owner = |i: usize| labels[edges[i].face.0 as usize];
        let around = |i| edges[twin(mesh, i)].next.0 as usize;
        let mut vertices = work.vec(count)?;
        let mut corners = work.vec(edges.len())?;
        let mut successor = work.vec(edges.len())?;
        successor.resize(edges.len(), None);
        for edge in edges {
            work.step(1)?;
            corners.push(edge.origin);
        }
        for (index, &start) in mesh.positions.iter().enumerate() {
            work.step(1)?;
            let vertex = VertId(index as u32);
            let end = start;
            vertices.push(Trajectory { start, end, vertex });
        }
        'vertices: for (index, first) in mesh.vertex_outgoing().iter().enumerate() {
            let first = first.expect("validated vertex fan").0 as usize;
            let start = mesh.positions[index];
            let mut previous = first;
            let first_sector = loop {
                work.step(1)?;
                let next = around(previous);
                if owner(previous) != owner(next) {
                    break next;
                }
                if next == first {
                    if let Some(motion) = motions.get(owner(first)) {
                        vertices[index].end = motion.end(start, None)?;
                    }
                    continue 'vertices;
                }
                previous = next;
            };
            // Split a pinched boundary into its contiguous sectors in the source fan.
            let mut current = first_sector;
            loop {
                let label = owner(current);
                let incoming = twin(mesh, previous);
                let vertex = VertId(vertices.len() as u32);
                loop {
                    work.step(1)?;
                    if label != UNSELECTED {
                        corners[current] = vertex;
                    }
                    previous = current;
                    current = around(current);
                    if current == first_sector || owner(current) != label {
                        break;
                    }
                }
                if label != UNSELECTED {
                    let boundary = [edges[incoming].origin, edges[previous].destination];
                    let end = motions[label].end(start, Some(boundary.map(|v| point(mesh, v))))?;
                    vertices.push(Trajectory { start, end, vertex });
                    successor[incoming] = Some(previous);
                }
                if current == first_sector {
                    break;
                }
            }
        }
        debug_assert_eq!(vertices.len(), count);
        Ok(Self {
            labels,
            vertices,
            corners,
            successor,
        })
    }
}
