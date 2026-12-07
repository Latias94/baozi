use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::sync::Arc;

use baozi_core::{MaterialId, Scene};

use super::{
    Evaluated, Evaluator, Placement, Shape,
    evaluate::{group, polygon},
};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    DEFAULT_MATERIAL_SLOT, convert_external_material_uvs, visit_external_positions, visit_instances,
};
use crate::lower::{bill_material_clone, bill_scene_clone, scene_error};
use crate::material::{FaceMeta, MaterialSlotId, TagInterner};
use crate::math::{
    IDENTITY, Mat4D, Vec3D, add, cross, det3, dot, is_finite, mul, mul_scalar, normalize, sub,
    transform_point,
};
use crate::mesh::{Corner, Face, FaceId, PolyMesh, VertId};
use crate::physics::convex::{convex_decomposition, convex_hull};
use crate::recipe::CollisionProxyKind;

impl Evaluator<'_, '_> {
    pub(super) fn convex_proxy(
        &mut self,
        source: &Evaluated,
        kind: CollisionProxyKind,
        margin: f64,
    ) -> Result<Evaluated, ModelError> {
        let mut input = ProxySource {
            positions: Vec::new(),
            faces: Vec::new(),
            votes: BTreeMap::new(),
            assets: Vec::new(),
            asset_indices: BTreeMap::new(),
            needs_surface: matches!(kind, CollisionProxyKind::ConvexDecomposition { .. }),
            ledger: &mut self.ledger,
            control: self.control,
        };
        input.value(source, &IDENTITY, None, 1)?;
        let material = input.preferred_material(&mut self.scene)?;
        match kind {
            CollisionProxyKind::ConvexHull { max_vertices } => {
                let hull =
                    convex_hull(&input.positions, max_vertices, input.ledger, input.control)?;
                Ok(polygon(deliver(
                    hull,
                    material,
                    margin,
                    input.ledger,
                    input.control,
                )?))
            }
            CollisionProxyKind::ConvexDecomposition {
                max_hulls,
                max_concavity,
                resolution,
            } => {
                let source = PolyMesh::new_with_control(
                    input.positions,
                    input.faces,
                    TagInterner::default(),
                    input.control,
                )?;
                let hulls = convex_decomposition(
                    &source,
                    max_hulls,
                    max_concavity,
                    resolution,
                    input.ledger,
                    input.control,
                )?;
                input.ledger.charge_instances(hulls.len())?;
                input
                    .ledger
                    .charge_buffer(hulls.len(), size_of::<Placement>() + size_of::<Evaluated>())?;
                let placements = hulls
                    .into_iter()
                    .map(|hull| {
                        let hull = deliver(hull, material, margin, input.ledger, input.control)?;
                        Ok(Placement::implicit(Arc::new(polygon(hull)), IDENTITY))
                    })
                    .collect::<Result<Vec<_>, ModelError>>()?;
                Ok(group(placements))
            }
            _ => unreachable!("only convex proxy kinds reach this evaluator"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SourceMaterial {
    Recipe(MaterialSlotId),
    External(usize, MaterialSlotId),
}

struct ProxySource<'source, 'ledger, 'control> {
    positions: Vec<Vec3D>,
    faces: Vec<Face>,
    votes: BTreeMap<SourceMaterial, usize>,
    assets: Vec<&'source Scene>,
    asset_indices: BTreeMap<*const Scene, usize>,
    needs_surface: bool,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
}

impl<'source> ProxySource<'source, '_, '_> {
    fn value(
        &mut self,
        value: &'source Evaluated,
        parent: &Mat4D,
        material: Option<MaterialSlotId>,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        let matrix = mul(parent, &value.mat);
        let key = |slot| SourceMaterial::Recipe(material.unwrap_or(slot));
        match &value.shape {
            Shape::Polygon(mesh, (_, triangles)) => {
                self.vote_polygon(mesh, key)?;
                self.polygon(mesh, *triangles, &matrix)
            }
            Shape::Group(children) => self.placements(children, &matrix, material, depth + 1),
            Shape::Solid(solid) => {
                if self.needs_surface || !solid.is_empty() {
                    let mesh = solid.to_poly_mesh(&IDENTITY, self.ledger, self.control)?;
                    self.vote_polygon(&mesh, key)?;
                    if self.needs_surface {
                        return self.polygon(
                            &mesh,
                            mesh.half_edges().len() - 2 * mesh.faces.len(),
                            &matrix,
                        );
                    }
                }
                // The raw surface can still contain vertices removed during polygon recovery.
                let count = product(solid.geometry_counts().1, 3)?;
                self.ledger.charge_geometry(count, 0)?;
                reserve(&mut self.positions, count, self.ledger)?;
                solid.visit_raw_triangles(&matrix, self.ledger, self.control, |points| {
                    self.positions.extend(points);
                })
            }
            Shape::External(external) => self.external(&external.scene, &matrix, material),
        }
    }

    fn placements(
        &mut self,
        children: &'source [Placement],
        parent: &Mat4D,
        material: Option<MaterialSlotId>,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.ledger.charge_instances(children.len())?;
        for child in children {
            let matrix = mul(parent, &child.mat);
            let material = material.or(child.material);
            self.value(&child.value, &matrix, material, depth)?;
            self.placements(&child.children, &matrix, material, depth + 1)?;
        }
        Ok(())
    }

    fn external(
        &mut self,
        scene: &'source Scene,
        matrix: &Mat4D,
        override_material: Option<MaterialSlotId>,
    ) -> Result<(), ModelError> {
        let asset = (override_material.is_none() && !scene.materials.is_empty())
            .then(|| self.asset_index(scene))
            .transpose()?;
        let key = |slot| match (override_material, asset) {
            (Some(slot), _) => SourceMaterial::Recipe(slot),
            (None, Some(asset)) if slot != DEFAULT_MATERIAL_SLOT => {
                SourceMaterial::External(asset, slot)
            }
            _ => SourceMaterial::Recipe(MaterialSlotId::default()),
        };
        if self.needs_surface {
            let mesh = PolyMesh::from_external_rest_pose(scene, matrix, self.ledger, self.control)?;
            self.vote_polygon(&mesh, key)?;
            return self.polygon(
                &mesh,
                mesh.half_edges().len() - 2 * mesh.faces.len(),
                &IDENTITY,
            );
        }

        let votes = &mut self.votes;
        let control = self.control;
        visit_instances(scene, None, self.ledger, control, |placed, ledger| {
            let copies = placed.placements().len();
            for primitive in &scene[placed.instance.mesh].primitives {
                control.check()?;
                let slot = primitive
                    .material
                    .map_or(DEFAULT_MATERIAL_SLOT, |id| MaterialSlotId(id.0));
                vote(
                    votes,
                    key(slot),
                    product(copies, primitive.face_count())?,
                    ledger,
                )?;
            }
            Ok(())
        })?;
        visit_external_positions(scene, matrix, self.ledger, control, |point, ledger| {
            if self.positions.len() == self.positions.capacity() {
                reserve(&mut self.positions, 1, ledger)?;
            }
            self.positions.push(point);
            Ok(())
        })
    }

    fn asset_index(&mut self, scene: &'source Scene) -> Result<usize, ModelError> {
        // Pointer identity only recognizes repeated placements. Ordering uses the traversal index.
        self.ledger.charge_work(search_cost(self.assets.len()))?;
        match self.asset_indices.entry(std::ptr::from_ref(scene)) {
            Entry::Occupied(entry) => Ok(*entry.get()),
            Entry::Vacant(entry) => {
                self.ledger.charge_memory(2 * size_of::<usize>() + 32)?;
                reserve(&mut self.assets, 1, self.ledger)?;
                let index = self.assets.len();
                self.assets.push(scene);
                Ok(*entry.insert(index))
            }
        }
    }

    fn vote_polygon(
        &mut self,
        mesh: &PolyMesh,
        key: impl Fn(MaterialSlotId) -> SourceMaterial,
    ) -> Result<(), ModelError> {
        // Polygon recovery can split a logical source face into several islands.
        let ids = mesh.logical_face_ids(self.ledger, self.control)?;
        self.ledger
            .charge_buffer(ids.len(), size_of::<(FaceId, SourceMaterial)>() + 32)?;
        let mut seen = BTreeSet::new();
        for (id, face) in ids.into_iter().zip(&mesh.faces) {
            self.control.check()?;
            self.ledger.charge_work(search_cost(seen.len()))?;
            let material = key(face.meta.material);
            if seen.insert((id, material)) {
                vote(&mut self.votes, material, 1, self.ledger)?;
            }
        }
        Ok(())
    }

    fn preferred_material(&mut self, scene: &mut Scene) -> Result<MaterialSlotId, ModelError> {
        self.ledger.charge_work(self.votes.len())?;
        let mut best = None;
        for (&key, &count) in &self.votes {
            self.control.check()?;
            let material = match key {
                SourceMaterial::Recipe(slot) => &scene.materials[slot.0 as usize],
                SourceMaterial::External(asset, slot) => {
                    &self.assets[asset].materials[slot.0 as usize]
                }
            };
            let rank = (
                material.physics.is_some_and(|physics| !physics.is_empty()),
                count,
                Reverse(key),
            );
            best = best.max(Some(rank));
        }
        match best.map(|(_, _, Reverse(key))| key) {
            Some(SourceMaterial::Recipe(slot)) => Ok(slot),
            Some(SourceMaterial::External(asset, slot)) => import_material(
                scene,
                self.assets[asset],
                MaterialId::new(slot.0),
                self.ledger,
                self.control,
            ),
            None => Ok(MaterialSlotId::default()),
        }
    }

    fn polygon(
        &mut self,
        mesh: &PolyMesh,
        triangles: usize,
        matrix: &Mat4D,
    ) -> Result<(), ModelError> {
        let count = mesh.positions.len();
        if !self.needs_surface {
            self.ledger.charge_geometry(count, 0)?;
        }
        self.ledger.charge_work(count)?;
        reserve(&mut self.positions, count, self.ledger)?;
        let base = self.positions.len();
        for &point in &mesh.positions {
            self.control.check()?;
            let point = transform_point(matrix, point);
            if !is_finite(point) {
                return Err(invalid(
                    "collision proxy source produced a non-finite vertex",
                ));
            }
            self.positions.push(point);
        }
        if !self.needs_surface {
            return Ok(());
        }
        reserve(&mut self.faces, triangles, self.ledger)?;
        self.ledger
            .charge_buffer(triangles, 3 * size_of::<Corner>() + 256)?;
        let reflected = det3(matrix) < 0.0;
        let base = u32::try_from(base).map_err(|_| overflow())?;
        u32::try_from(self.positions.len()).map_err(|_| overflow())?;
        for (index, face) in mesh.faces.iter().enumerate() {
            self.control.check()?;
            let corners = face.corners.len();
            let id = FaceId(u32::try_from(index).map_err(|_| overflow())?);
            self.ledger.charge_work(if mesh.has_tessellation(id) {
                corners
            } else {
                product(corners, corners)?
            })?;
            self.ledger.charge_buffer(corners, 256)?;
            for triangle in mesh.triangulate_face_with_control(id, self.control)? {
                self.control.check()?;
                let mut corners = triangle.map(|local| Corner {
                    vertex: VertId(base + face.corners[local].vertex.0),
                    uv0: [0.0; 2],
                });
                if reflected {
                    corners.swap(1, 2);
                }
                self.faces.push(Face {
                    corners: corners.to_vec(),
                    meta: FaceMeta::default(),
                });
            }
        }
        Ok(())
    }
}

fn vote(
    votes: &mut BTreeMap<SourceMaterial, usize>,
    material: SourceMaterial,
    count: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    ledger.charge_work(search_cost(votes.len()))?;
    if count != 0 {
        match votes.entry(material) {
            Entry::Occupied(mut entry) => {
                *entry.get_mut() = entry.get().checked_add(count).ok_or_else(overflow)?;
            }
            Entry::Vacant(entry) => {
                ledger.charge_memory(size_of::<(SourceMaterial, usize)>() + 32)?;
                entry.insert(count);
            }
        }
    }
    Ok(())
}

fn search_cost(len: usize) -> usize {
    1 + len.checked_ilog2().unwrap_or(0) as usize
}

fn import_material(
    destination: &mut Scene,
    source: &Scene,
    slot: MaterialId,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<MaterialSlotId, ModelError> {
    let material = &source[slot];
    if material.bindings.is_empty() {
        bill_material_clone(material, ledger, control)?;
        let index = u32::try_from(destination.materials.len()).map_err(|_| overflow())?;
        destination.materials.push(material.clone());
        return Ok(MaterialSlotId(index));
    }

    // Append a material library so core remaps texture, sampler and image IDs together.
    bill_scene_clone(source, ledger, control)?;
    let mut library = Scene::new();
    library.space = destination.space;
    library.materials.push(material.clone());
    library.images.clone_from(&source.images);
    library.samplers.clone_from(&source.samplers);
    library.textures.clone_from(&source.textures);
    convert_external_material_uvs(source.space, &mut library.materials, control)?;
    let map = destination.append(library).map_err(scene_error)?;
    Ok(MaterialSlotId(map.materials[0].0))
}

fn reserve<T>(
    buffer: &mut Vec<T>,
    additional: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    let needed = buffer.len().checked_add(additional).ok_or_else(overflow)?;
    if needed > buffer.capacity() {
        let capacity = needed.max(buffer.capacity().saturating_mul(2)).max(4);
        ledger.charge_buffer(capacity - buffer.capacity(), size_of::<T>())?;
        ledger.charge_work(buffer.len())?;
        buffer
            .try_reserve_exact(capacity - buffer.len())
            .map_err(|_| overflow())?;
    }
    Ok(())
}

fn deliver(
    mut hull: PolyMesh,
    material: MaterialSlotId,
    margin: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    ledger.charge_work(hull.faces.len())?;
    for face in &mut hull.faces {
        control.check()?;
        face.meta.material = material;
    }
    if margin == 0.0 {
        return Ok(hull);
    }
    ledger.charge_work(
        hull.positions
            .len()
            .saturating_mul(2)
            .saturating_add(hull.faces.len()),
    )?;
    let origin = hull.positions[0];
    let mut center = [0.0; 3];
    for &point in &hull.positions {
        control.check()?;
        center = add(
            center,
            mul_scalar(sub(point, origin), 1.0 / hull.positions.len() as f64),
        );
    }
    // Moving all support planes out by scaling about an interior point gives
    // every plane at least the requested margin while preserving the vertex cap.
    let mut radius = f64::INFINITY;
    for face in &hull.faces {
        control.check()?;
        let [a, b, c] =
            std::array::from_fn(|i| sub(hull.positions[face.corners[i].vertex.0 as usize], origin));
        let normal = normalize(cross(sub(b, a), sub(c, a)))
            .ok_or_else(|| invalid("cannot pad a degenerate convex hull"))?;
        radius = radius.min(dot(normal, sub(a, center)));
    }
    let factor = margin / radius;
    if !factor.is_finite() || radius <= 0.0 {
        return Err(invalid(
            "convex proxy padding exceeds the available precision",
        ));
    }
    for point in &mut hull.positions {
        control.check()?;
        *point = add(*point, mul_scalar(sub(sub(*point, origin), center), factor));
        if !is_finite(*point) {
            return Err(invalid("convex proxy padding produced a non-finite vertex"));
        }
    }
    hull.validate_surface_mesh_with_control(ledger, control)?;
    Ok(hull)
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
