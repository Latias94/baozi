use std::collections::HashMap;

use baozi_core::{JointLimits, KinematicJoint, KinematicJointKind, MetadataMap, MetadataValue};
use baozi_import::{ImportContext, ImportError};

use crate::{
    Build,
    build::reserve_map,
    copy_text,
    numbers::{nonnegative, scalar, scalar64},
    physics::unit_axis,
    xml::Element,
};

use super::{
    at,
    defaults::{Attributes, RigidPose, coordinates, fits_scene},
    document::{Compiler, boolean},
    location, metadata,
};

struct AuthoredJoint<'a> {
    body: &'a Element,
    duplicate: bool,
}

#[derive(Default)]
pub(super) struct JointNames<'a> {
    authored: HashMap<&'a str, AuthoredJoint<'a>>,
    next_generated: usize,
}

impl<'a> JointNames<'a> {
    pub(super) fn read(
        model: &'a Element,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut names = Self::default();
        for worldbody in model.named("worldbody") {
            names.collect(worldbody, None, ctx)?;
        }
        Ok(names)
    }

    fn collect(
        &mut self,
        element: &'a Element,
        body: Option<&'a Element>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        for child in &element.children {
            ctx.check_cancelled()?;
            match child.name.as_str() {
                "body" => self.collect(child, Some(child), ctx)?,
                "frame" => self.collect(child, body, ctx)?,
                "joint" | "freejoint" => {
                    let (Some(body), Some(name)) = (body, authored_name(child)) else {
                        continue;
                    };
                    if let Some(first) = self.authored.get_mut(name) {
                        first.duplicate = true;
                        let first_body = first.body.attr("name").unwrap_or("<unnamed>");
                        let second_body = body.attr("name").unwrap_or("<unnamed>");
                        ctx.recover(
                            "mjcf.duplicate_joint",
                            format!("duplicate MJCF joint name {name:?} in bodies {first_body:?} and {second_body:?}"),
                            Some(location(child)),
                        )?;
                    } else {
                        reserve_map(&mut self.authored, ctx)?;
                        self.authored.insert(
                            name,
                            AuthoredJoint {
                                body,
                                duplicate: false,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn generate(&mut self, ctx: &ImportContext<'_>) -> Result<String, ImportError> {
        loop {
            ctx.check_cancelled()?;
            let name = format!("mjcf_joint_{}", self.next_generated);
            self.next_generated += 1;
            if !self.authored.contains_key(name.as_str()) {
                return copy_text(&name, ctx);
            }
        }
    }
}

fn authored_name(element: &Element) -> Option<&str> {
    element.attr("name").filter(|name| !name.trim().is_empty())
}

pub(super) struct JointSource<'a> {
    attributes: Attributes<'a>,
    kind: &'a str,
    pub(super) position: [f64; 3],
    axis: [f64; 3],
    limited: bool,
    range: Option<[f64; 2]>,
    pub(super) reference: Option<f64>,
}

impl<'a> JointSource<'a> {
    pub(super) fn read(
        attributes: Attributes<'a>,
        frame: RigidPose,
        compiler: Compiler<'_>,
        build: &Build<'_, '_>,
    ) -> Result<(Self, MetadataMap), ImportError> {
        let element = attributes.element;
        let kind = attributes.attr("type").unwrap_or("hinge");
        if !matches!(kind, "free" | "ball" | "slide" | "hinge") {
            return Err(at(element, format_args!("unknown MJCF joint type {kind}")));
        }
        let position =
            frame.transform_point(attributes.parse("pos", coordinates)?.unwrap_or([0.0; 3]));
        let axis = frame.transform_vector(
            attributes
                .parse("axis", coordinates)?
                .unwrap_or([0.0, 0.0, 1.0]),
        );
        if !fits_scene(position) || !fits_scene(axis) {
            return Err(at(
                element,
                "composed MJCF joint position or axis exceeds the finite range",
            ));
        }
        let damping = attributes.parse("damping", scalar)?.unwrap_or(0.0);
        let range = attributes.parse::<[f64; 2]>("range", coordinates)?;
        let limited = match attributes.attr("limited").unwrap_or("auto") {
            "auto" if range.is_some() && !compiler.autolimits => {
                return Err(at(
                    element,
                    "MJCF joint range requires explicit limited when autolimits is false",
                ));
            }
            "auto" => range.is_some() && kind != "free",
            value => boolean(value).map_err(|error| error.with_location(location(element)))?,
        };
        let range = range.map(|range| {
            if compiler.degrees && matches!(kind, "hinge" | "ball") {
                range.map(f64::to_radians)
            } else {
                range
            }
        });
        let reference = if matches!(kind, "hinge" | "slide") {
            attributes.parse("ref", scalar64)?.map(|value| {
                if kind == "hinge" && compiler.degrees {
                    value.to_radians()
                } else {
                    value
                }
            })
        } else {
            None
        };
        let mut properties = joint_identity(element, kind, build)?;
        for (key, value) in [
            (
                "pos",
                MetadataValue::Vec3(position.map(|value| value as f32)),
            ),
            ("axis", MetadataValue::Vec3(axis.map(|value| value as f32))),
            ("limited", MetadataValue::Bool(limited)),
            ("damping", MetadataValue::Float(f64::from(damping))),
        ] {
            metadata(&mut properties, key, value, build)?;
        }
        if let Some(range) = range {
            metadata(
                &mut properties,
                "range",
                MetadataValue::Vec2(range.map(|value| value as f32)),
                build,
            )?;
        }
        if let Some(reference) = reference {
            metadata(
                &mut properties,
                "ref",
                MetadataValue::Float(reference),
                build,
            )?;
        }
        Ok((
            Self {
                attributes,
                kind,
                position,
                axis,
                limited,
                range,
                reference,
            },
            properties,
        ))
    }

    pub(super) fn typed(
        &self,
        names: &mut JointNames<'_>,
        ctx: &ImportContext<'_>,
    ) -> Result<Option<KinematicJoint>, ImportError> {
        let kind = match (self.kind, self.limited) {
            ("hinge", true) => KinematicJointKind::Revolute,
            ("hinge", false) => KinematicJointKind::Continuous,
            ("slide", _) => KinematicJointKind::Prismatic,
            _ => return Ok(None),
        };
        let name = authored_name(self.attributes.element);
        if name
            .and_then(|name| names.authored.get(name))
            .is_some_and(|name| name.duplicate)
        {
            return Ok(None);
        }
        let Some(axis) = unit_axis(self.axis) else {
            return Ok(None);
        };
        let limits = if self.limited {
            self.range.and_then(|[lower, upper]| {
                let reference = self.reference.unwrap_or(0.0);
                let bounds = JointLimits::new(lower - reference, upper - reference);
                bounds.is_valid().then_some(bounds)
            })
        } else {
            None
        };
        if self.limited && limits.is_none() {
            return Ok(None);
        }

        let name = match name {
            Some(name) => copy_text(name, ctx)?,
            None => names.generate(ctx)?,
        };
        let mut joint = KinematicJoint::new(name, kind, axis);
        joint.qpos0 = self.reference;
        joint.limits = limits;
        joint.damping = self.attributes.attr("damping").and_then(nonnegative);
        joint.friction = self.attributes.attr("frictionloss").and_then(nonnegative);
        joint.stiffness = self.attributes.attr("stiffness").and_then(nonnegative);
        joint.armature = self.attributes.parse("armature", |value| {
            nonnegative(value)
                .ok_or_else(|| crate::invalid("MJCF armature must be finite and nonnegative"))
        })?;
        Ok(Some(joint))
    }
}

pub(super) fn free_joint(
    element: &Element,
    build: &Build<'_, '_>,
) -> Result<MetadataMap, ImportError> {
    let mut properties = joint_identity(element, "free", build)?;
    metadata(
        &mut properties,
        "limited",
        MetadataValue::Bool(false),
        build,
    )?;
    metadata(&mut properties, "damping", MetadataValue::Float(0.0), build)?;
    Ok(properties)
}

fn joint_identity(
    element: &Element,
    kind: &str,
    build: &Build<'_, '_>,
) -> Result<MetadataMap, ImportError> {
    let mut properties = MetadataMap::new();
    metadata(
        &mut properties,
        "type",
        MetadataValue::String(copy_text(kind, build.ctx)?),
        build,
    )?;
    if let Some(name) = element.attr("name") {
        metadata(
            &mut properties,
            "name",
            MetadataValue::String(copy_text(name, build.ctx)?),
            build,
        )?;
    }
    Ok(properties)
}
