use std::collections::BTreeMap;

use baozi_core::{
    AttributeDomain, InfluenceRows, LogicalMesh, MaterialId, Positions, Primitive, TexcoordChannel,
    TexcoordValues, TopologyKind, TypedAttribute,
};

use super::{narrow, smooth_corner_normals_weighted};
use crate::NormalWeighting;
use crate::budget::{ModelLedger, overflow};
use crate::csg::{CsgControl, ProvenanceTable, Surface, SurfaceTriangle};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, MaterialSlotId, TagInterner};
use crate::math::{
    Mat4D, Vec3D, det3, dot, invert_affine, is_finite, normalize, transform_normal_from_inverse,
    transform_point, transform_vec,
};
use crate::mesh::{FaceId, PolyMesh};
use crate::ops::decal::card::DecalCard;
use crate::rig::{PreparedWeights, WeightRow};

pub(super) struct SkinGeometry<'a> {
    pub(super) weights: &'a PreparedWeights,
    pub(super) provenance: Option<&'a ProvenanceTable>,
    pub(super) ledger: &'a mut ModelLedger,
}

pub(super) struct PolygonPlacement<'a> {
    pub(super) residual: &'a Mat4D,
    pub(super) world: &'a Mat4D,
    pub(super) normal_space: &'a Mat4D,
    pub(super) mesh_to_normal_space: Option<&'a Mat4D>,
}

pub(super) fn polygon_mesh(
    mesh: &PolyMesh,
    placement: PolygonPlacement<'_>,
    material: Option<MaterialSlotId>,
    (angle, weighting): (f64, NormalWeighting),
    control: CsgControl<'_>,
    skin: Option<&PreparedWeights>,
    ledger: &mut ModelLedger,
) -> Result<LogicalMesh, ModelError> {
    invert_affine(placement.residual)?;
    let weighted = weighting == NormalWeighting::FaceWeighted;
    let normal_space = placement.normal_space;
    let override_inverse = if mesh.has_corner_normals() {
        mesh.ensure_adjacency_with(&mut || control.check())?;
        Some(invert_affine(normal_space)?)
    } else {
        None
    };
    let logical_ids = if weighted {
        Some(mesh.logical_face_ids(ledger, control)?)
    } else {
        None
    };
    let mut keys = Vec::new();
    if weighted {
        let count = mesh.half_edges().len() - 2 * mesh.faces.len();
        ledger.charge_buffer(count, size_of::<(u32, u32)>())?;
        ledger.charge_work(mesh.positions.len())?;
        ledger.charge_work(count)?;
        keys.reserve_exact(count);
    }
    let mut positions = Vec::with_capacity(mesh.positions.len());
    for (index, &point) in mesh.positions.iter().enumerate() {
        if index.is_multiple_of(256) {
            control.check()?;
        }
        // Face area and crease angles depend only on the linear part of placement.
        let placed = if placement.mesh_to_normal_space.is_some() {
            transform_vec(normal_space, point)
        } else {
            transform_point(normal_space, point)
        };
        positions.push(checked_polygon_point(placed)?);
    }
    let mirrored = det3(normal_space) < 0.0;
    let mut triangles = Vec::new();
    let mut indices = Vec::new();
    let mut groups = Vec::new();
    for (face_id, face) in mesh.faces.iter().enumerate() {
        if face_id.is_multiple_of(256) {
            control.check()?;
        }
        let face_id = FaceId(u32::try_from(face_id).map_err(|_| overflow())?);
        for mut local in mesh.triangulate_face_with_control(face_id, control)? {
            if mirrored {
                local.swap(1, 2);
            }
            let corners = local.map(|i| face.corners[i]);
            let mut overrides = [[0.0; 3]; 3];
            if let Some(inverse) = &override_inverse {
                ledger.charge_work(3)?;
                for (out, index) in overrides.iter_mut().zip(local) {
                    if let Some(normal) = mesh.corner_normal(face_id, index) {
                        *out = narrow(
                            transform_normal_from_inverse(inverse, normal.map(f64::from))
                                .ok_or_else(|| {
                                    ModelError::singular_transform("invalid placed corner normal")
                                })?,
                        );
                    }
                }
            }
            let vertices = corners.map(|corner| corner.vertex.0);
            let uv0 = corners.map(|corner| {
                face.meta
                    .metric_uv(mesh.positions[corner.vertex.0 as usize], placement.world)
                    .unwrap_or(corner.uv0)
            });
            indices.push(vertices);
            groups.push((0, face.meta.smoothing_group));
            if let Some(ids) = &logical_ids {
                keys.push((0, ids[face_id.0 as usize].0));
            }
            triangles.push(SurfaceTriangle {
                vertices,
                uv0,
                normals: overrides,
                material: face.meta.material,
                run_original_id: 0,
                face_id,
            });
        }
    }
    let normals = smooth_corner_normals_weighted(
        &positions,
        &indices,
        &groups,
        angle,
        mesh.hard_edges(),
        &keys,
        weighting,
        ledger,
        control,
    )?;
    for (triangle, normals) in triangles.iter_mut().zip(normals) {
        for (out, generated) in triangle.normals.iter_mut().zip(normals) {
            if *out == [0.0; 3] {
                *out = generated;
            }
        }
    }
    if let Some(mesh_to_normal_space) = placement.mesh_to_normal_space {
        if !weighted {
            ledger.charge_work(mesh.positions.len())?;
            ledger.charge_work(triangles.len())?;
        }
        for (index, (placed, &point)) in positions.iter_mut().zip(&mesh.positions).enumerate() {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            *placed = checked_polygon_point(transform_point(placement.residual, point))?;
        }
        rebase_surface_triangles(&mut triangles, mesh_to_normal_space, control)?;
    }
    lower_surface(
        Surface {
            positions,
            triangles,
            boolean_seam_edge_count: 0,
        },
        material,
        control,
        skin.map(|weights| SkinGeometry {
            weights,
            provenance: None,
            ledger,
        }),
        Some(mesh),
    )
}

fn checked_polygon_point(point: Vec3D) -> Result<Vec3D, ModelError> {
    if is_finite(point) {
        Ok(point)
    } else {
        Err(ModelError::singular_transform(
            "transform overflowed polygon positions",
        ))
    }
}

pub(super) fn rebase_surface(
    surface: &mut Surface,
    actual: &Mat4D,
    offset: Vec3D,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mut inverse = invert_affine(actual)?;
    for (row, value) in inverse.iter_mut().zip(offset) {
        row[3] += value;
    }
    for (index, point) in surface.positions.iter_mut().enumerate() {
        if index.is_multiple_of(256) {
            control.check()?;
        }
        *point = transform_point(&inverse, *point);
    }
    rebase_surface_triangles(&mut surface.triangles, actual, control)
}

fn rebase_surface_triangles(
    triangles: &mut [SurfaceTriangle],
    actual: &Mat4D,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mirrored = det3(actual) < 0.0;
    let columns: [Vec3D; 3] =
        std::array::from_fn(|column| std::array::from_fn(|row| actual[row][column]));
    for (index, tri) in triangles.iter_mut().enumerate() {
        if index.is_multiple_of(256) {
            control.check()?;
        }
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
    control: CsgControl<'_>,
    skin: Option<SkinGeometry<'_>>,
) -> Result<LogicalMesh, ModelError> {
    lower_surface(surface, material, control, skin, None)
}

pub(super) fn decal_mesh(
    card: &DecalCard,
    mat: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<LogicalMesh, ModelError> {
    let inverse = invert_affine(mat)?;
    let mirrored = det3(mat) < 0.0;
    let vertices = crate::budget::product(card.triangles.len(), 3)?;
    let mut positions = crate::ops::surface_atlas::buffer(vertices, ledger)?;
    let mut triangles = crate::ops::surface_atlas::buffer(card.triangles.len(), ledger)?;
    for triangle in &card.triangles {
        control.check()?;
        let base = u32::try_from(positions.len()).map_err(|_| overflow())?;
        for p in triangle.positions {
            positions.push(checked_polygon_point(transform_point(mat, p))?);
        }
        let columns: [Vec3D; 3] =
            std::array::from_fn(|i| std::array::from_fn(|row| inverse[row][i]));
        let normal = narrow(
            normalize(columns.map(|c| dot(c, triangle.normal)))
                .ok_or_else(|| ModelError::singular_transform("invalid mesh-card normal"))?,
        );
        let mut vertices = [base, base + 1, base + 2];
        let mut uv0 = triangle.uv.map(|uv| uv.map(|coord| coord as f32));
        if mirrored {
            vertices.swap(1, 2);
            uv0.swap(1, 2);
        }
        triangles.push(SurfaceTriangle {
            vertices,
            uv0,
            normals: [normal; 3],
            material: card.material,
            run_original_id: 0,
            face_id: FaceId(0),
        });
    }
    let mut mesh = surface_mesh(
        Surface {
            positions,
            triangles,
            boolean_seam_edge_count: 0,
        },
        None,
        control,
        None,
    )?;
    ledger.charge_memory(card.name.len())?;
    mesh.name = Some(card.name.clone());
    Ok(mesh)
}

fn lower_surface(
    surface: Surface,
    material: Option<MaterialSlotId>,
    control: CsgControl<'_>,
    mut skin: Option<SkinGeometry<'_>>,
    polygon: Option<&PolyMesh>,
) -> Result<LogicalMesh, ModelError> {
    let mut seen_vertices = Vec::new();
    let vertex_rows = if let Some(skin) = &mut skin {
        skin.ledger
            .charge_buffer(surface.positions.len(), size_of::<bool>())?;
        seen_vertices.resize(surface.positions.len(), false);
        skin.weights
            .vertex_rows(&surface.positions, skin.ledger, control)?
    } else {
        None
    };
    let mut face_rows = BTreeMap::<(u32, FaceId), WeightRow>::new();
    let mut partitions = BTreeMap::<MaterialSlotId, PrimitiveBuffers>::new();
    for (ordinal, tri) in surface.triangles.into_iter().enumerate() {
        if ordinal.is_multiple_of(256) {
            control.check()?;
        }
        let rows = if let Some(rows) = &vertex_rows {
            tri.vertices.map(|index| rows[index as usize])
        } else if let Some(skin) = &mut skin {
            let row = match face_rows.entry((tri.run_original_id, tri.face_id)) {
                std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    skin.ledger
                        .charge_buffer(1, size_of::<((u32, FaceId), WeightRow)>() + 24)?;
                    let (face, tags) = source_face(&tri, polygon, skin.provenance)?;
                    *entry.insert(skin.weights.face_row(face, tags, skin.ledger)?)
                }
            };
            [row; 3]
        } else {
            [WeightRow::default(); 3]
        };
        let part = partitions
            .entry(material.unwrap_or(tri.material))
            .or_default();
        for (corner, index) in tri.vertices.into_iter().enumerate() {
            part.corner(
                index,
                surface.positions[index as usize],
                tri.normals[corner],
                tri.uv0[corner],
                rows[corner],
                skin.as_mut()
                    .map(|skin| (&mut *skin.ledger, seen_vertices.as_mut_slice())),
            )?;
        }
    }
    Ok(LogicalMesh::new(
        partitions
            .into_iter()
            .map(|(material, buffers)| buffers.primitive(material))
            .collect(),
    ))
}

fn source_face<'a>(
    triangle: &SurfaceTriangle,
    polygon: Option<&'a PolyMesh>,
    provenance: Option<&'a ProvenanceTable>,
) -> Result<(&'a FaceMeta, &'a TagInterner), ModelError> {
    let missing = || {
        ModelError::new(
            ModelErrorKind::UnknownProvenance,
            format!(
                "missing source face {} in original run {}",
                triangle.face_id.0, triangle.run_original_id
            ),
        )
    };
    if let Some(mesh) = polygon {
        let face = mesh
            .faces
            .get(triangle.face_id.0 as usize)
            .ok_or_else(missing)?;
        return Ok((&face.meta, &mesh.tags));
    }
    let run = provenance
        .and_then(|table| table.runs.get(&triangle.run_original_id))
        .ok_or_else(missing)?;
    // Backend import writes source triangles in logical face order; all triangles
    // from one polygon have the same face metadata.
    let index = run
        .leaf
        .triangles
        .binary_search_by_key(&triangle.face_id, |source| source.face_id)
        .map_err(|_| missing())?;
    Ok((&run.leaf.triangles[index].meta, &run.leaf.tags))
}

#[derive(Default)]
struct PrimitiveBuffers {
    remap: BTreeMap<(u32, WeightRow), u32>,
    positions: Vec<Vec3D>,
    indices: Vec<u32>,
    normals: Vec<[f32; 3]>,
    texcoords: Vec<[f32; 2]>,
    influences: Option<InfluenceRows>,
}

impl PrimitiveBuffers {
    fn corner(
        &mut self,
        vertex: u32,
        position: Vec3D,
        normal: [f32; 3],
        uv: [f32; 2],
        row: WeightRow,
        skin: Option<(&mut ModelLedger, &mut [bool])>,
    ) -> Result<(), ModelError> {
        let index = match self.remap.entry((vertex, row)) {
            std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let index = u32::try_from(self.positions.len()).map_err(|_| overflow())?;
                if let Some((ledger, seen)) = skin {
                    if seen[vertex as usize] {
                        // bill_surface has already accounted for the source vertices.
                        // Every additional copy in this or another material partition
                        // consumes another delivered vertex.
                        ledger.charge_geometry(1, 0)?;
                        ledger.charge_buffer(1, 72)?;
                    }
                    ledger.charge_buffer(1, size_of::<WeightRow>() + size_of::<u32>())?;
                    ledger.charge_buffer(row.entries().count(), size_of::<(u32, f32)>())?;
                    if self.influences.is_none() {
                        ledger.charge_buffer(1, size_of::<u32>())?;
                    }
                    let influences = self
                        .influences
                        .get_or_insert_with(|| InfluenceRows::new(vec![0], Vec::new(), Vec::new()));
                    for (joint, weight) in row.entries() {
                        influences.joints.push(joint);
                        influences.weights.push(weight);
                    }
                    influences
                        .offsets
                        .push(u32::try_from(influences.joints.len()).map_err(|_| overflow())?);
                    seen[vertex as usize] = true;
                }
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
        primitive.influences = self.influences;
        primitive
    }
}

#[cfg(test)]
mod tests {
    use baozi_core::{Material, Node, PbrMetallicRoughness, Scene};

    use crate::lower::SceneLowerer;
    use crate::math::{IDENTITY, cross};
    use crate::mesh::VertId;
    use crate::primitives::make_box;
    use crate::{ModelBudget, ModelLedger};

    use super::*;

    fn identity_placement() -> PolygonPlacement<'static> {
        PolygonPlacement {
            residual: &IDENTITY,
            world: &IDENTITY,
            normal_space: &IDENTITY,
            mesh_to_normal_space: None,
        }
    }

    #[cfg(feature = "csg")]
    #[test]
    fn attached_corner_uvs_match_between_scene_and_csg() {
        use crate::csg::ManifoldSolid;
        use crate::material::UvScaleMode;

        let mut mesh = make_box([2.0; 3]).unwrap();
        let face = &mut mesh.faces[0];
        assert_eq!(face.meta.uv_scale_mode, UvScaleMode::AttachedToLocal);
        assert!(face.meta.uv_basis.is_some());
        face.corners[0].uv0 = [0.3125, -0.625];
        let control = CsgControl::default();
        let lowered = polygon_mesh(
            &mesh,
            identity_placement(),
            None,
            (0.0, NormalWeighting::TriangleArea),
            control,
            None,
            &mut ModelLedger::new(&ModelBudget::default()),
        )
        .unwrap();
        let primitive = &lowered.primitives[0];
        let TexcoordValues::Vec2(uvs) = &primitive.texcoords[0].values else {
            panic!("expected two-component corner UVs");
        };
        let scene_corners = primitive.indices.as_ref().unwrap().iter().zip(uvs);
        let mut expected = vec![Vec::new(); mesh.faces.len()];
        let mut corners =
            scene_corners.map(|(&i, &uv)| (primitive.positions.get_f64(i as usize), uv));
        for (index, face_corners) in expected.iter_mut().enumerate() {
            let triangles = mesh.triangulate_face(FaceId(index as u32)).unwrap();
            face_corners.extend(corners.by_ref().take(3 * triangles.len()));
        }
        assert!(corners.next().is_none());

        let solid = ManifoldSolid::from_mesh(
            &mesh,
            &IDENTITY,
            None,
            &mut ModelLedger::new(&ModelBudget::default()),
            control,
        )
        .unwrap();
        let surface = solid.reconstruct_surface(0.0).unwrap();
        let mut actual = vec![Vec::new(); mesh.faces.len()];
        for triangle in surface.triangles {
            let positions = triangle.vertices.map(|i| surface.positions[i as usize]);
            actual[triangle.face_id.0 as usize].extend(positions.into_iter().zip(triangle.uv0));
        }
        let sort_corners = |corners: &mut [(Vec3D, [f32; 2])]| {
            corners.sort_by(|(a, _), (b, _)| {
                (0..3)
                    .map(|i| a[i].total_cmp(&b[i]))
                    .find(|o| !o.is_eq())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        };
        for (expected, actual) in expected.iter_mut().zip(&mut actual) {
            sort_corners(expected);
            sort_corners(actual);
            assert_eq!(expected, actual);
        }
    }

    #[test]
    fn scene_lowering_uses_the_stored_diagonal_for_a_warped_cube() {
        let mut mesh = make_box([2.0; 3]).unwrap();
        mesh.positions[7][1] = 1.25;
        let warped = FaceId(3);
        let lower = |mesh: &PolyMesh| {
            polygon_mesh(
                mesh,
                identity_placement(),
                None,
                (0.0, NormalWeighting::TriangleArea),
                CsgControl::default(),
                None,
                &mut ModelLedger::new(&ModelBudget::default()),
            )
        };
        assert!(lower(&mesh).is_err());
        let corners = &mesh.faces[3].corners;
        let warp = corners
            .iter()
            .position(|corner| corner.vertex == VertId(7))
            .unwrap();
        let [a, b, c, d] = [0, 1, 2, 3].map(|offset| (warp + offset) % 4);
        let local = [[a, b, d], [b, c, d]];
        let expected =
            local.map(|tri| tri.map(|corner| mesh.positions[corners[corner].vertex.0 as usize]));
        mesh.set_face_tessellation(warped, local.map(|tri| tri.map(|i| i as u32)).to_vec())
            .unwrap();

        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let summary = mesh.validate_surface_mesh(&mut ledger, None).unwrap();
        let mut scene = Scene::new();
        scene.materials.push(Material::pbr_metallic_roughness(
            PbrMetallicRoughness::default(),
        ));
        let node = scene.add_root_node(Node::new());
        let mut lowerer = SceneLowerer::new(scene, ledger, CsgControl::default(), 0.0);
        lowerer
            .add_mesh(node, lower(&mesh).unwrap(), false)
            .unwrap();
        lowerer.scene.validate().unwrap();

        let primitive = &lowerer.scene.meshes[0].primitives[0];
        let Positions::F64(positions) = &primitive.positions else {
            panic!("expected double-precision positions");
        };
        let (indices, remainder) = primitive.indices.as_ref().unwrap().as_chunks::<3>();
        assert!(remainder.is_empty());
        assert_eq!(indices.len(), 12);
        let triangles = indices
            .iter()
            .map(|tri| tri.map(|i| positions[i as usize]))
            .collect::<Vec<_>>();
        assert_eq!(triangles[6..8], expected);
        let volume: f64 = triangles
            .iter()
            .map(|&[a, b, c]| dot(a, cross(b, c)) / 6.0)
            .sum();
        assert!((volume - 49.0 / 6.0).abs() < 1e-12);
        assert!((volume - summary.signed_volume).abs() < 1e-12);

        #[cfg(feature = "csg")]
        {
            let solid = crate::csg::ManifoldSolid::from_mesh(
                &mesh,
                &IDENTITY,
                None,
                &mut lowerer.ledger,
                CsgControl::default(),
            )
            .unwrap();
            let record = solid.provenance().runs.values().next().unwrap();
            let csg_triangles = record
                .leaf
                .triangles
                .iter()
                .map(|tri| tri.local_positions)
                .collect::<Vec<_>>();
            assert_eq!(triangles, csg_triangles);
            let surface = solid.reconstruct_surface(0.0).unwrap();
            let csg_volume: f64 = surface
                .triangles
                .iter()
                .map(|tri| {
                    let [a, b, c] = tri.vertices.map(|i| surface.positions[i as usize]);
                    dot(a, cross(b, c)) / 6.0
                })
                .sum();
            assert_eq!(surface.triangles.len(), indices.len());
            assert!((csg_volume - volume).abs() < 1e-12);
        }
    }
}
