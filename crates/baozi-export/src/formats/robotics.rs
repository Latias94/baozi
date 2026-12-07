use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write as _};

use baozi_core::{
    AnimationTarget, AuthoredTransform, GltfAnimationPointer, GltfPointerHost, Handedness,
    JointLimits, KinematicJoint, KinematicJointKind, Mat4, Material, MaterialId, MeshInstance,
    MeshInstanceId, MetadataMap, MetadataValue, Node, NodeId, RigidBodyPhysics, Scene, SceneSpace,
    Vec3, physics::robotics_geometry_parent,
};

use crate::{ExportContext, ExportError};

mod geometry;

pub(super) const CARDINAL_EPSILON: f64 = 1e-12;

#[derive(Clone, Copy)]
pub(super) enum Target {
    #[cfg(feature = "format-urdf")]
    Urdf,
    #[cfg(feature = "format-mjcf")]
    Mjcf,
}

impl Target {
    fn sidecar_prefix(self) -> &'static str {
        match self {
            #[cfg(feature = "format-urdf")]
            Self::Urdf => "urdf",
            #[cfg(feature = "format-mjcf")]
            Self::Mjcf => "mjcf",
        }
    }

    fn is_mjcf(self) -> bool {
        match self {
            #[cfg(feature = "format-urdf")]
            Self::Urdf => false,
            #[cfg(feature = "format-mjcf")]
            Self::Mjcf => true,
        }
    }
}

/// Each target row selects one signed source coordinate. The target is the same
/// right-handed, Z-up meter basis used by the robotics importers (`SceneSpace::BLENDER`).
#[derive(Clone, Copy)]
struct RoboticsSpaceMap {
    axes: [(usize, i8); 3],
    units: f64,
    reflected: bool,
}

impl RoboticsSpaceMap {
    fn new(source: SceneSpace) -> Result<Self, ExportError> {
        let (Some(up), Some(front), Some(handedness), Some(units)) = (
            source.up_axis,
            source.front_axis,
            source.handedness,
            source.unit_scale_to_meters,
        ) else {
            return Err(ExportError::invalid_data(
                "robotics export requires an explicit SceneSpace (up_axis, front_axis, handedness, unit_scale_to_meters)",
            ));
        };
        if !up.is_orthogonal_to(front) || !units.is_finite() || units <= 0.0 {
            return Err(ExportError::invalid_data(
                "robotics export requires perpendicular axes and a positive finite unit scale",
            ));
        }
        let up = up.components();
        let front = front.components();
        let reflected = handedness == Handedness::LeftHanded;
        let handedness_sign = if reflected { -1 } else { 1 };
        let [fx, fy, fz] = front;
        let [ux, uy, uz] = up;
        let right = [uy * fz - uz * fy, uz * fx - ux * fz, ux * fy - uy * fx]
            .map(|value| value * handedness_sign);
        let axes = [right, front.map(|value| -value), up].map(|row| {
            let index = row.iter().position(|&value| value != 0).expect("unit axis");
            (index, row[index])
        });
        Ok(Self {
            axes,
            units,
            reflected,
        })
    }

    fn basis(self) -> Mat4 {
        let mut columns = [[0.0; 4]; 4];
        for (target, (source, sign)) in self.axes.into_iter().enumerate() {
            columns[source][target] = f32::from(sign);
        }
        columns[3][3] = 1.0;
        Mat4::from_cols_array_2d(columns)
    }

    fn direction(self, value: [f64; 3]) -> [f64; 3] {
        self.axes
            .map(|(source, sign)| f64::from(sign) * value[source])
    }

    fn axial(self, value: [f64; 3]) -> [f64; 3] {
        let mapped = self.direction(value);
        if self.reflected {
            mapped.map(|value| -value)
        } else {
            mapped
        }
    }

    fn point(self, value: [f64; 3]) -> Result<[f64; 3], ExportError> {
        let point = self.direction(value).map(|value| value * self.units);
        if point.into_iter().all(f64::is_finite) {
            Ok(point)
        } else {
            Err(ExportError::invalid_data(
                "robotics position exceeds the finite range in meters",
            ))
        }
    }

    /// Conjugation by the coordinate basis maps the quaternion's vector part as an axial vector.
    fn pose(self, transform: AuthoredTransform, name: &str) -> Result<Pose, ExportError> {
        let invalid = || {
            ExportError::invalid_data(format!(
                "robotics link {name:?} requires a rigid transform (translation and proper rotation)"
            ))
        };
        let (translation, [w, x, y, z]) = match transform {
            AuthoredTransform::Trs {
                translation,
                rotation,
                scale,
            } => {
                if scale != Vec3::ONE {
                    return Err(invalid());
                }
                let [x, y, z, w] = rotation.to_array().map(f64::from);
                (translation.to_array().map(f64::from), [w, x, y, z])
            }
            AuthoredTransform::Matrix(matrix) => {
                let [x, y, z, [tx, ty, tz, _]] = matrix.to_cols_array_2d();
                let columns = [x, y, z].map(|[x, y, z, _]| [x, y, z].map(f64::from));
                let orthonormal = columns.iter().enumerate().all(|(row, a)| {
                    columns.iter().enumerate().all(|(column, b)| {
                        let dot = a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
                        let expected = if row == column { 1.0 } else { 0.0 };
                        (dot - expected).abs() <= 1e-6
                    })
                });
                if !orthonormal || matrix.determinant3x3_f64() <= 0.0 {
                    return Err(invalid());
                }
                ([tx, ty, tz].map(f64::from), rotation_quaternion(columns))
            }
            _ => return Err(invalid()),
        };
        let [x, y, z] = self.axial([x, y, z]);
        let quat = [w, x, y, z];
        let length = quat
            .into_iter()
            .map(|value| value * value)
            .sum::<f64>()
            .sqrt();
        let mut rotation = quat.map(|value| snap_zero(value / length));
        if rotation
            .into_iter()
            .find(|&value| value != 0.0)
            .is_some_and(|value| value < 0.0)
        {
            rotation = rotation.map(|value| -value);
        }
        Ok(Pose {
            translation: self.point(translation)?.map(snap_zero),
            rotation,
        })
    }

    fn inertia(self, inertia: [f64; 6]) -> [f64; 6] {
        let [xx, yy, zz, xy, xz, yz] = inertia;
        let tensor = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
        [(0, 0), (1, 1), (2, 2), (0, 1), (0, 2), (1, 2)].map(|(row, column)| {
            let (a, a_sign) = self.axes[row];
            let (b, b_sign) = self.axes[column];
            f64::from(a_sign * b_sign) * tensor[a][b] * self.units * self.units
        })
    }

    fn limits(
        self,
        mut limits: JointLimits,
        kind: KinematicJointKind,
    ) -> Result<JointLimits, ExportError> {
        if kind == KinematicJointKind::Prismatic {
            limits.lower *= self.units;
            limits.upper *= self.units;
            limits.velocity = limits.velocity.map(|value| value * self.units);
        }
        if !limits.is_valid() {
            return Err(ExportError::invalid_data(
                "robotics joint limits exceed the finite range in meters",
            ));
        }
        Ok(limits)
    }

    fn inertial(self, node: &Node) -> Result<Option<RigidBodyPhysics>, ExportError> {
        let Some(mut body) = node.rigid_body.filter(|body| {
            body.mass_kg > 0.0
                && RigidBodyPhysics::inertia_is_positive_definite(body.inertia_tensor)
        }) else {
            return Ok(None);
        };
        body.center_of_mass = self.point(body.center_of_mass)?;
        body.inertia_tensor = self.inertia(body.inertia_tensor);
        if !RigidBodyPhysics::inertia_is_positive_definite(body.inertia_tensor) {
            return Err(ExportError::invalid_data(
                "robotics inertia cannot be represented in kilograms times meters squared",
            ));
        }
        Ok(Some(body))
    }
}

fn snap_zero(value: f64) -> f64 {
    if value.abs() < CARDINAL_EPSILON {
        0.0
    } else {
        value
    }
}

/// Converts an orthonormal matrix with columns in XYZ order to a WXYZ quaternion.
fn rotation_quaternion(columns: [[f64; 3]; 3]) -> [f64; 4] {
    let [[xx, yx, zx], [xy, yy, zy], [xz, yz, zz]] = columns;
    let trace = xx + yy + zz;
    if trace > 0.0 {
        let s = 2.0 * (1.0 + trace).sqrt();
        return [s / 4.0, (zy - yz) / s, (xz - zx) / s, (yx - xy) / s];
    }

    let diagonal = [xx, yy, zz];
    let i = (0..3)
        .max_by(|&a, &b| diagonal[a].total_cmp(&diagonal[b]))
        .expect("three axes");
    let j = (i + 1) % 3;
    let k = (i + 2) % 3;
    let s = 2.0 * (1.0 + diagonal[i] - diagonal[j] - diagonal[k]).sqrt();
    let mut vector = [0.0; 3];
    vector[i] = s / 4.0;
    vector[j] = (columns[i][j] + columns[j][i]) / s;
    vector[k] = (columns[i][k] + columns[k][i]) / s;
    let [x, y, z] = vector;
    [(columns[j][k] - columns[k][j]) / s, x, y, z]
}

pub(super) struct Pose {
    pub(super) translation: [f64; 3],
    pub(super) rotation: [f64; 4],
}

pub(super) struct Joint<'a> {
    pub(super) name: String,
    pub(super) kind: KinematicJointKind,
    pub(super) axis: [f64; 3],
    pub(super) limits: Option<JointLimits>,
    pub(super) effort: Option<f64>,
    pub(super) velocity: Option<f64>,
    pub(super) authored: Option<&'a KinematicJoint>,
}

impl<'a> Joint<'a> {
    fn new(
        node: &'a Node,
        link: &str,
        names: &mut Names<'_>,
        map: RoboticsSpaceMap,
    ) -> Result<Self, ExportError> {
        let authored = node.joint.as_ref();
        let name = names.allocate(source_joint_name(node), &format!("{link}_joint"));
        let kind = authored.map_or(KinematicJointKind::Fixed, |joint| joint.kind);
        let mut axis = authored.map_or([0.0; 3], |joint| joint.axis);
        axis = match kind {
            KinematicJointKind::Fixed => axis,
            KinematicJointKind::Continuous | KinematicJointKind::Revolute => map.axial(axis),
            KinematicJointKind::Prismatic => map.direction(axis),
            _ => return Err(ExportError::invalid_data("unsupported robotics joint kind")),
        };
        if kind != KinematicJointKind::Fixed {
            let length = axis[0].hypot(axis[1]).hypot(axis[2]);
            axis = axis.map(|value| value / length);
        }
        let limits = authored
            .and_then(|joint| joint.limits)
            .map(|limits| map.limits(limits, kind))
            .transpose()?;
        let (effort, velocity) = if kind == KinematicJointKind::Continuous {
            // URDF stores these independently of motion bounds on continuous joints.
            (
                metadata_float(&node.metadata, "urdf.joint.limit.effort"),
                metadata_float(&node.metadata, "urdf.joint.limit.velocity"),
            )
        } else {
            limits.map_or((None, None), |limits| (limits.effort, limits.velocity))
        };
        Ok(Self {
            name,
            kind,
            axis,
            limits,
            effort,
            velocity,
            authored,
        })
    }
}

fn source_joint_name(node: &Node) -> Option<&str> {
    if let Some(joint) = &node.joint {
        return Some(&joint.name);
    }
    if let Some(name) = metadata_text(&node.metadata, "urdf.joint.name") {
        return Some(name);
    }
    match node.metadata.get("mjcf.joint.items") {
        Some(MetadataValue::Array(items)) => match items.as_slice() {
            [MetadataValue::Map(item)] => metadata_text(item, "name"),
            _ => None,
        },
        _ => None,
    }
}

fn metadata_text<'a>(metadata: &'a MetadataMap, key: &str) -> Option<&'a str> {
    match metadata.get(key) {
        Some(MetadataValue::String(value)) if !value.is_empty() => Some(value),
        _ => None,
    }
}

fn metadata_float(metadata: &MetadataMap, key: &str) -> Option<f64> {
    match metadata.get(key) {
        Some(MetadataValue::Float(value)) if value.is_finite() => Some(*value),
        _ => None,
    }
}

pub(super) fn geom_metadata<'a>(
    scene: &'a Scene,
    instance: &'a MeshInstance,
) -> impl Iterator<Item = &'a MetadataMap> + Clone {
    let node = &scene[instance.node];
    // The importer puts hidden nested mesh placements under their owning geom node.
    let owner = node.parent.and_then(|id| {
        let parent = &scene[id];
        (!node.visible && parent.metadata.contains_key("mjcf.geom.group"))
            .then_some(&parent.metadata)
    });
    [&instance.metadata, &node.metadata]
        .into_iter()
        .chain(owner)
}

#[cfg(feature = "format-mjcf")]
pub(super) fn geom_friction(scene: &Scene, instance: MeshInstanceId) -> Option<[f32; 3]> {
    geom_metadata(scene, &scene[instance]).find_map(|metadata| {
        match metadata.get("mjcf.geom.friction") {
            Some(MetadataValue::Vec3(values))
                if values
                    .iter()
                    .all(|&value| value.is_finite() && value >= 0.0) =>
            {
                Some(*values)
            }
            _ => None,
        }
    })
}

fn warn_joint_loss(
    node: &Node,
    link: &str,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let metadata = &node.metadata;
    if node.joint.is_none() {
        let urdf_kind = metadata_text(metadata, "urdf.joint.type");
        let mimic = metadata.get("urdf.joint.mimic");
        if mimic.is_some() || matches!(urdf_kind, Some("floating" | "planar")) {
            let name = metadata_text(metadata, "urdf.joint.name").unwrap_or("<unnamed>");
            let kind = if mimic.is_some() {
                "mimic"
            } else {
                urdf_kind.unwrap_or_default()
            };
            let mut message =
                format!("link {link:?} has an unsupported URDF {kind} joint {name:?}");
            if let Some(MetadataValue::Map(mimic)) = mimic
                && let Some(driver) = metadata_text(mimic, "joint")
            {
                message.push_str(&format!(" driven by {driver:?}"));
            }
            ctx.warn_loss("robotics.unsupported_joint", message)?;
        }
        if let Some(MetadataValue::Array(items)) = metadata.get("mjcf.joint.items")
            && !items.is_empty()
        {
            let mut declarations = Vec::with_capacity(items.len());
            for item in items {
                ctx.check_cancelled()?;
                if let MetadataValue::Map(item) = item {
                    let kind = metadata_text(item, "type").unwrap_or("unknown type");
                    let name = metadata_text(item, "name").unwrap_or("<unnamed>");
                    declarations.push(format!("{name:?} ({kind})"));
                }
            }
            ctx.warn_loss(
                "robotics.unsupported_joint",
                format!(
                    "link {link:?} has unsupported MJCF joints: {}",
                    declarations.join(", ")
                ),
            )?;
        }
    }
    if let Some(joint) = &node.joint
        && joint.kind != KinematicJointKind::Fixed
        && let Some(reference) = metadata_float(metadata, "mjcf.joint.ref")
        && reference != 0.0
    {
        ctx.warn_loss(
            "mjcf.joint_ref",
            format!(
                "export uses zero reference for joint {:?} on link {link:?}, omitting its MJCF ref {reference} (SI)",
                joint.name
            ),
        )?;
    }
    Ok(())
}

pub(super) struct MeshAsset {
    pub(super) filename: String,
    pub(super) name: Option<String>,
    pub(super) material: Option<MaterialId>,
    #[cfg(feature = "format-mjcf")]
    pub(super) contact: [i64; 2],
    pub(super) instance: MeshInstanceId,
}

pub(super) struct Link<'a> {
    source: NodeId,
    pub(super) name: String,
    pub(super) parent: Option<usize>,
    pub(super) pose: Pose,
    pub(super) inertial: Option<RigidBodyPhysics>,
    pub(super) joint: Option<Joint<'a>>,
    pub(super) visuals: Vec<MeshAsset>,
    pub(super) collisions: Vec<MeshAsset>,
}

/// Projects the validated tree in authored depth-first order, then stages its link-local meshes.
pub(super) fn project<'a>(
    scene: &'a Scene,
    target: Target,
    ctx: &mut ExportContext<'_>,
) -> Result<Vec<Link<'a>>, ExportError> {
    ctx.check_cancelled()?;
    let map = RoboticsSpaceMap::new(scene.space)?;
    let mut link_names = Names::new(scene.nodes.iter().filter_map(|node| node.name.as_deref()));
    let mut joint_names = Names::new(scene.nodes.iter().filter_map(source_joint_name));
    let mut geometry = geometry::Projection::new(scene, map, target);
    let mut links = Vec::with_capacity(scene.nodes.len());
    let mut pending: Vec<_> = scene.roots.iter().rev().map(|&root| (root, None)).collect();
    while let Some((id, parent)) = pending.pop() {
        ctx.check_cancelled()?;
        let node = &scene[id];
        let name = link_names.allocate(node.name.as_deref(), "link");
        warn_joint_loss(node, &name, ctx)?;
        let pose = map.pose(node.transform, &name)?;
        let inertial = map.inertial(node)?;
        let joint = parent
            .map(|_| Joint::new(node, &name, &mut joint_names, map))
            .transpose()?;
        let (visuals, collisions) = geometry.stage_link(node, &name, ctx)?;
        let index = links.len();
        links.push(Link {
            source: id,
            name,
            parent,
            pose,
            inertial,
            joint,
            visuals,
            collisions,
        });
        pending.extend(
            node.children
                .iter()
                .rev()
                .filter(|&&child| robotics_geometry_parent(&scene[child]).is_none())
                .map(|&child| (child, Some(index))),
        );
    }
    warn_animation_loss(scene, &links, &geometry.visual_materials, ctx)?;
    Ok(links)
}

struct Names<'a> {
    source: HashSet<&'a str>,
    used: HashSet<String>,
    next_ordinal: HashMap<String, usize>,
}

impl<'a> Names<'a> {
    fn new(source: impl Iterator<Item = &'a str>) -> Self {
        Self {
            source: source.collect(),
            used: HashSet::new(),
            next_ordinal: HashMap::new(),
        }
    }

    // Preserve distinct authored names and reserve them ahead of generated names.
    fn allocate(&mut self, source: Option<&str>, fallback: &str) -> String {
        let source = source.filter(|name| !name.is_empty());
        let base = source.unwrap_or(fallback);
        if (source.is_some() || !self.source.contains(base)) && self.used.insert(base.to_owned()) {
            return base.to_owned();
        }
        let ordinal = self.next_ordinal.entry(base.to_owned()).or_insert(2);
        loop {
            let name = format!("{base}_{ordinal}");
            *ordinal += 1;
            if !self.source.contains(name.as_str()) && self.used.insert(name.clone()) {
                return name;
            }
        }
    }
}

fn warn_animation_loss(
    scene: &Scene,
    links: &[Link<'_>],
    materials: &HashSet<MaterialId>,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    if scene.animations.is_empty() {
        return Ok(());
    }
    let mut nodes = HashSet::new();
    let mut instances = HashSet::new();
    for link in links {
        ctx.check_cancelled()?;
        nodes.insert(link.source);
        for mesh in link.visuals.iter().chain(&link.collisions) {
            ctx.check_cancelled()?;
            instances.insert(mesh.instance);
            nodes.insert(scene[mesh.instance].node);
        }
    }
    for channel in scene.animations.iter().flat_map(|clip| &clip.channels) {
        ctx.check_cancelled()?;
        let affects_export = match &channel.target {
            AnimationTarget::NodeTranslation(node)
            | AnimationTarget::NodeRotation(node)
            | AnimationTarget::NodeScale(node)
            | AnimationTarget::NodeEulerRotation { node, .. } => nodes.contains(node),
            AnimationTarget::MeshInstanceMorphWeights(instance)
            | AnimationTarget::SparseMorphWeight { instance, .. } => instances.contains(instance),
            AnimationTarget::Pointer(path) => {
                match GltfAnimationPointer::parse(path).map(|pointer| pointer.host()) {
                    Some(GltfPointerHost::Node(node)) => nodes.contains(&node),
                    Some(GltfPointerHost::Material(material)) => materials.contains(&material),
                    _ => false,
                }
            }
            _ => false,
        };
        if affects_export {
            return ctx.warn_loss(
                "robotics.animations",
                "robotics export writes the base pose and omits animation of exported links and meshes",
            );
        }
    }
    Ok(())
}

pub(super) fn base_color(material: &Material) -> Option<[f32; 4]> {
    material
        .pbr_metallic_roughness
        .map(|factors| factors.base_color)
        .or_else(|| {
            material
                .pbr_specular_glossiness
                .map(|factors| factors.diffuse)
        })
        .or_else(|| {
            material.legacy.map(|legacy| {
                let [r, g, b] = legacy.diffuse.map(|value| value.min(1.0));
                [r, g, b, legacy.opacity]
            })
        })
}

pub(super) fn material_name(id: MaterialId) -> String {
    format!("material_{}", id.index())
}

pub(super) fn robot_name<'a>(
    scene: &'a Scene,
    ctx: &'a ExportContext<'_>,
) -> impl fmt::Display + 'a {
    XmlAttr(
        scene
            .name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| ctx.sidecar_stem()),
    )
}

pub(super) struct XmlAttr<'a>(pub(super) &'a str);

impl fmt::Display for XmlAttr<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for ch in self.0.chars() {
            match ch {
                '&' => formatter.write_str("&amp;"),
                '<' => formatter.write_str("&lt;"),
                '>' => formatter.write_str("&gt;"),
                '"' => formatter.write_str("&quot;"),
                '\'' => formatter.write_str("&apos;"),
                '\t' => formatter.write_str("&#x9;"),
                '\n' => formatter.write_str("&#xA;"),
                '\r' => formatter.write_str("&#xD;"),
                '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => formatter.write_char('\u{fffd}'),
                _ => formatter.write_char(ch),
            }?;
        }
        Ok(())
    }
}

pub(super) struct Numbers<T, const N: usize>(pub(super) [T; N]);

impl<T: fmt::Display + PartialEq + Default, const N: usize> fmt::Display for Numbers<T, N> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, value) in self.0.iter().enumerate() {
            if index != 0 {
                formatter.write_str(" ")?;
            }
            if *value == T::default() {
                formatter.write_str("0")?;
            } else {
                fmt::Display::fmt(value, formatter)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use baozi_core::Quat;

    use super::*;
    use crate::Exporter;

    #[test]
    fn link_frames_omit_roundoff_on_cardinal_poses() {
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let parent = scene.add_root_node(Node::new());
        let mut child = Node::new();
        child.name = Some("jaw".into());
        child.transform = AuthoredTransform::Trs {
            translation: Vec3::new(-1.22e-16, 0.0, 0.03125),
            rotation: Quat::from_xyzw(0.0, 1.0, 0.0, -6.12e-17),
            scale: Vec3::ONE,
        };
        scene.add_child_node(parent, child).unwrap();
        let formats = Exporter::default();
        let cases = [
            #[cfg(feature = "format-urdf")]
            (
                "jaw.urdf",
                "xyz=\"0 0 0.03125\" rpy=\"3.141592653589793 0 3.141592653589793\"",
            ),
            #[cfg(feature = "format-mjcf")]
            ("jaw.mjcf", "pos=\"0 0 0.03125\" quat=\"0 0 1 0\""),
        ];
        for (filename, expected) in cases {
            let (xml, _) = formats.export_to_bytes(filename, &scene).unwrap();
            let xml = String::from_utf8(xml).unwrap();
            assert!(xml.contains(expected), "{xml}");
        }
    }
}
