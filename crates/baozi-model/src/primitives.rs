//! Analytical closed solids in right-handed, Y-up metric space.

mod extrusion;
mod loft;
mod revolution;
mod sections;
pub(crate) mod skeleton_hull;
mod sweep;

pub use extrusion::extrude_profile;
pub(crate) use extrusion::extrude_profile_with_budget;
pub(crate) use loft::loft_sample_count;
pub use loft::{LoftSection, make_loft};
pub(crate) use revolution::{
    capsule_profile, make_capsule_with_budget, make_cylinder_envelope, make_cylinder_with_budget,
    make_sphere_with_budget, make_torus_with_budget, revolve_profile_with_budget, ring_position,
};
pub use revolution::{make_capsule, make_cylinder, make_sphere, make_torus, revolve_profile};
pub use skeleton_hull::{HullCapStyle, SkeletonHullNode, make_skeleton_hull};
pub use sweep::make_sweep;

use crate::budget::overflow;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, PlanarUvBasis, TagInterner};
use crate::math::{Vec3D, cross, dot, normalize, sub};
use crate::mesh::{Corner, Face, PolyMesh, VertId};

const BEVEL_MARGIN: f64 = 1e-6;

/// Creates an axis-aligned box with full extents `size`, centered at the origin.
pub fn make_box(size: Vec3D) -> Result<PolyMesh, ModelError> {
    let half = box_half_extents(size)?;
    make_box_between(half.map(|extent| -extent), half)
}

pub(crate) fn make_box_between(min: Vec3D, max: Vec3D) -> Result<PolyMesh, ModelError> {
    if !(0..3).all(|axis| positive_finite(max[axis] - min[axis])) {
        return Err(invalid_primitive("box extents must be finite and positive"));
    }
    let mut mesh = MeshBuilder::new(8, 6);
    for corner in 0..8 {
        mesh.positions.push(std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        }));
    }
    for axis in 0..3 {
        for positive in [false, true] {
            let (corners, normal, tag) = box_face(axis, positive);
            mesh.oriented_planar(corners, normal, tag)?;
        }
    }
    mesh.finish()
}

/// Creates a centered box with six main faces, twelve bevel strips and eight corner triangles.
///
/// `chamfer` is the setback measured along each original face from its edge.
pub fn make_chamfered_box(size: Vec3D, chamfer: f64) -> Result<PolyMesh, ModelError> {
    let half = box_half_extents(size)?;
    let min_half = half.into_iter().fold(f64::INFINITY, f64::min);
    if !chamfer.is_finite() || chamfer <= 0.0 || chamfer >= min_half - BEVEL_MARGIN {
        return Err(invalid_bevel(
            "box chamfer must be positive and less than half the smallest extent minus 1e-6",
        ));
    }

    let inner = half.map(|extent| extent - chamfer);
    let mut mesh = MeshBuilder::new(24, 26);
    let vertex = |corner, full_axis| corner * 3 + full_axis;
    for corner in 0..8 {
        for (axis, extent) in half.into_iter().enumerate() {
            let mut extents = inner;
            extents[axis] = extent;
            mesh.positions.push(box_corner(extents, corner));
        }
    }
    for axis in 0..3 {
        for positive in [false, true] {
            let (corners, normal, tag) = box_face(axis, positive);
            mesh.oriented_planar(corners.map(|corner| vertex(corner, axis)), normal, tag)?;
        }
    }
    for edge_axis in 0..3 {
        let [axis_a, axis_b] = other_axes(edge_axis);
        for positive_a in [false, true] {
            for positive_b in [false, true] {
                let end_a =
                    (usize::from(positive_a) << axis_a) | (usize::from(positive_b) << axis_b);
                let end_b = end_a | (1 << edge_axis);
                let strip = [
                    vertex(end_a, axis_a),
                    vertex(end_b, axis_a),
                    vertex(end_b, axis_b),
                    vertex(end_a, axis_b),
                ];
                let mut normal = [0.0; 3];
                normal[axis_a] = if positive_a { 1.0 } else { -1.0 };
                normal[axis_b] = if positive_b { 1.0 } else { -1.0 };
                mesh.oriented_planar(strip, normal, "chamfer")?;
            }
        }
    }
    for corner in 0..8 {
        mesh.oriented_planar(
            [0, 1, 2].map(|axis| vertex(corner, axis)),
            box_corner([1.0; 3], corner),
            "corner",
        )?;
    }
    mesh.finish()
}

fn box_half_extents(size: Vec3D) -> Result<Vec3D, ModelError> {
    if !size.into_iter().all(positive_finite) {
        return Err(invalid_primitive("box extents must be finite and positive"));
    }
    Ok(size.map(|extent| extent * 0.5))
}

fn box_corner(extents: Vec3D, corner: usize) -> Vec3D {
    std::array::from_fn(|axis| {
        if corner & (1 << axis) == 0 {
            -extents[axis]
        } else {
            extents[axis]
        }
    })
}

fn other_axes(axis: usize) -> [usize; 2] {
    [(axis + 1) % 3, (axis + 2) % 3]
}

fn box_face(axis: usize, positive: bool) -> ([usize; 4], Vec3D, &'static str) {
    let [a, b] = other_axes(axis);
    let base = usize::from(positive) << axis;
    let corners = [
        base,
        base | (1 << a),
        base | (1 << a) | (1 << b),
        base | (1 << b),
    ];
    let mut normal = [0.0; 3];
    normal[axis] = if positive { 1.0 } else { -1.0 };
    let tag = match (axis, positive) {
        (1, true) => "cap_top",
        (1, false) => "cap_bottom",
        _ => "side",
    };
    (corners, normal, tag)
}

fn positive_finite(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn invalid_primitive(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

fn invalid_bevel(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidBevel, message)
}

fn cap_basis(y: f64, top: bool) -> PlanarUvBasis {
    PlanarUvBasis {
        origin: [0.0, y, 0.0],
        u_axis: [1.0, 0.0, 0.0],
        v_axis: [0.0, 0.0, if top { -1.0 } else { 1.0 }],
        texels_per_meter: 1.0,
    }
}

struct MeshBuilder {
    positions: Vec<Vec3D>,
    faces: Vec<Face>,
    tags: TagInterner,
}

impl MeshBuilder {
    fn new(vertices: usize, faces: usize) -> Self {
        Self {
            positions: Vec::with_capacity(vertices),
            faces: Vec::with_capacity(faces),
            tags: TagInterner::default(),
        }
    }

    fn oriented_planar<const N: usize>(
        &mut self,
        mut vertices: [usize; N],
        outward: Vec3D,
        tag: &str,
    ) -> Result<(), ModelError> {
        let origin = self.positions[vertices[0]];
        let first = sub(self.positions[vertices[1]], origin);
        let last = sub(self.positions[vertices[N - 1]], origin);
        if dot(cross(first, last), outward) < 0.0 {
            vertices.reverse();
        }
        self.planar(&vertices, tag)
    }

    fn planar(&mut self, vertices: &[usize], tag: &str) -> Result<(), ModelError> {
        let origin = self.positions[vertices[0]];
        let first = sub(self.positions[vertices[1]], origin);
        let last = sub(self.positions[vertices[vertices.len() - 1]], origin);
        let degenerate = || {
            ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "degenerate analytical face",
            )
        };
        let u_axis = normalize(first).ok_or_else(degenerate)?;
        let last = normalize(last).ok_or_else(degenerate)?;
        let normal = normalize(cross(u_axis, last)).ok_or_else(degenerate)?;
        let basis = PlanarUvBasis {
            origin,
            u_axis,
            v_axis: cross(normal, u_axis),
            texels_per_meter: 1.0,
        };
        self.projected(vertices.iter().copied(), basis, tag)
    }

    fn projected(
        &mut self,
        vertices: impl IntoIterator<Item = usize>,
        basis: PlanarUvBasis,
        tag: &str,
    ) -> Result<(), ModelError> {
        let corners = vertices
            .into_iter()
            .map(|vertex| corner(vertex, basis.project(self.positions[vertex])))
            .collect::<Result<_, _>>()?;
        self.face(corners, tag, 0, Some(basis));
        Ok(())
    }

    fn smooth(
        &mut self,
        vertices: impl IntoIterator<Item = (usize, [f32; 2])>,
    ) -> Result<(), ModelError> {
        let corners = vertices
            .into_iter()
            .map(|(vertex, uv)| corner(vertex, uv))
            .collect::<Result<_, _>>()?;
        self.face(corners, "side", 1, None);
        Ok(())
    }

    fn face(
        &mut self,
        corners: Vec<Corner>,
        tag: &str,
        smoothing_group: u32,
        uv_basis: Option<PlanarUvBasis>,
    ) {
        self.faces.push(Face {
            corners,
            meta: FaceMeta {
                smoothing_group,
                tags: vec![self.tags.intern(tag)],
                uv_basis,
                ..FaceMeta::default()
            },
        });
    }

    fn finish(self) -> Result<PolyMesh, ModelError> {
        let mesh = PolyMesh::new(self.positions, self.faces, self.tags)?;
        mesh.validate_closed_manifold()?;
        Ok(mesh)
    }
}

fn corner(vertex: usize, uv0: [f32; 2]) -> Result<Corner, ModelError> {
    if !uv0.into_iter().all(f32::is_finite) {
        return Err(ModelError::new(
            ModelErrorKind::PrecisionCollapse,
            "analytical UV is outside the finite f32 range",
        ));
    }
    Ok(Corner {
        vertex: VertId(u32::try_from(vertex).map_err(|_| overflow())?),
        uv0,
    })
}
