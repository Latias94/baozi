use baozi_core::TextureRole;

use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::{DecalMode, FaceFeatureOp, NodeDef, Recipe, surface::default_gutter};
use crate::selector::{FaceSelector, SelectorAssertion};

#[derive(Clone, Copy, PartialEq, Eq)]
enum UvLayout {
    Unknown,
    Boundary,
    Overlapping,
}

#[derive(Clone, Copy)]
pub(super) struct SurfaceFacts<'recipe> {
    uv: UvLayout,
    bound: Option<(&'recipe str, TextureRole)>,
    deferred: bool,
    bake: bool,
    gutter: u32,
}

impl<'recipe> SurfaceFacts<'recipe> {
    pub(super) const UNKNOWN: Self = Self {
        uv: UvLayout::Unknown,
        bound: None,
        deferred: false,
        bake: false,
        gutter: 0,
    };

    pub(super) fn after_operation(
        mut self,
        node: &'recipe NodeDef,
        recipe: &'recipe Recipe,
    ) -> Self {
        match node {
            // Box faces share the origin of their local planar UV projections.
            NodeDef::Box { .. } | NodeDef::ChamferedBox { .. } => {
                self.uv = UvLayout::Overlapping;
            }
            // Analytical side charts touch the UV boundary, so positive padding
            // necessarily requires a new atlas.
            NodeDef::Cylinder { .. }
            | NodeDef::Cone { .. }
            | NodeDef::Sphere { .. }
            | NodeDef::Capsule { .. }
            | NodeDef::Torus { .. }
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. }
            | NodeDef::Sweep { .. }
            | NodeDef::Loft { .. } => {
                self.uv = UvLayout::Boundary;
            }
            NodeDef::PaintMaterial {
                selector,
                material,
                assertion,
                ..
            } => {
                let def = &recipe.materials[material];
                let role = if def.normal_texture.is_some() {
                    Some(TextureRole::Normal)
                } else if def.emissive_texture.is_some() {
                    Some(TextureRole::Emissive)
                } else {
                    None
                };
                // An unasserted subset may be empty, or may replace every
                // previously painted face. Keep only guaranteed bindings.
                let selected = matches!(selector, FaceSelector::All)
                    || matches!(assertion, SelectorAssertion::NonEmpty)
                    || matches!(assertion, SelectorAssertion::ExactCount(count) if *count > 0);
                self.bound = role
                    .filter(|_| selected)
                    .map(|role| (material.as_str(), role));
            }
            NodeDef::AutoUv { gutter_px, .. } => {
                // Explicit unwrapping is authorized by the author and can merge
                // with an earlier deferred bake in the same surface stack.
                self.uv = UvLayout::Unknown;
                self.defer(Some(*gutter_px), false);
            }
            NodeDef::BakeSurfaceMaps { gutter_px, .. } => self.defer(*gutter_px, true),
            NodeDef::ProjectDecal {
                mode: DecalMode::Atlas,
                gutter_px,
                ..
            } => {
                // Projection may miss every face. A bake in the same stack still
                // requires an atlas, but projection alone is geometry-dependent.
                self.defer(*gutter_px, false);
            }
            NodeDef::Transform { .. }
            | NodeDef::Mirror { .. }
            | NodeDef::Align { .. }
            | NodeDef::FitBounds { .. }
            | NodeDef::TagFaces { .. }
            | NodeDef::AsOrigin { .. }
            | NodeDef::DefineSockets { .. }
            | NodeDef::FaceFeature {
                operation: FaceFeatureOp::DefineSockets { .. },
                ..
            }
            | NodeDef::ProjectDecal {
                mode: DecalMode::MeshCard,
                ..
            } => {}
            // Topology-changing operations and external assets require geometry
            // evaluation to establish UV injectivity and surviving materials.
            _ => return Self::UNKNOWN,
        }
        self
    }

    fn defer(&mut self, gutter: Option<u32>, bake: bool) {
        self.gutter = if self.deferred {
            self.gutter.max(gutter.unwrap_or(0))
        } else {
            gutter.unwrap_or_else(default_gutter)
        };
        self.deferred = true;
        self.bake |= bake;
    }

    pub(super) fn materialized(mut self, name: &str) -> Result<Self, ModelError> {
        if self.bake
            && (self.uv == UvLayout::Overlapping
                || self.uv == UvLayout::Boundary && self.gutter > 0)
            && let Some((material, role)) = self.bound
        {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                format!("cannot re-unwrap UV0 with a {role:?} texture binding on material {material:?}; apply auto_uv at the intended resolution and gutter before baking or projecting decals"),
            ).at_definition(name));
        }
        if self.deferred {
            self.uv = UvLayout::Unknown;
            self.deferred = false;
            self.bake = false;
            self.gutter = 0;
        }
        Ok(self)
    }
}
