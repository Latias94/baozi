use crate::{Aabb, AuthoredTransform, Axis, CancellationToken, LogicalMesh, Mat4, NodeId};

use super::{Scene, WorldTransformScratch, WorldTransforms};

/// How to position the base-pose bounds when fitting a scene.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum NormalizeAnchor {
    /// Leave the origin fixed during uniform scaling.
    #[default]
    None,
    /// Move the center of the bounds to the origin.
    Center,
    /// Center the bounds across the ground plane and place their lowest side on it.
    /// Uses the scene's signed up axis or [`Axis::PosY`] when unspecified.
    GroundOnUpAxis,
}

/// Reasons a fallible scene fit could not be computed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SceneFitError {
    /// The requested longest side was zero, negative, or non-finite.
    #[error("normalization target extent must be finite and positive")]
    InvalidTargetExtent,
    /// The source placement or resulting fit cannot be represented in the scene.
    #[error("scene placements or fitted bounds cannot be represented")]
    Unrepresentable,
    /// The caller requested cancellation.
    #[error("scene fit cancelled")]
    Cancelled,
    /// A memory reservation failed while computing the fit.
    #[error("could not reserve scene fit memory: {0}")]
    Allocation(#[from] std::collections::TryReserveError),
}

const _: () = assert!(std::mem::size_of::<SceneFitError>() <= 24);

type Extrema = ([f64; 3], [f64; 3]);

impl Scene {
    /// Computes the bounds of authored positions in their base-pose placements.
    /// A scene without mesh instance records uses mesh-local positions. Explicitly empty placement
    /// lists contribute no geometry. Skinning and morph evaluation are independent of this query.
    /// Returns `None` for empty geometry, any non-finite transformed position, or bounds outside
    /// the finite `f32` range.
    pub fn compute_bounds(&self) -> Option<Aabb> {
        self.compute_bounds_f64()
            .and_then(|(min, max)| Aabb::try_from_f64_extrema(min, max))
    }

    /// Returns the base-pose minimum and maximum coordinates without narrowing to `f32`.
    /// Uses the same placements and mesh-local fallback as [`Self::compute_bounds`].
    pub fn compute_bounds_f64(&self) -> Option<([f64; 3], [f64; 3])> {
        let mut extrema = None;
        if self.mesh_instances.is_empty() {
            for mesh in &self.meshes {
                extend_bounds(
                    &mut extrema,
                    mesh,
                    |point| Mat4::IDENTITY.transform_point3_f64(point),
                    None,
                )
                .ok()?;
            }
        } else if self
            .nodes
            .iter()
            .any(|node| node.exact_transform_f64().is_some())
        {
            let worlds = self.compute_world_transforms_f64();
            for (id, instance) in self.mesh_instances_iter() {
                for columns in self.instance_transforms_f64(id, &worlds) {
                    extend_bounds(
                        &mut extrema,
                        &self[instance.mesh],
                        |[x, y, z]| {
                            std::array::from_fn(|i| {
                                columns[0][i] * x
                                    + columns[1][i] * y
                                    + columns[2][i] * z
                                    + columns[3][i]
                            })
                        },
                        None,
                    )
                    .ok()?;
                }
            }
        } else {
            let worlds = self.compute_world_transforms();
            for placement in self.placements(&worlds) {
                extend_bounds(
                    &mut extrema,
                    &self[placement.mesh],
                    |point| placement.transform.transform_point3_f64(point),
                    None,
                )
                .ok()?;
            }
        }
        extrema
    }

    /// Computes a uniform scale and translation for the base-pose geometry without editing it.
    ///
    /// Unreferenced meshes contribute at identity. Explicitly empty instance lists contribute no
    /// geometry. The longest side is fitted to `target_extent` when supplied. Coincident points
    /// keep a scale of one and still use the requested anchor. The result uses `f32` components.
    ///
    /// Returns `None` for empty geometry, an invalid target extent, or a fit that cannot be
    /// applied to the hierarchy without substantial precision loss.
    pub fn fit_transform(
        &self,
        anchor: NormalizeAnchor,
        target_extent: Option<f32>,
    ) -> Option<Mat4> {
        self.try_fit_transform_with_worlds(anchor, target_extent, None)
            .ok()
            .flatten()
            .map(|(transform, _)| transform)
    }

    /// Computes a fit and the node world transforms with the fit as their common parent.
    ///
    /// See [`Scene::fit_transform`] for the geometry and anchoring rules. This variant supports
    /// cancellation and distinguishes an empty scene from a fit error.
    pub fn try_fit_transform_with_worlds(
        &self,
        anchor: NormalizeAnchor,
        target_extent: Option<f32>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Option<(Mat4, WorldTransforms)>, SceneFitError> {
        checkpoint(cancellation, 0)?;
        if target_extent.is_some_and(|extent| !extent.is_finite() || extent <= 0.0) {
            return Err(SceneFitError::InvalidTargetExtent);
        }
        if self.meshes.is_empty() && self.mesh_instances.is_empty() {
            return Ok(None);
        }

        let mut scratch = WorldTransformScratch::default();
        let mut referenced = Vec::new();
        referenced.try_reserve_exact(self.meshes.len())?;
        referenced.resize(self.meshes.len(), false);
        for (index, instance) in self.mesh_instances.iter().enumerate() {
            checkpoint(cancellation, index)?;
            let referenced = referenced
                .get_mut(instance.mesh.index())
                .ok_or(SceneFitError::Unrepresentable)?;
            *referenced = true;
        }
        let Some(authored) = self.unfitted_bounds(&referenced, &mut scratch, cancellation)? else {
            return Ok(None);
        };
        let fit = fitting_matrix(authored, anchor, self.space.up_axis, target_extent)?;
        let mut worlds = WorldTransforms::default();
        self.try_compute_world_transforms_into(
            &[],
            &mut worlds,
            &mut scratch,
            Some(fit),
            cancellation,
        )?;
        let (min, max) = self
            .bounds_for_fit(
                &referenced,
                WideAffine::from_mat4(fit)?,
                cancellation,
                |node, local| {
                    let world = worlds[node];
                    WideAffine::from_mat4(local.map_or(world, |local| world * local.to_matrix()))
                },
            )?
            .ok_or(SceneFitError::Unrepresentable)?;
        Aabb::try_from_f64_extrema(min, max).ok_or(SceneFitError::Unrepresentable)?;
        let original_extent = longest_side(authored);
        let expected_extent = if original_extent > 0.0 {
            target_extent.map_or(original_extent, f64::from)
        } else {
            0.0
        };
        let tolerance = expected_extent * 1e-3;
        let anchor_tolerance = if expected_extent > 0.0 {
            tolerance
        } else {
            1e-3 * f64::from(target_extent.unwrap_or(1.0))
        };
        // The fitted hierarchy stores Mat4 coefficients. Guard against substantial rounding
        // loss, including a nonzero width collapsing when the new root is composed.
        if (longest_side((min, max)) - expected_extent).abs() > tolerance
            || anchor != NormalizeAnchor::None
                && anchor_point((min, max), anchor, self.space.up_axis)
                    .into_iter()
                    .any(|component| component.abs() > anchor_tolerance)
        {
            return Err(SceneFitError::Unrepresentable);
        }
        checkpoint(cancellation, 0)?;
        Ok(Some((fit, worlds)))
    }

    fn unfitted_bounds(
        &self,
        referenced: &[bool],
        scratch: &mut WorldTransformScratch,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Option<Extrema>, SceneFitError> {
        let mut worlds = Vec::new();
        if !self.mesh_instances.is_empty() {
            worlds.try_reserve_exact(self.nodes.len())?;
            worlds.resize(self.nodes.len(), WideAffine::IDENTITY);
            self.walk_world_nodes(scratch, true, cancellation, |id, parent, node| {
                let local = WideAffine::from_mat4(node.transform.to_matrix())?;
                worlds[id.index()] = match parent {
                    Some(parent) => worlds[parent.index()].combine(local)?,
                    None => local,
                };
                Ok(())
            })?;
        }
        self.bounds_for_fit(
            referenced,
            WideAffine::IDENTITY,
            cancellation,
            |node, local| {
                let world = worlds[node.index()];
                match local {
                    Some(local) => world.combine(WideAffine::from_mat4(local.to_matrix())?),
                    None => Ok(world),
                }
            },
        )
    }

    fn bounds_for_fit(
        &self,
        referenced: &[bool],
        unplaced: WideAffine,
        cancellation: Option<&CancellationToken>,
        placement: impl Fn(NodeId, Option<&AuthoredTransform>) -> Result<WideAffine, SceneFitError>,
    ) -> Result<Option<Extrema>, SceneFitError> {
        let mut extrema = None;
        for (index, instance) in self.mesh_instances.iter().enumerate() {
            checkpoint(cancellation, index)?;
            if self.node(instance.node).is_none() {
                return Err(SceneFitError::Unrepresentable);
            }
            let mesh = &self[instance.mesh];
            let locals = instance.instance_transforms.as_deref();
            let locals = locals
                .into_iter()
                .flatten()
                .map(Some)
                .chain(locals.is_none().then_some(None));
            for (index, local) in locals.enumerate() {
                checkpoint(cancellation, index)?;
                let transform = placement(instance.node, local)?;
                extend_bounds(
                    &mut extrema,
                    mesh,
                    |point| transform.point(point),
                    cancellation,
                )?;
            }
        }
        for (index, (mesh, &referenced)) in self.meshes.iter().zip(referenced).enumerate() {
            checkpoint(cancellation, index)?;
            if !referenced {
                extend_bounds(
                    &mut extrema,
                    mesh,
                    |point| unplaced.point(point),
                    cancellation,
                )?;
            }
        }
        checkpoint(cancellation, 0)?;
        Ok(extrema)
    }
}

pub(super) fn checkpoint(
    cancellation: Option<&CancellationToken>,
    index: usize,
) -> Result<(), SceneFitError> {
    if index.is_multiple_of(1024) && cancellation.is_some_and(CancellationToken::is_cancelled) {
        return Err(SceneFitError::Cancelled);
    }
    Ok(())
}

// Keep the pre-fit product wide so a small fitted parent can rescue an overflowing f32 hierarchy.
#[derive(Clone, Copy)]
struct WideAffine([[f64; 3]; 4]);

impl WideAffine {
    const IDENTITY: Self = Self([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0.; 3]]);

    fn from_mat4(matrix: Mat4) -> Result<Self, SceneFitError> {
        if !matrix.is_affine() || !matrix.is_finite() {
            return Err(SceneFitError::Unrepresentable);
        }
        Ok(Self(
            matrix.columns.map(|[x, y, z, _]| [x, y, z].map(f64::from)),
        ))
    }

    fn combine(self, Self([x, y, z, translation]): Self) -> Result<Self, SceneFitError> {
        let columns = [
            self.vector(x),
            self.vector(y),
            self.vector(z),
            self.point(translation),
        ];
        columns
            .into_iter()
            .flatten()
            .all(f64::is_finite)
            .then_some(Self(columns))
            .ok_or(SceneFitError::Unrepresentable)
    }

    fn vector(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let [cx, cy, cz, _] = self.0;
        std::array::from_fn(|lane| cx[lane] * x + cy[lane] * y + cz[lane] * z)
    }

    fn point(self, point: [f64; 3]) -> [f64; 3] {
        let [x, y, z] = self.vector(point);
        let [tx, ty, tz] = self.0[3];
        [x + tx, y + ty, z + tz]
    }
}

fn extend_bounds(
    extrema: &mut Option<Extrema>,
    mesh: &LogicalMesh,
    point: impl Fn([f64; 3]) -> [f64; 3],
    cancellation: Option<&CancellationToken>,
) -> Result<(), SceneFitError> {
    for (index, primitive) in mesh.primitives.iter().enumerate() {
        checkpoint(cancellation, index)?;
        for vertex in 0..primitive.positions.len() {
            checkpoint(cancellation, vertex)?;
            let point = point(primitive.positions.get_f64(vertex));
            if !point.into_iter().all(f64::is_finite) {
                return Err(SceneFitError::Unrepresentable);
            }
            let (min, max) = extrema.get_or_insert((point, point));
            for lane in 0..3 {
                min[lane] = min[lane].min(point[lane]);
                max[lane] = max[lane].max(point[lane]);
            }
        }
    }
    Ok(())
}

fn longest_side((min, max): Extrema) -> f64 {
    (0..3).map(|axis| max[axis] - min[axis]).fold(0.0, f64::max)
}

fn fitting_matrix(
    (min, max): Extrema,
    anchor: NormalizeAnchor,
    up: Option<Axis>,
    target_extent: Option<f32>,
) -> Result<Mat4, SceneFitError> {
    let scale = if let Some(target) = target_extent {
        let extent = longest_side((min, max));
        if extent > 0.0 {
            (f64::from(target) / extent) as f32
        } else {
            1.0
        }
    } else {
        1.0
    };
    if !scale.is_finite() || scale <= 0.0 {
        return Err(SceneFitError::Unrepresentable);
    }

    let origin = anchor_point((min, max), anchor, up);
    let [x, y, z] = origin.map(|position| (-position * f64::from(scale)) as f32);
    let fit = Mat4::from_cols_array_2d([
        [scale, 0.0, 0.0, 0.0],
        [0.0, scale, 0.0, 0.0],
        [0.0, 0.0, scale, 0.0],
        [x, y, z, 1.0],
    ]);
    Aabb::try_from_f64_extrema(fit.transform_point3_f64(min), fit.transform_point3_f64(max))
        .ok_or(SceneFitError::Unrepresentable)?;
    Ok(fit)
}

fn anchor_point((min, max): Extrema, anchor: NormalizeAnchor, up: Option<Axis>) -> [f64; 3] {
    match anchor {
        NormalizeAnchor::None => [0.0; 3],
        NormalizeAnchor::Center => std::array::from_fn(|i| min[i].midpoint(max[i])),
        NormalizeAnchor::GroundOnUpAxis => {
            let up = up.unwrap_or(Axis::PosY).components();
            std::array::from_fn(|i| match up[i] {
                1 => min[i],
                -1 => max[i],
                _ => min[i].midpoint(max[i]),
            })
        }
    }
}
