//! One complete spatial recipe bound to the exact immutable Scene tables.
//!
//! All domain plans use the same conversion and source root. Preflight retains only
//! borrowed plans and fixed costs; the existing Scene transaction owns admission,
//! checked materialization and publication.

use crate::space_conversion::SpaceConversion;

use super::super::SceneTables;
use super::super::build::TypedStorageBuildControl;
use super::space_animation::{AnimationSpacePlan, AnimationSpacePlanError};
use super::space_appearance::{AppearanceSpacePlan, AppearanceSpacePlanError};
use super::space_deformation::{DeformationSpacePlan, DeformationSpacePlanError};
use super::space_geometry::{GeometrySpacePlan, GeometrySpacePlanError};
use super::space_nodes::{NodeSpacePlan, NodeSpacePlanError};
use super::space_spatial::{SpatialSpacePlan, SpatialSpacePlanError};

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum SceneSpacePlanError<E> {
    Nodes(NodeSpacePlanError<E>),
    Geometry(GeometrySpacePlanError<E>),
    Deformation(DeformationSpacePlanError<E>),
    Animation(AnimationSpacePlanError<E>),
    Spatial(SpatialSpacePlanError<E>),
    Appearance(AppearanceSpacePlanError<E>),
}

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct SceneSpacePlan<'a> {
    conversion: SpaceConversion,
    nodes: NodeSpacePlan<'a>,
    geometry: GeometrySpacePlan<'a>,
    deformation: Option<DeformationSpacePlan<'a>>,
    animation: Option<AnimationSpacePlan<'a>>,
    spatial: SpatialSpacePlan<'a>,
    appearance: AppearanceSpacePlan<'a>,
}

impl<'a> SceneSpacePlan<'a> {
    pub(in crate::canonical_scene::store) fn try_new<C: TypedStorageBuildControl>(
        source: &'a SceneTables,
        conversion: SpaceConversion,
        control: &mut C,
    ) -> Result<Self, SceneSpacePlanError<C::Error>> {
        let nodes = NodeSpacePlan::try_new(&source.nodes, conversion, control)
            .map_err(SceneSpacePlanError::Nodes)?;
        let geometry = GeometrySpacePlan::try_new(&source.geometry, conversion, control)
            .map_err(SceneSpacePlanError::Geometry)?;
        let deformation = source
            .deformation
            .as_ref()
            .map(|owner| DeformationSpacePlan::try_new(owner.as_ref(), conversion, control))
            .transpose()
            .map_err(SceneSpacePlanError::Deformation)?;
        let animation = source
            .animation
            .as_ref()
            .map(|owner| AnimationSpacePlan::try_new(owner.as_ref(), conversion, control))
            .transpose()
            .map_err(SceneSpacePlanError::Animation)?;
        let spatial = SpatialSpacePlan::try_new(&source.spatial, conversion, control)
            .map_err(SceneSpacePlanError::Spatial)?;
        let appearance = AppearanceSpacePlan::try_new(&source.appearance, conversion, control)
            .map_err(SceneSpacePlanError::Appearance)?;
        Ok(Self {
            conversion,
            nodes,
            geometry,
            deformation,
            animation,
            spatial,
            appearance,
        })
    }

    pub(in crate::canonical_scene::store) const fn conversion(self) -> SpaceConversion {
        self.conversion
    }

    pub(in crate::canonical_scene::store) const fn nodes(self) -> NodeSpacePlan<'a> {
        self.nodes
    }

    pub(in crate::canonical_scene::store) const fn geometry(self) -> GeometrySpacePlan<'a> {
        self.geometry
    }

    pub(in crate::canonical_scene::store) const fn deformation(
        self,
    ) -> Option<DeformationSpacePlan<'a>> {
        self.deformation
    }

    pub(in crate::canonical_scene::store) const fn animation(
        self,
    ) -> Option<AnimationSpacePlan<'a>> {
        self.animation
    }

    pub(in crate::canonical_scene::store) const fn spatial(self) -> SpatialSpacePlan<'a> {
        self.spatial
    }

    pub(in crate::canonical_scene::store) const fn appearance(self) -> AppearanceSpacePlan<'a> {
        self.appearance
    }
}
