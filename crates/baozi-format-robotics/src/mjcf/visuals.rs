//! Project MJCF bodies and visual elements into scene nodes.
//! Frame elements carry pose and default-class scope without adding nodes.
//! Joint metadata retains the authored body frame.

use std::collections::HashMap;

use baozi_core::{
    Camera, CameraId, CameraProjection, CollisionRole, LegacyAttenuation, Light, LightId,
    LightKind, MetadataValue, Node, NodeId, RigidBodyPhysics,
};
use baozi_import::{ImportContext, ImportError};

use crate::{
    Build,
    build::GeometryPlacement,
    build::reserve_map,
    copy_text, invalid,
    numbers::{floats, floats64, scalar},
    orientation,
    physics::static_body,
    push,
    xml::Element,
};

use super::{
    MjcfGeometryMode, MjcfOptions,
    assets::Assets,
    at, constraints,
    defaults::{Attributes, Defaults, Pose, RigidPose, coordinates},
    document::{Compiler, boolean, integer},
    geometry::{self, Geometry},
    joints::{JointNames, JointSource, free_joint},
    location, metadata, metadata_key,
    physics::{self, Inertia},
};

const COLLISION_OMITTED: &str = "baozi.robotics.collision_omitted";

pub(super) fn read<'a>(
    model: &'a Element,
    compiler: Compiler<'a>,
    defaults: &'a Defaults<'a>,
    assets: Assets<'a>,
    options: &MjcfOptions,
    build: &mut Build<'_, '_>,
) -> Result<(), ImportError> {
    let mut world = World {
        compiler,
        defaults,
        assets,
        options,
        joint_names: JointNames::read(model, build.ctx)?,
        world_link: None,
        body_names: model
            .named("contact")
            .any(|contact| contact.child("exclude").is_some())
            .then(HashMap::new),
        build,
    };
    for element in model.named("worldbody") {
        world.children(
            element,
            Scope {
                parent: None,
                class: defaults.child_class(element, None)?,
                frame: RigidPose::IDENTITY,
                fixed_to_world: true,
            },
        )?;
    }
    constraints::read(model, world.body_names.as_ref(), world.build)
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    parent: Option<NodeId>,
    class: Option<&'a str>,
    frame: RigidPose,
    fixed_to_world: bool,
}

impl Scope<'_> {
    fn node(
        self,
        element: &Element,
        pose: RigidPose,
        ctx: &ImportContext<'_>,
    ) -> Result<Node, ImportError> {
        let mut node = Node::new();
        node.name = name(element, ctx)?;
        node.set_transform_f64(self.frame.compose(pose, element)?.authored());
        Ok(node)
    }
}

struct World<'a, 'b, 'ctx, 'io> {
    compiler: Compiler<'a>,
    defaults: &'a Defaults<'a>,
    assets: Assets<'a>,
    options: &'b MjcfOptions,
    joint_names: JointNames<'a>,
    world_link: Option<NodeId>,
    body_names: Option<HashMap<&'a str, Option<NodeId>>>,
    build: &'b mut Build<'ctx, 'io>,
}

#[derive(Default)]
struct BodyData<'a> {
    items: Vec<MetadataValue>,
    first: Option<JointSource<'a>>,
    inertial: Option<(&'a Element, Scope<'a>)>,
}

impl<'a> World<'a, '_, '_, '_> {
    fn children(&mut self, element: &'a Element, scope: Scope<'a>) -> Result<(), ImportError> {
        for child in &element.children {
            self.build.ctx.check_cancelled()?;
            match child.name.as_str() {
                "body" => self.body(child, scope)?,
                "frame" => self.children(child, self.frame_scope(child, scope)?)?,
                "geom" | "site" | "camera" | "light" => {
                    let attributes = self.defaults.attributes(child, scope.class)?;
                    match child.name.as_str() {
                        "geom" => self.geom(attributes, scope)?,
                        "site" => {
                            let pose = Pose::read(attributes, self.compiler)?;
                            let mut marker = scope.node(child, pose.rigid, self.build.ctx)?;
                            marker.is_site =
                                marker.name.as_deref().is_some_and(|name| !name.is_empty());
                            self.build.node(scope.parent, marker)?;
                        }
                        "camera" => camera(attributes, scope, self.compiler, self.build)?,
                        _ => light(attributes, scope, self.build)?,
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn frame_scope(
        &self,
        element: &'a Element,
        scope: Scope<'a>,
    ) -> Result<Scope<'a>, ImportError> {
        let attributes = self.defaults.attributes(element, scope.class)?;
        let pose = Pose::read(attributes, self.compiler)?;
        // Frames have no pose defaults of their own. Their childclass still
        // selects defaults for the wrapped elements.
        Ok(Scope {
            class: self.defaults.child_class(element, scope.class)?,
            frame: scope.frame.compose(pose.rigid, element)?,
            ..scope
        })
    }

    fn body(&mut self, element: &'a Element, scope: Scope<'a>) -> Result<(), ImportError> {
        let attributes = self.defaults.attributes(element, scope.class)?;
        // The body node consumes the enclosing frame. Start a fresh frame
        // for descendants so that transform is not applied twice.
        let mut body_scope = Scope {
            parent: None,
            class: self.defaults.child_class(element, scope.class)?,
            frame: RigidPose::IDENTITY,
            fixed_to_world: scope.fixed_to_world,
        };
        let pose = Pose::read(attributes, self.compiler)?;
        let mut pose = scope.frame.compose(pose.rigid, element)?;
        let mut body = Node::new();
        body.name = name(element, self.build.ctx)?;
        let mut data = BodyData::default();
        self.collect_body(element, body_scope, &mut data)?;
        body.rigid_body = self.body_inertia(element, body_scope, &data)?;
        body_scope.fixed_to_world &= data.items.is_empty();

        let mut parent = scope.parent;
        if data.items.len() == 1
            && let Some(first) = data.first.as_ref()
        {
            if let Some(reference) = first.reference {
                metadata(
                    &mut body.metadata,
                    "mjcf.joint.ref",
                    MetadataValue::Float(reference),
                    self.build,
                )?;
            }
            if let Some(joint) = first.typed(&mut self.joint_names, self.build.ctx)? {
                // Shift the node origin to the joint. Undo that shift for attachments.
                let pivot = first.position;
                pose = pose.compose(RigidPose::translated(pivot), element)?;
                body_scope.frame = RigidPose::translated(pivot.map(|value| -value));
                if let Some(inertial) = &mut body.rigid_body {
                    for (center, offset) in inertial.center_of_mass.iter_mut().zip(pivot) {
                        *center -= offset;
                    }
                }
                body.joint = Some(joint);
                if let Some(id) = parent {
                    // A jointless body welded to the world is a static joint endpoint.
                    if scope.fixed_to_world && self.build.scene[id].rigid_body.is_none() {
                        self.build.scene[id].rigid_body = Some(static_body());
                    }
                } else {
                    parent = Some(self.world_link()?);
                }
            }
        }
        body.set_transform_f64(pose.authored());
        if !data.items.is_empty() {
            metadata(
                &mut body.metadata,
                "mjcf.joint.items",
                MetadataValue::Array(data.items),
                self.build,
            )?;
        }
        let id = self.build.node(parent, body)?;
        if let Some(names) = &mut self.body_names
            && let Some(name) = element.attr("name")
        {
            if let Some(existing) = names.get_mut(name) {
                *existing = None;
            } else {
                reserve_map(names, self.build.ctx)?;
                names.insert(name, Some(id));
            }
        }
        body_scope.parent = Some(id);
        self.children(element, body_scope)
    }

    fn world_link(&mut self) -> Result<NodeId, ImportError> {
        if let Some(id) = self.world_link {
            return Ok(id);
        }
        let mut world = Node::new();
        world.name = Some(copy_text("world", self.build.ctx)?);
        world.rigid_body = Some(static_body());
        let id = self.build.node(None, world)?;
        self.world_link = Some(id);
        Ok(id)
    }

    fn collect_body(
        &self,
        element: &'a Element,
        scope: Scope<'a>,
        data: &mut BodyData<'a>,
    ) -> Result<(), ImportError> {
        // Walk through frame wrappers in document order. A nested body owns
        // its own joint list, and freejoint bypasses class defaults.
        for child in &element.children {
            self.build.ctx.check_cancelled()?;
            let properties = match child.name.as_str() {
                "joint" => {
                    let attributes = self.defaults.attributes(child, scope.class)?;
                    let (source, properties) =
                        JointSource::read(attributes, scope.frame, self.compiler, self.build)?;
                    if data.items.is_empty() {
                        data.first = Some(source);
                    }
                    properties
                }
                "freejoint" => free_joint(child, self.build)?,
                "inertial" => {
                    data.inertial.get_or_insert((child, scope));
                    continue;
                }
                "frame" => {
                    self.collect_body(child, self.frame_scope(child, scope)?, data)?;
                    continue;
                }
                _ => continue,
            };
            push(
                &mut data.items,
                MetadataValue::Map(properties),
                self.build.ctx,
            )?;
        }
        Ok(())
    }

    fn body_inertia(
        &mut self,
        element: &'a Element,
        scope: Scope<'a>,
        data: &BodyData<'a>,
    ) -> Result<Option<RigidBodyPhysics>, ImportError> {
        if let Some((element, scope)) = data.inertial {
            return Ok(self
                .defaults
                .attributes(element, scope.class)
                .ok()
                .and_then(|attributes| physics::inertial(attributes, scope.frame, self.compiler)));
        }
        if data.items.is_empty() {
            return Ok(None);
        }
        let mut inertia = Inertia::default();
        if self.collect_inertia(element, scope, &mut inertia)? {
            inertia.finish(element, self.build.ctx)
        } else {
            Ok(None)
        }
    }

    fn collect_inertia(
        &mut self,
        element: &'a Element,
        scope: Scope<'a>,
        inertia: &mut Inertia,
    ) -> Result<bool, ImportError> {
        for child in &element.children {
            self.build.ctx.check_cancelled()?;
            let complete = match child.name.as_str() {
                "geom" => inertia.include_geom(
                    self.defaults.attributes(child, scope.class)?,
                    scope.frame,
                    self.compiler,
                    self.build.ctx,
                )?,
                "frame" => self.collect_inertia(child, self.frame_scope(child, scope)?, inertia)?,
                _ => continue,
            };
            if !complete {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn geom(&mut self, attributes: Attributes<'a>, scope: Scope<'a>) -> Result<(), ImportError> {
        let group = attributes.parse("group", integer)?.unwrap_or(0);
        let visible_group = (0..=2).contains(&group);
        let selected = match &self.options.geometry_mode {
            MjcfGeometryMode::VisualOnly => visible_group,
            MjcfGeometryMode::AllGeoms => true,
            MjcfGeometryMode::GroupFilter(groups) => groups.binary_search(&group).is_ok(),
        };
        if !selected {
            if matches!(self.options.geometry_mode, MjcfGeometryMode::VisualOnly) && group >= 3 {
                let (contype, conaffinity) = geometry::contact(attributes)?;
                if (contype != 0 || conaffinity != 0)
                    && !self.build.scene.metadata.contains_key(COLLISION_OMITTED)
                {
                    let key = metadata_key(COLLISION_OMITTED, self.build)?;
                    self.build
                        .scene
                        .metadata
                        .insert(key, MetadataValue::Bool(true));
                }
            }
            return Ok(());
        }
        let element = attributes.element;
        let kind = geometry::kind(attributes);
        if kind != "mesh" && attributes.attr("mesh").is_some_and(|name| !name.is_empty()) {
            return self.build.ctx.recover(
                "mjcf.geom_mesh_fit",
                "fitting an MJCF primitive to a mesh is unsupported",
                Some(location(element)),
            );
        }
        let pose = Pose::read(attributes, self.compiler)?;
        let shape = match Geometry::read(
            kind,
            attributes,
            pose.segment_length,
            self.options.plane_extent,
        )? {
            Geometry::Primitive(shape) => Some(shape),
            Geometry::Mesh => None,
            Geometry::Unsupported => {
                return self.build.ctx.recover(
                    "mjcf.geom_type",
                    format!("unsupported MJCF geom type {kind}"),
                    Some(location(element)),
                );
            }
        };
        let (contype, conaffinity) = geometry::contact(attributes)?;
        let friction = geometry::friction(attributes)?;
        let role = match (visible_group, contype != 0 || conaffinity != 0) {
            (true, true) => CollisionRole::VisualAndCollision,
            (false, true) => CollisionRole::Collision,
            (_, false) => CollisionRole::Visual,
        };
        let mut geom = scope.node(element, pose.rigid, self.build.ctx)?;
        for (key, value) in [
            ("mjcf.geom.group", group),
            ("mjcf.geom.contype", contype),
            ("mjcf.geom.conaffinity", conaffinity),
        ] {
            metadata(
                &mut geom.metadata,
                key,
                MetadataValue::Int(i64::from(value)),
                self.build,
            )?;
        }
        if let Some(friction) = friction {
            metadata(
                &mut geom.metadata,
                "mjcf.geom.friction",
                MetadataValue::Vec3(friction.map(|value| value as f32)),
                self.build,
            )?;
        }
        let id = self.build.node(scope.parent, geom)?;
        let material = self.assets.material(
            attributes,
            shape.is_some(),
            friction,
            self.compiler,
            self.build,
        )?;
        let placement = GeometryPlacement { material, role };
        if let Some(shape) = shape {
            self.build
                .primitive(id, shape, self.options.primitive_segments, placement)
        } else {
            self.assets
                .mesh(attributes, id, self.compiler, placement, self.build)
        }
    }
}

fn camera(
    attributes: Attributes<'_>,
    scope: Scope<'_>,
    compiler: Compiler<'_>,
    build: &mut Build<'_, '_>,
) -> Result<(), ImportError> {
    let element = attributes.element;
    let orthographic = attributes
        .layers()
        .find_map(|layer| {
            if let Some(value) = layer.attr("projection") {
                return Some(match value {
                    "perspective" => Ok(false),
                    "orthographic" => Ok(true),
                    _ => Err(at(layer, "unknown MJCF camera projection")),
                });
            }
            layer
                .attr("orthographic")
                .map(|value| boolean(value).map_err(|error| error.with_location(location(layer))))
        })
        .transpose()?
        .unwrap_or(false);
    let aspect = attributes.parse("resolution", camera_aspect)?;
    let fovy = attributes.parse("fovy", scalar)?.unwrap_or(45.0);
    let projection = if orthographic {
        let ymag = 0.5 * fovy;
        CameraProjection::Orthographic {
            xmag: ymag * aspect.unwrap_or(1.0),
            ymag,
            znear: 0.1,
            zfar: 1000.0,
        }
    } else {
        CameraProjection::Perspective {
            yfov: fovy.to_radians(),
            aspect_ratio: aspect,
            znear: 0.1,
            zfar: None,
        }
    };
    let mut camera = Camera::new(projection);
    if !camera.is_valid() {
        return Err(at(element, "invalid MJCF camera projection"));
    }
    camera.name = name(element, build.ctx)?;
    let pose = Pose::read(attributes, compiler)?;
    let mut placement = scope.node(element, pose.rigid, build.ctx)?;
    let id = CameraId::try_from(build.scene.cameras.len())
        .map_err(|_| invalid("camera index exceeds u32"))?;
    push(&mut placement.cameras, id, build.ctx)?;
    build.node(scope.parent, placement)?;
    push(&mut build.scene.cameras, camera, build.ctx)
}

fn camera_aspect(value: &str) -> Result<f32, ImportError> {
    let mut sizes = value.split_ascii_whitespace();
    let mut next = || {
        sizes
            .next()
            .and_then(|size| size.parse::<u32>().ok())
            .filter(|size| *size > 0)
    };
    let Some((width, height)) = next().zip(next()) else {
        return Err(invalid(
            "MJCF camera resolution requires positive integer dimensions",
        ));
    };
    if sizes.next().is_some() {
        return Err(invalid(
            "MJCF camera resolution takes exactly two dimensions",
        ));
    }
    Ok(width as f32 / height as f32)
}

fn light(
    attributes: Attributes<'_>,
    scope: Scope<'_>,
    build: &mut Build<'_, '_>,
) -> Result<(), ImportError> {
    if !attributes.parse("active", boolean)?.unwrap_or(true) {
        return Ok(());
    }
    let element = attributes.element;
    let kind = attributes
        .layers()
        .find_map(|layer| {
            layer.attr("type").map(Ok).or_else(|| {
                layer.attr("directional").map(|value| {
                    boolean(value)
                        .map(|directional| if directional { "directional" } else { "spot" })
                        .map_err(|error| error.with_location(location(layer)))
                })
            })
        })
        .transpose()?
        .unwrap_or("spot");
    let kind = match kind {
        "point" => LightKind::Point { range: None },
        "directional" => LightKind::Directional,
        "spot" => {
            let cutoff_deg = attributes.parse("cutoff", scalar)?.unwrap_or(45.0);
            if !cutoff_deg.is_finite() || cutoff_deg <= 0.0 || cutoff_deg > 180.0 {
                return Err(at(element, "invalid MJCF spot light cutoff"));
            }
            if cutoff_deg >= 180.0 {
                LightKind::Point { range: None }
            } else if cutoff_deg > 90.0 {
                build.ctx.recover(
                    "mjcf.light_cutoff",
                    format!(
                        "MJCF spot light cutoff {cutoff_deg} degrees exceeds 90 degrees; clamping to 90 degrees"
                    ),
                    Some(location(element)),
                )?;
                LightKind::Spot {
                    range: None,
                    inner_cone_angle: 0.0,
                    outer_cone_angle: std::f32::consts::FRAC_PI_2,
                }
            } else {
                LightKind::Spot {
                    range: None,
                    inner_cone_angle: 0.0,
                    outer_cone_angle: cutoff_deg.to_radians(),
                }
            }
        }
        _ => {
            return build.ctx.recover(
                "mjcf.light_type",
                format!("unsupported MJCF light type {kind}"),
                Some(location(element)),
            );
        }
    };
    let diffuse = attributes.parse("diffuse", floats)?.unwrap_or([0.7; 3]);
    let intensity = attributes.parse("intensity", scalar)?.unwrap_or(1.0);
    let mut light = Light::new(kind, diffuse, intensity);
    light.name = name(element, build.ctx)?;
    light.attenuation =
        attributes
            .parse("attenuation", floats)?
            .map(|[constant, linear, quadratic]| LegacyAttenuation {
                constant,
                linear,
                quadratic,
            });
    if !light.is_valid() {
        return Err(at(element, "invalid MJCF light parameters"));
    }
    let pos = attributes.parse("pos", coordinates)?.unwrap_or([0.0; 3]);
    let dir = attributes
        .parse("dir", floats64)?
        .unwrap_or([0.0, 0.0, -1.0]);
    let rotation = orientation::zaxis(dir.map(|component| -component))
        .map_err(|error| error.with_location(location(element)))?;
    let mut placement = scope.node(element, RigidPose::new(pos, rotation), build.ctx)?;
    let id = LightId::try_from(build.scene.lights.len())
        .map_err(|_| invalid("light index exceeds u32"))?;
    push(&mut placement.lights, id, build.ctx)?;
    build.node(scope.parent, placement)?;
    push(&mut build.scene.lights, light, build.ctx)
}

fn name(element: &Element, ctx: &ImportContext<'_>) -> Result<Option<String>, ImportError> {
    element
        .attr("name")
        .map(|name| copy_text(name, ctx))
        .transpose()
}
