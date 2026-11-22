use thiserror::Error;

use crate::canonical_scene::store::typed_storage::animation::build::AnimationConstruction;
use crate::canonical_scene::store::typed_storage::appearance::construction::AppearanceConstruction;
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::{
    SceneInputCollection, SceneValidationDomain, SceneValidationError, SceneValidationLimit,
    SceneValidationLimits,
};

use super::input::{Presence, SceneAuthoringBatch};
use crate::canonical_scene::store::typed_storage::deformation::construction::DeformationConstruction;
use crate::canonical_scene::store::typed_storage::node::build::NodeConstruction;
use crate::canonical_scene::store::typed_storage::spatial::construction::SpatialConstruction;

/// Checks top-level counts before any controlled domain validation or allocation.
/// The entity lower bound excludes collections that describe edges or nested storage.
pub(in crate::canonical_scene::store) fn validate_scene_input_envelope<E>(
    input: &SceneAuthoringBatch<'_, '_, '_, E>,
    limits: SceneValidationLimits,
) -> Result<(), SceneValidationError> {
    use SceneInputCollection as Collection;
    use SceneValidationLimit as Limit;

    let spatial = input.spatial();
    let nodes = input.nodes();
    let appearance = input.appearance();
    let geometry = input.geometry();
    let deformation = input.deformation();
    let animation = input.animations();
    let profile = input.profile();
    let roots = match nodes.roots() {
        Presence::Absent => 0,
        Presence::Present(roots) => roots.len(),
    };
    let lights = spatial.lights().len();
    let metadata = profile.metadata().entries().len();

    let maximum = u64::from(u32::MAX);
    let authored_nodes = nodes.nodes().len() as u64;
    require_count_domain(Collection::Nodes, authored_nodes, maximum - 1)?;
    let canonical_nodes = authored_nodes + 1;
    let mut entities = canonical_nodes;
    for (collection, count, contributes_entities) in [
        (Collection::Cameras, spatial.cameras().len(), true),
        (Collection::Lights, lights, true),
        (Collection::Roots, roots, false),
        (Collection::Images, appearance.images().len(), true),
        (Collection::Samplers, appearance.samplers().len(), true),
        (Collection::Textures, appearance.textures().len(), true),
        (
            Collection::MaterialBindings,
            appearance.bindings().len(),
            true,
        ),
        (Collection::Materials, appearance.materials().len(), true),
        (
            Collection::LogicalMeshes,
            geometry.logical_meshes().len(),
            true,
        ),
        (Collection::Primitives, geometry.primitives().len(), true),
        (Collection::Attributes, geometry.attributes().len(), true),
        (
            Collection::MeshInstances,
            geometry.mesh_instances().len(),
            true,
        ),
        (Collection::Skins, deformation.skins().len(), true),
        (
            Collection::MorphTargetDefinitions,
            deformation.morph_target_definitions().len(),
            true,
        ),
        (
            Collection::LogicalMorphs,
            deformation.logical_meshes().len(),
            false,
        ),
        (
            Collection::PrimitiveDeformations,
            deformation.primitives().len(),
            false,
        ),
        (
            Collection::MeshInstanceDeformations,
            deformation.mesh_instances().len(),
            false,
        ),
        (Collection::AnimationClips, animation.clips().len(), true),
        (
            Collection::AnimationChannels,
            animation.channels().len(),
            true,
        ),
        (Collection::Resources, profile.resources().len(), true),
        (
            Collection::SourceIdentities,
            profile.source_identities().len(),
            true,
        ),
        (
            Collection::SourceOrigins,
            profile.source_origins().len(),
            false,
        ),
        (Collection::MetadataEntries, metadata, false),
    ] {
        let count = count as u64;
        require_count_domain(collection, count, maximum)?;
        if contributes_entities {
            // Every contributing collection fits u32 and the list has fixed length.
            entities += count;
        }
    }

    require_envelope_limit(Limit::Nodes, canonical_nodes, limits.max_nodes())?;
    require_envelope_limit(Limit::Entities, entities, limits.max_entities())?;
    require_envelope_limit(Limit::Lights, lights as u64, limits.max_lights())?;
    require_envelope_limit(
        Limit::MetadataEntries,
        metadata as u64,
        limits.max_metadata_entries(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum SceneAuthoringAggregateLimit {
    Entities,
    Edges,
    SemanticCells,
    ScratchBytes,
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum SceneAuthoringAggregateError {
    #[error(
        "canonical Scene aggregate {limit:?} count {actual} exceeds configured maximum {maximum}"
    )]
    LimitExceeded {
        limit: SceneAuthoringAggregateLimit,
        actual: u64,
        maximum: u64,
    },
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct SceneDomainMetrics {
    entities: u64,
    edges: u64,
    semantic_cells: u64,
}

pub(in crate::canonical_scene::store) fn spatial_metrics(
    spatial: &SpatialConstruction<'_>,
) -> SceneDomainMetrics {
    SceneDomainMetrics {
        entities: spatial.entity_count(),
        edges: spatial.edge_count(),
        semantic_cells: spatial.semantic_cell_count(),
    }
}

pub(in crate::canonical_scene::store) fn node_metrics(
    nodes: &NodeConstruction<'_>,
) -> SceneDomainMetrics {
    SceneDomainMetrics {
        entities: nodes.canonical_node_count(),
        edges: nodes.edge_count(),
        semantic_cells: nodes.semantic_cell_count(),
    }
}

pub(in crate::canonical_scene::store) fn appearance_metrics(
    appearance: &AppearanceConstruction<'_>,
) -> SceneDomainMetrics {
    SceneDomainMetrics {
        entities: appearance.entity_count(),
        edges: appearance.edge_count(),
        semantic_cells: appearance.semantic_cell_count(),
    }
}

pub(in crate::canonical_scene::store) fn geometry_metrics<E: Copy>(
    geometry: &GeometryConstruction<'_, '_, E>,
) -> SceneDomainMetrics {
    SceneDomainMetrics {
        entities: geometry.entity_count(),
        edges: geometry.edge_count(),
        semantic_cells: geometry.semantic_cell_count(),
    }
}

pub(in crate::canonical_scene::store) fn deformation_metrics(
    deformation: &DeformationConstruction<'_, '_>,
) -> SceneDomainMetrics {
    SceneDomainMetrics {
        entities: deformation.entity_count(),
        edges: deformation.edge_count(),
        semantic_cells: deformation.semantic_cell_count(),
    }
}

pub(in crate::canonical_scene::store) fn animation_metrics(
    animation: &AnimationConstruction<'_>,
) -> SceneDomainMetrics {
    SceneDomainMetrics {
        entities: animation.entity_count(),
        edges: animation.edge_count(),
        semantic_cells: animation.semantic_cell_count(),
    }
}

pub(in crate::canonical_scene::store) fn remaining_limits_after(
    consumed: SceneDomainMetrics,
    limits: SceneValidationLimits,
) -> Result<SceneValidationLimits, SceneAuthoringAggregateError> {
    Ok(limits
        .with_max_entities(remaining(
            SceneAuthoringAggregateLimit::Entities,
            limits.max_entities(),
            consumed.entities,
        )?)
        .with_max_edges(remaining(
            SceneAuthoringAggregateLimit::Edges,
            limits.max_edges(),
            consumed.edges,
        )?)
        .with_max_payload_cells(remaining(
            SceneAuthoringAggregateLimit::SemanticCells,
            limits.max_payload_cells(),
            consumed.semantic_cells,
        )?))
}

fn require_envelope_limit(
    limit: SceneValidationLimit,
    actual: u64,
    maximum: u64,
) -> Result<(), SceneValidationError> {
    if actual <= maximum {
        Ok(())
    } else {
        Err(SceneValidationError::LimitExceeded {
            domain: SceneValidationDomain::Scene,
            limit,
            actual,
            maximum,
        })
    }
}

fn require_count_domain(
    collection: SceneInputCollection,
    actual: u64,
    maximum: u64,
) -> Result<(), SceneValidationError> {
    if actual <= maximum {
        Ok(())
    } else {
        Err(SceneValidationError::InputCountDomainExceeded {
            collection,
            actual,
            maximum,
        })
    }
}

fn remaining(
    limit: SceneAuthoringAggregateLimit,
    maximum: u64,
    consumed: u64,
) -> Result<u64, SceneAuthoringAggregateError> {
    maximum
        .checked_sub(consumed)
        .ok_or(SceneAuthoringAggregateError::LimitExceeded {
            limit,
            actual: consumed,
            maximum,
        })
}
