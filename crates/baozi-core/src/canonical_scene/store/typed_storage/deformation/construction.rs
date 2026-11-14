//! Length-only measurement bound to the original deformation input and actual destinations.

use std::fmt;

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::input::deformation::{
    DeformationAuthoringBatch, MorphDeltaPayloadAuthoring,
};
use crate::canonical_scene::store::production::{CanonicalAuthoringControl, Presence};
use crate::canonical_scene::store::typed_storage::GeometryStorage;
use crate::{SCENE_VALIDATION_POLL_INTERVAL, SceneValidationLimits, SceneValidationWork};

use super::build::DeformationStorageShape;
use super::{
    DeformationAuthoringFailure, DeformationAuthoringLimit as Limit,
    DeformationAuthoringSemanticError as Semantic,
};

/// Only immutable source borrows and fixed numeric facts survive measurement. This value is
/// consumed by the final writer; it owns no row plans, scratch allocation, or reservation.
pub(in crate::canonical_scene::store) struct DeformationConstruction<'input, 'tables> {
    pub(super) input: DeformationAuthoringBatch<'input>,
    pub(super) geometry: &'tables GeometryStorage,
    pub(super) canonical_index_by_local: &'tables [u32],
    pub(super) shape: DeformationStorageShape,
    semantic_cells: u64,
    relations: u64,
    measured_work: u64,
}

impl fmt::Debug for DeformationConstruction<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeformationConstruction")
            .field("shape", &self.shape)
            .field("semantic_cells", &self.semantic_cells)
            .field("relations", &self.relations)
            .field("measured_work", &self.measured_work)
            .finish_non_exhaustive()
    }
}

impl<'input, 'tables> DeformationConstruction<'input, 'tables> {
    pub(in crate::canonical_scene::store) fn measure<C: CanonicalAuthoringControl>(
        input: DeformationAuthoringBatch<'input>,
        geometry: &'tables GeometryStorage,
        canonical_index_by_local: &'tables [u32],
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, DeformationAuthoringFailure<C::Error>> {
        control
            .poll()
            .map_err(DeformationAuthoringFailure::Control)?;
        let logical_count = aligned_count(
            "logical morphs",
            geometry.logical_meshes().len(),
            input.logical_meshes().len(),
        )?;
        let primitive_count = aligned_count(
            "primitive deformation",
            geometry.primitives().len(),
            input.primitives().len(),
        )?;
        let instance_count = aligned_count(
            "mesh instance deformation",
            geometry.mesh_instances().len(),
            input.mesh_instances().len(),
        )?;
        let implicit_default = input.skins().is_empty()
            && input.morph_target_definitions().is_empty()
            && input.logical_meshes().is_empty()
            && input.primitives().is_empty()
            && input.mesh_instances().is_empty();
        let mut facts = Measurement {
            rows: [
                count(input.skins().len(), "skins")?,
                if implicit_default { 0 } else { logical_count },
                count(
                    input.morph_target_definitions().len(),
                    "morph target definitions",
                )?,
                if implicit_default { 0 } else { primitive_count },
                0,
                0,
                if implicit_default { 0 } else { instance_count },
            ],
            payloads: [0; 10],
            correction_count: 0,
            roots_and_selections: 0,
        };
        let mut meter = DescriptorMeter {
            control,
            maximum: limits.max_work(),
            work: 0,
        };
        let mut shape = facts.check(limits, 0)?;
        for &skin in input.skins() {
            let (joints, binds, names, correction, root) = meter.unit(|| {
                Ok((
                    count(skin.joints().len(), "skin joints")?,
                    count(skin.inverse_bind_matrices().len(), "inverse-bind matrices")?,
                    name_length(skin.name())?,
                    u64::from(skin.matrix_spaces().correction().is_some()),
                    u64::from(matches!(skin.skeleton_root(), Presence::Present(_))),
                ))
            })?;
            facts.add_payload(0, joints)?;
            facts.add_payload(1, binds)?;
            facts.add_payload(2, names)?;
            facts.correction_count = add(facts.correction_count, correction)?;
            facts.roots_and_selections = add(facts.roots_and_selections, root)?;
            shape = facts.check(limits, meter.work)?;
        }
        for &definition in input.morph_target_definitions() {
            let bytes = meter.unit(|| name_length(definition.name()))?;
            facts.add_payload(2, bytes)?;
            shape = facts.check(limits, meter.work)?;
        }
        for &logical in input.logical_meshes() {
            let weights =
                meter.unit(|| count(logical.default_weights().len(), "default morph weights"))?;
            facts.add_payload(7, weights)?;
            shape = facts.check(limits, meter.work)?;
        }
        for &primitive in input.primitives() {
            let (offsets, influences, targets) = meter.unit(|| {
                let (offsets, influences) = match primitive.influences() {
                    Presence::Absent => (0, 0),
                    Presence::Present(rows) => (
                        count(rows.vertex_offsets().len(), "influence row offsets")?,
                        count(rows.influences().len(), "influences")?,
                    ),
                };
                Ok((
                    offsets,
                    influences,
                    count(primitive.morph_targets().len(), "morph targets")?,
                ))
            })?;
            facts.add_payload(3, offsets)?;
            for column in 4..=6 {
                facts.add_payload(column, influences)?;
            }
            facts.add_rows(4, targets)?;
            shape = facts.check(limits, meter.work)?;
            for &target in primitive.morph_targets() {
                let deltas = meter.unit(|| count(target.deltas().len(), "morph deltas"))?;
                facts.add_rows(5, deltas)?;
                shape = facts.check(limits, meter.work)?;
                for &delta in target.deltas() {
                    let (values, indices) = meter.unit(|| match delta.payload() {
                        MorphDeltaPayloadAuthoring::Dense { values } => {
                            Ok((count(values.len(), "morph delta values")?, 0))
                        }
                        MorphDeltaPayloadAuthoring::Sparse {
                            indices, values, ..
                        } => Ok((
                            count(values.len(), "morph delta values")?,
                            count(indices.len(), "morph sparse indices")?,
                        )),
                    })?;
                    facts.add_payload(8, values)?;
                    facts.add_payload(9, indices)?;
                    shape = facts.check(limits, meter.work)?;
                }
            }
        }
        for &instance in input.mesh_instances() {
            let (weights, selection) = meter.unit(|| {
                Ok((
                    match instance.morph_weights() {
                        Presence::Absent => 0,
                        Presence::Present(weights) => {
                            count(weights.len(), "instance morph weights")?
                        }
                    },
                    u64::from(matches!(instance.skin(), Presence::Present(_))),
                ))
            })?;
            facts.add_payload(7, weights)?;
            facts.roots_and_selections = add(facts.roots_and_selections, selection)?;
            shape = facts.check(limits, meter.work)?;
        }
        meter
            .control
            .poll()
            .map_err(DeformationAuthoringFailure::Control)?;
        Ok(Self {
            input,
            geometry,
            canonical_index_by_local,
            shape,
            semantic_cells: facts.semantic_cells()?,
            relations: facts.relations()?,
            measured_work: meter.work,
        })
    }

    pub(in crate::canonical_scene::store) fn entity_count(&self) -> u64 {
        let rows = self.shape.row_counts();
        rows[0] + rows[2] + rows[4] + rows[5]
    }

    pub(in crate::canonical_scene::store) const fn edge_count(&self) -> u64 {
        self.relations
    }
    pub(in crate::canonical_scene::store) const fn reference_count(&self) -> u64 {
        self.relations
    }
    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.semantic_cells
    }

    pub(in crate::canonical_scene::store) fn canonical_bytes(&self) -> u64 {
        self.shape
            .canonical_bytes()
            .expect("measurement checks the initialized deformation footprint")
    }

    /// Actual completed descriptor actions plus the final writer's row/pool actions.
    pub(in crate::canonical_scene::store) fn construction_work(&self) -> u64 {
        self.measured_work
            .checked_add(
                self.work()
                    .expect("measurement checks deformation writer work"),
            )
            .expect("measurement checks total deformation construction work")
    }

    pub(in crate::canonical_scene::store) const fn scratch_bytes(&self) -> u64 {
        0
    }

    pub(in crate::canonical_scene::store) fn capacities(
        &self,
    ) -> Result<[CapacityPlan; 17], StorePlanError> {
        self.shape.capacities()
    }

    /// Only the remaining actual writes enter the retained-storage factory.
    pub(in crate::canonical_scene::store) fn work(&self) -> Result<u64, StorePlanError> {
        self.shape.work()
    }
    pub(in crate::canonical_scene::store) fn name_bytes(&self) -> usize {
        self.shape.name_bytes()
    }
}

struct Measurement {
    rows: [u64; 7],
    payloads: [u64; 10],
    correction_count: u64,
    roots_and_selections: u64,
}

impl Measurement {
    fn add_rows(&mut self, column: usize, amount: u64) -> Result<(), Semantic> {
        self.rows[column] = canonical_count(add(self.rows[column], amount)?, "deformation rows")?;
        Ok(())
    }

    fn add_payload(&mut self, column: usize, amount: u64) -> Result<(), Semantic> {
        self.payloads[column] =
            canonical_count(add(self.payloads[column], amount)?, "deformation payload")?;
        Ok(())
    }

    fn semantic_cells(&self) -> Result<u64, Semantic> {
        // A Mat4 occupies sixteen numeric cells; the inline correction has no pool entry.
        add(
            add(
                self.payloads.into_iter().try_fold(0, add)?,
                mul(self.payloads[1], 15)?,
            )?,
            mul(self.correction_count, 16)?,
        )
    }

    fn relations(&self) -> Result<u64, Semantic> {
        [
            self.payloads[0],
            self.roots_and_selections,
            self.rows[2],
            self.rows[4],
            self.rows[5],
        ]
        .into_iter()
        .try_fold(0, add)
    }

    fn check(
        &self,
        limits: SceneValidationLimits,
        measured_work: u64,
    ) -> Result<DeformationStorageShape, Semantic> {
        let shape =
            DeformationStorageShape::for_shape(self.rows, self.payloads).map_err(|_| overflow())?;
        let entities = [self.rows[0], self.rows[2], self.rows[4], self.rows[5]]
            .into_iter()
            .try_fold(0, add)?;
        let relations = self.relations()?;
        for (limit, actual, maximum) in [
            (Limit::Entities, entities, limits.max_entities()),
            (Limit::Edges, relations, limits.max_edges()),
            (Limit::References, relations, limits.max_references()),
            (
                Limit::SemanticCells,
                self.semantic_cells()?,
                limits.max_payload_cells(),
            ),
            (
                Limit::CanonicalBytes,
                shape.canonical_bytes().map_err(|_| overflow())?,
                limits.max_canonical_bytes(),
            ),
            (
                Limit::Work,
                add(measured_work, shape.work().map_err(|_| overflow())?)?,
                limits.max_work(),
            ),
        ] {
            require_limit(limit, actual, maximum)?;
        }
        Ok(shape)
    }
}

struct DescriptorMeter<'control, C> {
    control: &'control mut C,
    maximum: u64,
    work: u64,
}

impl<C: CanonicalAuthoringControl> DescriptorMeter<'_, C> {
    fn unit<T: Copy>(
        &mut self,
        action: impl Fn() -> Result<T, Semantic> + Copy,
    ) -> Result<T, DeformationAuthoringFailure<C::Error>> {
        let next = add(self.work, 1)?;
        require_limit(Limit::Work, next, self.maximum)?;
        let result = self
            .control
            .run_copy_unit(SceneValidationWork::Traversal, action)
            .map_err(DeformationAuthoringFailure::Control)?;
        self.work = next;
        let result = result?;
        if next.is_multiple_of(SCENE_VALIDATION_POLL_INTERVAL) {
            self.control
                .poll()
                .map_err(DeformationAuthoringFailure::Control)?;
        }
        Ok(result)
    }
}

fn aligned_count(table: &'static str, expected: usize, actual: usize) -> Result<u64, Semantic> {
    let expected = count(expected, table)?;
    if actual != 0 && actual as u64 != expected {
        return Err(Semantic::GeometryTableCardinality {
            table,
            expected: expected as u32,
            actual,
        });
    }
    Ok(expected)
}

fn name_length(name: Presence<&str>) -> Result<u64, Semantic> {
    match name {
        Presence::Absent => Ok(0),
        Presence::Present(name) => count(name.len(), "deformation name bytes"),
    }
}

fn count(value: usize, collection: &'static str) -> Result<u64, Semantic> {
    u32::try_from(value)
        .map(u64::from)
        .map_err(|_| Semantic::CountDomainTooLarge { collection })
}

fn canonical_count(value: u64, collection: &'static str) -> Result<u64, Semantic> {
    u32::try_from(value)
        .map(u64::from)
        .map_err(|_| Semantic::CountDomainTooLarge { collection })
}

fn require_limit(limit: Limit, actual: u64, maximum: u64) -> Result<(), Semantic> {
    if actual > maximum {
        Err(Semantic::LimitExceeded {
            limit,
            actual,
            maximum,
        })
    } else {
        Ok(())
    }
}

fn add(left: u64, right: u64) -> Result<u64, Semantic> {
    left.checked_add(right).ok_or_else(overflow)
}
fn mul(left: u64, right: u64) -> Result<u64, Semantic> {
    left.checked_mul(right).ok_or_else(overflow)
}
fn overflow() -> Semantic {
    Semantic::AccountingOverflow {
        dimension: "deformation descriptor measurement",
    }
}
