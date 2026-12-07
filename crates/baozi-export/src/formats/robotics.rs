use std::collections::HashSet;
use std::fmt::{self, Write as _};

use baozi_core::{
    AuthoredTransform, Handedness, JointLimits, KinematicJoint, KinematicJointKind, Mat4, Material,
    MaterialId, Node, Primitive, RigidBodyPhysics, Scene, SceneSpace, TopologyKind, Vec3,
    physics::robotics_geometry_parent,
};

use super::stl;
use crate::util::sanitize_component;
use crate::{ExportContext, ExportError};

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
        let negative = quat
            .into_iter()
            .find(|&value| value != 0.0)
            .is_some_and(|value| value < 0.0);
        let divisor = if negative { -length } else { length };
        Ok(Pose {
            translation: self.point(translation)?,
            rotation: quat.map(|value| value / divisor),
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
    pub(super) authored: Option<&'a KinematicJoint>,
}

impl<'a> Joint<'a> {
    fn new(
        authored: Option<&'a KinematicJoint>,
        link: &str,
        names: &mut HashSet<String>,
        map: RoboticsSpaceMap,
    ) -> Result<Self, ExportError> {
        let name = match authored {
            Some(joint) => unique_name(&joint.name, names),
            None => unique_name(&format!("{link}_joint"), names),
        };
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
        Ok(Self {
            name,
            kind,
            axis,
            limits,
            authored,
        })
    }
}

pub(super) struct MeshAsset {
    pub(super) filename: String,
    pub(super) material: Option<MaterialId>,
}

pub(super) struct Link<'a> {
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
    ctx: &mut ExportContext<'_>,
) -> Result<Vec<Link<'a>>, ExportError> {
    ctx.check_cancelled()?;
    let map = RoboticsSpaceMap::new(scene.space)?;
    let mut link_names = HashSet::new();
    let mut joint_names = HashSet::new();
    let mut links = Vec::with_capacity(scene.nodes.len());
    let mut pending: Vec<_> = scene.roots.iter().rev().map(|&root| (root, None)).collect();
    while let Some((id, parent)) = pending.pop() {
        ctx.check_cancelled()?;
        let node = &scene[id];
        let name = unique_name(
            node.name
                .as_deref()
                .filter(|name| !name.is_empty())
                .unwrap_or("link"),
            &mut link_names,
        );
        let pose = map.pose(node.transform, &name)?;
        let inertial = map.inertial(node)?;
        let joint = parent
            .map(|_| Joint::new(node.joint.as_ref(), &name, &mut joint_names, map))
            .transpose()?;
        let (visuals, collisions) = stage_geometry(scene, node, &name, map, ctx)?;
        let index = links.len();
        links.push(Link {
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
    Ok(links)
}

fn unique_name(value: &str, names: &mut HashSet<String>) -> String {
    let base = sanitize_component(value, 64);
    let mut name = base.clone();
    let mut ordinal = 2;
    while !names.insert(name.to_ascii_lowercase()) {
        name = format!("{base}_{ordinal}");
        ordinal += 1;
    }
    name
}

#[derive(Clone, Copy)]
struct Surface<'a> {
    primitive: &'a Primitive,
    transform: Mat4,
}

fn stage_geometry(
    scene: &Scene,
    node: &Node,
    link: &str,
    map: RoboticsSpaceMap,
    ctx: &mut ExportContext<'_>,
) -> Result<(Vec<MeshAsset>, Vec<MeshAsset>), ExportError> {
    let mut visuals = Vec::new();
    let mut collisions = Vec::new();
    let geometry = std::iter::once((node, Mat4::IDENTITY)).chain(
        node.children
            .iter()
            .map(|&child| &scene[child])
            .filter(|child| robotics_geometry_parent(child).is_some())
            .map(|child| (child, child.transform.to_matrix())),
    );
    let basis = map.basis();
    for (node, local) in geometry {
        ctx.check_cancelled()?;
        let basis = basis * local;
        for &id in &node.mesh_instances {
            ctx.check_cancelled()?;
            let instance = &scene[id];
            let transforms = instance
                .instance_transforms
                .as_deref()
                .unwrap_or(&[AuthoredTransform::IDENTITY]);
            for transform in transforms {
                ctx.check_cancelled()?;
                let transform = basis * transform.to_matrix();
                for primitive in &scene[instance.mesh].primitives {
                    ctx.check_cancelled()?;
                    if primitive.face_count() == 0 {
                        continue;
                    }
                    if !matches!(
                        primitive.topology,
                        TopologyKind::Triangles
                            | TopologyKind::TriangleStrip
                            | TopologyKind::TriangleFan
                            | TopologyKind::Polygons
                    ) {
                        ctx.warn_loss(
                            "robotics.topology",
                            "STL companion meshes omit points and lines",
                        )?;
                        continue;
                    }
                    let surface = Surface {
                        primitive,
                        transform,
                    };
                    if instance.collision_role.is_visual() {
                        visuals.push(surface);
                    }
                    if instance.collision_role.is_collision() {
                        collisions.push(surface);
                    }
                }
            }
        }
    }
    let collision_surfaces = if collisions.is_empty() {
        &visuals
    } else {
        &collisions
    };
    Ok((
        stage_surfaces(&visuals, link, "visual", scene.space, map.units, ctx)?,
        stage_surfaces(
            collision_surfaces,
            link,
            "collision",
            scene.space,
            map.units,
            ctx,
        )?,
    ))
}

fn stage_surfaces(
    surfaces: &[Surface<'_>],
    link: &str,
    role: &str,
    source_space: SceneSpace,
    units: f64,
    ctx: &mut ExportContext<'_>,
) -> Result<Vec<MeshAsset>, ExportError> {
    if !surfaces.is_empty() && !ctx.supports_sidecars() {
        return Err(ExportError::unsupported(
            "export.sidecars",
            "this output requires a sidecar sink",
        ));
    }
    let mut assets = Vec::with_capacity(surfaces.len());
    let stem = format!("{}_{link}_{role}", ctx.sidecar_stem());
    for (index, surface) in surfaces.iter().enumerate() {
        ctx.report_progress("encode", None)?;
        let candidate = if surfaces.len() == 1 {
            stem.clone()
        } else {
            format!("{stem}_{}", index + 1)
        };
        let filename = ctx.reserve_sidecar_name(&candidate, "stl");
        let payload = stl::encode_sidecar(
            surface.primitive,
            surface.transform,
            source_space,
            units,
            ctx,
        )?;
        ctx.stage_sidecar(&filename, || payload)?;
        assets.push(MeshAsset {
            filename,
            material: surface.primitive.material,
        });
    }
    Ok(assets)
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

struct XmlAttr<'a>(&'a str);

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
