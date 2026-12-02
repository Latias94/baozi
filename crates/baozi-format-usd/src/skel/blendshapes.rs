//! Bind UsdSkel blend-shape tokens to targets and project offsets onto mesh vertices.
//! Keep tokens as the join keys for animation weights. Authored in-betweens
//! are reported as unsupported rather than silently emitted as extra targets.

use baozi_core::{AttributeDomain, MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo};
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError};

use crate::{
    copy_text, invalid,
    layer::{Array, ListOp, Specifier, Value, field, push},
    mesh::Geometry,
    stage::Index,
    xform::{checkpoint, tuple, vec3},
};

use super::{has_value, inactive, optional_array, required_array, scratch, target_ordinal, token};

#[derive(Default)]
pub(crate) struct BlendShapes<'a, 'data>(Vec<Shape<'a, 'data>>);

impl<'a, 'data> BlendShapes<'a, 'data> {
    pub(crate) fn read(
        index: &Index<'a, 'data>,
        mesh: usize,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let prim = index.nth(mesh);
        let names = optional_array(prim, "skel:blendShapes")?.unwrap_or_default();
        let Some(targets) = targets(index, mesh, ctx)? else {
            return Ok(Self::default());
        };
        if names.len() != targets.len() {
            ctx.recover(
                "usd.skel_blend_shapes",
                format!(
                    "incomplete blend shapes at {}: skel:blendShapes count does not match skel:blendShapeTargets",
                    index.path(mesh)
                ),
                None,
            )?;
            return Ok(Self::default());
        }
        let mut shapes = budget.array(names.len(), "OpenUSD blend shape bindings")?;
        let (mut sorted, _name_bytes) = scratch(names.len(), "OpenUSD blend shape names", ctx)?;
        // Names and relationship targets are paired by ordinal. Sort only the
        // duplicate-check scratch list, not the mesh's morph target order.
        for (row, (name, target)) in names.iter().zip(targets).enumerate() {
            checkpoint(row, ctx)?;
            let name = token(name)?;
            sorted.push(name);
            let Value::Path(target) = target else {
                return Err(invalid("skel:blendShapeTargets entries must be paths"));
            };
            let shape = target_ordinal(index, mesh, target, ctx)?.filter(|&row| {
                let prim = index.nth(row);
                prim.type_name == "BlendShape"
                    && prim.specifier == Specifier::Def
                    && !inactive(index, row)
            });
            let Some(shape) = shape else {
                ctx.recover(
                    "usd.skel_blend_shape_binding",
                    format!(
                        "cannot resolve skel:blendShapeTargets <{target}> on {} to a BlendShape",
                        index.path(mesh)
                    ),
                    None,
                )?;
                continue;
            };
            shapes.push(Shape::read(index, shape, name, ctx)?);
        }
        sorted.sort_unstable();
        ctx.check_cancelled()?;
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(invalid(format_args!(
                "duplicate skel:blendShapes token at {}",
                index.path(mesh)
            )));
        }
        Ok(Self(shapes))
    }

    pub(crate) fn has_normal_offsets(&self) -> bool {
        self.0.iter().any(|shape| shape.normals.is_some())
    }

    pub(crate) fn tokens(&self) -> impl ExactSizeIterator<Item = &'a str> + '_ {
        self.0.iter().map(|shape| shape.token)
    }

    pub(crate) fn apply(
        &self,
        geometry: &mut Geometry<'_>,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if self.0.is_empty() {
            return Ok(());
        }
        let target_count = self.0.len();
        let mut targets = budget.array(target_count, "OpenUSD morph target definitions")?;
        let mut defaults = budget.array(target_count, "OpenUSD default morph weights")?;
        defaults.resize(target_count, 0.0);
        let sparse = self.0.iter().any(|shape| shape.indices.is_some());
        let primitives = &mut geometry.mesh.primitives;
        let mut maps = budget.array(primitives.len(), "OpenUSD morph point maps")?;
        for (primitive, points) in primitives.iter_mut().zip(&geometry.source_points) {
            ctx.check_cancelled()?;
            primitive.morph_deltas =
                budget.array(target_count, "OpenUSD primitive morph deltas")?;
            maps.push(ProjectedPoints::read(points, sparse, ctx)?);
        }
        for shape in &self.0 {
            ctx.check_cancelled()?;
            let (indices, _index_bytes) = shape.point_indices(geometry.point_count, ctx)?;
            let (positions, _position_bytes) = decode_offsets(shape.positions, ctx)?;
            let (normals, _normal_bytes) = shape
                .normals
                .map(|values| decode_offsets(values, ctx))
                .transpose()?
                .unzip();
            targets.push(
                MorphTargetInfo::default()
                    .with_name(Some(copy_text(shape.name, ctx)?))
                    .with_mode(MorphMode::Relative),
            );
            for (map, primitive) in maps.iter().zip(primitives.iter_mut()) {
                ctx.check_cancelled()?;
                let (positions, mut normals) =
                    map.project(&indices, &positions, normals.as_deref(), budget, ctx)?;
                if normals.is_some()
                    && primitive
                        .normals
                        .as_ref()
                        .is_none_or(|normals| normals.domain != AttributeDomain::Vertex)
                {
                    ctx.recover(
                        "usd.skel_blend_shape_normals",
                        format!(
                            "blend shape {:?} has normal offsets without base normals",
                            shape.token
                        ),
                        None,
                    )?;
                    normals = None;
                }
                primitive.morph_deltas.push(
                    MorphTargetDeltas::default()
                        .with_positions(positions)
                        .with_normals(normals)
                        .with_tangents(None),
                );
            }
        }
        geometry.mesh.morph_targets = targets;
        geometry.mesh.default_morph_weights = defaults;
        Ok(())
    }
}

type SparseRows = Vec<(u32, usize)>;
type OffsetRows = Vec<[f32; 3]>;

struct Shape<'a, 'data> {
    token: &'a str,
    name: &'a str,
    indices: Option<Array<'a, 'data>>,
    positions: Array<'a, 'data>,
    normals: Option<Array<'a, 'data>>,
}

impl<'a, 'data> Shape<'a, 'data> {
    fn read(
        index: &Index<'a, 'data>,
        row: usize,
        token: &'a str,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let prim = index.nth(row);
        let mut inbetweens = false;
        for (index_in_prim, property) in prim.properties.iter().enumerate() {
            checkpoint(index_in_prim, ctx)?;
            if !property.value.as_ref().is_some_and(has_value) {
                continue;
            }
            if property.name.starts_with("inbetweens:") {
                inbetweens = true;
            } else if let Some(name) = property
                .name
                .strip_suffix(".connect")
                .or_else(|| property.name.strip_suffix(".timeSamples"))
                && matches!(name, "pointIndices" | "offsets" | "normalOffsets")
            {
                ctx.recover(
                    "usd.skel_blend_shape_property",
                    format!("unsupported {} on {}", property.name, index.path(row)),
                    None,
                )?;
            }
        }
        if inbetweens {
            ctx.recover(
                "usd.skel_blend_shape_inbetweens",
                format!("unsupported blend shape inbetweens at {}", index.path(row)),
                None,
            )?;
        }
        Ok(Self {
            token,
            name: match field(&prim.fields, "displayName") {
                Some(Value::Text(name)) => name,
                _ => token,
            },
            indices: optional_array(prim, "pointIndices")?.filter(|rows| !rows.is_empty()),
            positions: required_array(prim, "offsets")?,
            normals: optional_array(prim, "normalOffsets")?.filter(|rows| !rows.is_empty()),
        })
    }

    fn point_indices(
        &self,
        point_count: usize,
        ctx: &ImportContext<'_>,
    ) -> Result<(SparseRows, ByteReservation), ImportError> {
        let expected = self.indices.map_or(point_count, Array::len);
        if self.positions.len() != expected
            || self
                .normals
                .is_some_and(|normals| normals.len() != expected)
        {
            return Err(invalid(format_args!(
                "blend shape {:?} offset count must match its {}",
                self.token,
                if self.indices.is_some() {
                    "pointIndices"
                } else {
                    "mesh points"
                }
            )));
        }
        let indices = self.indices.unwrap_or_default();
        let (mut sorted, charge) =
            scratch(indices.len(), "OpenUSD sparse blend shape points", ctx)?;
        // Sort by source point for lookup, but keep the authored row index so
        // position and normal offsets still use the same pairing.
        for (row, index) in indices.iter().enumerate() {
            checkpoint(row, ctx)?;
            let point = index
                .integer()
                .ok_or_else(|| invalid("blend shape point indices must be integers"))?;
            let index = u32::try_from(point)
                .ok()
                .filter(|&point| (point as usize) < point_count)
                .ok_or_else(|| {
                    invalid(format_args!(
                        "blend shape {:?} point index {point} is out of range",
                        self.name
                    ))
                })?;
            sorted.push((index, row));
        }
        sorted.sort_unstable();
        ctx.check_cancelled()?;
        if sorted.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(invalid(format_args!(
                "blend shape {:?} has a duplicate point index",
                self.name
            )));
        }
        Ok((sorted, charge))
    }
}

fn targets<'a, 'data>(
    index: &Index<'a, 'data>,
    mesh: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<&'a [Value<'data>]>, ImportError> {
    let Some(property) = index.nth(mesh).property("skel:blendShapeTargets") else {
        return Ok(Some(&[]));
    };
    if property.type_name != "rel" {
        return Err(invalid("skel:blendShapeTargets must be a relationship"));
    }
    if property.fields.iter().any(|field| {
        field.name == "targetPaths"
            && matches!(field.operation, Some(ListOp::Delete | ListOp::Reorder))
    }) {
        ctx.recover(
            "usd.skel_blend_shape_binding",
            format!(
                "unsupported list editing of skel:blendShapeTargets at {}",
                index.path(mesh)
            ),
            None,
        )?;
        return Ok(None);
    }
    match property.value.as_ref() {
        None | Some(Value::None) => Ok(Some(&[])),
        Some(Value::Array(targets)) => Ok(Some(targets)),
        Some(value @ Value::Path(_)) => Ok(Some(std::slice::from_ref(value))),
        _ => Err(invalid("skel:blendShapeTargets must contain paths")),
    }
}

fn decode_offsets(
    values: Array<'_, '_>,
    ctx: &ImportContext<'_>,
) -> Result<(OffsetRows, ByteReservation), ImportError> {
    let (mut offsets, charge) = scratch(values.len(), "OpenUSD blend shape offsets", ctx)?;
    for (row, value) in values.iter().enumerate() {
        checkpoint(row, ctx)?;
        offsets.push(vec3(tuple(value)?)?.to_array());
    }
    Ok((offsets, charge))
}

struct ProjectedPoints<'a> {
    points: &'a [u32],
    by_source: Option<(Vec<(u32, u32)>, ByteReservation)>,
}

impl<'a> ProjectedPoints<'a> {
    fn read(points: &'a [u32], sparse: bool, ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        let mut by_source = None;
        if sparse {
            let mut identity = true;
            for (vertex, &point) in points.iter().enumerate() {
                checkpoint(vertex, ctx)?;
                if vertex != point as usize {
                    identity = false;
                    break;
                }
            }
            if !identity {
                let (mut lookup, charge) =
                    scratch(points.len(), "OpenUSD sparse morph point lookup", ctx)?;
                for (vertex, &point) in points.iter().enumerate() {
                    checkpoint(vertex, ctx)?;
                    lookup.push((point, vertex as u32));
                }
                lookup.sort_unstable();
                ctx.check_cancelled()?;
                by_source = Some((lookup, charge));
            }
        }
        Ok(Self { points, by_source })
    }

    fn project(
        &self,
        indices: &[(u32, usize)],
        positions: &[[f32; 3]],
        normals: Option<&[[f32; 3]]>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(Option<MorphDelta>, Option<MorphDelta>), ImportError> {
        if self.points.is_empty() {
            return Ok((None, None));
        }
        if indices.is_empty() {
            let dense = |offsets: &[[f32; 3]]| {
                let mut projected =
                    budget.array(self.points.len(), "OpenUSD dense morph values")?;
                for (vertex, &point) in self.points.iter().enumerate() {
                    checkpoint(vertex, ctx)?;
                    projected.push(offsets[point as usize]);
                }
                Ok::<_, ImportError>(MorphDelta::Dense(projected))
            };
            return Ok((Some(dense(positions)?), normals.map(dense).transpose()?));
        }
        let matches = self.sparse_rows(indices, budget, ctx)?;
        if matches.is_empty() {
            return Ok((None, None));
        }
        let sparse = |offsets: &[[f32; 3]]| {
            let mut indices = budget.array(matches.len(), "OpenUSD sparse morph indices")?;
            let mut values = budget.array(matches.len(), "OpenUSD sparse morph values")?;
            for (index, &(vertex, row)) in matches.iter().enumerate() {
                checkpoint(index, ctx)?;
                indices.push(vertex);
                values.push(offsets[row]);
            }
            Ok::<_, ImportError>(MorphDelta::Sparse { indices, values })
        };
        Ok((Some(sparse(positions)?), normals.map(sparse).transpose()?))
    }

    fn sparse_rows(
        &self,
        indices: &[(u32, usize)],
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<SparseRows, ImportError> {
        let mut matches = Vec::new();
        if indices.len() > self.points.len() {
            // Scan the smaller side when most source points were dropped.
            // Iterating projected vertices already emits ascending indices.
            for (vertex, &point) in self.points.iter().enumerate() {
                checkpoint(vertex, ctx)?;
                if let Ok(row) = indices.binary_search_by_key(&point, |&(point, _)| point) {
                    push(&mut matches, (vertex as u32, indices[row].1), budget)?;
                }
            }
        } else if let Some((lookup, _)) = &self.by_source {
            // A source point can map to several output vertices at seams.
            // Re-sort by output vertex to maintain sparse delta ordering.
            for (index, &(point, row)) in indices.iter().enumerate() {
                checkpoint(index, ctx)?;
                let start = lookup.partition_point(|&(source, _)| source < point);
                for &(_, vertex) in lookup[start..]
                    .iter()
                    .take_while(|&&(source, _)| source == point)
                {
                    checkpoint(matches.len(), ctx)?;
                    push(&mut matches, (vertex, row), budget)?;
                }
            }
            matches.sort_unstable();
        } else {
            for (index, &(point, row)) in indices.iter().enumerate() {
                checkpoint(index, ctx)?;
                if (point as usize) < self.points.len() {
                    push(&mut matches, (point, row), budget)?;
                }
            }
        }
        Ok(matches)
    }
}
