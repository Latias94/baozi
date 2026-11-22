use super::*;
use crate::document::Accessor;
use baozi_import::ParseContext;
use baozi_import::authoring::{
    MorphDeltaAuthoring, MorphDeltaPayloadAuthoring, MorphDeltaSemantic,
    MorphTargetDefinitionAuthoring, MorphTargetIdentity, PrimitiveMorphTargetAuthoring,
};
use std::ops::Range;

pub(super) struct MorphContracts<'scope> {
    meshes: MeteredVec<'scope, Option<usize>>,
    cells: usize,
    definitions: usize,
    logical_meshes: usize,
    primitives: usize,
    targets: usize,
    deltas: usize,
}

impl MorphContracts<'_> {
    pub(super) fn selected_mesh_width(&self, source_index: usize) -> Option<usize> {
        self.meshes.as_slice().get(source_index).copied().flatten()
    }
}

pub(super) struct LogicalMorphStorage<'scope> {
    pub(super) definitions: AuthoringRange,
    pub(super) weights: MeteredVec<'scope, f32>,
}

pub(super) struct MorphTargetStorage {
    pub(super) deltas: Range<usize>,
}

pub(super) struct MorphDeltaStorage<'scope> {
    pub(super) semantic: MorphDeltaSemantic,
    pub(super) values: MeteredVec<'scope, f32>,
    pub(super) sparse: Option<SparseMorphStorage<'scope>>,
}

pub(super) struct SparseMorphStorage<'scope> {
    logical_count: u32,
    indices: MeteredVec<'scope, u32>,
}

pub(super) struct MorphStorage<'scope> {
    pub(super) definitions: MeteredVec<'scope, MorphTargetDefinitionAuthoring<'static>>,
    pub(super) logical_meshes: MeteredVec<'scope, LogicalMorphStorage<'scope>>,
    pub(super) primitives: MeteredVec<'scope, Range<usize>>,
    pub(super) targets: MeteredVec<'scope, MorphTargetStorage>,
    pub(super) deltas: MeteredVec<'scope, MorphDeltaStorage<'scope>>,
}

fn add_cells(ctx: &mut ParseContext<'_, '_>, cells: &mut usize, count: usize) -> Result<()> {
    *cells = {
        let argument_0 = ctx.limits().max_morph_cells;
        checked_add_with_limit(ctx, "max_morph_cells", *cells, count, argument_0)
    }?;
    Ok(())
}

pub(super) fn target_count(
    ctx: &mut ParseContext<'_, '_>,
    mesh_index: usize,
    mesh: &json::mesh::Mesh<'_>,
) -> Result<usize> {
    let mut count = None;

    for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
        let targets = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            primitive.targets.as_ref()
        };
        if let Some(targets) = targets {
            if targets.is_empty() {
                return Err(gltf_parse_error(format_args!(
                    "glTF mesh {mesh_index} primitive {primitive_index} has an empty targets array"
                )));
            }
            if count.is_some_and(|count| count != targets.len()) {
                return Err(gltf_parse_error(format_args!(
                    "glTF mesh {mesh_index} primitives disagree on morph target count"
                )));
            }
            count = Some(targets.len());
        }
    }
    Ok(count.unwrap_or(0))
}

fn validate_weights(
    ctx: &mut ParseContext<'_, '_>,
    weights: &[f32],
    expected: usize,
    owner: impl fmt::Display,
) -> Result<()> {
    if weights.is_empty() || weights.len() != expected {
        return Err(gltf_parse_error(format_args!(
            "{owner} morph weight count must equal {expected}"
        )));
    }

    {
        for (index, value) in weights.iter().enumerate() {
            poll_parser_loop(ctx, index)?;
            {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                {
                    if !value.is_finite() {
                        return Err(gltf_parse_error(format_args!(
                            "{owner} morph weights must be finite"
                        )));
                    }
                }
            };
        }
        Ok(())
    }
}

type MorphAccessor = (Semantic, MorphDeltaSemantic, Option<json::Index>);

fn target_accessors(target: &json::mesh::MorphTarget<'_>) -> [MorphAccessor; 3] {
    [
        (
            Semantic::Positions,
            MorphDeltaSemantic::Position,
            target.positions,
        ),
        (
            Semantic::Normals,
            MorphDeltaSemantic::Normal,
            target.normals,
        ),
        (
            Semantic::Tangents,
            MorphDeltaSemantic::Tangent,
            target.tangents,
        ),
    ]
}

pub(super) fn preflight<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    document: &crate::document::Document<'_>,
    closure: &ResourceClosure<'_>,
    geometry: &GeometryContracts<'_>,
    selected_nodes: &[bool],
) -> Result<MorphContracts<'scope>> {
    let root = document.tables();
    let mut contracts = MorphContracts {
        meshes: try_vec_capacity(ctx, root.meshes.len(), "gltf-morph-mesh-contracts")?,
        cells: 0,
        definitions: 0,
        logical_meshes: 0,
        primitives: 0,
        targets: 0,
        deltas: 0,
    };

    for (mesh_index, mesh) in root.meshes.iter().enumerate() {
        let selected = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            closure.meshes.as_slice()[mesh_index]
        };
        if !selected {
            contracts.meshes.try_push_reserved(None)?;
            continue;
        }
        let width = target_count(ctx, mesh_index, mesh)?;
        contracts.logical_meshes += 1;
        if let Some(weights) = &mesh.weights {
            validate_weights(ctx, weights, width, format_args!("glTF mesh {mesh_index}"))?;
        }
        {
            let argument_0 = width
                .checked_mul(2)
                .ok_or_else(|| ctx.allocation_failure("gltf-morph-definition-count"))?;
            add_cells(ctx, &mut contracts.cells, argument_0)
        }?;
        contracts.definitions = contracts
            .definitions
            .checked_add(width)
            .ok_or_else(|| ctx.allocation_failure("gltf-morph-definition-count"))?;
        let geometry = geometry.meshes.as_slice()[mesh_index]
            .as_ref()
            .ok_or_else(|| gltf_parse_error("glTF morph geometry contracts are missing"))?;
        for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
            let vertex_count = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                geometry.primitives.as_slice()[primitive_index].position_count
            };
            contracts.primitives = contracts
                .primitives
                .checked_add(1)
                .ok_or_else(|| ctx.allocation_failure("gltf-morph-primitive-count"))?;
            contracts.targets = contracts
                .targets
                .checked_add(width)
                .ok_or_else(|| ctx.allocation_failure("gltf-morph-target-count"))?;
            add_cells(ctx, &mut contracts.cells, width)?;
            for target in primitive.targets.iter().flatten() {
                let unsupported = {
                    ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                    target.other_attributes.first_key_value()
                };
                if let Some((semantic, _)) = unsupported {
                    return Err(GltfFailure::unsupported("morph target attribute", format_args!("morph attribute {semantic} is outside the POSITION/NORMAL/TANGENT profile")).into());
                }
                for (semantic, kind, accessor) in target_accessors(target) {
                    let Some(accessor) = accessor else { continue };
                    let has_base = {
                        ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                        root.attributes(&primitive.attributes)
                            .get(&semantic)
                            .is_some()
                    };
                    if !has_base {
                        return Err(gltf_parse_error(format_args!(
                            "glTF mesh {mesh_index} primitive {primitive_index} morph {kind:?} has no corresponding base attribute"
                        )));
                    }
                    let info = accessor::validate_mesh_attribute(
                        ctx,
                        document,
                        accessor.value(),
                        AccessorOwner::Primitive {
                            mesh_index,
                            primitive_index,
                        },
                        MeshAttributeUse::Morph(semantic),
                    )?;
                    if info.count != vertex_count {
                        return Err(gltf_parse_error(format_args!(
                            "glTF mesh {mesh_index} primitive {primitive_index} morph accessor count must equal {vertex_count}"
                        )));
                    }
                    let scalars = vertex_count
                        .checked_mul(3)
                        .ok_or_else(|| ctx.allocation_failure("gltf-morph-value-count"))?;
                    add_cells(ctx, &mut contracts.cells, scalars)?;
                    contracts.deltas = contracts
                        .deltas
                        .checked_add(1)
                        .ok_or_else(|| ctx.allocation_failure("gltf-morph-delta-count"))?;
                }
            }
        }
        contracts.meshes.try_push_reserved(Some(width))?;
    }
    // Overrides borrow the admitted backend's immutable arrays. Count them before any resource IO.
    let mut override_cells = 0;
    for (node_index, node) in root.nodes.iter().enumerate() {
        let selected = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            selected_nodes[node_index]
        };
        if !selected {
            continue;
        }
        if let Some(weights) = &node.weights {
            let mesh = node.mesh.ok_or_else(|| {
                gltf_parse_error(format_args!(
                    "glTF node {node_index} has morph weights without a mesh"
                ))
            })?;
            let width = contracts
                .meshes
                .as_slice()
                .get(mesh.value())
                .copied()
                .flatten()
                .ok_or_else(|| gltf_parse_error("glTF morph mesh was not selected"))?;
            validate_weights(ctx, weights, width, format_args!("glTF node {node_index}"))?;
            add_cells(ctx, &mut override_cells, weights.len())?;
        }
    }
    let mut total = contracts.cells;
    add_cells(ctx, &mut total, override_cells)?;
    Ok(contracts)
}

fn read_delta<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    accessor: Accessor<'_>,
    buffers: &[Option<BufferData<'_>>],
    vertices: usize,
    semantic: MorphDeltaSemantic,
) -> Result<MorphDeltaStorage<'scope>> {
    let mut bounds = accessor::MeshAccessorBounds::<3>::new(
        accessor.row(),
        accessor.index(),
        semantic == MorphDeltaSemantic::Position,
    )?;
    let bound = accessor::bind(ctx, accessor, buffers)?;
    let mut samples = bound.samples::<3>().ok_or_else(|| {
        GltfFailure::invalid_accessor(Some(accessor.index()), "invalid morph accessor shape")
    })?;
    let count_changed = || gltf_parse_error("glTF morph delta value count changed after preflight");
    if samples.len() != vertices {
        return Err(count_changed());
    }
    let sparse_count = bound.implicit_base_override_count();
    let mut sparse = sparse_count
        .map(|count| -> Result<_> {
            Ok(SparseMorphStorage {
                logical_count: authoring_u32(ctx, vertices, "gltf-morph-logical-count")?,
                indices: try_vec_capacity(ctx, count, "gltf-morph-delta-indices")?,
            })
        })
        .transpose()?;
    let count = sparse_count
        .unwrap_or(vertices)
        .checked_mul(3)
        .ok_or_else(|| ctx.allocation_failure("gltf-morph-value-count"))?;
    let mut values = try_vec_capacity(ctx, count, "gltf-morph-delta-values")?;
    if let Some(storage) = &mut sparse {
        let overrides = count / 3;
        // Logical admission includes every implicit row; only explicit values need decoding.
        ctx.charge_batch([(ImportWorkClass::MorphCells, to_u64(vertices) * 3)])?;
        if overrides < vertices {
            bounds.observe_stored([0.0; 3])?;
        }
        for start in (0..overrides).step_by(GEOMETRY_POLL_INTERVAL) {
            let rows = (overrides - start).min(GEOMETRY_POLL_INTERVAL);
            ctx.charge_batch([(ImportWorkClass::WorkUnits, to_u64(rows) * 3)])?;
            for _ in 0..rows {
                let (row, sample) = samples.next_override().ok_or_else(count_changed)?;
                bounds.observe(&sample)?;
                // Explicit zero rows carry the same authored selector as nonzero overrides.
                storage.indices.try_push_reserved(row as u32)?;
                values.try_extend_from_slice_reserved(&sample.decoded)?;
                #[cfg(test)]
                crate::control_tests::morph_vec3_completed(storage.indices.len(), sample.decoded);
            }
        }
    } else {
        for start in (0..vertices).step_by(GEOMETRY_POLL_INTERVAL) {
            let rows = (vertices - start).min(GEOMETRY_POLL_INTERVAL);
            ctx.charge_batch([
                (ImportWorkClass::WorkUnits, to_u64(rows) * 3),
                (ImportWorkClass::MorphCells, to_u64(rows) * 3),
            ])?;
            for _ in 0..rows {
                let sample = samples.next().ok_or_else(count_changed)?;
                bounds.observe(&sample)?;
                values.try_extend_from_slice_reserved(&sample.decoded)?;
                #[cfg(test)]
                crate::control_tests::morph_vec3_completed(values.len() / 3, sample.decoded);
            }
        }
    }
    bounds.finish()?;
    Ok(MorphDeltaStorage {
        semantic,
        values,
        sparse,
    })
}

pub(super) fn build_storage<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    document: &crate::document::Document<'_>,
    buffers: &[Option<BufferData<'_>>],
    geometry: &GeometryContracts<'_>,
    contracts: &MorphContracts<'_>,
) -> Result<MorphStorage<'scope>> {
    let source_meshes = document.meshes();
    {
        let mut storage = MorphStorage {
            definitions: try_vec_capacity(ctx, contracts.definitions, "gltf-morph-definitions")?,
            logical_meshes: try_vec_capacity(ctx, contracts.logical_meshes, "gltf-logical-morphs")?,
            primitives: try_vec_capacity(ctx, contracts.primitives, "gltf-primitive-morphs")?,
            targets: try_vec_capacity(ctx, contracts.targets, "gltf-morph-targets")?,
            deltas: try_vec_capacity(ctx, contracts.deltas, "gltf-morph-deltas")?,
        };
        for mesh in source_meshes {
            ctx.poll()?;
            let width = {
                ctx.charge_batch([
                    (ImportWorkClass::WorkUnits, 1),
                    (ImportWorkClass::MorphCells, 0),
                ])?;
                contracts.meshes.as_slice()[mesh.index()]
            };
            let Some(width) = width else {
                continue;
            };
            let offset = authoring_u32(
                ctx,
                storage.definitions.len(),
                "gltf-morph-definition-offset",
            )?;
            let mut weights = try_vec_capacity(ctx, width, "gltf-morph-default-weights")?;
            for index in 0..width {
                if index.is_multiple_of(GEOMETRY_POLL_INTERVAL) {
                    ctx.poll()?;
                }
                {
                    ctx.charge_batch([
                        (ImportWorkClass::WorkUnits, 2),
                        (ImportWorkClass::MorphCells, 2),
                    ])?;
                    {
                        storage.definitions.try_push_reserved(
                            MorphTargetDefinitionAuthoring::new(
                                MorphTargetIdentity::new(
                                    u32::try_from(index).map_err(|_| {
                                        ctx.allocation_failure("gltf-morph-identity")
                                    })?,
                                ),
                                Presence::Absent,
                            ),
                        )?;
                        weights.try_push_reserved(
                            mesh.weights().map_or(0.0, |weights| weights[index]),
                        )?;
                    }
                };
            }
            storage
                .logical_meshes
                .try_push_reserved(LogicalMorphStorage {
                    definitions: AuthoringRange::new(
                        offset,
                        authoring_u32(ctx, width, "gltf-morph-definition-width")?,
                    ),
                    weights,
                })?;
            let mesh_geometry = geometry.meshes.as_slice()[mesh.index()]
                .as_ref()
                .ok_or_else(|| gltf_parse_error("glTF morph geometry is missing"))?;
            for primitive in mesh.primitives() {
                ctx.poll()?;
                let start = {
                    ctx.charge_batch([
                        (ImportWorkClass::WorkUnits, 1),
                        (ImportWorkClass::MorphCells, 0),
                    ])?;
                    storage.targets.len()
                };
                let source_targets =
                    json_primitive(ctx, document, mesh.index(), primitive.index())?
                        .targets
                        .as_deref()
                        .unwrap_or(&[]);
                let vertices =
                    mesh_geometry.primitives.as_slice()[primitive.index()].position_count;
                for target_index in 0..width {
                    if target_index.is_multiple_of(GEOMETRY_POLL_INTERVAL) {
                        ctx.poll()?;
                    }
                    let delta_start = storage.deltas.len();
                    if let Some(target) = source_targets.get(target_index) {
                        for (_, semantic, accessor) in target_accessors(target) {
                            let Some(accessor) = accessor else { continue };
                            let accessor =
                                document.accessors().nth(accessor.value()).ok_or_else(|| {
                                    gltf_parse_error("glTF morph accessor disappeared")
                                })?;
                            let delta = read_delta(ctx, accessor, buffers, vertices, semantic)?;
                            ctx.charge_batch([
                                (ImportWorkClass::WorkUnits, 1),
                                (ImportWorkClass::MorphCells, 0),
                            ])?;
                            storage.deltas.try_push_reserved(delta)?;
                        }
                    }
                    ctx.poll()?;
                    {
                        ctx.charge_batch([
                            (ImportWorkClass::WorkUnits, 1),
                            (ImportWorkClass::MorphCells, 1),
                        ])?;
                        {
                            storage.targets.try_push_reserved(MorphTargetStorage {
                                deltas: delta_start..storage.deltas.len(),
                            })
                        }
                    }?;
                }
                storage
                    .primitives
                    .try_push_reserved(start..storage.targets.len())?;
            }
        }
        Ok(storage)
    }
}

pub(super) fn delta_authoring<'a>(delta: &'a MorphDeltaStorage<'_>) -> MorphDeltaAuthoring<'a> {
    let values = delta.values.as_slice();
    let payload = match &delta.sparse {
        Some(sparse) => MorphDeltaPayloadAuthoring::Sparse {
            logical_count: sparse.logical_count,
            indices: sparse.indices.as_slice(),
            values,
        },
        None => MorphDeltaPayloadAuthoring::Dense { values },
    };
    MorphDeltaAuthoring::new(delta.semantic, payload)
}

pub(super) fn target_authoring<'a>(
    target: &MorphTargetStorage,
    deltas: &'a [MorphDeltaAuthoring<'a>],
) -> PrimitiveMorphTargetAuthoring<'a> {
    PrimitiveMorphTargetAuthoring::new(&deltas[target.deltas.clone()])
}
