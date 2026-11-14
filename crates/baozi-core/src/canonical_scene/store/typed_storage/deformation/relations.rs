//! Actual deformation relations, with scoped numeric sizing and caller-owned algorithm scratch.
//!
//! Writers qualify names, matrices, weights, scalar values, CSR shape, and sparse indices. This
//! pass checks destination relationships and the two real reductions: permutations and palettes.

use thiserror::Error;

use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::canonical_scene::store::typed_storage::{
    GeometryStorage, NodeStorage, StoredAttributeSemantic,
};
use crate::deform::MorphDeltaSemantic;

use super::error::{DeformationAuthoringLimit, DeformationAuthoringSemanticError};
use super::*;

#[cfg(test)]
mod tests;

#[derive(Debug, Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum DeformationRelationError {
    #[error(transparent)]
    Semantic(DeformationAuthoringSemanticError),
    #[error("deformation relation invariant failed")]
    Invariant,
}

impl DeformationRelationError {
    pub(in crate::canonical_scene::store) fn into_authoring(
        self,
    ) -> Option<DeformationAuthoringSemanticError> {
        match self {
            Self::Semantic(error) => Some(error),
            Self::Invariant => None,
        }
    }
}

impl From<DeformationAuthoringSemanticError> for DeformationRelationError {
    fn from(error: DeformationAuthoringSemanticError) -> Self {
        Self::Semantic(error)
    }
}

/// The first location attaining the largest palette index within one logical mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct PaletteJointLocation {
    pub(in crate::canonical_scene::store) primitive: u32,
    pub(in crate::canonical_scene::store) influence: u32,
    pub(in crate::canonical_scene::store) palette_joint: u32,
}

/// Ephemeral lengths and executed/remaining action totals, never a stored Scene schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct DeformationRelationRequirements {
    pub(in crate::canonical_scene::store) palette_maxima: usize,
    pub(in crate::canonical_scene::store) uniqueness_marks: usize,
    pub(in crate::canonical_scene::store) sizing_work: u64,
    relation_work: u64,
}

impl DeformationRelationRequirements {
    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn initialization_work_units(self) -> Option<u64> {
        u64::try_from(self.palette_maxima)
            .ok()?
            .checked_add(u64::try_from(self.uniqueness_marks).ok()?)
    }

    pub(in crate::canonical_scene::store) const fn relation_work(self) -> u64 {
        self.relation_work
    }
}

pub(in crate::canonical_scene::store) struct DeformationRelationScratch<'scratch> {
    pub(in crate::canonical_scene::store) palette_maxima:
        &'scratch mut [Option<PaletteJointLocation>],
    pub(in crate::canonical_scene::store) uniqueness_marks: &'scratch mut [u64],
}

impl<'scratch> DeformationRelationScratch<'scratch> {
    pub(in crate::canonical_scene::store) const fn new(
        palette_maxima: &'scratch mut [Option<PaletteJointLocation>],
        uniqueness_marks: &'scratch mut [u64],
    ) -> Self {
        Self {
            palette_maxima,
            uniqueness_marks,
        }
    }

    /// Production initializes the admitted buffers through its scoped scratch owner.
    #[cfg(test)]
    fn initialize<C: TypedStorageValidationControl>(
        &mut self,
        control: &mut C,
    ) -> Result<bool, C::Error> {
        for maximum in self.palette_maxima.iter_mut() {
            if control.run_unit(|| *maximum = None)? != Some(()) {
                return Ok(false);
            }
        }
        for mark in self.uniqueness_marks.iter_mut() {
            if control.run_unit(|| *mark = 0)? != Some(()) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

// None means that control did not run the action. Semantic errors retain the inner typed channel;
// only an omitted action becomes false. Private range/shape failures use Invariant explicitly.
macro_rules! relation_action {
    ($control:expr, $action:expr) => {
        match $control.run_unit($action)? {
            Some(Ok(value)) => value,
            Some(Err(error)) => return Ok(Err(error)),
            None => return Ok(Ok(false)),
        }
    };
}

impl DeformationStorage {
    /// Run only after real Validate entry. Each actual descriptor or CSR boundary-pair visit is
    /// admitted against the same remaining Scene allowance before entering original control.
    /// Ws = logical rows + primitive descriptors + CSR vertex groups.
    pub(in crate::canonical_scene::store) fn relation_requirements<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        remaining_work: u64,
    ) -> Result<Result<DeformationRelationRequirements, DeformationRelationError>, C::Error> {
        let mut sizing_work = 0_u64;
        let mut uniqueness_marks = 0_usize;
        let mut groups = 0_u64;
        for logical in &self.logical_morphs {
            let width = match sizing_action(control, remaining_work, &mut sizing_work, || {
                Ok(actual(logical.definitions.get(&self.morph_definitions))?.len())
            })? {
                Ok(width) => width,
                Err(error) => return Ok(Err(error)),
            };
            uniqueness_marks = uniqueness_marks.max(width);
        }
        for primitive in &self.primitives {
            let rows = match sizing_action(control, remaining_work, &mut sizing_work, || {
                primitive
                    .influences
                    .map(|rows| -> Result<_, DeformationRelationError> {
                        let influences = actual(rows.influences.get(&self.influence_joints))?;
                        Ok((
                            actual(rows.vertex_offsets.get(&self.influence_vertex_offsets))?,
                            influences.len(),
                        ))
                    })
                    .transpose()
            })? {
                Ok(rows) => rows,
                Err(error) => return Ok(Err(error)),
            };
            if let Some((offsets, influence_count)) = rows {
                for pair in offsets.windows(2) {
                    let width =
                        match sizing_action(control, remaining_work, &mut sizing_work, || {
                            let start = actual(usize::try_from(pair[0]).ok())?;
                            let end = actual(usize::try_from(pair[1]).ok())?;
                            actual(end.checked_sub(start).filter(|_| end <= influence_count))
                        })? {
                            Ok(width) => width,
                            Err(error) => return Ok(Err(error)),
                        };
                    uniqueness_marks = uniqueness_marks.max(width);
                    let Some(next) = groups.checked_add(1) else {
                        return Ok(Err(DeformationRelationError::Invariant));
                    };
                    groups = next;
                }
            }
        }
        // Every remaining loop is over these actual rows/pools, plus the groups just measured.
        // Roots belong to their skin descriptor action; no matrix/scalar/name/index scan remains.
        let relation_work = [
            self.skins.len(),
            self.joints.len(),
            self.logical_morphs.len(),
            self.morph_definitions.len(),
            self.primitives.len(),
            self.influence_joints.len(),
            self.morph_targets.len(),
            self.morph_deltas.len(),
            self.mesh_instances.len(),
        ]
        .into_iter()
        .try_fold(groups, |total, count| {
            total.checked_add(u64::try_from(count).ok()?)
        });
        let Some(relation_work) = relation_work else {
            return Ok(Err(DeformationRelationError::Invariant));
        };
        Ok(Ok(DeformationRelationRequirements {
            palette_maxima: if self.influence_joints.is_empty() {
                0
            } else {
                self.logical_morphs.len()
            },
            uniqueness_marks,
            sizing_work,
            relation_work,
        }))
    }

    /// Wr = skins + joints + logical rows + definitions + primitives + CSR groups + influences
    ///    + targets + deltas + instances. Scratch initialization is admitted and charged separately.
    pub(in crate::canonical_scene::store) fn validate_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        nodes: &NodeStorage,
        geometry: &GeometryStorage,
        scratch: &mut DeformationRelationScratch<'_>,
    ) -> Result<Result<bool, DeformationRelationError>, C::Error> {
        let implicit_default = self.is_implicit_default();
        for (table, expected, actual_count) in [
            (
                "logical morphs",
                geometry.logical_meshes().len(),
                self.logical_morphs.len(),
            ),
            (
                "primitive deformation",
                geometry.primitives().len(),
                self.primitives.len(),
            ),
            (
                "mesh instance deformation",
                geometry.mesh_instances().len(),
                self.mesh_instances.len(),
            ),
        ] {
            if !implicit_default && expected != actual_count {
                let Ok(expected) = u32::try_from(expected) else {
                    return Ok(Err(DeformationRelationError::Invariant));
                };
                return Ok(Err(
                    DeformationAuthoringSemanticError::GeometryTableCardinality {
                        table,
                        expected,
                        actual: actual_count,
                    }
                    .into(),
                ));
            }
        }
        let palette_count = if self.influence_joints.is_empty() {
            0
        } else {
            self.logical_morphs.len()
        };
        if nodes.nodes.is_empty() || scratch.palette_maxima.len() != palette_count {
            return Ok(Err(DeformationRelationError::Invariant));
        }
        match self.validate_skin_relations(control, nodes)? {
            Ok(true) => {}
            other => return Ok(other),
        }
        let mut uniqueness = Uniqueness::new(scratch.uniqueness_marks);
        match self.validate_mesh_relations(
            control,
            geometry,
            scratch.palette_maxima,
            &mut uniqueness,
        )? {
            Ok(true) => {}
            other => return Ok(other),
        }
        self.validate_instance_relations(control, geometry, scratch.palette_maxima)
    }

    fn validate_skin_relations<C: TypedStorageValidationControl>(
        &self,
        control: &mut C,
        nodes: &NodeStorage,
    ) -> Result<Result<bool, DeformationRelationError>, C::Error> {
        let node_count = nodes.nodes.len() - 1;
        for (skin_index, skin) in self.skins.iter().enumerate() {
            let joints = relation_action!(control, || {
                if let Some(root) = skin.skeleton_root
                    && !valid_node(root, nodes)
                {
                    return Err(DeformationAuthoringSemanticError::SkeletonRootOutOfRange {
                        skin: skin_index,
                        node: root.0,
                        node_count,
                    }
                    .into());
                }
                actual(skin.joints.get(&self.joints))
            });
            for (joint, &node) in joints.iter().enumerate() {
                relation_action!(control, || {
                    if !valid_node(node, nodes) {
                        return Err(DeformationAuthoringSemanticError::JointNodeOutOfRange {
                            skin: skin_index,
                            joint,
                            node: node.0,
                            node_count,
                        }
                        .into());
                    }
                    Ok(())
                });
            }
        }
        Ok(Ok(true))
    }

    fn validate_mesh_relations<C: TypedStorageValidationControl>(
        &self,
        control: &mut C,
        geometry: &GeometryStorage,
        palette_maxima: &mut [Option<PaletteJointLocation>],
        uniqueness: &mut Uniqueness<'_>,
    ) -> Result<Result<bool, DeformationRelationError>, C::Error> {
        for (mesh_index, logical) in self.logical_morphs.iter().enumerate() {
            let (definitions, primitives, marker) = relation_action!(control, || {
                let definitions = actual(logical.definitions.get(&self.morph_definitions))?;
                let mesh = actual(geometry.logical_meshes().get(mesh_index))?;
                let primitives = actual(mesh.primitives.checked(geometry.primitives().len()))?;
                actual(self.primitives.get(primitives.clone()))?;
                Ok((
                    definitions,
                    primitives,
                    uniqueness.begin_group(definitions.len())?,
                ))
            });
            let target_count = match u32::try_from(definitions.len()) {
                Ok(count) => count,
                Err(_) => return Ok(Err(DeformationRelationError::Invariant)),
            };
            for (target, definition) in definitions.iter().enumerate() {
                relation_action!(control, || {
                    let identity = definition.stable_identity.value();
                    if identity >= target_count {
                        return Err(
                            DeformationAuthoringSemanticError::MorphTargetIdentityOutOfRange {
                                logical_mesh: mesh_index,
                                target,
                                identity,
                                target_count,
                            }
                            .into(),
                        );
                    }
                    if !uniqueness.mark(identity, marker)? {
                        return Err(
                            DeformationAuthoringSemanticError::DuplicateMorphTargetIdentity {
                                logical_mesh: mesh_index,
                                target,
                                identity,
                            }
                            .into(),
                        );
                    }
                    Ok(())
                });
            }
            for primitive_index in primitives {
                let (targets, influences, vertex_count, base_fields) = relation_action!(
                    control,
                    || {
                        let primitive = actual(self.primitives.get(primitive_index))?;
                        let source = actual(geometry.primitives().get(primitive_index))?;
                        let targets = actual(primitive.morph_targets.get(&self.morph_targets))?;
                        if targets.len() != definitions.len() {
                            return Err(DeformationAuthoringSemanticError::PrimitiveMorphTargetCountMismatch {
                            primitive: primitive_index,
                            expected: target_count,
                            actual: targets.len(),
                        }
                        .into());
                        }
                        let attributes = actual(source.attributes.get(geometry.attributes()))?;
                        // Geometry relations run first. Sorted built-ins have a bounded prefix:
                        // Position, plus Vertex/Corner Normal and Tangent, independent of UV/customs.
                        let mut base_fields = [false; 3];
                        for attribute in attributes.iter().take(5) {
                            match attribute.semantic {
                                StoredAttributeSemantic::Position => base_fields[0] = true,
                                StoredAttributeSemantic::Normal => base_fields[1] = true,
                                StoredAttributeSemantic::Tangent => base_fields[2] = true,
                                _ => {}
                            }
                        }
                        let influences = primitive
                        .influences
                        .map(|rows| -> Result<_, DeformationRelationError> {
                            let offsets = actual(
                                rows.vertex_offsets.get(&self.influence_vertex_offsets),
                            )?;
                            let expected = u64::from(source.vertex_count) + 1;
                            if u64::try_from(offsets.len()).ok() != Some(expected) {
                                return Err(DeformationAuthoringSemanticError::InfluenceOffsetCountMismatch {
                                    primitive: primitive_index,
                                    expected,
                                    actual: offsets.len(),
                                }
                                .into());
                            }
                            let joints = actual(rows.influences.get(&self.influence_joints))?;
                            let orders = actual(rows.influences.get(&self.influence_source_orders))?;
                            Ok((offsets, joints, orders))
                        })
                        .transpose()?;
                        Ok((targets, influences, source.vertex_count, base_fields))
                    }
                );
                if let Some((offsets, joints, orders)) = influences {
                    for (vertex, pair) in offsets.windows(2).enumerate() {
                        let (range, marker) = relation_action!(control, || {
                            let start = actual(usize::try_from(pair[0]).ok())?;
                            let end = actual(usize::try_from(pair[1]).ok())?;
                            let range = start..end;
                            actual(joints.get(range.clone()))?;
                            Ok((range.clone(), uniqueness.begin_group(range.len())?))
                        });
                        let width = match u32::try_from(range.len()) {
                            Ok(width) => width,
                            Err(_) => return Ok(Err(DeformationRelationError::Invariant)),
                        };
                        for local in range {
                            relation_action!(control, || {
                                let order = *actual(orders.get(local))?;
                                let vertex = actual(u32::try_from(vertex).ok())?;
                                if order >= width {
                                    return Err(DeformationAuthoringSemanticError::InfluenceSourceOrderOutOfRange {
                                        primitive: primitive_index,
                                        vertex,
                                        influence: local,
                                        source_order: order,
                                        row_width: width,
                                    }
                                    .into());
                                }
                                if !uniqueness.mark(order, marker)? {
                                    return Err(DeformationAuthoringSemanticError::DuplicateInfluenceSourceOrder {
                                        primitive: primitive_index,
                                        vertex,
                                        source_order: order,
                                    }
                                    .into());
                                }
                                let joint = *actual(joints.get(local))?;
                                let maximum = actual(palette_maxima.get_mut(mesh_index))?;
                                if maximum.is_none_or(|maximum| joint > maximum.palette_joint) {
                                    *maximum = Some(PaletteJointLocation {
                                        primitive: actual(u32::try_from(primitive_index).ok())?,
                                        influence: actual(u32::try_from(local).ok())?,
                                        palette_joint: joint,
                                    });
                                }
                                Ok(())
                            });
                        }
                    }
                }
                for (target_index, target) in targets.iter().enumerate() {
                    let deltas = relation_action!(control, || {
                        actual(target.deltas.get(&self.morph_deltas))
                    });
                    for (delta_index, delta) in deltas.iter().enumerate() {
                        relation_action!(control, || {
                            if !base_fields[semantic_ordinal(delta.semantic)] {
                                return Err(
                                    DeformationAuthoringSemanticError::MorphBaseAttributeMissing {
                                        primitive: primitive_index,
                                        target: target_index,
                                        delta: delta_index,
                                        semantic: delta.semantic,
                                    }
                                    .into(),
                                );
                            }
                            match delta.payload {
                                StoredMorphDeltaPayload::Dense(values) => {
                                    let expected = u64::from(vertex_count) * 3;
                                    if u64::try_from(values.len()).ok() != Some(expected) {
                                        return Err(DeformationAuthoringSemanticError::DenseMorphScalarCount {
                                            primitive: primitive_index,
                                            target: target_index,
                                            semantic: delta.semantic,
                                            expected,
                                            actual: values.len(),
                                        }
                                        .into());
                                    }
                                }
                                StoredMorphDeltaPayload::Sparse { logical_count, .. } => {
                                    if logical_count != vertex_count {
                                        return Err(DeformationAuthoringSemanticError::SparseMorphLogicalCount {
                                            primitive: primitive_index,
                                            target: target_index,
                                            semantic: delta.semantic,
                                            expected: vertex_count,
                                            actual: logical_count,
                                        }
                                        .into());
                                    }
                                }
                            }
                            Ok(())
                        });
                    }
                }
            }
        }
        Ok(Ok(true))
    }

    fn validate_instance_relations<C: TypedStorageValidationControl>(
        &self,
        control: &mut C,
        geometry: &GeometryStorage,
        palette_maxima: &[Option<PaletteJointLocation>],
    ) -> Result<Result<bool, DeformationRelationError>, C::Error> {
        for (index, instance) in self.mesh_instances.iter().enumerate() {
            relation_action!(control, || {
                let source = actual(geometry.mesh_instances().get(index))?;
                let logical_index = actual(usize::try_from(source.logical_mesh.0).ok())?;
                let logical = actual(self.logical_morphs.get(logical_index))?;
                if let Some(skin_index) = instance.skin {
                    let Some(skin) = self.skins.get(skin_index.0 as usize) else {
                        return Err(DeformationAuthoringSemanticError::InstanceSkinOutOfRange {
                            instance: index,
                            skin: skin_index.0,
                            skin_count: actual(u32::try_from(self.skins.len()).ok())?,
                        }
                        .into());
                    };
                    if let Some(maximum) = palette_maxima.get(logical_index).copied().flatten()
                        && maximum.palette_joint as usize >= skin.joints.len()
                    {
                        return Err(DeformationAuthoringSemanticError::PaletteJointOutOfRange {
                            instance: index,
                            logical_mesh: source.logical_mesh.0,
                            skin: skin_index.0,
                            joint_count: actual(u32::try_from(skin.joints.len()).ok())?,
                            primitive: maximum.primitive,
                            influence: maximum.influence,
                            palette_joint: maximum.palette_joint,
                        }
                        .into());
                    }
                }
                if let Some(weights) = instance.morph_weights
                    && weights.len() != logical.definitions.len()
                {
                    return Err(DeformationAuthoringSemanticError::InstanceMorphWidth {
                        instance: index,
                        expected: actual(u32::try_from(logical.definitions.len()).ok())?,
                        actual: weights.len(),
                    }
                    .into());
                }
                Ok(())
            });
        }
        Ok(Ok(true))
    }
}

fn sizing_action<C: TypedStorageValidationControl, R>(
    control: &mut C,
    remaining_work: u64,
    sizing_work: &mut u64,
    action: impl FnOnce() -> Result<R, DeformationRelationError>,
) -> Result<Result<R, DeformationRelationError>, C::Error> {
    let Some(attempted) = sizing_work.checked_add(1) else {
        return Ok(Err(DeformationAuthoringSemanticError::AccountingOverflow {
            dimension: "deformation relation sizing work",
        }
        .into()));
    };
    if attempted > remaining_work {
        return Ok(Err(DeformationAuthoringSemanticError::LimitExceeded {
            limit: DeformationAuthoringLimit::Work,
            actual: attempted,
            maximum: remaining_work,
        }
        .into()));
    }
    match control.run_unit(action)? {
        Some(result) => {
            *sizing_work = attempted;
            Ok(result)
        }
        None => Ok(Err(DeformationRelationError::Invariant)),
    }
}

struct Uniqueness<'scratch> {
    marks: &'scratch mut [u64],
    next_marker: u64,
}

impl<'scratch> Uniqueness<'scratch> {
    fn new(marks: &'scratch mut [u64]) -> Self {
        Self {
            marks,
            next_marker: 1,
        }
    }

    fn begin_group(&mut self, width: usize) -> Result<u64, DeformationRelationError> {
        if width > self.marks.len() {
            return Err(DeformationRelationError::Invariant);
        }
        let marker = self.next_marker;
        self.next_marker = actual(marker.checked_add(1))?;
        Ok(marker)
    }

    fn mark(&mut self, ordinal: u32, marker: u64) -> Result<bool, DeformationRelationError> {
        let mark = actual(self.marks.get_mut(ordinal as usize))?;
        if *mark == marker {
            return Ok(false);
        }
        *mark = marker;
        Ok(true)
    }
}

fn actual<T>(value: Option<T>) -> Result<T, DeformationRelationError> {
    value.ok_or(DeformationRelationError::Invariant)
}

fn valid_node(index: StoredNodeIndex, nodes: &NodeStorage) -> bool {
    index.0 != 0 && (index.0 as usize) < nodes.nodes.len()
}

fn semantic_ordinal(semantic: MorphDeltaSemantic) -> usize {
    match semantic {
        MorphDeltaSemantic::Position => 0,
        MorphDeltaSemantic::Normal => 1,
        MorphDeltaSemantic::Tangent => 2,
    }
}
