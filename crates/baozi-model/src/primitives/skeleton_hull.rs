use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::TagId;
use crate::mesh::PolyMesh;

mod cage;
mod frames;
mod junction;
mod rings;
mod tree;

use cage::{Cage, NODE_TAG_PREFIX, Tessellation, with_face_context};
use frames::{Frame, Layout};
use rings::Ring;
use tree::Tree;

pub(crate) const MIN_HULL_SEGMENTS: usize = 4;
pub(crate) const MAX_HULL_SEGMENTS: usize = 32;

pub(crate) const fn default_hull_segments() -> u32 {
    8
}

/// An authored joint of a branching [`super::make_skeleton_hull`] control cage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkeletonHullNode {
    /// Nonempty identifier, unique within this hull.
    pub id: String,
    /// Parent joint ID, or `None` for the sole root.
    pub parent: Option<String>,
    /// Joint coordinates in meters in recipe space.
    pub position: [f64; 3],
    /// Positive transverse elliptical semi-axes `[rx, ry]` in meters.
    pub radius: [f64; 2],
    /// Local roll in degrees about the transported tangent.
    #[serde(default)]
    pub roll_deg: f64,
}

/// Tip termination for a branching skeleton hull.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HullCapStyle {
    /// One convex polygon at each valence-one joint.
    #[default]
    Flat,
    /// One rounded band and a triangle fan extending by the smaller tip radius.
    Domed,
}

/// Builds a smooth polygonal control cage around a single metric joint tree.
///
/// Each bone contributes a quad strip. Branch junctions contribute the outward
/// facets of a convex hull with a disk removed at each port. The port and strip
/// boundaries share vertex IDs. The result is a single embedded, closed sphere
/// topology. Skeletons that cannot meet the port, inset, or surface checks are
/// rejected. Resource limits and interruption apply to construction and validation.
pub fn make_skeleton_hull(
    nodes: &[SkeletonHullNode],
    segments: u32,
    cap_style: HullCapStyle,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    control.check()?;
    let segments = check_segments(segments, ledger)?;
    let before_tree = ledger.usage().memory_bytes;
    let tree = Tree::new(nodes, ledger, control)?;
    let tree_bytes = ledger.usage().memory_bytes - before_tree;
    let plan = Plan::new(&tree, segments, cap_style, ledger, control)?;
    let (construction_scratch, validation_scratch) = plan.reserve(&tree, ledger, control)?;

    let samples: [_; MAX_HULL_SEGMENTS] = std::array::from_fn(|i| {
        let (sin, cos) = (TAU * i as f64 / segments as f64).sin_cos();
        [cos, sin]
    });
    let samples = &samples[..segments];
    let layout = Layout::new(&tree, samples, control)?;
    let mesh = Cage::build(&tree, &layout, &plan, samples, cap_style, control)?;
    drop(layout);
    ledger.release_memory(construction_scratch);

    let before_validation = ledger.usage().memory_bytes;
    let checked = mesh.validate_surface_mesh_with_scratch(ledger, control, validation_scratch);
    ledger.release_memory(validation_scratch + (ledger.usage().memory_bytes - before_validation));
    let (summary, shells) = checked.map_err(|error| {
        let mut error = with_face_context(error, &mesh);
        if error.kind == ModelErrorKind::NonManifoldInput
            && !error.message.starts_with("skeleton_hull")
        {
            error.message = format!(
                "skeleton_hull rooted at {:?}: {}",
                tree.id(tree.order[0]),
                error.message
            );
        }
        error
    })?;
    if shells != 1 || summary.vertex_count + summary.face_count != summary.edge_count + 2 {
        return Err(unembeddable(format!(
            "tree rooted at {:?} must enclose one genus-zero shell",
            tree.id(tree.order[0])
        )));
    }
    drop(tree);
    ledger.release_memory(tree_bytes);
    Ok(mesh)
}

pub(crate) fn check_skeleton_hull(
    nodes: &[SkeletonHullNode],
    segments: u32,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    check_segments(segments, ledger)?;
    let before = ledger.usage().memory_bytes;
    let result = Tree::new(nodes, ledger, control).map(drop);
    ledger.release_memory(ledger.usage().memory_bytes - before);
    result
}

fn check_segments(segments: u32, ledger: &ModelLedger) -> Result<usize, ModelError> {
    if !(MIN_HULL_SEGMENTS..=MAX_HULL_SEGMENTS).contains(&(segments as usize)) {
        return Err(invalid(format!(
            "segments must be in {MIN_HULL_SEGMENTS}..={MAX_HULL_SEGMENTS}"
        )));
    }
    ledger.check_segments(segments)?;
    Ok(segments as usize)
}

fn invalid(message: impl std::fmt::Display) -> ModelError {
    ModelError::new(
        ModelErrorKind::InvalidRecipe,
        format!("skeleton_hull {message}"),
    )
}

fn unembeddable(message: impl std::fmt::Display) -> ModelError {
    ModelError::new(
        ModelErrorKind::NonManifoldInput,
        format!("skeleton_hull {message}"),
    )
}

struct Plan {
    vertices: usize,
    faces: usize,
    corners: usize,
    quads: usize,
    max_corners: usize,
    max_junction_points: usize,
}

impl Plan {
    fn new(
        tree: &Tree<'_>,
        segments: usize,
        cap_style: HullCapStyle,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let count = tree.joints.len();
        ledger.charge_work(count)?;
        let mut rings = count;
        let mut leaves = 0;
        let mut junction_faces = 0usize;
        let mut max_junction_points = 0;
        for joint in &tree.joints {
            control.check()?;
            let valence = joint.valence();
            if valence == 1 {
                leaves += 1;
            } else if valence >= 3 {
                rings = sum(rings, valence - 1)?;
                // A triangulated convex sphere has 2V - 4 faces. Each opened
                // port removes exactly segments - 2 faces from that sphere.
                junction_faces = sum(junction_faces, product(valence, segments + 2)? - 4)?;
                let points = product(valence, segments)?;
                max_junction_points = max_junction_points.max(points);
                let horizon = product(points, 6)?;
                let factor = 12 + 6 * (horizon.ilog2() as usize + 1);
                // Worst case: a scan of all current faces and a sort of all
                // visible directed edges per point, plus port support and coverage.
                ledger.charge_work(product(product(points, points)?, factor)?)?;
            }
        }
        let domes = if cap_style == HullCapStyle::Domed {
            leaves
        } else {
            0
        };
        rings = sum(rings, domes)?;
        let strips = sum(count - 1, domes)?;
        let quads = product(strips, segments)?;
        let (tips, cap_corners, max_corners) = match cap_style {
            HullCapStyle::Flat => (leaves, product(leaves, segments)?, segments),
            HullCapStyle::Domed => (
                product(leaves, segments)?,
                product(leaves, 3 * segments)?,
                4,
            ),
        };
        ledger.charge_work(product(rings, 2 * segments * segments + 8 * segments)?)?;
        ledger.charge_work(product(strips, segments * (segments + 64))?)?;
        let corners = sum(
            sum(product(quads, 4)?, product(junction_faces, 3)?)?,
            cap_corners,
        )?;
        ledger.charge_work(product(corners, 12)?)?;
        Ok(Self {
            vertices: sum(product(rings, segments)?, domes)?,
            faces: sum(sum(quads, junction_faces)?, tips)?,
            corners,
            quads,
            max_corners,
            max_junction_points,
        })
    }

    fn reserve(
        &self,
        tree: &Tree<'_>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(usize, usize), ModelError> {
        crate::ops::charge_mesh(ledger, self.vertices, self.faces, self.corners)?;
        ledger.charge_buffer(3, 160)?;
        for joint in &tree.joints {
            control.check()?;
            ledger.charge_memory(sum(
                160,
                product(sum(NODE_TAG_PREFIX.len(), joint.node.id.len())?, 3)?,
            )?)?;
        }
        let before = ledger.usage().memory_bytes;
        ledger.charge_buffer(
            tree.joints.len(),
            size_of::<(Frame, Frame, [f64; 2], [Option<Ring>; 2], TagId)>(),
        )?;
        ledger.charge_buffer(self.quads, size_of::<Tessellation>())?;
        ledger.charge_buffer(
            self.max_junction_points,
            2 * size_of::<[usize; 3]>() + 6 * size_of::<[usize; 2]>(),
        )?;
        let construction = ledger.usage().memory_bytes - before;
        let triangles = self.corners - 2 * self.faces;
        let validation = PolyMesh::prepay_validation_scratch(
            ledger,
            self.vertices,
            triangles,
            self.max_corners,
            1,
        )?;
        Ok((construction, validation))
    }
}

fn sum(a: usize, b: usize) -> Result<usize, ModelError> {
    a.checked_add(b).ok_or_else(overflow)
}
