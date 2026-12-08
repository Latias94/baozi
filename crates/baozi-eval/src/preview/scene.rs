use std::collections::BTreeSet;

use baozi_core::{
    AttributeDomain, CancellationToken, GeometryRoleFilter, ImageId, LogicalMesh, MeshInstance,
    MeshInstanceId, Primitive, Scene, Vec3,
};

use crate::deform::{InstancePose, Morphs, PlacedPrimitive, deform};
use crate::occurrence::{MeshPlacements, MeshSources, contact_owner};
use crate::{
    EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose, WidePose, check_cancelled, checkpoint,
};

use super::albedo::albedo_texture_binding;
use super::budget::candidate_triangles;
use super::part_id::LegendOrder;
use super::shaded::texture_bindings;
use super::{CoverageReport, PreviewError, PreviewMode, PreviewTextures};

impl PreviewTextures {
    /// Collects the albedo image IDs referenced by visible surface primitives in image-ID order.
    ///
    /// Uses sampled visibility when a pose is supplied and authored visibility otherwise.
    /// When there are no mesh instances, collects from unplaced meshes.
    pub fn required_image_ids(
        scene: &Scene,
        pose: Option<&ScenePose>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<BTreeSet<ImageId>, PreviewError> {
        check_cancelled(cancellation)?;
        if let Some(pose) = pose {
            pose.check_scene_match(scene)?;
        }
        let textures = Self::default();
        let input = SceneInput {
            scene,
            pose,
            textures: &textures,
            cancellation,
        };
        let mut images = BTreeSet::new();
        input.visit_meshes(|source| {
            if source.placement_count() == 0 {
                return Ok(());
            }
            for (index, primitive) in source.mesh.primitives.iter().enumerate() {
                checkpoint(cancellation, index)?;
                if let Some(texture) = primitive
                    .material
                    .and_then(|id| scene.material(id))
                    .and_then(albedo_texture_binding)
                    .and_then(|binding| scene.texture(binding.texture))
                    && !images.contains(&texture.image)
                    && candidate_triangles(primitive, cancellation)? > 0
                {
                    images.insert(texture.image);
                }
            }
            Ok(())
        })?;
        check_cancelled(cancellation)?;
        Ok(images)
    }

    /// Collects image IDs needed for the given preview mode, deduplicated and ordered by ID.
    ///
    /// Albedo preserves the base-color/diffuse-only order of [`Self::required_image_ids`].
    /// Shaded also collects metallic-roughness, normal, emissive, and occlusion maps for
    /// lit materials. Other modes do not require images. The caller supplies decoded pixels.
    pub fn required_image_ids_for_mode(
        scene: &Scene,
        pose: Option<&ScenePose>,
        mode: PreviewMode,
        cancellation: Option<&CancellationToken>,
    ) -> Result<BTreeSet<ImageId>, PreviewError> {
        if mode == PreviewMode::Albedo {
            return Self::required_image_ids(scene, pose, cancellation);
        }
        check_cancelled(cancellation)?;
        if let Some(pose) = pose {
            pose.check_scene_match(scene)?;
        }
        let mut images = BTreeSet::new();
        if mode != PreviewMode::Shaded {
            return Ok(images);
        }
        let textures = Self::default();
        let input = SceneInput {
            scene,
            pose,
            textures: &textures,
            cancellation,
        };
        input.visit_meshes(|source| {
            if source.placement_count() == 0 {
                return Ok(());
            }
            for (index, primitive) in source.mesh.primitives.iter().enumerate() {
                checkpoint(cancellation, index)?;
                if let Some(material) = primitive.material.and_then(|id| scene.material(id))
                    && candidate_triangles(primitive, cancellation)? != 0
                {
                    images.extend(
                        texture_bindings(material)
                            .into_iter()
                            .flatten()
                            .filter_map(|binding| scene.texture(binding.texture))
                            .map(|texture| texture.image),
                    );
                }
            }
            Ok(())
        })?;
        check_cancelled(cancellation)?;
        Ok(images)
    }
}

pub(super) struct SceneInput<'a> {
    pub(super) scene: &'a Scene,
    pub(super) pose: Option<&'a ScenePose>,
    pub(super) textures: &'a PreviewTextures,
    pub(super) cancellation: Option<&'a CancellationToken>,
}

#[derive(Clone, Copy)]
pub(super) struct MeshSource<'a> {
    pub(super) mesh: &'a LogicalMesh,
    pub(super) placements: MeshPlacements<'a>,
}

impl<'a> SceneInput<'a> {
    pub(super) fn visual_sources(&self) -> MeshSources<'a> {
        MeshSources::filtered(
            self.scene,
            self.pose,
            GeometryRoleFilter::VisualOnly,
            self.cancellation,
        )
    }

    pub(super) fn visit_meshes(
        &self,
        mut visit: impl FnMut(MeshSource<'a>) -> Result<(), PreviewError>,
    ) -> Result<[usize; 2], PreviewError> {
        self.visit_mesh_sources(false, |source, _| visit(source))
    }

    pub(super) fn visit_all_meshes(
        &self,
        visit: impl FnMut(MeshSource<'a>, bool) -> Result<(), PreviewError>,
    ) -> Result<[usize; 2], PreviewError> {
        self.visit_mesh_sources(true, visit)
    }

    fn visit_mesh_sources(
        &self,
        include_hidden: bool,
        mut visit: impl FnMut(MeshSource<'a>, bool) -> Result<(), PreviewError>,
    ) -> Result<[usize; 2], PreviewError> {
        let mut visible = 0;
        let mut hidden = 0;
        let sources = self.visual_sources();
        for placements in sources.selected() {
            let placements = placements?;
            let is_visible = sources.is_visible(placements)?;
            if placements.instance.is_some() {
                visible += usize::from(is_visible);
                hidden += usize::from(!is_visible);
            }
            if is_visible || include_hidden {
                let mesh = self
                    .scene
                    .mesh(placements.mesh)
                    .ok_or(EvalError::InvalidData(
                        "mesh instance references an unknown mesh",
                    ))?;
                visit(MeshSource { mesh, placements }, is_visible)?;
            }
        }
        Ok([visible, hidden])
    }

    fn sampled_pose(&self) -> Result<&'a ScenePose, EvalError> {
        self.pose
            .ok_or(EvalError::InvalidData("preview is missing a sampled pose"))
    }
}

impl<'a> MeshSource<'a> {
    pub(super) fn placement_count(self) -> usize {
        self.placements.count()
    }

    pub(super) fn is_unplaced(self) -> bool {
        self.placements.instance.is_none()
    }

    pub(super) fn morph_weights(self, input: &SceneInput<'a>) -> Result<&'a [f32], EvalError> {
        let Some((id, instance)) = self.placements.instance else {
            return Ok(&[]);
        };
        if let Some(pose) = input.pose {
            return pose.morph_weights(id).ok_or(EvalError::InvalidData(
                "preview pose is missing morph weights",
            ));
        }
        Ok(instance
            .morph_weights
            .as_deref()
            .unwrap_or(&self.mesh.default_morph_weights))
    }

    pub(super) fn primitives(
        self,
        placement: usize,
    ) -> impl Iterator<Item = PrimitivePlacement<'a>> {
        self.mesh
            .primitives
            .iter()
            .enumerate()
            .map(move |(index, primitive)| PrimitivePlacement {
                primitive,
                index,
                instance: self
                    .placements
                    .instance
                    .map(|(id, source)| (id, source, placement)),
            })
    }
}

pub(super) struct PrimitivePlacement<'a> {
    pub(super) primitive: &'a Primitive,
    pub(super) index: usize,
    instance: Option<(MeshInstanceId, &'a MeshInstance, usize)>,
}

impl<'scene> PrimitivePlacement<'scene> {
    pub(super) fn sampled_placement_with_wide_worlds<'a>(
        &self,
        input: &SceneInput<'a>,
        wide: Option<&'a WidePose<'_>>,
    ) -> Result<Option<(PlacedPrimitive<'a>, Morphs<'a>)>, EvalError>
    where
        'scene: 'a,
    {
        let Some((id, source, placement)) = self.instance else {
            return Ok(None);
        };
        let sampled = InstancePose::with_wide_worlds(
            input.scene,
            input.sampled_pose()?,
            id,
            source,
            input.cancellation,
            wide,
        )?;
        let local = source
            .instance_transforms
            .as_ref()
            .map(|locals| locals[placement]);
        Ok(Some((
            sampled.place(self.primitive, local)?,
            sampled.morphs(self.primitive)?,
        )))
    }

    pub(super) fn positions<'a>(
        &'a self,
        input: &SceneInput<'_>,
        evaluator: &SceneEvaluator,
        wide: Option<&WidePose<'_>>,
        scratch: &'a mut EvaluatedPrimitive,
    ) -> Result<impl Iterator<Item = [f64; 3]> + 'a, EvalError> {
        check_cancelled(input.cancellation)?;
        if let Some((id, _, placement)) = self.instance {
            if let Some(wide) = wide {
                wide.deform_primitive_at(id, placement, self.index, false, scratch)?;
            } else {
                evaluator.deform_positions_f64_at(
                    input.scene,
                    input.sampled_pose()?,
                    id,
                    placement,
                    self.index,
                    scratch,
                )?;
            }
            check_cancelled(input.cancellation)?;
        }
        Ok((0..self.primitive.positions.len()).map(move |vertex| self.position(scratch, vertex)))
    }

    pub(super) fn position(&self, scratch: &EvaluatedPrimitive, vertex: usize) -> [f64; 3] {
        if self.instance.is_some() {
            scratch.positions_f64()[vertex]
        } else {
            self.primitive.positions.get_f64(vertex)
        }
    }

    pub(super) fn is_face_reflected(&self, scratch: &EvaluatedPrimitive, face: usize) -> bool {
        self.instance.is_some() && scratch.is_face_reflected(face)
    }

    pub(super) fn normals<'a>(
        &'a self,
        input: &SceneInput<'_>,
        wide: Option<&WidePose<'_>>,
        scratch: &'a mut EvaluatedPrimitive,
    ) -> Result<Option<&'a [[f32; 3]]>, EvalError> {
        let primitive = self.primitive;
        let Some(normals) = self.authored_vertex_normals() else {
            return Ok(None);
        };
        let Some((placement, morphs)) = self.sampled_placement_with_wide_worlds(input, wide)?
        else {
            return Ok(Some(normals));
        };
        // Frame-only deformation avoids narrowing the world positions a second time.
        match deform(primitive, placement, morphs, (false, true), scratch) {
            Ok(()) => Ok(scratch.normals()),
            Err(error @ (EvalError::Cancelled | EvalError::Allocation)) => Err(error),
            Err(_) => Ok(None),
        }
    }

    fn authored_vertex_normals(&self) -> Option<&[[f32; 3]]> {
        self.primitive
            .normals
            .as_ref()
            .filter(|attribute| {
                attribute.domain == AttributeDomain::Vertex
                    && attribute.values.len() == self.primitive.positions.len()
            })
            .map(|normals| normals.values.as_slice())
    }

    pub(super) fn evaluate_section(
        &self,
        wide: &WidePose<'_>,
        sample_normals: bool,
        scratch: &mut EvaluatedPrimitive,
    ) -> Result<(), EvalError> {
        let Some((id, _, placement)) = self.instance else {
            return Ok(());
        };
        if sample_normals && self.authored_vertex_normals().is_some() {
            match wide.deform_primitive_at(id, placement, self.index, true, scratch) {
                Ok(()) => return Ok(()),
                Err(error @ (EvalError::Cancelled | EvalError::Allocation)) => return Err(error),
                // Keep the positions and use geometric normals if the frame is invalid.
                Err(_) => {}
            }
        }
        wide.deform_primitive_at(id, placement, self.index, false, scratch)
    }

    pub(super) fn section_normals<'a>(
        &'a self,
        scratch: &'a EvaluatedPrimitive,
    ) -> Option<&'a [[f32; 3]]> {
        if self.instance.is_some() {
            scratch.normals()
        } else {
            self.authored_vertex_normals()
        }
    }
}

type Bounds = ([f64; 3], [f64; 3]);

fn include(bounds: &mut Option<Bounds>, point: [f64; 3]) {
    let (min, max) = bounds.get_or_insert((point, point));
    for (axis, value) in point.into_iter().enumerate() {
        min[axis] = min[axis].min(value);
        max[axis] = max[axis].max(value);
    }
}

/// Bounds and normalization are kept wide until each vertex has been recentered.
pub(super) struct Recenter {
    pub(super) center: [f64; 3],
    pub(super) radius: f64,
    pub(super) min: Vec3,
    pub(super) max: Vec3,
}

impl Recenter {
    pub(super) fn measure(
        input: &SceneInput<'_>,
        evaluator: &SceneEvaluator,
        wide: Option<&WidePose<'_>>,
        scratch: &mut EvaluatedPrimitive,
        coverage: &mut CoverageReport,
        focus: &[bool],
        mut legend: Option<&mut LegendOrder>,
    ) -> Result<Self, PreviewError> {
        let (mut bounds, mut focused_bounds) = (None, None);
        let mut occurrence = 0;
        input.visit_meshes(|source| {
            for placement in 0..source.placement_count() {
                checkpoint(input.cancellation, placement)?;
                let focused = focus.get(occurrence) == Some(&true);
                let mut part_bounds = None;
                for primitive in source.primitives(placement) {
                    for (index, point) in primitive
                        .positions(input, evaluator, wide, scratch)?
                        .enumerate()
                    {
                        checkpoint(input.cancellation, index)?;
                        if !point.into_iter().all(f64::is_finite) {
                            return Err(EvalError::NonFinite("preview position").into());
                        }
                        include(&mut part_bounds, point);
                    }
                }
                if let Some((min, max)) = part_bounds {
                    include(&mut bounds, min);
                    include(&mut bounds, max);
                    if focused {
                        include(&mut focused_bounds, min);
                        include(&mut focused_bounds, max);
                    }
                }
                if let Some(legend) = &mut legend {
                    let owner = source.placements.instance.and_then(|(_, instance)| {
                        input.scene.node(contact_owner(input.scene, instance.node))
                    });
                    legend.consider(occurrence, owner, part_bounds);
                }
                occurrence += 1;
            }
            Ok(())
        })?;
        if let Some((min, max)) = bounds {
            coverage.bounds_min = Some(min);
            coverage.bounds_max = Some(max);
        }
        let framed = if !focus.is_empty() {
            Some(focused_bounds.ok_or_else(|| {
                PreviewError::InvalidConfig("focused occurrences have no vertices to frame".into())
            })?)
        } else {
            bounds
        };
        if let Some((min, max)) = framed {
            coverage.framed_bounds_min = Some(min);
            coverage.framed_bounds_max = Some(max);
        }
        let frame = Self::from_bounds(framed.unwrap_or(([0.0; 3], [0.0; 3])));
        coverage.recenter_offset_world = frame.center;
        Ok(frame)
    }

    fn from_bounds((min, max): Bounds) -> Self {
        let center = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
        let radius = (0..3)
            .map(|axis| (center[axis] - min[axis]).max(max[axis] - center[axis]))
            .fold(0.0, f64::max);
        let mut frame = Self {
            center,
            radius: if radius > 0.0 { radius } else { 1.0 },
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
        frame.min = frame.position(min);
        frame.max = frame.position(max);
        frame
    }

    pub(super) fn position(&self, point: [f64; 3]) -> Vec3 {
        Vec3::from_array(self.position_f64(point).map(|value| value as f32))
    }

    pub(super) fn position_f64(&self, point: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|axis| (point[axis] - self.center[axis]) / self.radius)
    }
}
