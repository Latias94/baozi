use std::collections::BTreeMap;

use baozi_core::{
    AttributeDomain, LogicalMesh, MaterialId, Positions, Primitive, TexcoordChannel,
    TexcoordValues, TopologyKind, TypedAttribute,
};

use super::{narrow, smooth_corner_normals};
use crate::budget::overflow;
use crate::csg::{CsgControl, Surface, SurfaceTriangle};
use crate::error::ModelError;
use crate::material::{MaterialSlotId, UvScaleMode};
use crate::math::{Mat4D, Vec3D, det3, dot, invert_affine, is_finite, normalize, transform_point};
use crate::mesh::{FaceId, PolyMesh};

pub(super) fn polygon_mesh(
    mesh: &PolyMesh,
    residual: &Mat4D,
    world: &Mat4D,
    material: Option<MaterialSlotId>,
    angle: f64,
    control: CsgControl<'_>,
) -> Result<LogicalMesh, ModelError> {
    invert_affine(residual)?;
    let positions = mesh
        .positions
        .iter()
        .map(|&point| transform_point(residual, point))
        .collect::<Vec<_>>();
    if !positions.iter().copied().all(is_finite) {
        return Err(ModelError::singular_transform(
            "transform overflowed polygon positions",
        ));
    }
    let mirrored = det3(residual) < 0.0;
    let mut triangles = Vec::new();
    let mut indices = Vec::new();
    let mut groups = Vec::new();
    for (face_id, face) in mesh.faces.iter().enumerate() {
        if face_id.is_multiple_of(256) {
            control.check()?;
        }
        let face_id = FaceId(u32::try_from(face_id).map_err(|_| overflow())?);
        for mut triangle in mesh.triangulate_face(face_id)? {
            if mirrored {
                triangle.swap(1, 2);
            }
            let corners = triangle.map(|corner| &face.corners[corner]);
            let vertices = corners.map(|corner| corner.vertex.0);
            let uv0 = corners.map(
                |corner| match (face.meta.uv_scale_mode, face.meta.uv_basis) {
                    (UvScaleMode::WorldTexelDensity, Some(basis)) => {
                        basis.project_transformed(mesh.positions[corner.vertex.0 as usize], world)
                    }
                    _ => corner.uv0,
                },
            );
            indices.push(vertices);
            groups.push((0, face.meta.smoothing_group));
            triangles.push(SurfaceTriangle {
                vertices,
                uv0,
                normals: [[0.0; 3]; 3],
                material: face.meta.material,
                run_original_id: 0,
                face_id,
            });
        }
    }
    let normals = smooth_corner_normals(&positions, &indices, &groups, angle)?;
    for (triangle, normals) in triangles.iter_mut().zip(normals) {
        triangle.normals = normals;
    }
    surface_mesh(
        Surface {
            positions,
            triangles,
            boolean_seam_edge_count: 0,
        },
        material,
    )
}

pub(super) fn rebase_surface(surface: &mut Surface, actual: &Mat4D) -> Result<(), ModelError> {
    let inverse = invert_affine(actual)?;
    let mirrored = det3(actual) < 0.0;
    let columns: [Vec3D; 3] =
        std::array::from_fn(|column| std::array::from_fn(|row| actual[row][column]));
    for point in &mut surface.positions {
        *point = transform_point(&inverse, *point);
    }
    for tri in &mut surface.triangles {
        if mirrored {
            tri.vertices.swap(1, 2);
            tri.uv0.swap(1, 2);
            tri.normals.swap(1, 2);
        }
        for n in &mut tri.normals {
            let normal = columns.map(|column| dot(column, n.map(f64::from)));
            *n = narrow(normalize(normal).ok_or_else(|| {
                ModelError::singular_transform("invalid back-transformed CSG normal")
            })?);
        }
    }
    Ok(())
}

pub(super) fn surface_mesh(
    surface: Surface,
    material: Option<MaterialSlotId>,
) -> Result<LogicalMesh, ModelError> {
    let mut partitions = BTreeMap::<MaterialSlotId, PrimitiveBuffers>::new();
    for tri in surface.triangles {
        let part = partitions
            .entry(material.unwrap_or(tri.material))
            .or_default();
        for ((index, normal), uv) in tri.vertices.into_iter().zip(tri.normals).zip(tri.uv0) {
            part.corner(index, surface.positions[index as usize], normal, uv)?;
        }
    }
    Ok(LogicalMesh::new(
        partitions
            .into_iter()
            .map(|(material, buffers)| buffers.primitive(material))
            .collect(),
    ))
}

#[derive(Default)]
struct PrimitiveBuffers {
    remap: BTreeMap<u32, u32>,
    positions: Vec<Vec3D>,
    indices: Vec<u32>,
    normals: Vec<[f32; 3]>,
    texcoords: Vec<[f32; 2]>,
}

impl PrimitiveBuffers {
    fn corner(
        &mut self,
        vertex: u32,
        position: Vec3D,
        normal: [f32; 3],
        uv: [f32; 2],
    ) -> Result<(), ModelError> {
        let index = match self.remap.entry(vertex) {
            std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let index = u32::try_from(self.positions.len()).map_err(|_| overflow())?;
                self.positions.push(position);
                *entry.insert(index)
            }
        };
        self.indices.push(index);
        self.normals.push(normal);
        self.texcoords.push(uv);
        Ok(())
    }

    fn primitive(self, material: MaterialSlotId) -> Primitive {
        let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F64(self.positions));
        primitive.material = Some(MaterialId::new(material.0));
        primitive.indices = Some(self.indices);
        primitive.normals = Some(TypedAttribute::new(AttributeDomain::Corner, self.normals));
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(self.texcoords),
        ));
        primitive
    }
}
