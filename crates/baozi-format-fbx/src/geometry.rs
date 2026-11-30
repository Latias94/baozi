use std::ops::Range;

use baozi_core::{Positions, Primitive, TopologyKind};
use baozi_import::{CancellationToken, DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::{check_cancelled, invalid, tree::FbxNode};

mod edges;
mod layers;
mod projection;

use layers::Layers;
use projection::{Output, Projection};

const UNMAPPED: u32 = u32::MAX;

pub(crate) struct Geometry<'a> {
    pub(crate) parts: Vec<Part>,
    // Includes authored control points unused by any retained polygon.
    pub(crate) control_point_count: usize,
    pub(crate) projection: Option<Prepared<'a>>,
}

pub(crate) struct Part {
    pub(crate) primitive: Primitive,
    // The default slot is zero. Explicitly unassigned faces have no slot.
    pub(crate) material_slot: Option<usize>,
    // Indexed in the same order as the part's positions.
    pub(crate) control_points: Vec<u32>,
}

pub(crate) fn mesh<'a>(
    geometry: &'a FbxNode<'_>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
    deferred: bool,
) -> Result<Geometry<'a>, ImportError> {
    let source = MeshSource::read(geometry, budget, context)?;
    let control_point_count = source.control_point_count();
    budget.count_geometry(0, source.polygon_vertices.len())?;

    let layers = Layers::read(geometry, &source, budget, context)?;
    let mut faces = budget.array(source.polygon_ends.len(), "FBX face assignments")?;
    let mut warned_material = false;
    for face in 0..source.polygon_ends.len() {
        checkpoint(face, context)?;
        let material_slot = layers.material_slot(face, &source, &mut warned_material, context)?;
        faces.push(Face {
            material_slot,
            kind: FaceKind::of(source.corners(face).len()),
            index: face,
        });
    }
    context.check_cancelled()?;
    faces.sort_unstable();
    context.check_cancelled()?;

    let mut count = usize::from(!faces.is_empty() || control_point_count != 0);
    for (index, pair) in faces.windows(2).enumerate() {
        checkpoint(index, context)?;
        count += usize::from(!pair[0].same_part(pair[1]));
    }
    let mut parts = budget.array(count, "FBX material parts")?;
    let output = if deferred {
        Output::Prepare(budget)
    } else {
        Output::Serial(budget)
    };
    if faces.is_empty() && control_point_count != 0 {
        parts.push(source.part(&[], &layers, &mut [], output, context)?);
    } else if !faces.is_empty() {
        let mut remap = budget.array(control_point_count, "FBX control-point remap")?;
        for point in 0..control_point_count {
            checkpoint(point, context)?;
            remap.push(UNMAPPED);
        }
        let mut start = 0;
        // Keep authored face order inside each part while compacting its local control points.
        for end in 1..=faces.len() {
            checkpoint(end, context)?;
            if faces
                .get(end)
                .is_none_or(|next| !next.same_part(faces[start]))
            {
                parts.push(source.part(
                    &faces[start..end],
                    &layers,
                    &mut remap,
                    output,
                    context,
                )?);
                start = end;
            }
        }
    }
    context.check_cancelled()?;
    Ok(Geometry {
        parts,
        control_point_count,
        projection: deferred.then_some(Prepared {
            source,
            layers,
            faces,
        }),
    })
}

pub(crate) struct Prepared<'a> {
    source: MeshSource,
    layers: Layers<'a>,
    faces: Vec<Face>,
}

impl Prepared<'_> {
    pub(crate) fn fill(
        &self,
        primitives: &mut [Primitive],
        control_points: &[Vec<u32>],
        token: &CancellationToken,
    ) -> Result<(), ImportError> {
        check_cancelled(token)?;
        let mut groups = self.faces.chunk_by(|left, right| left.same_part(*right));
        for (primitive, control_points) in primitives.iter_mut().zip(control_points) {
            let corner_count = primitive.corner_count();
            let Positions::F64(positions) = &mut primitive.positions else {
                unreachable!("FBX mesh projection uses f64 positions");
            };
            debug_assert!(positions.is_empty() && positions.capacity() >= control_points.len());
            for (row, &point) in control_points.iter().enumerate() {
                if row.is_multiple_of(1024) {
                    check_cancelled(token)?;
                }
                positions.push(self.source.position(point as usize));
            }
            let projection = Projection {
                source: &self.source,
                faces: groups.next().unwrap_or_default(),
                control_points,
                corner_count,
                edges: self.layers.edges.as_ref(),
                output: Output::Fill,
                token,
            };
            self.layers.project(&projection, primitive)?;
        }
        check_cancelled(token)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Face {
    material_slot: Option<usize>,
    kind: FaceKind,
    index: usize,
}

impl Face {
    fn same_part(self, other: Self) -> bool {
        self.material_slot == other.material_slot && self.kind == other.kind
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FaceKind {
    Surface,
    Line,
    Point,
}

impl FaceKind {
    fn of(corners: usize) -> Self {
        match corners {
            1 => Self::Point,
            2 => Self::Line,
            _ => Self::Surface,
        }
    }

    fn topology(self, polygons: bool) -> TopologyKind {
        match self {
            Self::Surface if polygons => TopologyKind::Polygons,
            Self::Surface => TopologyKind::Triangles,
            Self::Line => TopologyKind::Lines,
            Self::Point => TopologyKind::Points,
        }
    }
}

struct MeshSource {
    positions: Vec<f64>,
    polygon_vertices: Vec<i64>,
    polygon_ends: Vec<usize>,
}

impl MeshSource {
    fn read(
        geometry: &FbxNode<'_>,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        context.check_cancelled()?;
        let vertices = geometry.child("Vertices");
        let indices = geometry.child("PolygonVertexIndex");
        let coordinates = vertices.map_or(0, FbxNode::numeric_len);
        if !coordinates.is_multiple_of(3) {
            return Err(invalid("Vertices must contain XYZ triples"));
        }
        let control_points = coordinates / 3;
        ImportLimits::check_count(
            "vertices",
            control_points,
            context.limits().max_vertices.min(UNMAPPED as usize),
        )?;
        ImportLimits::check_count(
            "indices",
            indices.map_or(0, FbxNode::numeric_len),
            context.limits().max_indices,
        )?;
        let positions = vertices
            .map(|node| node.floats(budget, context))
            .transpose()?
            .unwrap_or_default();
        let polygon_vertices = indices
            .map(|node| node.integers(budget, context))
            .transpose()?
            .unwrap_or_default();

        let unterminated = polygon_vertices.last().is_some_and(|&index| index >= 0);
        let mut face_count = usize::from(unterminated);
        for (corner, &index) in polygon_vertices.iter().enumerate() {
            checkpoint(corner, context)?;
            if point_index(index) >= control_points as u64 {
                return Err(invalid(format_args!(
                    "PolygonVertexIndex corner {corner} references a control point outside Vertices"
                )));
            }
            face_count += usize::from(index < 0);
        }
        if unterminated {
            context.recover(
                "fbx.geometry.polygon",
                "PolygonVertexIndex is missing its final negative polygon terminator",
                None,
            )?;
        }

        let mut polygon_ends = budget.array(face_count, "FBX polygon ranges")?;
        for (corner, &index) in polygon_vertices.iter().enumerate() {
            checkpoint(corner, context)?;
            let end = corner + 1;
            if index < 0 || end == polygon_vertices.len() {
                polygon_ends.push(end);
            }
        }
        Ok(Self {
            positions,
            polygon_vertices,
            polygon_ends,
        })
    }

    fn control_point_count(&self) -> usize {
        self.positions.len() / 3
    }

    fn point(&self, corner: usize) -> u32 {
        point_index(self.polygon_vertices[corner]) as u32
    }

    fn position(&self, point: usize) -> [f64; 3] {
        let offset = point * 3;
        [
            self.positions[offset],
            self.positions[offset + 1],
            self.positions[offset + 2],
        ]
    }

    fn corners(&self, face: usize) -> Range<usize> {
        let start = if face == 0 {
            0
        } else {
            self.polygon_ends[face - 1]
        };
        start..self.polygon_ends[face]
    }

    fn part(
        &self,
        faces: &[Face],
        layers: &Layers<'_>,
        remap: &mut [u32],
        output: Output<'_>,
        context: &ImportContext<'_>,
    ) -> Result<Part, ImportError> {
        let budget = output
            .budget()
            .expect("part construction requires a decode budget");
        let kind = faces.first().map_or(FaceKind::Surface, |face| face.kind);
        let mut vertex_count = 0;
        let mut corner_count = 0;
        let mut polygons = false;
        for face in faces {
            let corners = self.corners(face.index);
            polygons |= corners.len() > 3;
            for corner in corners {
                checkpoint(corner_count, context)?;
                corner_count += 1;
                let slot = &mut remap[self.point(corner) as usize];
                if *slot == UNMAPPED {
                    *slot = vertex_count as u32;
                    vertex_count += 1;
                }
            }
        }
        if faces.is_empty() {
            vertex_count = self.control_point_count();
        }
        budget.count_geometry(vertex_count, 0)?;

        let mut positions = budget.array(vertex_count, "FBX part positions")?;
        let mut control_points = budget.array(vertex_count, "FBX part control points")?;
        let mut indices = budget.array(corner_count, "FBX part indices")?;
        let mut sizes = if polygons {
            Some(budget.array(faces.len(), "FBX part polygon sizes")?)
        } else {
            None
        };
        for face in faces {
            let corners = self.corners(face.index);
            if let Some(sizes) = &mut sizes {
                sizes.push(
                    u32::try_from(corners.len())
                        .map_err(|_| invalid("FBX polygon is too large"))?,
                );
            }
            for corner in corners {
                checkpoint(indices.len(), context)?;
                let point = self.point(corner);
                let vertex = remap[point as usize];
                if vertex as usize == control_points.len() {
                    if output.fills() {
                        positions.push(self.position(point as usize));
                    }
                    control_points.push(point);
                }
                indices.push(vertex);
            }
        }
        if faces.is_empty() {
            // An empty polygon stream leaves the control points available without drawing points.
            for point in 0..vertex_count {
                checkpoint(point, context)?;
                if output.fills() {
                    positions.push(self.position(point));
                }
                control_points.push(point as u32);
            }
        } else {
            for (index, &point) in control_points.iter().enumerate() {
                checkpoint(index, context)?;
                remap[point as usize] = UNMAPPED;
            }
        }

        let mut primitive = Primitive::new(kind.topology(polygons), Positions::F64(positions));
        primitive.indices = Some(indices);
        primitive.polygon_face_sizes = sizes;
        let projection = Projection {
            source: self,
            faces,
            control_points: &control_points,
            corner_count,
            edges: layers.edges.as_ref(),
            output,
            token: context.cancellation(),
        };
        layers.project(&projection, &mut primitive)?;
        Ok(Part {
            primitive,
            material_slot: faces.first().map_or(Some(0), |face| face.material_slot),
            control_points,
        })
    }
}

fn point_index(index: i64) -> u64 {
    if index < 0 {
        (!index) as u64
    } else {
        index as u64
    }
}

fn checkpoint(index: usize, context: &ImportContext<'_>) -> Result<(), ImportError> {
    if index.is_multiple_of(1024) {
        context.check_cancelled()?;
    }
    Ok(())
}
