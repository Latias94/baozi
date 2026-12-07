//! Project MJCF bodies and visual elements into scene nodes.
//! Frame elements carry pose and default-class scope without adding nodes.
//! Keep ordered joint metadata in the local coordinates of its owning body.

use baozi_core::{
    Camera, CameraId, CameraProjection, CollisionRole, LegacyAttenuation, Light, LightId,
    LightKind, MetadataMap, MetadataValue, Node, NodeId, Vec3,
};
use baozi_import::{ImportContext, ImportError};

use crate::{
    Build,
    build::GeometryPlacement,
    copy_text, invalid,
    numbers::{floats, scalar},
    orientation,
    primitives::Shape,
    push,
    xml::Element,
};

use super::{
    MjcfGeometryMode, MjcfOptions,
    assets::Assets,
    at,
    defaults::{Attributes, Defaults, Pose, RigidPose},
    document::{Compiler, boolean},
    location, metadata,
    physics::{self, JointSource},
};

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
        build,
    };
    for element in model.named("worldbody") {
        world.children(
            element,
            Scope {
                parent: None,
                class: defaults.child_class(element, None)?,
                frame: RigidPose::IDENTITY,
            },
        )?;
    }
    world.build.remove_duplicate_joints()
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    parent: Option<NodeId>,
    class: Option<&'a str>,
    frame: RigidPose,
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
        node.transform = self.frame.compose(pose, element)?.authored();
        Ok(node)
    }
}

struct World<'a, 'b, 'ctx, 'io> {
    compiler: Compiler<'a>,
    defaults: &'a Defaults<'a>,
    assets: Assets<'a>,
    options: &'b MjcfOptions,
    build: &'b mut Build<'ctx, 'io>,
}

#[derive(Default)]
struct BodyJoints<'a> {
    items: Vec<MetadataValue>,
    first: Option<JointSource<'a>>,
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
                            let marker = scope.node(child, pose.rigid, self.build.ctx)?;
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
        };
        let pose = Pose::read(attributes, self.compiler)?;
        let mut body = scope.node(element, pose.rigid, self.build.ctx)?;
        body.rigid_body = element
            .child("inertial")
            .and_then(|element| self.defaults.attributes(element, body_scope.class).ok())
            .and_then(|attributes| physics::inertial(attributes, self.compiler));
        let mut joints = BodyJoints::default();
        self.collect_joints(element, body_scope, &mut joints)?;
        if scope.parent.is_some()
            && joints.items.len() == 1
            && let Some(first) = joints.first
        {
            body.joint = first.typed(self.compiler, self.build.ctx)?;
        }
        if !joints.items.is_empty() {
            metadata(
                &mut body.metadata,
                "mjcf.joint.items",
                MetadataValue::Array(joints.items),
                self.build,
            )?;
        }
        body_scope.parent = Some(self.build.node(scope.parent, body)?);
        self.children(element, body_scope)
    }

    fn collect_joints(
        &mut self,
        element: &'a Element,
        scope: Scope<'a>,
        joints: &mut BodyJoints<'a>,
    ) -> Result<(), ImportError> {
        // Walk through frame wrappers in document order. A nested body owns
        // its own joint list, and freejoint bypasses class defaults.
        for child in &element.children {
            self.build.ctx.check_cancelled()?;
            let properties = match child.name.as_str() {
                "joint" => {
                    let attributes = self.defaults.attributes(child, scope.class)?;
                    let (properties, limited) =
                        joint(attributes, scope.frame, self.compiler, self.build)?;
                    if joints.items.is_empty() {
                        joints.first = Some(JointSource {
                            attributes,
                            frame: scope.frame,
                            limited,
                        });
                    }
                    properties
                }
                "freejoint" => free_joint(child, self.build)?,
                "frame" => {
                    self.collect_joints(child, self.frame_scope(child, scope)?, joints)?;
                    continue;
                }
                _ => continue,
            };
            if let Some(name) = child.attr("name").filter(|name| !name.trim().is_empty()) {
                self.build.observe_joint_name(name)?;
            }
            push(
                &mut joints.items,
                MetadataValue::Map(properties),
                self.build.ctx,
            )?;
        }
        Ok(())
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
            return Ok(());
        }
        let element = attributes.element;
        let kind = attributes.attr("type").unwrap_or_else(|| {
            if attributes.attr("mesh").is_some() {
                "mesh"
            } else {
                "sphere"
            }
        });
        if kind != "mesh" && attributes.attr("mesh").is_some_and(|name| !name.is_empty()) {
            return self.build.ctx.recover(
                "mjcf.geom_mesh_fit",
                "fitting an MJCF primitive to a mesh is unsupported",
                Some(location(element)),
            );
        }
        let pose = Pose::read(attributes, self.compiler)?;
        let shape = match geometry(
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
        let contype = attributes.parse("contype", integer)?.unwrap_or(1);
        let conaffinity = attributes.parse("conaffinity", integer)?.unwrap_or(1);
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
        let id = self.build.node(scope.parent, geom)?;
        let material =
            self.assets
                .material(attributes, shape.is_some(), self.compiler, self.build)?;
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

enum Geometry {
    Primitive(Shape),
    Mesh,
    Unsupported,
}

fn geometry(
    kind: &str,
    attributes: Attributes<'_>,
    length: Option<f32>,
    plane_extent: f32,
) -> Result<Geometry, ImportError> {
    if length.is_some() && !matches!(kind, "capsule" | "cylinder" | "ellipsoid" | "box") {
        return Err(at(
            attributes.element,
            "MJCF fromto requires a capsule, cylinder, ellipsoid, or box",
        ));
    }
    if kind == "mesh" {
        return Ok(Geometry::Mesh);
    }
    let [x, y, z] = attributes.parse("size", geom_size)?.unwrap_or([0.0; 3]);
    let half_length = length.map(|length| 0.5 * length);
    let radii = half_length.map_or([x, y, z], |half_length| [x, x, half_length]);
    let shape = match kind {
        "plane" => Shape::Plane {
            half_extents: [x, y].map(|extent| if extent == 0.0 { plane_extent } else { extent }),
        },
        "sphere" => Shape::Sphere { radius: x },
        "cylinder" => Shape::Cylinder {
            radius: x,
            half_length: half_length.unwrap_or(y),
        },
        "capsule" => {
            let half_length = half_length.unwrap_or(y);
            if half_length <= 0.0 {
                return Err(at(
                    attributes.element,
                    "MJCF capsule half-length must be positive",
                ));
            }
            Shape::Capsule {
                radius: x,
                half_length,
            }
        }
        "ellipsoid" => Shape::Ellipsoid { radii },
        "box" => Shape::Box {
            half_extents: radii,
        },
        _ => return Ok(Geometry::Unsupported),
    };
    Ok(Geometry::Primitive(shape))
}

fn geom_size(value: &str) -> Result<[f32; 3], ImportError> {
    let mut result = [0.0; 3];
    let mut parts = value.split_ascii_whitespace();
    for lane in &mut result {
        let Some(part) = parts.next() else {
            return Ok(result);
        };
        *lane = scalar(part)?;
    }
    if parts.next().is_some() {
        return Err(invalid("MJCF geom size takes at most three components"));
    }
    Ok(result)
}

fn joint(
    attributes: Attributes<'_>,
    frame: RigidPose,
    compiler: Compiler<'_>,
    build: &Build<'_, '_>,
) -> Result<(MetadataMap, bool), ImportError> {
    let kind = attributes.attr("type").unwrap_or("hinge");
    if !matches!(kind, "free" | "ball" | "slide" | "hinge") {
        return Err(at(
            attributes.element,
            format_args!("unknown MJCF joint type {kind}"),
        ));
    }
    let mut properties = joint_identity(attributes.element, kind, build)?;
    let mut pos = attributes.parse("pos", floats)?.unwrap_or([0.0; 3]);
    let mut axis = attributes.parse("axis", floats)?.unwrap_or([0.0, 0.0, 1.0]);
    if frame != RigidPose::IDENTITY {
        // Map the anchor as a point and the axis as a direction. Only the
        // anchor receives the enclosing frame's translation.
        let frame = frame.authored().to_matrix();
        let position = frame.transform_point3(Vec3::from(pos));
        let direction = frame.transform_vector3(Vec3::from(axis));
        if !position.is_finite() || !direction.is_finite() {
            return Err(at(
                attributes.element,
                "composed MJCF joint position or axis exceeds the finite range",
            ));
        }
        pos = position.to_array();
        axis = direction.to_array();
    }
    let damping = attributes.parse("damping", scalar)?.unwrap_or(0.0);
    let range = attributes.parse::<[f32; 2]>("range", floats)?;
    let limited = match attributes.attr("limited").unwrap_or("auto") {
        "auto" if range.is_some() && !compiler.autolimits => {
            return Err(at(
                attributes.element,
                "MJCF joint range requires explicit limited when autolimits is false",
            ));
        }
        "auto" => range.is_some() && kind != "free",
        value => {
            boolean(value).map_err(|error| error.with_location(location(attributes.element)))?
        }
    };
    metadata(&mut properties, "pos", MetadataValue::Vec3(pos), build)?;
    metadata(&mut properties, "axis", MetadataValue::Vec3(axis), build)?;
    metadata(
        &mut properties,
        "limited",
        MetadataValue::Bool(limited),
        build,
    )?;
    metadata(
        &mut properties,
        "damping",
        MetadataValue::Float(f64::from(damping)),
        build,
    )?;
    if let Some(mut range) = range {
        if compiler.degrees && matches!(kind, "hinge" | "ball") {
            range = range.map(f32::to_radians);
        }
        metadata(&mut properties, "range", MetadataValue::Vec2(range), build)?;
    }
    Ok((properties, limited))
}

fn free_joint(element: &Element, build: &Build<'_, '_>) -> Result<MetadataMap, ImportError> {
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
    let pos = attributes
        .parse("pos", floats)?
        .map_or(Vec3::ZERO, Vec3::from);
    let dir = attributes.parse("dir", floats)?.unwrap_or([0.0, 0.0, -1.0]);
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

fn integer(value: &str) -> Result<i32, ImportError> {
    value
        .trim()
        .parse()
        .map_err(|_| invalid("expected an MJCF integer"))
}
