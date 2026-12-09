use baozi_core::TextureRole;

use crate::error::{ModelError, ModelErrorKind};
use crate::ops::decal::Projection;
use crate::recipe::{
    DecalMode, DecalProjection, FaceFeatureOp, NodeDef, Recipe, UpAxis, surface::default_gutter,
};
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
    stock: Option<&'recipe NodeDef>,
    deferred: bool,
    needs_atlas: bool,
    gutter: u32,
}

impl<'recipe> SurfaceFacts<'recipe> {
    pub(super) const UNKNOWN: Self = Self {
        uv: UvLayout::Unknown,
        bound: None,
        stock: None,
        deferred: false,
        needs_atlas: false,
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
                self.stock = Some(node);
            }
            NodeDef::SkeletonHull { .. } => self.uv = UvLayout::Overlapping,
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
                face_selector,
                projection,
                frame,
                ..
            } => {
                let targeted = self.uv != UvLayout::Unknown
                    && self.bound.is_some()
                    && frame.is_none()
                    && self.stock.is_some_and(|stock| {
                        targets_box(stock, face_selector, projection, recipe.up_axis)
                    });
                self.defer(*gutter_px, targeted);
            }
            NodeDef::Transform { .. }
            | NodeDef::Mirror { .. }
            | NodeDef::Align { .. }
            | NodeDef::FitBounds { .. } => self.stock = None,
            NodeDef::TagFaces { .. }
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

    fn defer(&mut self, gutter: Option<u32>, needs_atlas: bool) {
        self.gutter = if self.deferred {
            self.gutter.max(gutter.unwrap_or(0))
        } else {
            gutter.unwrap_or_else(default_gutter)
        };
        self.deferred = true;
        self.needs_atlas |= needs_atlas;
    }

    pub(super) fn materialized(mut self, name: &str) -> Result<Self, ModelError> {
        if self.needs_atlas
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
            self.needs_atlas = false;
            self.gutter = 0;
        }
        Ok(self)
    }
}

fn targets_box(
    stock: &NodeDef,
    selector: &FaceSelector,
    projection: &DecalProjection,
    up: UpAxis,
) -> bool {
    let (size, chamfer) = match stock {
        NodeDef::Box { size } => (*size, 0.0),
        NodeDef::ChamferedBox { size, chamfer } => (*size, *chamfer),
        _ => unreachable!("known box stock"),
    };
    let half = size.map(|extent| extent * 0.5);
    let inner = half.map(|extent| extent - chamfer);
    if !inner
        .iter()
        .all(|extent| extent.is_finite() && *extent > 0.0)
    {
        return false;
    }
    let Ok(projector) = Projection::new(projection) else {
        return false;
    };
    (0..3).any(|axis| {
        [-1.0, 1.0].into_iter().any(|sign| {
            let selected = match selector {
                FaceSelector::All => true,
                FaceSelector::Top => axis == up.index() && sign > 0.0,
                FaceSelector::Bottom => axis == up.index() && sign < 0.0,
                FaceSelector::Sides => axis != up.index(),
                _ => false,
            };
            if !selected {
                return false;
            }
            let Projection::Planar { origin, .. } = projector else {
                // The cylindrical broad phase admits every selected triangle.
                return true;
            };
            // A point inside the footprint proves the broad phase will keep at
            // least one triangle. A missed or unresolved projection can be a no-op.
            let mut point = std::array::from_fn(|i| origin[i].clamp(-inner[i], inner[i]));
            let mut normal = [0.0; 3];
            point[axis] = sign * half[axis];
            normal[axis] = sign;
            projector.uv(point, normal).is_some()
        })
    })
}
