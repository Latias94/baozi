//! Checked final writes into the existing seventeen-buffer deformation owner.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::Presence;
use crate::canonical_scene::store::production::input::deformation::{
    InfluenceRowsAuthoring, MorphDeltaAuthoring, MorphDeltaPayloadAuthoring,
    PrimitiveDeformationAuthoring, SkinAuthoring,
};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals,
    capacity, finish,
};
use crate::deform::SkinMatrixSpaces;
use crate::entity::{EntityNameError, MAX_ENTITY_NAME_BYTES};

use super::construction::DeformationConstruction;
use super::error::{DeformationAuthoringSemanticError as Semantic, DeformationBuildResult};
use super::*;

#[cfg(test)]
mod tests;

const SKINS: usize = 0;
const LOGICAL_MORPHS: usize = 1;
const MORPH_DEFINITIONS: usize = 2;
const PRIMITIVES: usize = 3;
const MORPH_TARGETS: usize = 4;
const MORPH_DELTAS: usize = 5;
const MESH_INSTANCES: usize = 6;
const JOINTS: usize = 7;
const INVERSE_BIND_MATRICES: usize = 8;
const NAMES: usize = 9;
const INFLUENCE_VERTEX_OFFSETS: usize = 10;
const INFLUENCE_JOINTS: usize = 11;
const INFLUENCE_WEIGHTS: usize = 12;
const INFLUENCE_SOURCE_ORDERS: usize = 13;
const MORPH_WEIGHTS: usize = 14;
const MORPH_VALUES: usize = 15;
const MORPH_SPARSE_INDICES: usize = 16;

/// Fixed initialized lengths only. This shape neither binds an input nor authorizes writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct DeformationStorageShape {
    rows: [u32; 7],
    payloads: [usize; 10],
}

impl DeformationStorageShape {
    /// Rows: skins, logical morphs, definitions, primitives, targets, deltas, instances.
    /// Pools: joints, inverse binds, names, CSR offsets, influence joints/weights/source orders,
    /// morph weights, morph values, sparse indices. Malformed source lengths remain available
    /// to the checked writer and final relations for precise semantic errors.
    pub(in crate::canonical_scene::store) fn for_shape(
        rows: [u64; 7],
        payloads: [u64; 10],
    ) -> Result<Self, StorePlanError> {
        let mut checked_rows = [0; 7];
        for (output, count) in checked_rows.iter_mut().zip(rows) {
            *output = u32::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?;
        }
        let mut checked_payloads = [0; 10];
        for (output, count) in checked_payloads.iter_mut().zip(payloads) {
            *output = usize::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?;
        }
        let shape = Self {
            rows: checked_rows,
            payloads: checked_payloads,
        };
        shape.capacities()?;
        Ok(shape)
    }

    pub(in crate::canonical_scene::store) fn for_storage(
        storage: &DeformationStorage,
    ) -> Result<Self, StorePlanError> {
        Self::for_shape(
            lengths([
                storage.skins.len(),
                storage.logical_morphs.len(),
                storage.morph_definitions.len(),
                storage.primitives.len(),
                storage.morph_targets.len(),
                storage.morph_deltas.len(),
                storage.mesh_instances.len(),
            ])?,
            lengths([
                storage.joints.len(),
                storage.inverse_bind_matrices.len(),
                storage.names.len(),
                storage.influence_vertex_offsets.len(),
                storage.influence_joints.len(),
                storage.influence_weights.len(),
                storage.influence_source_orders.len(),
                storage.morph_weights.len(),
                storage.morph_values.len(),
                storage.morph_sparse_indices.len(),
            ])?,
        )
    }

    /// Fixed admission order: seven row tables followed by ten payload buffers.
    /// The checked result keeps reconstruction independent of an infallibility assumption.
    pub(in crate::canonical_scene::store) fn capacities(
        self,
    ) -> Result<[CapacityPlan; 17], StorePlanError> {
        let rows = self.row_counts();
        let payloads = self.payload_counts();
        Ok([
            capacity::<StoredSkin>(rows[0])?,
            capacity::<StoredLogicalMorph>(rows[1])?,
            capacity::<StoredMorphDefinition>(rows[2])?,
            capacity::<StoredPrimitiveDeformation>(rows[3])?,
            capacity::<StoredMorphTarget>(rows[4])?,
            capacity::<StoredMorphDelta>(rows[5])?,
            capacity::<StoredMeshInstanceDeformation>(rows[6])?,
            capacity::<StoredNodeIndex>(payloads[0])?,
            capacity::<Mat4>(payloads[1])?,
            capacity::<u8>(payloads[2])?,
            capacity::<u32>(payloads[3])?,
            capacity::<u32>(payloads[4])?,
            capacity::<f32>(payloads[5])?,
            capacity::<u32>(payloads[6])?,
            capacity::<f32>(payloads[7])?,
            capacity::<f32>(payloads[8])?,
            capacity::<u32>(payloads[9])?,
        ])
    }

    pub(in crate::canonical_scene::store) fn row_counts(self) -> [u64; 7] {
        self.rows.map(u64::from)
    }

    pub(in crate::canonical_scene::store) fn payload_counts(self) -> [u64; 10] {
        self.payloads.map(|count| count as u64)
    }

    pub(in crate::canonical_scene::store) fn name_bytes(self) -> usize {
        self.payloads[NAMES - 7]
    }

    /// Exact successful construction work, including string actions. Cancellation or an
    /// invariant failure consumes only the prefix whose actions actually ran.
    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        self.row_counts()
            .into_iter()
            .chain(self.payload_counts())
            .try_fold(0_u64, |sum, count| {
                sum.checked_add(count).ok_or(StorePlanError::SizeOverflow)
            })
    }

    pub(in crate::canonical_scene::store) fn canonical_bytes(self) -> Result<u64, StorePlanError> {
        Self::canonical_bytes_for_shape(self.row_counts(), self.payload_counts())
    }

    /// The real typed owner header and used rows/payload elements for this target ABI.
    /// Inline corrections are already part of StoredSkin. Owner infrastructure and unused
    /// allocator capacity belong to retained admission rather than canonical bytes.
    pub(in crate::canonical_scene::store) fn canonical_bytes_for_shape(
        rows: [u64; 7],
        payloads: [u64; 10],
    ) -> Result<u64, StorePlanError> {
        let counts = [
            rows[0],
            rows[1],
            rows[2],
            rows[3],
            rows[4],
            rows[5],
            rows[6],
            payloads[0],
            payloads[1],
            payloads[2],
            payloads[3],
            payloads[4],
            payloads[5],
            payloads[6],
            payloads[7],
            payloads[8],
            payloads[9],
        ];
        let widths = [
            std::mem::size_of::<StoredSkin>(),
            std::mem::size_of::<StoredLogicalMorph>(),
            std::mem::size_of::<StoredMorphDefinition>(),
            std::mem::size_of::<StoredPrimitiveDeformation>(),
            std::mem::size_of::<StoredMorphTarget>(),
            std::mem::size_of::<StoredMorphDelta>(),
            std::mem::size_of::<StoredMeshInstanceDeformation>(),
            std::mem::size_of::<StoredNodeIndex>(),
            std::mem::size_of::<Mat4>(),
            std::mem::size_of::<u8>(),
            std::mem::size_of::<u32>(),
            std::mem::size_of::<u32>(),
            std::mem::size_of::<f32>(),
            std::mem::size_of::<u32>(),
            std::mem::size_of::<f32>(),
            std::mem::size_of::<f32>(),
            std::mem::size_of::<u32>(),
        ];
        let header = u64::try_from(std::mem::size_of::<DeformationStorage>())
            .map_err(|_| StorePlanError::SizeOverflow)?;
        counts
            .into_iter()
            .zip(widths)
            .try_fold(header, |sum, (count, width)| {
                let width = u64::try_from(width).map_err(|_| StorePlanError::SizeOverflow)?;
                count
                    .checked_mul(width)
                    .and_then(|bytes| sum.checked_add(bytes))
                    .ok_or(StorePlanError::SizeOverflow)
            })
    }
}

impl DeformationConstruction<'_, '_> {
    /// The caller admits all seventeen capacities and the retained owner before entering.
    /// Each local qualification runs inside the action that writes its final row or pool cell.
    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        self,
        mut control: C,
    ) -> DeformationBuildResult<(DeformationStorage, u64, u64), C::Error> {
        let builder = DeformationStorageBuilder {
            capacities: self
                .capacities()
                .map_err(|_| TypedStorageBuildError::Invariant)?,
        };
        let mut storage = builder.allocate()?;
        let rows = self.shape.row_counts();
        for (index, &skin) in self.input.skins().iter().enumerate() {
            builder.write_skin(
                &mut storage,
                index,
                skin,
                self.canonical_index_by_local,
                &mut control,
            )?;
        }
        let definition_count = self.input.morph_target_definitions().len() as u32;
        for logical_mesh in 0..rows[LOGICAL_MORPHS] as usize {
            let authored = self.input.logical_meshes().get(logical_mesh).copied();
            let expected_offset = storage.morph_definitions.len() as u32;
            let weights_start = storage.morph_weights.len();
            let definitions = authored.map(|row| row.definitions());
            write(
                &mut storage.logical_morphs,
                builder.capacities[LOGICAL_MORPHS],
                &mut control,
                || {
                    let (offset, count, weight_count) = match authored {
                        None => (expected_offset, 0, 0),
                        Some(row) => {
                            let range = row.definitions();
                            let end = u64::from(range.offset()) + u64::from(range.count());
                            if range.offset() != expected_offset {
                                return Err(Semantic::MorphDefinitionRangeOrder {
                                    logical_mesh,
                                    expected: expected_offset,
                                    actual: range.offset(),
                                }
                                .into());
                            }
                            if end > u64::from(definition_count) {
                                return Err(Semantic::MorphDefinitionRangeOutOfRange {
                                    logical_mesh,
                                    offset: range.offset(),
                                    end,
                                    definition_count,
                                }
                                .into());
                            }
                            if row.default_weights().len() != range.count() as usize {
                                return Err(Semantic::LogicalMorphWidthMismatch {
                                    logical_mesh,
                                    definition_count: range.count(),
                                    default_count: row.default_weights().len(),
                                }
                                .into());
                            }
                            (range.offset(), range.count(), row.default_weights().len())
                        }
                    };
                    let owned = offset + count;
                    if logical_mesh + 1 == self.geometry.logical_meshes().len()
                        && owned != definition_count
                    {
                        return Err(Semantic::UnownedMorphDefinitions {
                            owned,
                            definition_count,
                        }
                        .into());
                    }
                    Ok(StoredLogicalMorph {
                        definitions: TableRange::new(offset as usize, count as usize),
                        default_weights: TableRange::new(weights_start, weight_count),
                    })
                },
            )?;
            if let Some(authored) = authored {
                for (target, &weight) in authored.default_weights().iter().enumerate() {
                    write(
                        &mut storage.morph_weights,
                        builder.capacities[MORPH_WEIGHTS],
                        &mut control,
                        || {
                            if !weight.is_finite() {
                                return Err(Semantic::NonFiniteDefaultMorphWeight {
                                    logical_mesh,
                                    target,
                                }
                                .into());
                            }
                            Ok(weight)
                        },
                    )?;
                }
            }
            if let Some(definitions) = definitions {
                let start = definitions.offset() as usize;
                let end = start + definitions.count() as usize;
                let source = self
                    .input
                    .morph_target_definitions()
                    .get(start..end)
                    .ok_or(TypedStorageBuildError::Invariant)?;
                for (target, &definition) in source.iter().enumerate() {
                    let name = definition.name();
                    let name_start = storage.names.len();
                    write(
                        &mut storage.morph_definitions,
                        builder.capacities[MORPH_DEFINITIONS],
                        &mut control,
                        || {
                            check_name_length(name).map_err(|source| {
                                Semantic::InvalidMorphTargetName {
                                    logical_mesh,
                                    target,
                                    source,
                                }
                            })?;
                            Ok(StoredMorphDefinition {
                                logical_mesh: StoredLogicalMeshIndex(logical_mesh as u32),
                                target_ordinal: target as u32,
                                stable_identity: definition.identity(),
                                name: name_range(name_start, name),
                            })
                        },
                    )?;
                    append_checked_name(
                        &mut storage.names,
                        builder.capacities[NAMES],
                        name,
                        &mut control,
                        |source| Semantic::InvalidMorphTargetName {
                            logical_mesh,
                            target,
                            source,
                        },
                    )?;
                }
            }
        }
        if self.geometry.logical_meshes().is_empty() && definition_count != 0 {
            // There is no logical row into which this ownership check can be folded. A rejected
            // source still completes its real semantic action, without allocating a fake row.
            return control
                .run_unit(|| {
                    Err(Semantic::UnownedMorphDefinitions {
                        owned: 0,
                        definition_count,
                    }
                    .into())
                })
                .map_err(TypedStorageBuildError::Control)?;
        }
        for primitive in 0..rows[PRIMITIVES] as usize {
            builder.write_primitive(
                &mut storage,
                primitive,
                self.input.primitives().get(primitive).copied(),
                &mut control,
            )?;
        }
        for instance in 0..rows[MESH_INSTANCES] as usize {
            let authored = self.input.mesh_instances().get(instance).copied();
            let weight_start = storage.morph_weights.len();
            write(
                &mut storage.mesh_instances,
                builder.capacities[MESH_INSTANCES],
                &mut control,
                || {
                    let skin = match authored.map(|row| row.skin()) {
                        None | Some(Presence::Absent) => None,
                        Some(Presence::Present(skin)) => Some(StoredSkinIndex(skin.index())),
                    };
                    let morph_weights = match authored.map(|row| row.morph_weights()) {
                        None | Some(Presence::Absent) => None,
                        Some(Presence::Present(weights)) => {
                            Some(TableRange::new(weight_start, weights.len()))
                        }
                    };
                    Ok(StoredMeshInstanceDeformation {
                        skin,
                        morph_weights,
                    })
                },
            )?;
            if let Some(authored) = authored
                && let Presence::Present(weights) = authored.morph_weights()
            {
                for (target, &weight) in weights.iter().enumerate() {
                    write(
                        &mut storage.morph_weights,
                        builder.capacities[MORPH_WEIGHTS],
                        &mut control,
                        || {
                            if !weight.is_finite() {
                                return Err(Semantic::NonFiniteInstanceMorphWeight {
                                    instance,
                                    target,
                                }
                                .into());
                            }
                            Ok(weight)
                        },
                    )?;
                }
            }
        }
        let (bytes, allocations) = builder.finish(&storage)?;
        Ok((storage, bytes, allocations))
    }
}

struct DeformationStorageBuilder {
    capacities: [CapacityPlan; 17],
}

impl DeformationStorageBuilder {
    fn allocate<E>(&self) -> BuildResult<DeformationStorage, E> {
        Ok(DeformationStorage {
            skins: allocate(self.capacities[SKINS])?,
            logical_morphs: allocate(self.capacities[LOGICAL_MORPHS])?,
            morph_definitions: allocate(self.capacities[MORPH_DEFINITIONS])?,
            primitives: allocate(self.capacities[PRIMITIVES])?,
            morph_targets: allocate(self.capacities[MORPH_TARGETS])?,
            morph_deltas: allocate(self.capacities[MORPH_DELTAS])?,
            mesh_instances: allocate(self.capacities[MESH_INSTANCES])?,
            joints: allocate(self.capacities[JOINTS])?,
            inverse_bind_matrices: allocate(self.capacities[INVERSE_BIND_MATRICES])?,
            names: allocate(self.capacities[NAMES])?,
            influence_vertex_offsets: allocate(self.capacities[INFLUENCE_VERTEX_OFFSETS])?,
            influence_joints: allocate(self.capacities[INFLUENCE_JOINTS])?,
            influence_weights: allocate(self.capacities[INFLUENCE_WEIGHTS])?,
            influence_source_orders: allocate(self.capacities[INFLUENCE_SOURCE_ORDERS])?,
            morph_weights: allocate(self.capacities[MORPH_WEIGHTS])?,
            morph_values: allocate(self.capacities[MORPH_VALUES])?,
            morph_sparse_indices: allocate(self.capacities[MORPH_SPARSE_INDICES])?,
        })
    }

    fn write_skin<C: TypedStorageBuildControl>(
        &self,
        storage: &mut DeformationStorage,
        skin_index: usize,
        skin: SkinAuthoring<'_>,
        node_map: &[u32],
        control: &mut C,
    ) -> DeformationBuildResult<(), C::Error> {
        let name_start = storage.names.len();
        let joint_start = storage.joints.len();
        let bind_start = storage.inverse_bind_matrices.len();
        write_bounded(
            &mut storage.skins,
            self.capacities[SKINS],
            control,
            16,
            || {
                check_name_length(skin.name()).map_err(|source| Semantic::InvalidSkinName {
                    skin: skin_index,
                    source,
                })?;
                if skin.joints().len() != skin.inverse_bind_matrices().len() {
                    return Err(Semantic::InverseBindCountMismatch {
                        skin: skin_index,
                        joint_count: skin.joints().len(),
                        inverse_bind_count: skin.inverse_bind_matrices().len(),
                    }
                    .into());
                }
                check_skin_spaces(skin_index, skin.matrix_spaces())?;
                let skeleton_root = match skin.skeleton_root() {
                    Presence::Absent => None,
                    Presence::Present(root) => Some(project_node(
                        root.index(),
                        node_map,
                        Semantic::SkeletonRootOutOfRange {
                            skin: skin_index,
                            node: root.index(),
                            node_count: node_map.len(),
                        },
                    )?),
                };
                Ok(StoredSkin {
                    name: name_range(name_start, skin.name()),
                    joints: TableRange::new(joint_start, skin.joints().len()),
                    inverse_bind_matrices: TableRange::new(
                        bind_start,
                        skin.inverse_bind_matrices().len(),
                    ),
                    skeleton_root,
                    matrix_spaces: skin.matrix_spaces(),
                })
            },
        )?;
        append_checked_name(
            &mut storage.names,
            self.capacities[NAMES],
            skin.name(),
            control,
            |source| Semantic::InvalidSkinName {
                skin: skin_index,
                source,
            },
        )?;
        for (joint, &node) in skin.joints().iter().enumerate() {
            write(
                &mut storage.joints,
                self.capacities[JOINTS],
                control,
                || {
                    project_node(
                        node.index(),
                        node_map,
                        Semantic::JointNodeOutOfRange {
                            skin: skin_index,
                            joint,
                            node: node.index(),
                            node_count: node_map.len(),
                        },
                    )
                },
            )?;
        }
        for (joint, &matrix) in skin.inverse_bind_matrices().iter().enumerate() {
            write_bounded(
                &mut storage.inverse_bind_matrices,
                self.capacities[INVERSE_BIND_MATRICES],
                control,
                16,
                || {
                    if !matrix.is_finite() {
                        return Err(Semantic::NonFiniteInverseBind {
                            skin: skin_index,
                            joint,
                        }
                        .into());
                    }
                    if !matrix.is_affine() {
                        return Err(Semantic::NonAffineInverseBind {
                            skin: skin_index,
                            joint,
                        }
                        .into());
                    }
                    Ok(matrix)
                },
            )?;
        }
        Ok(())
    }

    fn write_primitive<C: TypedStorageBuildControl>(
        &self,
        storage: &mut DeformationStorage,
        primitive: usize,
        authored: Option<PrimitiveDeformationAuthoring<'_>>,
        control: &mut C,
    ) -> DeformationBuildResult<(), C::Error> {
        let rows = match authored.map(|row| row.influences()) {
            None | Some(Presence::Absent) => None,
            Some(Presence::Present(rows)) => Some(rows),
        };
        let target_start = storage.morph_targets.len();
        let targets = authored.map_or(&[][..], |row| row.morph_targets());
        let influences = rows.map(|rows| StoredInfluenceRows {
            vertex_offsets: TableRange::new(
                storage.influence_vertex_offsets.len(),
                rows.vertex_offsets().len(),
            ),
            influences: TableRange::new(storage.influence_joints.len(), rows.influences().len()),
        });
        write(
            &mut storage.primitives,
            self.capacities[PRIMITIVES],
            control,
            || {
                Ok(StoredPrimitiveDeformation {
                    influences,
                    morph_targets: TableRange::new(target_start, targets.len()),
                })
            },
        )?;
        if let Some(rows) = rows {
            self.write_influences(storage, primitive, rows, control)?;
        }
        for (target, &authored_target) in targets.iter().enumerate() {
            let target_index = StoredMorphTargetIndex(storage.morph_targets.len() as u32);
            let delta_start = storage.morph_deltas.len();
            write(
                &mut storage.morph_targets,
                self.capacities[MORPH_TARGETS],
                control,
                || {
                    Ok(StoredMorphTarget {
                        primitive: primitive as u32,
                        target_ordinal: target as u32,
                        deltas: TableRange::new(delta_start, authored_target.deltas().len()),
                    })
                },
            )?;
            let mut previous = None;
            for (delta, &authored_delta) in authored_target.deltas().iter().enumerate() {
                self.write_delta(
                    storage,
                    primitive,
                    target,
                    delta,
                    target_index,
                    authored_delta,
                    previous,
                    control,
                )?;
                previous = Some(semantic_ordinal(authored_delta.semantic()));
            }
        }
        Ok(())
    }

    fn write_influences<C: TypedStorageBuildControl>(
        &self,
        storage: &mut DeformationStorage,
        primitive: usize,
        rows: InfluenceRowsAuthoring<'_>,
        control: &mut C,
    ) -> DeformationBuildResult<(), C::Error> {
        let influence_count = rows.influences().len() as u32;
        let offsets = rows.vertex_offsets();
        for (position, &offset) in offsets.iter().enumerate() {
            write(
                &mut storage.influence_vertex_offsets,
                self.capacities[INFLUENCE_VERTEX_OFFSETS],
                control,
                || {
                    if position == 0 && offset != 0 {
                        return Err(Semantic::InfluenceFirstOffset {
                            primitive,
                            actual: offset,
                        }
                        .into());
                    }
                    if offset > influence_count {
                        return Err(Semantic::InfluenceOffsetOutOfRange {
                            primitive,
                            position,
                            offset,
                            influence_count,
                        }
                        .into());
                    }
                    if position != 0 && offsets[position - 1] > offset {
                        return Err(Semantic::InfluenceOffsetOrder {
                            primitive,
                            position,
                            previous: offsets[position - 1],
                            current: offset,
                        }
                        .into());
                    }
                    if position + 1 == offsets.len() && offset != influence_count {
                        return Err(Semantic::InfluenceFinalOffset {
                            primitive,
                            expected: influence_count,
                            actual: offset,
                        }
                        .into());
                    }
                    Ok(offset)
                },
            )?;
        }
        for (influence, &value) in rows.influences().iter().enumerate() {
            write(
                &mut storage.influence_joints,
                self.capacities[INFLUENCE_JOINTS],
                control,
                || Ok(value.joint()),
            )?;
            write(
                &mut storage.influence_weights,
                self.capacities[INFLUENCE_WEIGHTS],
                control,
                || {
                    if !value.weight().is_finite() {
                        return Err(Semantic::NonFiniteInfluenceWeight {
                            primitive,
                            influence,
                        }
                        .into());
                    }
                    if value.weight() < 0.0 {
                        return Err(Semantic::NegativeInfluenceWeight {
                            primitive,
                            influence,
                        }
                        .into());
                    }
                    Ok(value.weight())
                },
            )?;
            write(
                &mut storage.influence_source_orders,
                self.capacities[INFLUENCE_SOURCE_ORDERS],
                control,
                || Ok(value.source_order()),
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn write_delta<C: TypedStorageBuildControl>(
        &self,
        storage: &mut DeformationStorage,
        primitive: usize,
        target: usize,
        delta: usize,
        target_index: StoredMorphTargetIndex,
        authored: MorphDeltaAuthoring<'_>,
        previous: Option<u8>,
        control: &mut C,
    ) -> DeformationBuildResult<(), C::Error> {
        let semantic = authored.semantic();
        let value_start = storage.morph_values.len();
        let index_start = storage.morph_sparse_indices.len();
        write(
            &mut storage.morph_deltas,
            self.capacities[MORPH_DELTAS],
            control,
            || {
                let ordinal = semantic_ordinal(semantic);
                if let Some(previous) = previous {
                    if previous == ordinal {
                        return Err(Semantic::DuplicateMorphSemantic {
                            primitive,
                            target,
                            delta,
                            semantic,
                        }
                        .into());
                    }
                    if previous > ordinal {
                        return Err(Semantic::MorphSemanticOrder {
                            primitive,
                            target,
                            delta,
                        }
                        .into());
                    }
                }
                let payload = match authored.payload() {
                    MorphDeltaPayloadAuthoring::Dense { values } => {
                        StoredMorphDeltaPayload::Dense(TableRange::new(value_start, values.len()))
                    }
                    MorphDeltaPayloadAuthoring::Sparse {
                        logical_count,
                        indices,
                        values,
                    } => {
                        if indices.len().checked_mul(3) != Some(values.len()) {
                            return Err(Semantic::SparseMorphScalarCount {
                                primitive,
                                target,
                                semantic,
                                index_count: indices.len(),
                                actual: values.len(),
                            }
                            .into());
                        }
                        StoredMorphDeltaPayload::Sparse {
                            logical_count,
                            indices: TableRange::new(index_start, indices.len()),
                            values: TableRange::new(value_start, values.len()),
                        }
                    }
                };
                Ok(StoredMorphDelta {
                    target: target_index,
                    semantic,
                    payload,
                })
            },
        )?;
        let values = match authored.payload() {
            MorphDeltaPayloadAuthoring::Dense { values } => values,
            MorphDeltaPayloadAuthoring::Sparse {
                logical_count,
                indices,
                values,
            } => {
                for (element, &index) in indices.iter().enumerate() {
                    write(
                        &mut storage.morph_sparse_indices,
                        self.capacities[MORPH_SPARSE_INDICES],
                        control,
                        || {
                            if index >= logical_count {
                                return Err(Semantic::SparseMorphIndexOutOfRange {
                                    primitive,
                                    target,
                                    semantic,
                                    element,
                                    index,
                                    logical_count,
                                }
                                .into());
                            }
                            if element != 0 && indices[element - 1] >= index {
                                return Err(Semantic::SparseMorphIndexOrder {
                                    primitive,
                                    target,
                                    semantic,
                                    element,
                                }
                                .into());
                            }
                            Ok(index)
                        },
                    )?;
                }
                values
            }
        };
        for (scalar, &value) in values.iter().enumerate() {
            write(
                &mut storage.morph_values,
                self.capacities[MORPH_VALUES],
                control,
                || {
                    if !value.is_finite() {
                        return Err(Semantic::NonFiniteMorphDelta {
                            primitive,
                            target,
                            semantic,
                            scalar,
                        }
                        .into());
                    }
                    Ok(value)
                },
            )?;
        }
        Ok(())
    }

    fn finish<E>(&self, storage: &DeformationStorage) -> BuildResult<(u64, u64), E> {
        backing_totals([
            finish(&storage.skins, self.capacities[SKINS])?,
            finish(&storage.logical_morphs, self.capacities[LOGICAL_MORPHS])?,
            finish(
                &storage.morph_definitions,
                self.capacities[MORPH_DEFINITIONS],
            )?,
            finish(&storage.primitives, self.capacities[PRIMITIVES])?,
            finish(&storage.morph_targets, self.capacities[MORPH_TARGETS])?,
            finish(&storage.morph_deltas, self.capacities[MORPH_DELTAS])?,
            finish(&storage.mesh_instances, self.capacities[MESH_INSTANCES])?,
            finish(&storage.joints, self.capacities[JOINTS])?,
            finish(
                &storage.inverse_bind_matrices,
                self.capacities[INVERSE_BIND_MATRICES],
            )?,
            finish(&storage.names, self.capacities[NAMES])?,
            finish(
                &storage.influence_vertex_offsets,
                self.capacities[INFLUENCE_VERTEX_OFFSETS],
            )?,
            finish(&storage.influence_joints, self.capacities[INFLUENCE_JOINTS])?,
            finish(
                &storage.influence_weights,
                self.capacities[INFLUENCE_WEIGHTS],
            )?,
            finish(
                &storage.influence_source_orders,
                self.capacities[INFLUENCE_SOURCE_ORDERS],
            )?,
            finish(&storage.morph_weights, self.capacities[MORPH_WEIGHTS])?,
            finish(&storage.morph_values, self.capacities[MORPH_VALUES])?,
            finish(
                &storage.morph_sparse_indices,
                self.capacities[MORPH_SPARSE_INDICES],
            )?,
        ])
    }
}

/// Capacity is checked before control admits the action; a semantic error returned by that
/// action consumes its completed unit, while interruption/unwind leaves only the executed prefix.
fn write<T, C: TypedStorageBuildControl>(
    values: &mut Vec<T>,
    capacity: CapacityPlan,
    control: &mut C,
    value: impl FnOnce() -> DeformationBuildResult<T, C::Error>,
) -> DeformationBuildResult<(), C::Error> {
    write_bounded(values, capacity, control, 1, value)
}

fn write_bounded<T, C: TypedStorageBuildControl>(
    values: &mut Vec<T>,
    capacity: CapacityPlan,
    control: &mut C,
    max_cost: u16,
    value: impl FnOnce() -> DeformationBuildResult<T, C::Error>,
) -> DeformationBuildResult<(), C::Error> {
    if values.len() >= capacity.desired_capacity() || values.len() == values.capacity() {
        return Err(TypedStorageBuildError::Invariant.into());
    }
    control
        .run_bounded_unit(max_cost, || {
            values.push(value()?);
            Ok(())
        })
        .map_err(TypedStorageBuildError::Control)?
}

fn project_node<E>(
    node: u32,
    node_map: &[u32],
    error: Semantic,
) -> DeformationBuildResult<StoredNodeIndex, E> {
    let canonical = *node_map.get(node as usize).ok_or(error)?;
    if canonical == 0 {
        return Err(TypedStorageBuildError::Invariant.into());
    }
    Ok(StoredNodeIndex(canonical))
}

fn check_skin_spaces(skin: usize, spaces: SkinMatrixSpaces) -> Result<(), Semantic> {
    let canonical = SkinMatrixSpaces::canonical();
    if spaces.input_position() != canonical.input_position()
        || spaces.inverse_bind_from() != canonical.inverse_bind_from()
        || spaces.inverse_bind_to() != canonical.inverse_bind_to()
        || spaces.current_joint_from() != canonical.current_joint_from()
        || spaces.current_joint_to() != canonical.current_joint_to()
        || spaces.output_position() != canonical.output_position()
    {
        return Err(Semantic::NonCanonicalSkinMatrixSpaces { skin });
    }
    if let Some(correction) = spaces.correction() {
        if correction.from() != spaces.input_position()
            || correction.to() != spaces.output_position()
        {
            return Err(Semantic::ContradictorySkinCorrectionSpaces {
                skin,
                from: correction.from(),
                to: correction.to(),
                expected_from: spaces.input_position(),
                expected_to: spaces.output_position(),
            });
        }
        if !correction.matrix().is_finite() {
            return Err(Semantic::NonFiniteSkinCorrection { skin });
        }
        if !correction.matrix().is_affine() {
            return Err(Semantic::NonAffineSkinCorrection { skin });
        }
    }
    Ok(())
}

fn check_name_length(name: Presence<&str>) -> Result<(), EntityNameError> {
    if let Presence::Present(name) = name
        && name.len() > MAX_ENTITY_NAME_BYTES
    {
        return Err(EntityNameError::TooLong {
            actual: name.len(),
            maximum: MAX_ENTITY_NAME_BYTES,
        });
    }
    Ok(())
}

fn name_range(start: usize, name: Presence<&str>) -> Option<TextRange> {
    match name {
        Presence::Absent => None,
        Presence::Present(name) => Some(TextRange(TableRange::new(start, name.len()))),
    }
}

fn append_checked_name<C: TypedStorageBuildControl>(
    values: &mut Vec<u8>,
    capacity: CapacityPlan,
    name: Presence<&str>,
    control: &mut C,
    error: impl Fn(EntityNameError) -> Semantic,
) -> DeformationBuildResult<(), C::Error> {
    if let Presence::Present(name) = name {
        for (offset, character) in name.char_indices() {
            for &byte in &name.as_bytes()[offset..offset + character.len_utf8()] {
                if values.len() >= capacity.desired_capacity() || values.len() == values.capacity()
                {
                    return Err(TypedStorageBuildError::Invariant.into());
                }
                control
                    .run_string_unit(|| -> DeformationBuildResult<(), C::Error> {
                        if character.is_control() {
                            return Err(error(EntityNameError::ControlCharacter { offset }).into());
                        }
                        values.push(byte);
                        Ok(())
                    })
                    .map_err(TypedStorageBuildError::Control)??;
            }
        }
    }
    Ok(())
}

const fn semantic_ordinal(semantic: MorphDeltaSemantic) -> u8 {
    match semantic {
        MorphDeltaSemantic::Position => 0,
        MorphDeltaSemantic::Normal => 1,
        MorphDeltaSemantic::Tangent => 2,
    }
}

fn lengths<const N: usize>(counts: [usize; N]) -> Result<[u64; N], StorePlanError> {
    let mut lengths = [0; N];
    for (index, count) in counts.into_iter().enumerate() {
        lengths[index] = u64::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?;
    }
    Ok(lengths)
}
