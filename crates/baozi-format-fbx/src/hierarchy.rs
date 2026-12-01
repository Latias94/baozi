use baozi_core::{AuthoredTransform, EulerOrder, Mat4, Quat, Vec3};
use baozi_import::{ImportContext, ImportError};

use crate::{invalid, properties::PropertySet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inheritance {
    ParentMatrix,
    ComponentwiseScale,
    IgnoreParentScale,
}

/// Scale propagated by FBX in its unscaled parent frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InheritanceScale {
    effective: [f64; 3],
    inherited: [f64; 3],
    effective_animated: bool,
    inherited_animated: bool,
    effective_uniform: bool,
    inherited_uniform: bool,
}

impl InheritanceScale {
    pub(crate) fn can_cancel_uniform_parent(self) -> bool {
        self.effective_uniform && self.inherited_uniform
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ModelTransform {
    pub(crate) translation: Vec3,
    pub(crate) rotation_degrees: Vec3,
    pub(crate) scale: Vec3,
    pub(crate) order: EulerOrder,
    pub(crate) rotation_offset: Vec3,
    pub(crate) rotation_pivot: Vec3,
    pub(crate) pre_rotation: Quat,
    pub(crate) post_rotation_inverse: Quat,
    pub(crate) scaling_offset: Vec3,
    pub(crate) scaling_pivot: Vec3,
    inheritance: Inheritance,
    local: AuthoredTransform,
    geometric: AuthoredTransform,
}

impl ModelTransform {
    pub(crate) fn read(
        properties: PropertySet<'_, '_>,
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let vector = |key, default| read_vec3(properties, key, default);
        let use_rotation_space = properties.integer("RotationActive")?.unwrap_or(1) != 0
            && properties
                .integer("RotationSpaceForLimitOnly")?
                .unwrap_or(0)
                == 0;
        let pre_rotation = vector("PreRotation", Vec3::ZERO)?;
        let post_rotation = vector("PostRotation", Vec3::ZERO)?;
        let (order, pre_rotation, post_rotation_inverse) = if use_rotation_space {
            (
                rotation_order(properties.integer("RotationOrder")?.unwrap_or(0), context)?,
                euler_rotation(EulerOrder::Zyx, pre_rotation),
                euler_rotation(EulerOrder::Zyx, post_rotation).conjugate(),
            )
        } else {
            (EulerOrder::Zyx, Quat::IDENTITY, Quat::IDENTITY)
        };
        let segment_compensation = properties
            .integer_any(&["segmentScaleCompensate", "SegmentScaleCompensate"])?
            .is_some_and(|value| value != 0);
        let inherit_type = if segment_compensation {
            Some(2)
        } else {
            properties.integer("InheritType")?
        };
        let inheritance = match inherit_type {
            Some(0) => Inheritance::ComponentwiseScale,
            None | Some(1) => Inheritance::ParentMatrix,
            Some(2) => Inheritance::IgnoreParentScale,
            Some(value) => {
                context.recover(
                    "fbx.inherit_type",
                    format!("unknown FBX InheritType {value}. Lenient import uses parent matrix multiplication"),
                    None,
                )?;
                Inheritance::ParentMatrix
            }
        };
        let geometric = AuthoredTransform::Trs {
            translation: vector("GeometricTranslation", Vec3::ZERO)?,
            rotation: euler_rotation(EulerOrder::Zyx, vector("GeometricRotation", Vec3::ZERO)?),
            scale: vector("GeometricScaling", Vec3::ONE)?,
        };
        let mut model = Self {
            translation: vector("Lcl Translation", Vec3::ZERO)?,
            rotation_degrees: vector("Lcl Rotation", Vec3::ZERO)?,
            scale: vector("Lcl Scaling", Vec3::ONE)?,
            order,
            rotation_offset: vector("RotationOffset", Vec3::ZERO)?,
            rotation_pivot: vector("RotationPivot", Vec3::ZERO)?,
            pre_rotation,
            post_rotation_inverse,
            scaling_offset: vector("ScalingOffset", Vec3::ZERO)?,
            scaling_pivot: vector("ScalingPivot", Vec3::ZERO)?,
            inheritance,
            local: AuthoredTransform::IDENTITY,
            geometric,
        };
        model.local = model.compose_local();
        if !model.local.is_valid() || !model.local.to_matrix().is_finite() {
            return Err(invalid(
                "model local transform exceeds the supported finite range",
            ));
        }
        if !geometric.is_valid() || !geometric.to_matrix().is_finite() {
            return Err(invalid(
                "geometric transform exceeds the supported finite range",
            ));
        }
        Ok(model)
    }

    pub(crate) fn local(&self) -> AuthoredTransform {
        self.local
    }

    pub(crate) fn geometric(&self) -> AuthoredTransform {
        self.geometric
    }

    pub(crate) fn has_pivot_chain(&self) -> bool {
        self.rotation_offset != Vec3::ZERO
            || self.rotation_pivot != Vec3::ZERO
            || self.pre_rotation != Quat::IDENTITY
            || self.post_rotation_inverse != Quat::IDENTITY
            || self.scaling_offset != Vec3::ZERO
            || self.scaling_pivot != Vec3::ZERO
    }

    pub(crate) fn ignores_parent_scale(&self) -> bool {
        self.inheritance == Inheritance::IgnoreParentScale
    }

    pub(crate) fn uncompensated_scale(&self, animated: bool, uniform: bool) -> InheritanceScale {
        InheritanceScale {
            effective: wide(self.scale),
            inherited: [1.0; 3],
            effective_animated: animated,
            inherited_animated: false,
            effective_uniform: uniform,
            inherited_uniform: true,
        }
    }

    // Resolves FBX's static inherit mode into a local transform that Baozi can
    // compose by ordinary parent matrix multiplication.
    pub(crate) fn resolve_inheritance(
        &self,
        parent: Option<InheritanceScale>,
        rotation_animated: bool,
        scale_animated: bool,
        scale_uniform: bool,
        context: &mut ImportContext<'_>,
    ) -> Result<(AuthoredTransform, InheritanceScale, bool), ImportError> {
        let authored = self.uncompensated_scale(scale_animated, scale_uniform);
        let unchanged = (self.local, authored, false);
        let Some(parent) = parent else {
            return Ok(unchanged);
        };
        let (inherited, inherited_animated, inherited_uniform, dynamic_compensation, mode) =
            match self.inheritance {
                Inheritance::ParentMatrix => return Ok(unchanged),
                Inheritance::ComponentwiseScale => {
                    let rotation = self.pre_rotation
                        * euler_rotation(self.order, self.rotation_degrees)
                        * self.post_rotation_inverse;
                    let matrix = Mat4::from_trs(Vec3::ZERO, rotation, Vec3::ONE);
                    let mixes_axes = (0..3).any(|row| {
                        (0..3).any(|column| row != column && matrix.columns[column][row] != 0.0)
                    });
                    let dynamic = !parent.effective_uniform
                        && (rotation_animated || parent.effective_animated && mixes_axes);
                    (
                        parent.effective,
                        parent.effective_animated,
                        parent.effective_uniform,
                        dynamic,
                        "RrSs",
                    )
                }
                Inheritance::IgnoreParentScale => {
                    let dynamic = parent.effective_animated
                        || parent.inherited_animated
                        || (rotation_animated || scale_animated)
                            && parent.effective != parent.inherited;
                    (
                        parent.inherited,
                        parent.inherited_animated,
                        parent.inherited_uniform,
                        dynamic,
                        "Rrs",
                    )
                }
            };
        let effective = std::array::from_fn(|axis| authored.effective[axis] * inherited[axis]);
        if !effective.into_iter().all(f64::is_finite) {
            return Err(invalid(
                "inherited model scale exceeds the supported finite range",
            ));
        }

        // FBX applies the chosen inherited scale on the right of L = R * S.
        // Baozi's parent world already contains diag(parent.effective), so remove
        // it on the left. Translation is scaled by the parent in both systems.
        let base = self.local.to_matrix();
        let mut compensated = base;
        let mut missing = false;
        for (column, inherited) in inherited.into_iter().enumerate() {
            for (row, parent) in parent.effective.into_iter().enumerate() {
                let coefficient = &mut compensated.columns[column][row];
                if *coefficient == 0.0 || parent == inherited {
                    continue;
                }
                let target = f64::from(*coefficient) * inherited;
                if parent == 0.0 {
                    // Ignore rounding residue from nominally zero rotation entries.
                    missing |=
                        target.abs() > effective[column].abs() * (4.0 * f64::from(f32::EPSILON));
                    continue;
                }
                let value = target / parent;
                let stored = value as f32;
                if !stored.is_finite() || (stored == 0.0 && value != 0.0) {
                    missing = true;
                } else {
                    *coefficient = stored;
                }
            }
        }
        if missing {
            context.recover(
                "fbx.inherit_type",
                format!("FBX {mode} inheritance cannot be fully represented through the parent scale. Lenient import keeps the representable compensation"),
                None,
            )?;
        }
        let local = if compensated == base {
            self.local
        } else {
            AuthoredTransform::Matrix(compensated)
        };
        // Propagate authored scale like an ordinary parent after a lossy fallback.
        let propagated = if missing {
            unchanged.1
        } else {
            InheritanceScale {
                effective,
                inherited,
                effective_animated: scale_animated || inherited_animated,
                inherited_animated,
                effective_uniform: scale_uniform && inherited_uniform,
                inherited_uniform,
            }
        };
        Ok((local, propagated, dynamic_compensation))
    }

    fn compose_local(&self) -> AuthoredTransform {
        let rotation = euler_rotation(self.order, self.rotation_degrees);
        if !self.has_pivot_chain() {
            return AuthoredTransform::Trs {
                translation: self.translation,
                rotation,
                scale: self.scale,
            };
        }
        let rotation = self.pre_rotation * rotation * self.post_rotation_inverse;
        let translation = wide(self.translation);
        let rotation_offset = wide(self.rotation_offset);
        let rotation_pivot = wide(self.rotation_pivot);
        let scaling_offset = wide(self.scaling_offset);
        let scaling_pivot = wide(self.scaling_pivot);
        let scale = wide(self.scale);

        // T * Roff * Rp * Rpre * R * Rpost^-1 * Rp^-1 * Soff * Sp * S * Sp^-1.
        // Collapse the static translations in f64 before narrowing the final matrix.
        let after_rotation = std::array::from_fn(|axis| {
            -rotation_pivot[axis] + scaling_offset[axis] + (1.0 - scale[axis]) * scaling_pivot[axis]
        });
        let turned =
            Mat4::from_trs(Vec3::ZERO, rotation, Vec3::ONE).transform_point3_f64(after_rotation);
        let translation = Vec3::from_array(std::array::from_fn(|axis| {
            (translation[axis] + rotation_offset[axis] + rotation_pivot[axis] + turned[axis]) as f32
        }));
        AuthoredTransform::Matrix(Mat4::from_trs(translation, rotation, self.scale))
    }
}

fn read_vec3(
    properties: PropertySet<'_, '_>,
    key: &str,
    default: Vec3,
) -> Result<Vec3, ImportError> {
    let Some(value) = properties.vec3(key)? else {
        return Ok(default);
    };
    let value = Vec3::from_array(value.map(|number| number as f32));
    value.is_finite().then_some(value).ok_or_else(|| {
        invalid(format_args!(
            "property {key} exceeds the supported finite transform range"
        ))
    })
}

fn wide(value: Vec3) -> [f64; 3] {
    value.to_array().map(f64::from)
}

fn euler_rotation(order: EulerOrder, degrees: Vec3) -> Quat {
    order.to_quat(degrees.to_array().map(f32::to_radians))
}

fn rotation_order(index: i64, context: &mut ImportContext<'_>) -> Result<EulerOrder, ImportError> {
    // FBX lists the fixed-axis operations from first applied to last applied.
    // Baozi lists quaternion factors in multiplication order.
    Ok(match index {
        0 => EulerOrder::Zyx,
        1 => EulerOrder::Yzx,
        2 => EulerOrder::Xzy,
        3 => EulerOrder::Zxy,
        4 => EulerOrder::Yxz,
        5 => EulerOrder::Xyz,
        _ => {
            context.recover(
                "fbx.rotation_order",
                format!(
                    "unsupported FBX RotationOrder {index}. Lenient import uses fixed-axis XYZ"
                ),
                None,
            )?;
            EulerOrder::Zyx
        }
    })
}
