//! Fluent Rust authoring for the canonical recipe graph.

use std::collections::BTreeMap;

use crate::LoftSection;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialDef;
use crate::ops::{DeformKind, ShellDirection};
use crate::profile::Profile2D;
use crate::recipe::{
    ALIGN_AXES_REQUIRED, AnimationTrackDef, ExternalCleanupStep, FaceFeatureOp, InstanceNode,
    NodeDef, PathSpec, Recipe, TrackValues, TransformDef, normalize_profile,
};
use crate::selector::{EdgeSelector, FaceSelector, SelectorAssertion};

mod procedural;
mod surface;

/// Builds a Recipe v1 while preserving authored placement and animation order.
/// Duplicate definitions and materials are reported by [`Self::build`].
#[derive(Debug, Default)]
pub struct RecipeBuilder {
    recipe: Recipe,
    error: Option<ModelError>,
}

impl RecipeBuilder {
    /// Starts an empty recipe.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the model's display name.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.recipe.name = Some(name.into());
        self
    }

    /// Registers a reusable modeling operation.
    pub fn define(mut self, name: impl Into<String>, node: NodeDef) -> Self {
        insert_named(&mut self.recipe.defs, &mut self.error, name.into(), node);
        self
    }

    /// Defines a box centered at its local origin.
    pub fn box_part(self, name: impl Into<String>, size: [f64; 3]) -> Self {
        self.define(name, NodeDef::Box { size })
    }

    /// Sweeps a 2D profile along a sampled or declarative path using rotation-minimizing frames.
    pub fn sweep(
        self,
        name: impl Into<String>,
        profile: Profile2D,
        path: impl Into<PathSpec>,
        scale_end: Option<f64>,
    ) -> Self {
        self.define(
            name,
            NodeDef::Sweep {
                profile,
                path: path.into(),
                scale_end,
                profile_scale_curve: None,
            },
        )
    }

    /// Sweeps a profile with piecewise-linear scale knots `[t, scale]` at normalized path lengths.
    pub fn sweep_with_scale_curve(
        self,
        name: impl Into<String>,
        profile: Profile2D,
        path: impl Into<PathSpec>,
        profile_scale_curve: Vec<[f64; 2]>,
    ) -> Self {
        self.define(
            name,
            NodeDef::Sweep {
                profile,
                path: path.into(),
                scale_end: None,
                profile_scale_curve: Some(profile_scale_curve),
            },
        )
    }

    /// Lofts an ordered list of placed 2D profiles into a closed solid.
    pub fn loft(
        self,
        name: impl Into<String>,
        sections: Vec<LoftSection>,
        closed: bool,
        resample_segments: Option<u32>,
    ) -> Self {
        self.define(
            name,
            NodeDef::Loft {
                sections,
                closed,
                resample_segments,
            },
        )
    }

    /// Offsets a solid into a closed or open-faced wall shell.
    pub fn shell(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        thickness: f64,
        direction: ShellDirection,
        open_faces: Option<FaceSelector>,
        assertion: SelectorAssertion,
    ) -> Self {
        self.define(
            name,
            NodeDef::Shell {
                source: source.into(),
                thickness,
                direction,
                open_faces,
                assertion,
            },
        )
    }

    /// Applies a bounded bend, twist, or taper to a polygon solid.
    pub fn deform(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        deform: DeformKind,
        segments: Option<u32>,
    ) -> Self {
        self.define(
            name,
            NodeDef::Deform {
                source: source.into(),
                deform,
                segments,
            },
        )
    }

    /// Bevels selected convex or concave logical edges on a closed polygon solid.
    ///
    /// `width` is the perpendicular setback on each incident face in meters.
    /// Use one segment for a flat chamfer or 2 to 64 for a circular-arc fillet.
    pub fn bevel_edges(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        selector: EdgeSelector,
        width: f64,
        segments: u32,
        assertion: SelectorAssertion,
    ) -> Self {
        self.define(
            name,
            NodeDef::BevelEdges {
                source: source.into(),
                selector,
                width,
                segments,
                assertion,
            },
        )
    }

    /// Defines a [`NodeDef::FaceFeature`] with the default workplane frame.
    pub fn face_feature(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        selector: FaceSelector,
        operation: FaceFeatureOp,
    ) -> Self {
        self.define(
            name,
            NodeDef::FaceFeature {
                source: source.into(),
                selector,
                up: None,
                origin: Default::default(),
                operation,
                assertion: SelectorAssertion::None,
                tag: None,
            },
        )
    }

    /// Registers a reusable material.
    pub fn material(mut self, name: impl Into<String>, material: MaterialDef) -> Self {
        insert_named(
            &mut self.recipe.materials,
            &mut self.error,
            name.into(),
            material,
        );
        self
    }

    /// Appends a root placement.
    pub fn root(mut self, root: InstanceNode) -> Self {
        self.recipe.roots.push(root);
        self
    }

    /// Appends an animation track.
    pub fn animation(mut self, track: AnimationTrackDef) -> Self {
        self.recipe.animations.push(track);
        self
    }

    /// Finishes the recipe and checks names, JSON nesting, material factors, and floats.
    /// Checks collision references. The compiler resolves geometry and other operations.
    pub fn build(self) -> Result<Recipe, ModelError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let recipe = self.recipe.normalized()?;
        crate::recipe::validate_collision_references(&recipe, None)?;
        Ok(recipe)
    }
}

fn insert_named<T>(
    map: &mut BTreeMap<String, T>,
    error: &mut Option<ModelError>,
    name: String,
    value: T,
) {
    match map.entry(name) {
        std::collections::btree_map::Entry::Occupied(entry) => {
            error.get_or_insert_with(|| {
                ModelError::new(ModelErrorKind::DuplicateName, "duplicate recipe name")
                    .at_node(entry.key())
            });
        }
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(value);
        }
    }
}

const JSON_DEPTH: usize = 256;

pub(crate) fn check_json_depth(depth: usize) -> Result<(), ModelError> {
    if depth < JSON_DEPTH {
        Ok(())
    } else {
        Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("recipe JSON nesting exceeds {JSON_DEPTH} levels"),
        ))
    }
}

pub(crate) fn check_recipe_depth(recipe: &Recipe) -> Result<(), ModelError> {
    fn placement(node: &InstanceNode) -> (usize, usize, &[InstanceNode]) {
        let local = node.skin.as_ref().map_or(3, |skin| match skin.weights {
            crate::rig::WeightStrategy::AxisGradient { .. } => 5,
            crate::rig::WeightStrategy::ByFaceTag { .. } => 4,
            _ => 3,
        });
        (local, 2, &node.children)
    }
    check_tree(&recipe.roots, 2, |node| Ok(placement(node)))?;
    for node in recipe.defs.values() {
        match node {
            NodeDef::Group { children } => check_tree(children, 4, |node| Ok(placement(node)))?,
            NodeDef::Shell {
                open_faces: Some(selector),
                ..
            }
            | NodeDef::PaintMaterial { selector, .. }
            | NodeDef::TagFaces { selector, .. }
            | NodeDef::InsetFaces { selector, .. }
            | NodeDef::FaceFeature { selector, .. }
            | NodeDef::ProjectDecal {
                face_selector: selector,
                ..
            }
            | NodeDef::ExtrudeFaces { selector, .. } => {
                check_tree(std::slice::from_ref(selector), 3, |selector| {
                    Ok(match selector {
                        FaceSelector::Not(inner) => (0, 1, std::slice::from_ref(inner.as_ref())),
                        FaceSelector::And(items) | FaceSelector::Or(items) => (1, 2, items),
                        FaceSelector::Facing { .. } | FaceSelector::InBox { .. } => (3, 0, &[]),
                        FaceSelector::AreaGt(_)
                        | FaceSelector::Tag(_)
                        | FaceSelector::Material(_)
                        | FaceSelector::FromPart(_) => (1, 0, &[]),
                        FaceSelector::All
                        | FaceSelector::Top
                        | FaceSelector::Bottom
                        | FaceSelector::Sides => (0, 0, &[]),
                    })
                })?;
            }
            NodeDef::BevelEdges { selector, .. } => {
                check_edge_depth(selector, 3, |_| Ok(()))?;
            }
            NodeDef::Subdivide { creases, .. } => {
                for rule in creases {
                    check_edge_depth(&rule.selector, 5, |_| Ok(()))?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn check_edge_depth(
    selector: &EdgeSelector,
    depth: usize,
    mut visit: impl FnMut(&EdgeSelector) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    check_tree(std::slice::from_ref(selector), depth, |selector| {
        visit(selector)?;
        Ok(match selector {
            EdgeSelector::Not(inner) => (0, 1, std::slice::from_ref(inner.as_ref())),
            EdgeSelector::And(items) | EdgeSelector::Or(items) => (1, 2, items),
            EdgeSelector::FaceTag { .. } | EdgeSelector::OnSeam { .. } => (2, 0, &[]),
            EdgeSelector::DihedralAngleGt(_) => (1, 0, &[]),
            EdgeSelector::All
            | EdgeSelector::Convex
            | EdgeSelector::Concave
            | EdgeSelector::BooleanSeam
            | EdgeSelector::Sharp
            | EdgeSelector::Vertical
            | EdgeSelector::Horizontal
            | EdgeSelector::TopRim
            | EdgeSelector::BottomRim => (0, 0, &[]),
        })
    })
}

// Inspect the deepest local JSON value and the offset to any recursive children.
fn check_tree<'a, T>(
    mut siblings: &'a [T],
    mut depth: usize,
    mut inspect: impl FnMut(&'a T) -> Result<(usize, usize, &'a [T]), ModelError>,
) -> Result<(), ModelError> {
    let mut pending = Vec::new();
    loop {
        if let Some((node, rest)) = siblings.split_first() {
            let (local, offset, children) = inspect(node)?;
            check_json_depth(depth + local)?;
            siblings = rest;
            if !children.is_empty() {
                if !rest.is_empty() {
                    pending.push((rest, depth));
                }
                siblings = children;
                depth += offset;
            }
        } else if let Some(next) = pending.pop() {
            (siblings, depth) = next;
        } else {
            return Ok(());
        }
    }
}

// Drop a rejected owned recipe without recursing through its placements or selectors.
pub(crate) fn discard_deep_recipe(recipe: Recipe) {
    fn drain<T>(mut pending: Vec<T>, mut visit: impl FnMut(T, &mut Vec<T>)) {
        while let Some(node) = pending.pop() {
            visit(node, &mut pending);
        }
    }

    let placement = |mut node: InstanceNode, pending: &mut Vec<_>| {
        pending.append(&mut node.children);
    };
    drain(recipe.roots, placement);
    for node in recipe.defs.into_values() {
        match node {
            NodeDef::Group { children } => drain(children, placement),
            NodeDef::Shell {
                open_faces: Some(selector),
                ..
            }
            | NodeDef::PaintMaterial { selector, .. }
            | NodeDef::TagFaces { selector, .. }
            | NodeDef::InsetFaces { selector, .. }
            | NodeDef::FaceFeature { selector, .. }
            | NodeDef::ProjectDecal {
                face_selector: selector,
                ..
            }
            | NodeDef::ExtrudeFaces { selector, .. } => {
                drain(vec![selector], |node, pending| match node {
                    FaceSelector::Not(inner) => pending.push(*inner),
                    FaceSelector::And(mut items) | FaceSelector::Or(mut items) => {
                        pending.append(&mut items)
                    }
                    _ => {}
                });
            }
            NodeDef::BevelEdges { selector, .. } => drain(vec![selector], drain_edge),
            NodeDef::Subdivide { creases, .. } => {
                for rule in creases {
                    drain(vec![rule.selector], drain_edge);
                }
            }
            _ => {}
        }
    }
}

fn drain_edge(node: EdgeSelector, pending: &mut Vec<EdgeSelector>) {
    match node {
        EdgeSelector::Not(inner) => pending.push(*inner),
        EdgeSelector::And(mut items) | EdgeSelector::Or(mut items) => pending.append(&mut items),
        _ => {}
    }
}

// Visit the typed numbers before serde_json can encode a non-finite Option as null.
pub(crate) fn normalize_numbers<'a, T: 'a + Copy + Into<f64> + From<f32>>(
    values: impl IntoIterator<Item = &'a mut T>,
) -> Result<(), ModelError> {
    for value in values {
        let n = (*value).into();
        if !n.is_finite() {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                "recipe floats must be finite",
            ));
        }
        if n == 0.0 {
            *value = T::from(0.0);
        }
    }
    Ok(())
}

pub(crate) fn normalize_fields(recipe: &mut Recipe) -> Result<(), ModelError> {
    for (name, material) in &mut recipe.materials {
        material
            .validate()
            .map_err(|error| error.at_material(name))?;
        normalize_numbers(
            material
                .base_color
                .iter_mut()
                .chain(&mut material.emissive)
                .chain([&mut material.metallic, &mut material.roughness]),
        )?;
    }
    for (name, node) in &mut recipe.defs {
        normalize_node(node).map_err(|error| error.at_definition(name))?;
    }
    normalize_placements(&mut recipe.roots)?;
    for track in &mut recipe.animations {
        normalize_numbers(&mut track.timestamps)?;
        match &mut track.values {
            TrackValues::Translation(values) | TrackValues::Scale(values) => {
                normalize_numbers(values.iter_mut().flatten())?
            }
            TrackValues::Rotation(values) => normalize_numbers(values.iter_mut().flatten())?,
            TrackValues::AxisAngleDeg { axis, angles_deg } => {
                normalize_numbers(axis.iter_mut().chain(angles_deg))?;
            }
            TrackValues::EulerDeg { values, .. } => normalize_numbers(values.iter_mut().flatten())?,
        }
    }
    procedural::normalize_assets(recipe)
}

fn normalize_transform(transform: &mut TransformDef) -> Result<(), ModelError> {
    normalize_numbers(
        transform
            .translate
            .iter_mut()
            .chain(&mut transform.rotate_deg)
            .chain(&mut transform.scale),
    )
}

fn normalize_placements(placements: &mut [InstanceNode]) -> Result<(), ModelError> {
    for placement in placements {
        normalize_transform(&mut placement.transform)?;
        if let Some(attach) = &mut placement.attach {
            normalize_numbers([attach.gap_mut()])?;
        }
        if let Some(skin) = &mut placement.skin {
            procedural::normalize_skin(skin)?;
        }
        if let Some(body) = placement.rigid_body {
            body.validate()?;
        }
        if let Some(joint) = &mut placement.joint {
            joint.normalize()?;
        }
        normalize_placements(&mut placement.children)?;
    }
    Ok(())
}

fn normalize_selector(selector: &mut FaceSelector) -> Result<(), ModelError> {
    match selector {
        FaceSelector::Facing { dir, angle_tol_deg } => {
            normalize_numbers(dir.iter_mut().chain([angle_tol_deg]))
        }
        FaceSelector::InBox { min, max } => normalize_numbers(min.iter_mut().chain(max)),
        FaceSelector::AreaGt(area) => normalize_numbers([area]),
        FaceSelector::And(selectors) | FaceSelector::Or(selectors) => {
            selectors.iter_mut().try_for_each(normalize_selector)
        }
        FaceSelector::Not(selector) => normalize_selector(selector),
        FaceSelector::All
        | FaceSelector::Top
        | FaceSelector::Bottom
        | FaceSelector::Sides
        | FaceSelector::FromPart(_)
        | FaceSelector::Tag(_)
        | FaceSelector::Material(_) => Ok(()),
    }
}

fn normalize_edge_selector(selector: &mut EdgeSelector) -> Result<(), ModelError> {
    match selector {
        EdgeSelector::DihedralAngleGt(angle) => normalize_numbers([angle]),
        EdgeSelector::And(selectors) | EdgeSelector::Or(selectors) => {
            selectors.iter_mut().try_for_each(normalize_edge_selector)
        }
        EdgeSelector::Not(inner) => normalize_edge_selector(inner),
        EdgeSelector::All
        | EdgeSelector::Convex
        | EdgeSelector::Concave
        | EdgeSelector::BooleanSeam
        | EdgeSelector::OnSeam { .. }
        | EdgeSelector::Sharp
        | EdgeSelector::Vertical
        | EdgeSelector::Horizontal
        | EdgeSelector::TopRim
        | EdgeSelector::BottomRim
        | EdgeSelector::FaceTag { .. } => Ok(()),
    }
}

fn normalize_node(node: &mut NodeDef) -> Result<(), ModelError> {
    match node {
        NodeDef::Box { size } => normalize_numbers(size),
        NodeDef::ChamferedBox { size, chamfer } => {
            normalize_numbers(size.iter_mut().chain([chamfer]))
        }
        NodeDef::Cylinder {
            radius_bottom,
            radius_top,
            height,
            ..
        } => normalize_numbers([radius_bottom, radius_top, height]),
        NodeDef::Cone { radius, height, .. } => normalize_numbers([radius, height]),
        NodeDef::Sphere { radius, .. } => normalize_numbers([radius]),
        NodeDef::Capsule {
            radius,
            cylinder_height,
            ..
        } => normalize_numbers([radius, cylinder_height]),
        NodeDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => normalize_numbers([major_radius, minor_radius]),
        NodeDef::Extrude {
            profile,
            height,
            top_chamfer,
            bottom_chamfer,
        } => {
            normalize_profile(profile)?;
            normalize_numbers(
                [height]
                    .into_iter()
                    .chain(top_chamfer)
                    .chain(bottom_chamfer),
            )
        }
        NodeDef::Sweep {
            profile,
            path,
            scale_end,
            profile_scale_curve,
        } => {
            normalize_profile(profile)?;
            path.normalize_floats()?;
            normalize_numbers(
                scale_end
                    .iter_mut()
                    .chain(profile_scale_curve.iter_mut().flatten().flatten()),
            )
        }
        NodeDef::Loft { sections, .. } => sections.iter_mut().try_for_each(|section| {
            normalize_profile(&mut section.profile)?;
            normalize_transform(&mut section.transform)
        }),
        NodeDef::Shell {
            thickness,
            open_faces,
            ..
        } => {
            normalize_numbers([thickness])?;
            if let Some(selector) = open_faces {
                normalize_selector(selector)?;
            }
            Ok(())
        }
        NodeDef::InsetFaces {
            selector,
            distance,
            depth,
            ..
        } => {
            normalize_numbers([distance, depth])?;
            normalize_selector(selector)
        }
        NodeDef::ExtrudeFaces {
            selector,
            distance,
            scale,
            ..
        } => {
            normalize_numbers([distance, scale])?;
            normalize_selector(selector)
        }
        NodeDef::FaceFeature {
            selector,
            up,
            operation,
            ..
        } => {
            normalize_selector(selector)?;
            normalize_numbers(up.iter_mut().flatten())?;
            operation.normalize_floats()
        }
        NodeDef::Deform { deform, .. } => match deform {
            DeformKind::Bend { angle_deg, .. } | DeformKind::Twist { angle_deg, .. } => {
                normalize_numbers([angle_deg])
            }
            DeformKind::Taper {
                scale_start,
                scale_end,
                ..
            } => normalize_numbers(scale_start.iter_mut().chain(scale_end)),
        },
        NodeDef::BevelEdges {
            selector, width, ..
        } => {
            normalize_numbers([width])?;
            normalize_edge_selector(selector)
        }
        NodeDef::Subdivide { creases, .. } => creases.iter_mut().try_for_each(|rule| {
            normalize_numbers([&mut rule.weight])?;
            normalize_edge_selector(&mut rule.selector)
        }),
        NodeDef::Revolve { points_rz, .. } => normalize_numbers(points_rz.iter_mut().flatten()),
        NodeDef::Transform { transform, .. } => normalize_transform(transform),
        NodeDef::Align { x, y, z, .. } => {
            let axes = [x, y, z];
            if axes.iter().all(|axis| axis.is_none()) {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    ALIGN_AXES_REQUIRED,
                ));
            }
            normalize_numbers(axes.into_iter().flatten().map(|axis| &mut axis.offset))
        }
        NodeDef::PaintMaterial { selector, .. } | NodeDef::TagFaces { selector, .. } => {
            normalize_selector(selector)
        }
        NodeDef::ArrayLinear { step, .. } => normalize_numbers(step),
        NodeDef::ArrayRadial {
            axis, angle_deg, ..
        } => normalize_numbers(axis.iter_mut().chain([angle_deg])),
        NodeDef::DefineSockets { sockets, .. } => sockets.iter_mut().try_for_each(|socket| {
            normalize_numbers(
                socket
                    .origin
                    .iter_mut()
                    .chain(&mut socket.up)
                    .chain(&mut socket.forward),
            )
        }),
        NodeDef::Group { children } => normalize_placements(children),
        NodeDef::PlaceOnTop { gap, .. } => normalize_numbers([gap]),
        NodeDef::ConditionExternal { steps, .. } => {
            steps.iter_mut().try_for_each(|step| match step {
                ExternalCleanupStep::Simplify {
                    target_ratio,
                    max_error,
                    ..
                } => normalize_numbers(target_ratio.iter_mut().chain(max_error)),
                ExternalCleanupStep::RecomputeNormals {
                    smooth_angle_deg, ..
                } => normalize_numbers(smooth_angle_deg),
                ExternalCleanupStep::RemoveDegenerates {}
                | ExternalCleanupStep::WeldVertices {}
                | ExternalCleanupStep::FixInfacingNormals {} => Ok(()),
            })
        }
        NodeDef::FitBounds {
            target_extent_m,
            fit_box_m,
            ..
        } => normalize_numbers(
            target_extent_m
                .iter_mut()
                .chain(fit_box_m.iter_mut().flatten()),
        ),
        NodeDef::CollisionProxy { kind, margin_m, .. } => {
            kind.validate()?;
            normalize_numbers([margin_m])
        }
        NodeDef::AutoUv {
            angle_threshold_deg,
            ..
        } => normalize_numbers([angle_threshold_deg]),
        NodeDef::BakeSurfaceMaps {
            edge_wear,
            cavity_ao,
            micro_roughness_noise,
            ..
        } => surface::normalize_bake(
            edge_wear.as_mut(),
            cavity_ao.as_mut(),
            micro_roughness_noise.as_mut(),
        ),
        NodeDef::ProjectDecal {
            face_selector,
            projection,
            pattern,
            ..
        } => {
            normalize_selector(face_selector)?;
            surface::normalize_projection(projection)?;
            surface::normalize_pattern(pattern)
        }
        NodeDef::Mirror { .. }
        | NodeDef::Boolean { .. }
        | NodeDef::AttachSocket { .. }
        | NodeDef::ExternalPart { .. }
        | NodeDef::ExternalSolid { .. } => Ok(()),
    }
}
