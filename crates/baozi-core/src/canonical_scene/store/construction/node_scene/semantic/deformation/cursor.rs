//! Ordered traversal of logical deformation rows and their actual retained payloads.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DeformationCursorPhase {
    Skins,
    LogicalMorphs,
    MorphDefinitions,
    Primitives,
    MorphTargets,
    MorphDeltas,
    MeshInstances,
}

#[must_use = "the deformation cursor must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneDeformationCursor<'scene> {
    tables: NodeSceneDeformationTables<'scene>,
    phase: DeformationCursorPhase,
    next_skin: usize,
    next_logical_morph: usize,
    next_morph_definition: usize,
    next_primitive: usize,
    next_morph_target: usize,
    next_morph_delta: usize,
    next_mesh_instance: usize,
}

impl<'scene> NodeSceneDeformationCursor<'scene> {
    pub(super) fn new(tables: NodeSceneDeformationTables<'scene>) -> Self {
        Self {
            tables,
            phase: DeformationCursorPhase::Skins,
            next_skin: 0,
            next_logical_morph: 0,
            next_morph_definition: 0,
            next_primitive: 0,
            next_morph_target: 0,
            next_morph_delta: 0,
            next_mesh_instance: 0,
        }
    }

    pub(in crate::canonical_scene::store) fn skin_count(&self) -> usize {
        self.tables.storage.skins.len()
    }

    pub(in crate::canonical_scene::store) fn logical_morph_count(&self) -> usize {
        self.tables.logical_morph_count()
    }

    pub(in crate::canonical_scene::store) fn morph_definition_count(&self) -> usize {
        self.tables.storage.morph_definitions.len()
    }

    pub(in crate::canonical_scene::store) fn primitive_count(&self) -> usize {
        self.tables.primitive_count()
    }

    pub(in crate::canonical_scene::store) fn morph_target_count(&self) -> usize {
        self.tables.storage.morph_targets.len()
    }

    pub(in crate::canonical_scene::store) fn morph_delta_count(&self) -> usize {
        self.tables.storage.morph_deltas.len()
    }

    pub(in crate::canonical_scene::store) fn mesh_instance_count(&self) -> usize {
        self.tables.mesh_instance_count()
    }

    pub(in crate::canonical_scene::store) fn next_skin(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneDeformationSkin<'scene>>> {
        self.enter_phase(DeformationCursorPhase::Skins)?;
        let Some(row) = next_row(self.next_skin, self.skin_count())? else {
            return Ok(None);
        };
        let view = self.tables.skin_at(row)?;
        self.next_skin += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_logical_morph(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneDeformationLogicalMorph<'scene>>> {
        self.enter_phase(DeformationCursorPhase::LogicalMorphs)?;
        let Some(row) = next_row(self.next_logical_morph, self.logical_morph_count())? else {
            return Ok(None);
        };
        let view = self.tables.logical_morph_at(row)?;
        self.next_logical_morph += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_morph_definition(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneDeformationMorphDefinition<'scene>>> {
        self.enter_phase(DeformationCursorPhase::MorphDefinitions)?;
        let Some(row) = next_row(self.next_morph_definition, self.morph_definition_count())? else {
            return Ok(None);
        };
        let view = self.tables.morph_definition_at(row)?;
        self.next_morph_definition += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_primitive(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneDeformationPrimitive<'scene>>> {
        self.enter_phase(DeformationCursorPhase::Primitives)?;
        let Some(row) = next_row(self.next_primitive, self.primitive_count())? else {
            return Ok(None);
        };
        let view = self.tables.primitive_at(row)?;
        self.next_primitive += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_morph_target(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneDeformationMorphTarget>> {
        self.enter_phase(DeformationCursorPhase::MorphTargets)?;
        let Some(row) = next_row(self.next_morph_target, self.morph_target_count())? else {
            return Ok(None);
        };
        let view = self.tables.morph_target_at(row)?;
        self.next_morph_target += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_morph_delta(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneDeformationMorphDelta<'scene>>> {
        self.enter_phase(DeformationCursorPhase::MorphDeltas)?;
        let Some(row) = next_row(self.next_morph_delta, self.morph_delta_count())? else {
            return Ok(None);
        };
        let view = self.tables.morph_delta_at(row)?;
        self.next_morph_delta += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_mesh_instance(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneDeformationMeshInstance<'scene>>> {
        self.enter_phase(DeformationCursorPhase::MeshInstances)?;
        let Some(row) = next_row(self.next_mesh_instance, self.mesh_instance_count())? else {
            return Ok(None);
        };
        let view = self.tables.mesh_instance_at(row)?;
        self.next_mesh_instance += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn finish(self) -> NodeSceneSemanticResult<()> {
        if self.next_skin != self.skin_count()
            || self.next_logical_morph != self.logical_morph_count()
            || self.next_morph_definition != self.morph_definition_count()
            || self.next_primitive != self.primitive_count()
            || self.next_morph_target != self.morph_target_count()
            || self.next_morph_delta != self.morph_delta_count()
            || self.next_mesh_instance != self.mesh_instance_count()
        {
            return Err(invariant(
                "deformation cursor ended before its actual table counts",
            ));
        }
        Ok(())
    }

    fn enter_phase(&mut self, target: DeformationCursorPhase) -> NodeSceneSemanticResult<()> {
        if target < self.phase {
            return Err(invariant(
                "deformation cursor cannot return to an earlier table phase",
            ));
        }
        for (phase, next, count) in [
            (
                DeformationCursorPhase::Skins,
                self.next_skin,
                self.skin_count(),
            ),
            (
                DeformationCursorPhase::LogicalMorphs,
                self.next_logical_morph,
                self.logical_morph_count(),
            ),
            (
                DeformationCursorPhase::MorphDefinitions,
                self.next_morph_definition,
                self.morph_definition_count(),
            ),
            (
                DeformationCursorPhase::Primitives,
                self.next_primitive,
                self.primitive_count(),
            ),
            (
                DeformationCursorPhase::MorphTargets,
                self.next_morph_target,
                self.morph_target_count(),
            ),
            (
                DeformationCursorPhase::MorphDeltas,
                self.next_morph_delta,
                self.morph_delta_count(),
            ),
        ] {
            if phase < target && next != count {
                return Err(invariant(
                    "earlier deformation table must be exhausted before advancing",
                ));
            }
        }
        self.phase = target;
        Ok(())
    }
}

fn next_row(next: usize, count: usize) -> NodeSceneSemanticResult<Option<usize>> {
    if next > count {
        return Err(invariant(
            "deformation cursor advanced beyond its actual count",
        ));
    }
    Ok((next < count).then_some(next))
}
