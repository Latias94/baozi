use std::borrow::Cow;

use baozi_core::{AuthoredTransform64, NodeId, Primitive, Scene};

use super::{PassContext, Placement, PlacementScope, PostProcessError, checkpoint};

pub(super) type Affine64 = [[f64; 4]; 4];

#[derive(Clone, Copy)]
pub(super) struct ExtentLimit<'a> {
    pub(super) max: f64,
    pub(super) worlds: &'a [Affine64],
}

impl ExtentLimit<'_> {
    pub(super) fn bounds(
        self,
        scene: &Scene,
        placement: &Placement,
        scope: PlacementScope,
        draws: &[Cow<'_, Primitive>],
        context: &PassContext<'_>,
    ) -> Result<Option<ComponentBounds>, PostProcessError> {
        let Some(authored_frame) = scene
            .instance_transforms_f64(placement.id, self.worlds)
            .next()
        else {
            return Ok(None);
        };
        let authored_draws = &scene[scene[placement.id].mesh].primitives;
        let Some(authored) = Bounds::from_draws(authored_draws, &authored_frame, context)? else {
            return Ok(None);
        };
        let output_frame = match scope {
            PlacementScope::Static(owner) | PlacementScope::SkinOnOwner(owner) => {
                self.worlds[owner.index()]
            }
            // Movable skinned batches keep bind-space vertices. Their final owner follows
            // the first placement in the merged component.
            PlacementScope::Skin(_) | PlacementScope::StaticRoot => {
                AuthoredTransform64::IDENTITY.to_matrix_f64()
            }
        };
        let output = if placement.bake.is_none() && authored_frame == output_frame {
            Some(authored)
        } else {
            Bounds::from_draws(draws.iter().map(Cow::as_ref), &output_frame, context)?
        };
        Ok(output.map(|output| ComponentBounds { authored, output }))
    }

    pub(super) fn fits(self, bounds: ComponentBounds, skin_owner: Option<NodeId>) -> bool {
        if !bounds.authored.fits(self.max) {
            return false;
        }
        let output = match skin_owner {
            Some(owner) => bounds.output.transformed(&self.worlds[owner.index()]),
            None => Some(bounds.output),
        };
        output.is_some_and(|output| output.fits(self.max))
    }
}

#[derive(Clone, Copy)]
pub(super) struct ComponentBounds {
    authored: Bounds,
    output: Bounds,
}

impl ComponentBounds {
    pub(super) fn union(self, other: Self) -> Self {
        Self {
            authored: self.authored.union(other.authored),
            output: self.output.union(other.output),
        }
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: [f64; 3],
    max: [f64; 3],
}

impl Bounds {
    fn from_draws<'a>(
        draws: impl IntoIterator<Item = &'a Primitive>,
        frame: &Affine64,
        context: &PassContext<'_>,
    ) -> Result<Option<Self>, PostProcessError> {
        let mut bounds = None;
        for draw in draws {
            context.check_cancelled()?;
            for row in 0..draw.positions.len() {
                checkpoint(Some(context), row)?;
                let point = transform_point(frame, draw.positions.get_f64(row));
                if !Self::include_point(&mut bounds, point) {
                    return Ok(None);
                }
            }
        }
        Ok(bounds)
    }

    fn include_point(bounds: &mut Option<Self>, point: [f64; 3]) -> bool {
        if !point.into_iter().all(f64::is_finite) {
            return false;
        }
        let point = Self {
            min: point,
            max: point,
        };
        *bounds = Some(bounds.map_or(point, |bounds| bounds.union(point)));
        true
    }

    fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|axis| self.min[axis].min(other.min[axis])),
            max: std::array::from_fn(|axis| self.max[axis].max(other.max[axis])),
        }
    }

    fn transformed(self, frame: &Affine64) -> Option<Self> {
        let mut bounds = None;
        for x in [self.min[0], self.max[0]] {
            for y in [self.min[1], self.max[1]] {
                for z in [self.min[2], self.max[2]] {
                    if !Self::include_point(&mut bounds, transform_point(frame, [x, y, z])) {
                        return None;
                    }
                }
            }
        }
        bounds
    }

    fn fits(self, max: f64) -> bool {
        (0..3).all(|axis| self.max[axis] - self.min[axis] <= max)
    }
}

fn transform_point([a, b, c, translation]: &Affine64, [x, y, z]: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] * x + b[axis] * y + c[axis] * z + translation[axis])
}
