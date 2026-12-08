use std::sync::Arc;

use super::{Evaluated, Evaluator, Mount, Placement, Shape, union_bounds};
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{IDENTITY, Mat4D, invert_affine, mul, mul_scalar, rotate_deg, sub, translate};
use crate::mating::{MatingPatch, anchor_normal};
use crate::recipe::{
    ALIGN_AXES_REQUIRED, AlignAnchor, AttachToParent, AxisAlign, TransformDef, UpAxis,
};
use crate::socket::{BuiltInAnchor, SocketFrame, SocketRef, align_child_to_target};

impl Evaluator<'_, '_> {
    pub(super) fn align(
        &mut self,
        source: &str,
        target: &str,
        axes: [Option<AxisAlign>; 3],
    ) -> Result<Evaluated, ModelError> {
        if axes.iter().all(Option::is_none) {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                ALIGN_AXES_REQUIRED,
            ));
        }
        if axes.iter().flatten().any(|a| !a.offset.is_finite()) {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                "align offsets must be finite",
            ));
        }
        let source = self.eval(source)?;
        let target = self.eval(target)?;
        let mut placed = source.as_ref().clone();
        for row in &mut placed.mat[..3] {
            row[3] = 0.0;
        }
        // Keep the source's linear transform and nested placements while measuring
        // its anchors without the translation that alignment replaces.
        let source_bounds = self.align_bounds(&placed, "source")?;
        let target_bounds = self.align_bounds(&target, "target")?;
        let mut expected = [None; 3];
        for (i, axis) in axes.into_iter().enumerate() {
            if let Some(axis) = axis {
                let from = anchor(axis.source, source_bounds.min[i], source_bounds.max[i]);
                let to = anchor(axis.target, target_bounds.min[i], target_bounds.max[i]);
                let goal = to + axis.offset;
                placed.mat[i][3] = goal - from;
                expected[i] = Some((axis.source, goal));
            } else {
                placed.mat[i][3] = source.mat[i][3];
            }
        }
        invert_affine(&placed.mat)?;
        let bounds = self.align_bounds(&placed, "source")?;
        for (i, goal) in expected.into_iter().enumerate() {
            if let Some((kind, goal)) = goal {
                let actual = anchor(kind, bounds.min[i], bounds.max[i]);
                let relative = 8.0 * f64::EPSILON;
                let width_tolerance =
                    relative * source_bounds.max[i] - relative * source_bounds.min[i];
                let tolerance = width_tolerance.max(relative * goal.abs());
                if (actual - goal).abs() > tolerance {
                    return Err(ModelError::new(
                        ModelErrorKind::InvalidRecipe,
                        "align anchor cannot be resolved at the placed coordinates",
                    ));
                }
            }
        }
        Ok(placed)
    }

    fn align_bounds(
        &mut self,
        value: &Evaluated,
        operand: &str,
    ) -> Result<crate::socket::Aabb64, ModelError> {
        self.placed_bounds(value, &[], &IDENTITY, 1)?
            .ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    format!("align {operand} has empty bounds"),
                )
            })
    }

    pub(super) fn mount(
        &mut self,
        parent: &Arc<Evaluated>,
        child: &Arc<Evaluated>,
        attach: &AttachToParent,
        center: bool,
    ) -> Result<Mount, ModelError> {
        let (frame, pivot, patch) = match attach {
            AttachToParent::OnTop { gap } => {
                let (target, pivot, patch) = self.stack_frames(parent, child, *gap, center)?;
                (target.matrix(), pivot, patch)
            }
            AttachToParent::Socket {
                parent_socket,
                child_socket,
                gap,
                twist_deg,
            } => {
                let target = self.resolve_socket(parent, parent_socket)?;
                let pivot = self.resolve_socket(child, child_socket)?;
                let patch = MatingPatch::socket(target, parent_socket, *gap, self.recipe.up_axis);
                let mut frame = target.matrix();
                if *twist_deg != 0.0 {
                    // Local +Z is the mating socket's forward axis.
                    frame = mul(&frame, &rotate_deg([0.0, 0.0, *twist_deg]));
                }
                (frame, pivot, patch)
            }
        };
        self.build_mount(parent, &frame, pivot, patch)
    }

    fn build_mount(
        &mut self,
        parent: &Evaluated,
        target_frame: &Mat4D,
        pivot: SocketFrame,
        mut patch: MatingPatch,
    ) -> Result<Mount, ModelError> {
        let shift = if patch.gap == 0.0 {
            IDENTITY
        } else {
            let normal = match patch.normal {
                Some(normal) => normal,
                None => self.support_normal(parent, patch.point, patch.preferred)?,
            };
            patch.normal = Some(normal);
            translate(mul_scalar(normal, patch.gap))
        };
        let frame = mul(&shift, target_frame);
        let child_offset = invert_affine(&pivot.matrix())?;
        invert_affine(&frame)?;
        Ok(Mount {
            frame,
            child_offset,
            patch,
        })
    }

    fn stack_frames(
        &mut self,
        target: &Evaluated,
        child: &Evaluated,
        gap: f64,
        center: bool,
    ) -> Result<(SocketFrame, SocketFrame, MatingPatch), ModelError> {
        let mut target = self.anchor_frame(target, BuiltInAnchor::TopCenter)?;
        let pivot = self.anchor_frame(child, BuiltInAnchor::BottomCenter)?;
        if !center {
            let mut origin = pivot.origin();
            let up = self.recipe.up_axis.index();
            origin[up] = target.origin()[up];
            let [_, y, z] = target.axes();
            target = SocketFrame::new(origin, y, z)?;
        }
        let patch = MatingPatch {
            on_top: true,
            ..MatingPatch::socket(
                target,
                &SocketRef::Anchor(BuiltInAnchor::TopCenter),
                gap,
                self.recipe.up_axis,
            )
        };
        Ok((target, pivot, patch))
    }

    pub(super) fn pair(
        &mut self,
        target: Arc<Evaluated>,
        child: Arc<Evaluated>,
        attach: &AttachToParent,
        names: [Option<&str>; 2],
        center: Option<bool>,
        name: &str,
    ) -> Result<Evaluated, ModelError> {
        self.ledger.charge_instances(2)?;
        self.ledger.charge_buffer(2, size_of::<Placement>())?;
        let mut target_placement = Placement::implicit(target.clone(), IDENTITY);
        let centered = center.unwrap_or(true);
        let mat;
        let children = if names == [None; 2] {
            let patch;
            (mat, patch) = match attach {
                AttachToParent::OnTop { gap } => {
                    let (top, bottom, patch) =
                        self.stack_frames(&target, &child, *gap, centered)?;
                    let mut offset = sub(top.origin(), bottom.origin());
                    offset[self.recipe.up_axis.index()] += gap;
                    (translate(offset), patch)
                }
                AttachToParent::Socket {
                    parent_socket,
                    child_socket,
                    gap,
                    ..
                } => {
                    let target = self.resolve_socket(&target, parent_socket)?;
                    let child = self.resolve_socket(&child, child_socket)?;
                    (
                        align_child_to_target(&child, &target),
                        MatingPatch::socket(target, parent_socket, *gap, self.recipe.up_axis),
                    )
                }
            };
            invert_affine(&mat)?;
            self.ledger.charge_buffer(1, size_of::<MatingPatch>())?;
            let mut child = Placement::implicit(child.clone(), mat);
            child.legacy_mate = Some(Box::new(patch));
            let children = vec![target_placement, child];
            self.check_overlap(&children);
            children
        } else {
            self.ledger.charge_buffer(1, size_of::<Mount>())?;
            let mount = self.mount(&target, &child, attach, centered)?;
            mat = mul(&mount.frame, &mount.child_offset);
            invert_affine(&mat)?;
            let mut child = Placement::implicit(child.clone(), mat);
            child.authored = Some(TransformDef::default());
            child.name = names[1].map(str::to_owned);
            child.mount = Some(Box::new(mount));
            target_placement.authored = Some(TransformDef::default());
            target_placement.name = names[0].map(str::to_owned);
            target_placement.bounds =
                union_bounds(target_placement.bounds.into_iter().chain(child.bounds));
            target_placement.children.push(child);
            vec![target_placement]
        };
        if center.is_none()
            && (0..3).any(|i| {
                i != self.recipe.up_axis.index() && child.mat[i][3] != 0.0 && mat[i][3] != 0.0
            })
        {
            self.geometry_warning(
                name,
                "geometry.place_on_top_centered_offset",
                "place_on_top centered a horizontally translated child. Set center_xy = false to preserve its offset or center_xy = true to center it explicitly".into(),
            );
        }
        let bounds = union_bounds(children.iter().filter_map(|child| child.bounds));
        Ok(Evaluated::new(Shape::Group(children.into()), bounds))
    }
}

fn anchor(anchor: AlignAnchor, min: f64, max: f64) -> f64 {
    match anchor {
        AlignAnchor::Min => min,
        AlignAnchor::Center => min.midpoint(max),
        AlignAnchor::Max => max,
    }
}

impl MatingPatch {
    fn socket(frame: SocketFrame, reference: &SocketRef, gap: f64, up_axis: UpAxis) -> Self {
        let [tangent, _up, forward] = frame.axes();
        Self {
            point: frame.origin(),
            normal: match reference {
                SocketRef::Anchor(BuiltInAnchor::TopCenter) => Some(up_axis.direction()),
                SocketRef::Anchor(BuiltInAnchor::BottomCenter) => {
                    Some(mul_scalar(up_axis.direction(), -1.0))
                }
                SocketRef::Anchor(anchor) => anchor_normal(*anchor),
                SocketRef::Named(_) => None,
            },
            // Off-surface sockets (such as the center of a hollow bore) fall back
            // to their authored `forward` axis instead of latching onto a distant wall.
            preferred: forward,
            tangent,
            gap,
            on_top: false,
        }
    }
}
