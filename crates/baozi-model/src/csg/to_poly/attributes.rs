use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use crate::budget::{overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, OriginSet, PlanarUvBasis, TagId, TagInterner, UvScaleMode};
use crate::math::{
    IDENTITY, Vec3D, dot, is_finite, length, mul_scalar, transform_point, transform_vec,
};
use crate::mesh::{Corner, Face, PolyMesh, VertId};

use super::super::provenance::charge_name;
use super::super::surface::{RawRun, RawSurface, RawTriangle};
use super::{FaceKey, Work, search_cost};

pub(super) fn triangulated_mesh(
    raw: RawSurface<'_>,
    work: &mut Work<'_, '_>,
) -> Result<(PolyMesh, Vec<FaceKey>), ModelError> {
    let RawSurface {
        positions,
        triangles,
        runs,
    } = raw;
    let count = triangles.len();
    work.ledger.charge_geometry(positions.len(), count)?;
    work.charge_mesh(positions.len(), count, product(count, 3)?)?;
    let mut tags = BTreeSet::new();
    let mut origins = BTreeSet::new();
    for triangle in &triangles {
        work.step(1)?;
        let run = &runs[triangle.run];
        collect_names(tag_names(triangle, run), &mut tags, work)?;
        collect_names(origin_names(triangle, run), &mut origins, work)?;
    }
    let tags = intern_names(tags, work)?;
    let origins = intern_names(origins, work)?;
    let mut groups = BTreeMap::new();
    let mut faces = Vec::with_capacity(count);
    let mut keys = work.vec(count)?;
    for triangle in &triangles {
        work.step(1)?;
        let run = &runs[triangle.run];
        let source = triangle.source;
        let tag_ids = remap_names(
            tag_names(triangle, run),
            source.meta.tags.len(),
            &tags,
            work,
        )?;
        let source_origins = &source.meta.origins;
        let face_origins =
            if *source_origins == OriginSet::Unassigned && run.record.origin_names.is_empty() {
                OriginSet::Unassigned
            } else {
                let capacity = match source_origins {
                    OriginSet::Assigned(ids) if ids.is_empty() => 0,
                    _ => source_origins
                        .len()
                        .checked_add(run.record.origin_names.len())
                        .ok_or_else(overflow)?,
                };
                OriginSet::Assigned(remap_names(
                    origin_names(triangle, run),
                    capacity,
                    &origins,
                    work,
                )?)
            };
        let group = remap_group(
            run.original_id,
            source.meta.smoothing_group,
            &mut groups,
            work,
        )?;
        let uv_basis = source
            .meta
            .uv_basis
            .map(|basis| placed_basis(basis, source.meta.uv_scale_mode, run))
            .transpose()?;
        faces.push(Face {
            corners: (0..3)
                .map(|i| Corner {
                    vertex: VertId(triangle.vertices[i]),
                    uv0: triangle.uv0[i],
                })
                .collect(),
            meta: FaceMeta {
                material: run.record.material_override.unwrap_or(source.meta.material),
                smoothing_group: group,
                tags: tag_ids,
                origins: face_origins,
                uv_basis,
                uv_scale_mode: source.meta.uv_scale_mode,
            },
        });
        keys.push((run.original_id, source.face_id.0));
    }
    let mut mesh = PolyMesh::new_with_control(positions, faces, tags, work.control)?;
    mesh.origins = origins;
    for triangle in triangles {
        work.step(3)?;
        for (side, marks) in triangle.marks.into_iter().enumerate() {
            if !marks.is_empty() {
                mesh.mark_edge_categories(
                    VertId(triangle.vertices[side]),
                    VertId(triangle.vertices[(side + 1) % 3]),
                    marks,
                );
            }
        }
    }
    Ok((mesh, keys))
}

fn tag_names<'a>(
    triangle: &RawTriangle<'a>,
    run: &RawRun<'a>,
) -> impl Iterator<Item = Result<&'a str, ModelError>> + 'a {
    let ids = &triangle.source.meta.tags;
    let tags = &run.record.leaf.tags;
    ids.iter().map(|&id| resolve(tags, id))
}

fn origin_names<'a>(
    triangle: &RawTriangle<'a>,
    run: &RawRun<'a>,
) -> impl Iterator<Item = Result<&'a str, ModelError>> + 'a {
    let (ids, names): (&[TagId], &[String]) = match &triangle.source.meta.origins {
        OriginSet::Unassigned => (&[], &run.record.origin_names),
        OriginSet::Assigned(ids) if ids.is_empty() => (&[], &[]),
        OriginSet::Assigned(ids) => (ids, &run.record.origin_names),
    };
    let origins = &run.record.leaf.origins;
    ids.iter()
        .map(|&id| resolve(origins, id))
        .chain(names.iter().map(|name| Ok(name.as_str())))
}

fn resolve(interner: &TagInterner, id: TagId) -> Result<&str, ModelError> {
    interner.resolve(id).ok_or_else(|| {
        ModelError::new(
            ModelErrorKind::UnknownProvenance,
            format!("source name ID {} is not registered", id.0),
        )
    })
}

fn collect_names<'a>(
    names: impl Iterator<Item = Result<&'a str, ModelError>>,
    unique: &mut BTreeSet<&'a str>,
    work: &mut Work<'_, '_>,
) -> Result<(), ModelError> {
    for name in names {
        work.step(search_cost(unique.len()))?;
        let name = name?;
        if !unique.contains(name) {
            work.ledger.charge_memory(64)?;
            unique.insert(name);
        }
    }
    Ok(())
}

fn intern_names(
    unique: BTreeSet<&str>,
    work: &mut Work<'_, '_>,
) -> Result<TagInterner, ModelError> {
    u32::try_from(unique.len()).map_err(|_| overflow())?;
    let cost = search_cost(unique.len());
    let mut interner = TagInterner::default();
    for name in unique {
        work.step(cost)?;
        charge_name(work.ledger, name)?;
        interner.intern(name);
    }
    Ok(interner)
}

fn remap_names<'a>(
    names: impl Iterator<Item = Result<&'a str, ModelError>>,
    count: usize,
    interner: &TagInterner,
    work: &mut Work<'_, '_>,
) -> Result<Vec<TagId>, ModelError> {
    let mut ids = work.vec(count)?;
    let cost = search_cost(interner.names().size_hint().0);
    for name in names {
        work.step(cost)?;
        ids.push(interner.get(name?).expect("collected name"));
    }
    work.step(product(ids.len(), search_cost(ids.len()))?)?;
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

fn remap_group(
    run: u32,
    group: u32,
    groups: &mut BTreeMap<(u32, u32), u32>,
    work: &mut Work<'_, '_>,
) -> Result<u32, ModelError> {
    if group == 0 {
        return Ok(0);
    }
    work.step(search_cost(groups.len()))?;
    let count = groups.len();
    match groups.entry((run, group)) {
        Entry::Occupied(entry) => Ok(*entry.get()),
        Entry::Vacant(entry) => {
            work.ledger.charge_memory(64)?;
            let id = u32::try_from(count)
                .ok()
                .and_then(|n| n.checked_add(1))
                .ok_or_else(overflow)?;
            entry.insert(id);
            Ok(id)
        }
    }
}

fn placed_basis(
    basis: PlanarUvBasis,
    mode: UvScaleMode,
    run: &RawRun<'_>,
) -> Result<PlanarUvBasis, ModelError> {
    if run.effective == IDENTITY {
        return Ok(basis);
    }
    let axis_in_world = |axis: Vec3D| {
        let inverse = &run.effective_inverse;
        let covector =
            std::array::from_fn(|i| dot(axis, [inverse[0][i], inverse[1][i], inverse[2][i]]));
        let magnitude = length(axis);
        if mode == UvScaleMode::WorldTexelDensity && magnitude != 0.0 {
            mul_scalar(
                covector,
                length(transform_vec(&run.effective, axis)) / magnitude,
            )
        } else {
            covector
        }
    };
    let origin = transform_point(&run.effective, basis.origin);
    let [u_axis, v_axis] = [basis.u_axis, basis.v_axis].map(axis_in_world);
    if ![origin, u_axis, v_axis].into_iter().all(is_finite) || !basis.texels_per_meter.is_finite() {
        return Err(ModelError::singular_transform(
            "placement overflowed the solid's UV basis",
        ));
    }
    Ok(PlanarUvBasis {
        origin,
        u_axis,
        v_axis,
        ..basis
    })
}
