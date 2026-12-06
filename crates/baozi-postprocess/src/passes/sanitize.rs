use std::collections::HashSet;

use baozi_core::{
    AttributeDomain, CustomAttributeData, MeshInstance, MorphDelta, Primitive, Scene, TangentBasis,
    TexcoordValues, TopologyKind,
};

use super::normals::{FALLBACK_NORMAL, unit};
use super::tangents::fallback_tangent;
use super::topology::{
    CHECK_INTERVAL, checked_vertex, checkpoint, collinear, face_width, finite_position,
    fixed_face_corners, list_topology, output_corner_count, replace_faces, validate_topology,
};
use super::vertex_map::Rows;
use crate::{PassContext, PostProcessDiagnosticSubject, PostProcessError, PostProcessPass};

/// Direct mutation counts from degenerate face removal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RemoveDegeneratesStats {
    /// Removed faces of any supported topology, including line segments and polygons.
    pub faces_removed: usize,
    /// Removed triangles from triangle lists, strips, and fans.
    pub triangles_removed: usize,
    /// Primitives that lost all of their faces during this run.
    pub primitives_emptied: usize,
    /// Empty primitives removed from their mesh when removal was requested.
    pub empty_primitives_removed: usize,
}

/// Removes faces with repeated vertex indices or zero geometric length or area.
/// Primitives with position morphs or skin influences, and meshes used by any skinned
/// instance, are checked only for repeated indices because their positions can deform.
#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveDegenerates;

impl PostProcessPass for RemoveDegenerates {
    fn name(&self) -> &'static str {
        "remove_degenerates"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

impl RemoveDegenerates {
    /// Removes degenerate faces and reports edits, retaining each primitive's position rows.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<RemoveDegeneratesStats, PostProcessError> {
        self.remove(scene, ctx, false)
    }

    /// Removes degenerate faces and drops primitives with no remaining corners.
    ///
    /// Mesh IDs are preserved. Primitive indices can shift after an empty primitive is removed.
    /// Use [`crate::GenerateBounds::referenced_only`] to refresh the remaining primitive bounds.
    pub fn run_and_drop_empty_primitives(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<RemoveDegeneratesStats, PostProcessError> {
        self.remove(scene, ctx, true)
    }

    fn remove(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
        drop_empty: bool,
    ) -> Result<RemoveDegeneratesStats, PostProcessError> {
        ctx.check_cancelled()?;
        let mut stats = RemoveDegeneratesStats::default();
        let skinned_meshes = skinned_meshes(&scene.mesh_instances, ctx)?;
        for (mesh, data) in scene.meshes.iter_mut().enumerate() {
            ctx.check_cancelled()?;
            let skinned = skinned_meshes.contains(&mesh);
            for (primitive, p) in data.primitives.iter_mut().enumerate() {
                let triangles = list_topology(p.topology) == TopologyKind::Triangles;
                let removed = remove_degenerate_faces(p, skinned, ctx)?;
                stats.faces_removed += removed;
                if triangles {
                    stats.triangles_removed += removed;
                }
                if removed != 0 {
                    stats.primitives_emptied += usize::from(p.corner_count() == 0);
                    ctx.warn_with_subject(
                        self.name(),
                        self.name(),
                        PostProcessDiagnosticSubject::Primitive { mesh, primitive },
                        format!(
                            "mesh {mesh}, primitive {primitive}: removed {removed} degenerate faces"
                        ),
                    );
                }
            }
            if drop_empty {
                ctx.check_cancelled()?;
                let mut next_index = 0;
                data.primitives.retain(|p| {
                    let primitive = next_index;
                    next_index += 1;
                    if p.corner_count() != 0 {
                        return true;
                    }
                    stats.empty_primitives_removed += 1;
                    ctx.warn_with_subject(
                        self.name(),
                        "remove_degenerates.empty_primitive",
                        PostProcessDiagnosticSubject::Primitive { mesh, primitive },
                        "removed a primitive with no remaining corners",
                    );
                    false
                });
            }
        }
        ctx.check_cancelled()?;
        Ok(stats)
    }
}

/// Direct mutation counts from sanitizing optional geometry data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SanitizeInvalidDataStats {
    /// Primitives with repaired attributes or cleared invalid bounds, counted once each.
    pub primitives_sanitized: usize,
}

/// Cleans invalid optional geometry data and rejects invalid vertex references or positions.
#[derive(Debug, Clone, Copy, Default)]
pub struct SanitizeInvalidData;

impl PostProcessPass for SanitizeInvalidData {
    fn name(&self) -> &'static str {
        "sanitize_invalid_data"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

impl SanitizeInvalidData {
    /// Sanitizes optional data and returns the number of primitives edited.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<SanitizeInvalidDataStats, PostProcessError> {
        ctx.check_cancelled()?;
        let mut stats = SanitizeInvalidDataStats::default();
        for (mesh, data) in scene.meshes.iter_mut().enumerate() {
            ctx.check_cancelled()?;
            for (primitive, p) in data.primitives.iter_mut().enumerate() {
                validate_geometry(p, ctx)?;
                let subject = PostProcessDiagnosticSubject::Primitive { mesh, primitive };
                let attributes_changed = sanitize_attributes(p, ctx)?;
                if attributes_changed {
                    ctx.warn_with_subject(
                        self.name(),
                        self.name(),
                        subject,
                        format!("mesh {mesh}, primitive {primitive}: cleaned invalid geometry attributes"),
                    );
                }
                let bounds_changed = p
                    .bounds
                    .is_some_and(|bounds| p.positions.is_empty() || !bounds.is_valid());
                if bounds_changed {
                    p.bounds = None;
                    ctx.warn_with_subject(
                        self.name(),
                        self.name(),
                        subject,
                        format!("mesh {mesh}, primitive {primitive}: cleared invalid bounds"),
                    );
                }
                stats.primitives_sanitized += usize::from(attributes_changed || bounds_changed);
            }
        }
        ctx.check_cancelled()?;
        Ok(stats)
    }
}

pub(super) fn skinned_meshes(
    instances: &[MeshInstance],
    ctx: &PassContext<'_>,
) -> Result<HashSet<usize>, PostProcessError> {
    let mut meshes = HashSet::new();
    for (index, instance) in instances.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if instance.skin.is_some() && !meshes.contains(&instance.mesh.index()) {
            meshes.try_reserve(1)?;
            meshes.insert(instance.mesh.index());
        }
    }
    Ok(meshes)
}

pub(super) fn deformation_protects_positions(p: &Primitive, skinned: bool) -> bool {
    skinned
        || p.influences.is_some()
        || p.morph_deltas
            .iter()
            .any(|target| target.positions.is_some())
}

fn validate_geometry(p: &Primitive, ctx: &PassContext<'_>) -> Result<(), PostProcessError> {
    ctx.check_cancelled()?;
    validate_topology(p, Some(ctx))?;
    if let Some(indices) = &p.indices {
        for corner in 0..indices.len() {
            checkpoint(Some(ctx), corner)?;
            checked_vertex(p, corner)?;
        }
    }
    for vertex in 0..p.positions.len() {
        checkpoint(Some(ctx), vertex)?;
        finite_position(p, vertex)?;
    }
    Ok(())
}

fn remove_degenerate_faces(
    p: &mut Primitive,
    skinned: bool,
    ctx: &PassContext<'_>,
) -> Result<usize, PostProcessError> {
    validate_geometry(p, ctx)?;
    if p.topology == TopologyKind::Points {
        return Ok(0);
    }

    let check_positions = !deformation_protects_positions(p, skinned);
    let mut seen = HashSet::new();
    let mut rejected = Vec::new();
    let mut offset = 0;
    let mut removed_polygon_corners = 0;
    for face in 0..p.face_count() {
        checkpoint(Some(ctx), face)?;
        let (width, corners) = face_corners(p, face, &mut offset)?;
        if is_degenerate(p, width, corners, check_positions, &mut seen, ctx)? {
            rejected.try_reserve(1)?;
            rejected.push(face);
            if p.topology == TopologyKind::Polygons {
                removed_polygon_corners += width;
            }
        }
    }
    let removed = rejected.len();
    if removed == 0 {
        return Ok(0);
    }

    let topology = list_topology(p.topology);
    let kept = p.face_count() - removed;
    let mut faces = Vec::new();
    faces.try_reserve_exact(kept)?;
    let mut corners = Vec::new();
    let mut sizes = p.polygon_face_sizes.as_ref().map(|_| Vec::new());
    if let Some(sizes) = &mut sizes {
        sizes.try_reserve_exact(kept)?;
        corners.try_reserve_exact(p.corner_count() - removed_polygon_corners)?;
    } else {
        corners.try_reserve_exact(output_corner_count(kept, face_width(topology))?)?;
    }
    let mut rejected = rejected.into_iter().peekable();
    let mut offset = 0;
    for face in 0..p.face_count() {
        checkpoint(Some(ctx), face)?;
        let (width, input) = face_corners(p, face, &mut offset)?;
        if rejected.next_if_eq(&face).is_some() {
            continue;
        }
        faces.push(face);
        for (i, corner) in input.enumerate() {
            checkpoint(Some(ctx), i)?;
            corners.push(corner);
        }
        if let Some(sizes) = &mut sizes {
            sizes.push(width as u32);
        }
    }
    replace_faces(
        p,
        topology,
        sizes,
        &corners,
        Rows::Mapped(&faces),
        Some(ctx),
    )?;
    Ok(removed)
}

fn face_corners(
    p: &Primitive,
    face: usize,
    offset: &mut usize,
) -> Result<(usize, impl Iterator<Item = usize> + use<>), PostProcessError> {
    Ok(if let Some(sizes) = &p.polygon_face_sizes {
        let width = sizes[face] as usize;
        let start = *offset;
        *offset += width;
        (width, (start..*offset).chain([0; 3].into_iter().take(0)))
    } else {
        let width = face_width(p.topology);
        let fixed = fixed_face_corners(p, face)?;
        (width, (0..0).chain(fixed.into_iter().take(width)))
    })
}

fn is_degenerate(
    p: &Primitive,
    width: usize,
    corners: impl Iterator<Item = usize>,
    check_positions: bool,
    seen: &mut HashSet<usize>,
    ctx: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    let mut vertices = corners.map(|corner| p.vertex_index(corner));
    let a = vertices.next().unwrap();
    let b = vertices.next().unwrap();
    if a == b {
        return Ok(true);
    }
    let pa = p.positions.get_f64(a);
    let pb = p.positions.get_f64(b);
    if width == 2 {
        return Ok(check_positions && pa == pb);
    }
    if width == 3 {
        let c = vertices.next().unwrap();
        return Ok(a == c
            || b == c
            || (check_positions && collinear(pa, pb, p.positions.get_f64(c))));
    }

    let indexed = p.indices.is_some();
    if indexed {
        seen.clear();
        seen.try_reserve(width)?;
        seen.insert(a);
        seen.insert(b);
    }
    let mut end = (pa != pb).then_some(pb);
    let mut all_collinear = check_positions;
    for (i, vertex) in vertices.enumerate() {
        checkpoint(Some(ctx), i)?;
        if indexed && !seen.insert(vertex) {
            return Ok(true);
        }
        if all_collinear {
            let point = p.positions.get_f64(vertex);
            if let Some(end) = end {
                all_collinear = collinear(pa, end, point);
            } else if pa != point {
                end = Some(point);
            }
        }
    }
    Ok(all_collinear)
}

fn sanitize_attributes(p: &mut Primitive, ctx: &PassContext<'_>) -> Result<bool, PostProcessError> {
    let mut changed = sanitize_morphs(p, ctx)?;
    for (stream, fallback) in [
        (&mut p.normals, FALLBACK_NORMAL),
        (&mut p.bitangents, [0.0, 0.0, -1.0]),
    ] {
        if let Some(attribute) = stream {
            changed |= replace_invalid(&mut attribute.values, fallback, invalid_direction, ctx)?;
        }
    }
    if let Some(tangents) = &mut p.tangents {
        let has_sign = tangents.basis != TangentBasis::Unknown;
        let tangent_domain = tangents.domain;
        let normal_for = |row| {
            use AttributeDomain::{Corner, Face, Vertex};
            let normals = p.normals.as_ref()?;
            let normal_row = match (tangent_domain, normals.domain) {
                (domain, other) if domain == other => row,
                (Corner, Vertex) => match &p.indices {
                    Some(indices) => *indices.get(row)? as usize,
                    None => row,
                },
                (Corner, Face)
                    if matches!(
                        p.topology,
                        TopologyKind::Points | TopologyKind::Lines | TopologyKind::Triangles
                    ) =>
                {
                    row / face_width(p.topology)
                }
                _ => return None,
            };
            unit(normals.values.get(normal_row)?.map(f64::from))
        };
        for (row, [direction @ .., sign]) in tangents.values.iter_mut().enumerate() {
            checkpoint(Some(ctx), row)?;
            if invalid_direction(*direction) {
                *direction = normal_for(row).map_or([1.0, 0.0, 0.0], fallback_tangent);
                changed = true;
            }
            if !sign.is_finite() || (has_sign && sign.abs() != 1.0) {
                *sign = if sign.is_finite() && *sign < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                changed = true;
            }
        }
    }
    for channel in &mut p.texcoords {
        let values = match &mut channel.values {
            TexcoordValues::Vec2(values) => values.as_flattened_mut(),
            TexcoordValues::Vec3(values) => values.as_flattened_mut(),
            _ => return Err(PostProcessError::invalid("unsupported UV encoding")),
        };
        changed |= replace_invalid(values, 0.0, |value| !value.is_finite(), ctx)?;
    }
    for channel in &mut p.colors {
        changed |= replace_invalid(
            channel.values.as_flattened_mut(),
            0.0,
            |value| !value.is_finite(),
            ctx,
        )?;
    }
    for (i, attribute) in p.custom_attributes.iter_mut().enumerate() {
        checkpoint(Some(ctx), i)?;
        changed |= match &mut attribute.data {
            CustomAttributeData::F32(v) => replace_invalid(v, 0.0, |v| !f32::is_finite(v), ctx)?,
            CustomAttributeData::F64(v) => replace_invalid(v, 0.0, |v| !f64::is_finite(v), ctx)?,
            CustomAttributeData::I32(_) | CustomAttributeData::U32(_) => false,
            _ => {
                return Err(PostProcessError::invalid(
                    "unsupported custom attribute encoding",
                ));
            }
        };
    }
    if let Some(rows) = &mut p.influences {
        changed |= replace_invalid(
            &mut rows.weights,
            0.0,
            |v| !f32::is_finite(v) || v < 0.0,
            ctx,
        )?;
    }
    ctx.check_cancelled()?;
    Ok(changed)
}

fn sanitize_morphs(p: &mut Primitive, ctx: &PassContext<'_>) -> Result<bool, PostProcessError> {
    let mut changed = false;
    let vertices = p.positions.len();
    for (i, target) in p.morph_deltas.iter_mut().enumerate() {
        checkpoint(Some(ctx), i)?;
        for (stream, is_position) in [
            (&mut target.positions, true),
            (&mut target.normals, false),
            (&mut target.tangents, false),
        ] {
            let Some(delta) = stream else { continue };
            let values = match delta {
                MorphDelta::Dense(values) if values.len() == vertices => values,
                MorphDelta::Sparse { indices, values } if indices.len() == values.len() => {
                    let mut previous = None;
                    for (i, &vertex) in indices.iter().enumerate() {
                        checkpoint(Some(ctx), i)?;
                        if vertex as usize >= vertices
                            || previous.is_some_and(|previous| previous >= vertex)
                        {
                            return Err(PostProcessError::invalid(
                                "invalid sparse morph vertex indices",
                            ));
                        }
                        previous = Some(vertex);
                    }
                    values
                }
                _ => return Err(PostProcessError::invalid("invalid morph attribute length")),
            };
            if is_position {
                for chunk in values.chunks(CHECK_INTERVAL) {
                    ctx.check_cancelled()?;
                    if chunk.iter().copied().any(non_finite_row) {
                        return Err(PostProcessError::invalid("non-finite morph positions"));
                    }
                }
            } else {
                changed |= replace_invalid(values, [0.0; 3], non_finite_row, ctx)?;
            }
        }
    }
    Ok(changed)
}

fn invalid_direction(direction: [f32; 3]) -> bool {
    direction == [0.0; 3] || non_finite_row(direction)
}

fn non_finite_row(row: [f32; 3]) -> bool {
    !row.into_iter().all(f32::is_finite)
}

fn replace_invalid<T: Copy>(
    values: &mut [T],
    fallback: T,
    invalid: impl Fn(T) -> bool,
    ctx: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    let mut changed = false;
    for chunk in values.chunks_mut(CHECK_INTERVAL) {
        ctx.check_cancelled()?;
        for value in chunk {
            if invalid(*value) {
                *value = fallback;
                changed = true;
            }
        }
    }
    Ok(changed)
}
