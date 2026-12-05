use baozi_core::{
    AttributeDomain, Axis, ColorInterpretation, FrontFaceWinding, Handedness, Mat4, Material,
    Primitive, Scene, SceneSpace, TexcoordValues, TopologyKind, UvOrigin,
};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};

use super::{
    CornerTruth, FaceMaterialTruth, InstanceGroundTruth, OracleCheck, OracleError,
    OrientedFaceTruth,
    geometry::{cross, dot},
};

pub(super) fn instances(
    scene: &Scene,
    correct_reflected_winding: bool,
) -> Result<Vec<InstanceGroundTruth>, OracleError> {
    scene.validate().map_err(invalid)?;
    let space = MetricSpace::new(scene.space)?;
    let evaluator = SceneEvaluator::new();
    let has_deformation = !scene.skins.is_empty()
        || scene
            .meshes
            .iter()
            .any(|mesh| !mesh.morph_targets.is_empty());
    let pose = has_deformation
        .then(|| ScenePose::from_rest(scene))
        .transpose()
        .map_err(invalid)?;
    let mut evaluated = EvaluatedPrimitive::default();
    let mut pending: Vec<_> = scene
        .roots
        .iter()
        .rev()
        .map(|&root| (root, Affine::identity()))
        .collect();
    let mut instances = Vec::new();
    while let Some((node, parent_world)) = pending.pop() {
        let node = &scene[node];
        if !node.visible {
            continue;
        }
        let world = parent_world.compose(node.transform.to_matrix());
        pending.extend(node.children.iter().rev().map(|&child| (child, world)));
        for &id in &node.mesh_instances {
            let attachment = &scene[id];
            let mesh = &scene[attachment.mesh];
            let placements = attachment.instance_transforms.as_deref().map_or_else(
                || vec![world],
                |local| {
                    local
                        .iter()
                        .map(|local| world.compose(local.to_matrix()))
                        .collect()
                },
            );
            for (placement_index, placement) in placements.into_iter().enumerate() {
                let mut space = space;
                // 3MF Core §3.3 preserves the sign of the solid volume under reflections.
                space.reverse ^= correct_reflected_winding && placement.determinant() < 0.0;
                let mut faces = Vec::new();
                for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
                    let positions = if let Some(pose) = pose
                        .as_ref()
                        .filter(|_| attachment.skin.is_some() || !mesh.morph_targets.is_empty())
                    {
                        evaluator
                            .deform_positions_f64_at(
                                scene,
                                pose,
                                id,
                                placement_index,
                                primitive_index,
                                &mut evaluated,
                            )
                            .map_err(invalid)?;
                        evaluated.positions_f64().to_vec()
                    } else {
                        (0..primitive.positions.len())
                            .map(|vertex| placement.point(primitive.positions.get_f64(vertex)))
                            .collect()
                    };
                    primitive_faces(scene, primitive, space, &positions, &mut faces)?;
                }
                if faces.is_empty() {
                    return Err(invalid("visible mesh placement has no faces"));
                }
                instances.push(InstanceGroundTruth::from_faces(faces));
            }
        }
    }
    Ok(instances)
}

#[derive(Clone, Copy)]
pub(super) struct MetricSpace {
    basis: [[f64; 3]; 3],
    units: f64,
    flip_v: bool,
    reverse: bool,
}

impl MetricSpace {
    pub(super) fn new(space: SceneSpace) -> Result<Self, OracleError> {
        let units = space
            .unit_scale_to_meters
            .filter(|units| units.is_finite() && *units > 0.0)
            .ok_or_else(|| invalid("a positive meters-per-unit declaration is required"))?;
        let up = space
            .up_axis
            .unwrap_or(Axis::PosY)
            .components()
            .map(f64::from);
        let front = space
            .front_axis
            .unwrap_or(Axis::PosZ)
            .components()
            .map(f64::from);
        if dot(up, front) != 0.0 {
            return Err(invalid("up and front axes must be orthogonal"));
        }
        let handedness = if space.handedness == Some(Handedness::LeftHanded) {
            -1.0
        } else {
            1.0
        };
        let right = cross(up, front).map(|coordinate| coordinate * handedness);
        Ok(Self {
            basis: [right, up, front],
            units,
            flip_v: space.uv_origin == Some(UvOrigin::BottomLeft),
            reverse: space.front_face_winding == Some(FrontFaceWinding::Clockwise),
        })
    }

    pub(super) fn point(self, point: [f64; 3]) -> [f64; 3] {
        self.vector(point).map(|coordinate| coordinate * self.units)
    }

    fn vector(self, vector: [f64; 3]) -> [f64; 3] {
        self.basis.map(|axis| dot(axis, vector))
    }

    pub(super) fn local_point(self, meters: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| {
            (0..3).map(|j| self.basis[j][i] * meters[j]).sum::<f64>() / self.units
        })
    }
}

#[derive(Clone, Copy)]
struct Affine([[f64; 4]; 3]);

impl Affine {
    fn identity() -> Self {
        Self([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ])
    }

    fn compose(self, local: Mat4) -> Self {
        Self(self.0.map(|row| {
            local.columns.map(|column| {
                row.into_iter()
                    .zip(column.map(f64::from))
                    .map(|(a, b)| a * b)
                    .sum()
            })
        }))
    }

    fn point(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        self.0.map(|[a, b, c, t]| a * x + b * y + c * z + t)
    }

    fn determinant(self) -> f64 {
        let [x, y, z] = self.0.map(|[a, b, c, _]| [a, b, c]);
        dot(x, cross(y, z))
    }
}

fn primitive_faces(
    scene: &Scene,
    primitive: &Primitive,
    space: MetricSpace,
    world_positions: &[[f64; 3]],
    output: &mut Vec<OrientedFaceTruth>,
) -> Result<(), OracleError> {
    let material = primitive
        .material
        .and_then(|material| scene.material(material))
        .map(face_material);
    let mut offset = 0;
    for face in 0..primitive.face_count() {
        let indices: Vec<_> = match primitive.topology {
            TopologyKind::Polygons => {
                let end = offset + primitive.polygon_face_sizes.as_ref().unwrap()[face] as usize;
                let indices = (offset..end).collect();
                offset = end;
                indices
            }
            _ => primitive
                .triangle_corners(face)
                .ok_or_else(|| {
                    invalid(format_args!(
                        "unsupported surface topology {:?}",
                        primitive.topology
                    ))
                })?
                .to_vec(),
        };
        let mut corners = Vec::with_capacity(indices.len());
        for corner in indices {
            let vertex = primitive.vertex_index(corner);
            let row = |domain| match domain {
                AttributeDomain::Corner => corner,
                AttributeDomain::Face => face,
                AttributeDomain::Vertex => vertex,
                _ => unreachable!("new attribute domain"),
            };
            let uv = |set| {
                primitive
                    .texcoord(set)
                    .map(|channel| {
                        let TexcoordValues::Vec2(values) = &channel.values else {
                            return Err(invalid(format_args!("non-2D UV set {set}")));
                        };
                        let [u, v] = values[row(channel.domain)].map(f64::from);
                        Ok([u, if space.flip_v { 1.0 - v } else { v }])
                    })
                    .transpose()
            };
            let color_rgba = primitive.primary_color().map(|channel| {
                let mut rgba = channel.values[row(channel.domain)].map(f64::from);
                if channel.color_space == ColorInterpretation::SrgbColor {
                    rgba[..3]
                        .iter_mut()
                        .for_each(|component| *component = srgb_to_linear(*component));
                }
                rgba
            });
            corners.push(CornerTruth {
                position_m: space.point(world_positions[vertex]),
                uv0: uv(0)?,
                uv1: uv(1)?,
                color_rgba,
                normal: primitive.normals.as_ref().map(|normals| {
                    space.vector(normals.values[row(normals.domain)].map(f64::from))
                }),
            });
        }
        if space.reverse {
            corners.reverse();
        }
        output.push(OrientedFaceTruth {
            corners,
            material: material.clone(),
        });
    }
    Ok(())
}

fn face_material(material: &Material) -> FaceMaterialTruth {
    let (base_color, metallic_roughness) = if let Some(pbr) = material.pbr_metallic_roughness {
        (
            pbr.base_color.map(f64::from),
            [pbr.metallic, pbr.roughness].map(f64::from),
        )
    } else if let Some(specular) = material.pbr_specular_glossiness {
        (
            specular.diffuse.map(f64::from),
            [0.0, 1.0 - f64::from(specular.glossiness)],
        )
    } else if let Some(legacy) = material.legacy {
        let [r, g, b] = legacy.diffuse;
        let roughness = (2.0 / (2.0 + f64::from(legacy.shininess))).sqrt();
        ([r, g, b, legacy.opacity].map(f64::from), [0.0, roughness])
    } else {
        ([1.0; 4], [1.0; 2])
    };
    FaceMaterialTruth {
        base_color,
        metallic_roughness,
        alpha_mode: material.alpha_mode,
        texture_slots: material
            .bindings
            .iter()
            .map(|binding| (binding.role, binding.uv_set))
            .collect(),
    }
}

fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn invalid(detail: impl std::fmt::Display) -> OracleError {
    OracleError::new(OracleCheck::Scene, detail.to_string())
}
