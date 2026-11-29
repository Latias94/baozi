use baozi_core::{FrontFaceWinding, Mat4, Primitive, Scene, SceneSpace, TopologyKind};
use earcut::Earcut;
use sha2::{Digest, Sha256};

use super::{
    space::SpaceMap,
    topology::fixed_face_corners,
    triangulate::{MAX_POLYGON_CORNERS, triangulate_face},
};
use crate::{PassContext, PostProcessError};

type Point = [i64; 3];

/// Computes a SHA-256 fingerprint of the scene's placed base geometry.
///
/// Positions use the glTF basis and meters. Unknown source conventions inherit the glTF
/// conventions. Each component is rounded to the nearest `position_step_meters` cell, with
/// ties rounded away from zero. The positive, finite grid step is part of the fingerprint.
///
/// The fingerprint preserves face orientation and placement multiplicity. It is independent
/// of storage order, indexing, attribute seams, primitive grouping, and baked versus instanced
/// placement, including reflection-corrected winding. It expands strips and fans and
/// triangulates polygon rings in canonical corner order without changing their tessellation
/// when the grid collapses an edge. Surfaces with different triangulations can have different
/// fingerprints.
/// Only referenced positions and connectivity contribute. Unplaced meshes contribute at
/// identity, and appearance, animation, skinning, and morphs are independent of the digest.
pub fn canonical_geometry_hash(
    scene: &Scene,
    position_step_meters: f64,
) -> Result<[u8; 32], PostProcessError> {
    if !position_step_meters.is_finite() || position_step_meters <= 0.0 {
        return Err(PostProcessError::invalid(
            "fingerprint grid step must be positive and finite",
        ));
    }
    scene.validate()?;
    let (space, _) = SpaceMap::new(scene.space, SceneSpace::GLTF)?;
    let reverse = scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise);
    let worlds = scene.compute_world_transforms();
    let mut geometry = CanonicalGeometry::default();
    for placement in scene.placements_with_unplaced(&worlds) {
        let reverse = reverse ^ (placement.transform.determinant3x3_f64() < 0.0);
        let frame = Frame {
            world: placement.transform,
            space: &space,
            step: position_step_meters,
        };
        for primitive in &scene[placement.mesh].primitives {
            geometry.append(primitive, &frame, reverse)?;
        }
    }
    Ok(geometry.digest(position_step_meters))
}

struct Frame<'a> {
    world: Mat4,
    space: &'a SpaceMap,
    step: f64,
}

impl Frame<'_> {
    fn point(&self, primitive: &Primitive, corner: usize) -> Result<Point, PostProcessError> {
        Ok(self.corner(primitive, corner)?.cell)
    }

    fn corner(&self, primitive: &Primitive, corner: usize) -> Result<Corner, PostProcessError> {
        let vertex = primitive.vertex_index(corner);
        let local = primitive.positions.get_f64(vertex);
        let world = self.space.point(self.world.transform_point3_f64(local));
        let cell = world.map(|value| (value / self.step).round());
        const END: f64 = 9_223_372_036_854_775_808.0;
        if cell.into_iter().any(|value| !(-END..END).contains(&value)) {
            return Err(PostProcessError::invalid(
                "fingerprint position exceeds the quantized grid",
            ));
        }
        Ok(Corner {
            cell: cell.map(|value| value as i64),
            world,
            local,
        })
    }
}

#[derive(Clone, Copy)]
struct Corner {
    cell: Point,
    world: [f64; 3],
    local: [f64; 3],
}

impl Corner {
    fn cmp(self, other: Self) -> std::cmp::Ordering {
        self.cell.cmp(&other.cell).then_with(|| {
            let [x, y, z] = std::array::from_fn(|i| self.world[i].total_cmp(&other.world[i]));
            x.then(y).then(z)
        })
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Element {
    Point(Point),
    Line([Point; 2]),
    Triangle([Point; 3]),
    Polygon(Vec<Point>),
}

impl Element {
    fn line(mut points: [Point; 2]) -> Self {
        points.sort_unstable();
        Self::Line(points)
    }

    fn triangle(mut points: [Point; 3], reverse: bool) -> Self {
        if reverse {
            points.swap(1, 2);
        }
        let [a, b, c] = points;
        Self::Triangle(points.min([b, c, a]).min([c, a, b]))
    }

    fn encode(&self, hasher: &mut Sha256) {
        let (kind, points): (u8, &[Point]) = match self {
            Self::Point(point) => (0, std::slice::from_ref(point)),
            Self::Line(points) => (1, points),
            Self::Triangle(points) => (2, points),
            Self::Polygon(points) => (3, points),
        };
        hasher.update([kind]);
        if kind == 3 {
            hasher.update((points.len() as u64).to_le_bytes());
        }
        for point in points {
            for lane in point {
                hasher.update(lane.to_le_bytes());
            }
        }
    }
}

#[derive(Default)]
struct CanonicalGeometry {
    elements: Vec<Element>,
    ring: Vec<Corner>,
    projection: Vec<[f64; 3]>,
    earcut: Earcut<f64>,
    triangles: Vec<usize>,
}

impl CanonicalGeometry {
    fn append(
        &mut self,
        primitive: &Primitive,
        frame: &Frame<'_>,
        reverse: bool,
    ) -> Result<(), PostProcessError> {
        let point = |corner| frame.point(primitive, corner);
        if let Some(sizes) = &primitive.polygon_face_sizes {
            let mut start = 0;
            for &size in sizes {
                let size = size as usize;
                if size > MAX_POLYGON_CORNERS {
                    return Err(PostProcessError::invalid(
                        "polygon exceeds earcut's vertex limit",
                    ));
                }
                let end = start + size;
                self.ring.clear();
                self.ring.try_reserve_exact(size)?;
                for corner in start..end {
                    self.ring.push(frame.corner(primitive, corner)?);
                }
                self.append_polygon(frame, reverse)?;
                start = end;
            }
            return Ok(());
        }
        let faces = primitive.face_count();
        self.elements.try_reserve(faces)?;
        for face in 0..faces {
            let [a, b, c] = fixed_face_corners(primitive, face)?;
            self.elements.push(match primitive.topology {
                TopologyKind::Points => Element::Point(point(a)?),
                TopologyKind::Lines | TopologyKind::LineStrip | TopologyKind::LineLoop => {
                    Element::line([point(a)?, point(b)?])
                }
                _ => Element::triangle([point(a)?, point(b)?, point(c)?], reverse),
            });
        }
        Ok(())
    }

    fn append_polygon(&mut self, frame: &Frame<'_>, reverse: bool) -> Result<(), PostProcessError> {
        if let &[a, b, c] = self.ring.as_slice() {
            self.elements.try_reserve(1)?;
            self.elements
                .push(Element::triangle([a.cell, b.cell, c.cell], reverse));
            return Ok(());
        }
        if reverse {
            self.ring.reverse();
        }
        let start = minimum_rotation(&self.ring);
        self.ring.rotate_left(start);
        self.projection.clear();
        self.projection.try_reserve_exact(self.ring.len())?;
        let origin = self.ring[0].local;
        self.projection.extend(self.ring.iter().map(|point| {
            let relative = std::array::from_fn(|i| point.local[i] - origin[i]);
            frame
                .space
                .point(frame.world.transform_vector3_f64(relative))
        }));
        if self
            .projection
            .iter()
            .flatten()
            .any(|value| !value.is_finite())
        {
            self.projection.clear();
            self.projection
                .extend(self.ring.iter().map(|point| point.world));
        }
        triangulate_face(
            &mut self.projection,
            &mut self.earcut,
            &mut self.triangles,
            &PassContext::default(),
        )?;
        if self.triangles.is_empty() {
            self.elements.try_reserve(1)?;
            let mut polygon = Vec::new();
            polygon.try_reserve_exact(self.ring.len())?;
            polygon.extend(self.ring.iter().map(|corner| corner.cell));
            self.elements.push(Element::Polygon(polygon));
        } else {
            let (triangles, _) = self.triangles.as_chunks::<3>();
            self.elements.try_reserve(triangles.len())?;
            for triangle in triangles {
                self.elements.push(Element::triangle(
                    triangle.map(|i| self.ring[i].cell),
                    false,
                ));
            }
        }
        Ok(())
    }

    fn digest(mut self, position_step_meters: f64) -> [u8; 32] {
        self.elements.sort_unstable();
        let mut hasher = Sha256::new();
        hasher.update(b"baozi:geometry:v1\0");
        hasher.update(position_step_meters.to_le_bytes());
        for element in &self.elements {
            element.encode(&mut hasher);
        }
        hasher.finalize().into()
    }
}

// Compare two possible starts at a time. A mismatched prefix rules out every start in that
// prefix on the greater side, including when quantization made several vertices coincident.
fn minimum_rotation(ring: &[Corner]) -> usize {
    use std::cmp::Ordering;

    let len = ring.len();
    let (mut left, mut right, mut matched) = (0, 1, 0);
    while left < len && right < len && matched < len {
        match ring[(left + matched) % len].cmp(ring[(right + matched) % len]) {
            Ordering::Equal => {
                matched += 1;
                continue;
            }
            Ordering::Greater => left = (left + matched + 1).max(right + 1),
            Ordering::Less => right = (right + matched + 1).max(left + 1),
        }
        matched = 0;
    }
    left.min(right)
}
