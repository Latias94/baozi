use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use baozi_core::{MaterialId, Scene};

use super::{Evaluated, Placement, Shape, invalid, reserve};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::external::{
    DEFAULT_MATERIAL_SLOT, convert_external_material_uvs, visit_external_positions, visit_instances,
};
use crate::lower::{bill_material_clone, bill_scene_clone, scene_error};
use crate::material::{FaceMeta, MaterialSlotId};
use crate::math::{IDENTITY, Mat4D, Vec3D, det3, is_finite, mul, transform_point};
use crate::mesh::{Corner, Face, FaceId, PolyMesh, VertId};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SourceMaterial {
    Recipe(MaterialSlotId),
    External(usize, MaterialSlotId),
}

pub(super) struct ProxyLeaf<'a> {
    pub(super) value: &'a Evaluated,
    pub(super) parent: Mat4D,
    pub(super) material: Option<MaterialSlotId>,
    pub(super) depth: usize,
    pub(super) weight: usize,
}

impl<'a> ProxyLeaf<'a> {
    pub(super) fn collect(
        value: &'a Evaluated,
        cap: u32,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<Self>, ModelError> {
        let mut collector = LeafCollector {
            parts: Vec::new(),
            cap: cap as usize,
            ledger,
            control,
        };
        collector.value(value, IDENTITY, None, 1)?;
        if collector.parts.is_empty() {
            return Err(invalid("convex decomposition requires a source solid"));
        }
        Ok(collector.parts)
    }
}

struct LeafCollector<'a, 'ledger, 'control> {
    parts: Vec<ProxyLeaf<'a>>,
    cap: usize,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
}

impl<'a> LeafCollector<'a, '_, '_> {
    fn value(
        &mut self,
        value: &'a Evaluated,
        parent: Mat4D,
        material: Option<MaterialSlotId>,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        self.ledger.charge_work(1)?;
        let weight = match &value.shape {
            Shape::Group(children) => {
                return self.placements(children, &mul(&parent, &value.mat), material, depth + 1);
            }
            Shape::Solid(solid) => solid.geometry_counts().1,
            Shape::Polygon(_, (_, triangles)) => *triangles,
            Shape::External(_) => 1,
        };
        if weight == 0 {
            return Ok(());
        }
        if self.parts.len() == self.cap {
            return Err(invalid(
                "convex decomposition max_hulls must allow at least one hull per solid child",
            ));
        }
        reserve(&mut self.parts, 1, self.ledger)?;
        self.parts.push(ProxyLeaf {
            value,
            parent,
            material,
            depth,
            weight,
        });
        Ok(())
    }

    fn placements(
        &mut self,
        placements: &'a [Placement],
        parent: &Mat4D,
        material: Option<MaterialSlotId>,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.ledger.charge_instances(placements.len())?;
        for child in placements {
            let matrix = mul(parent, &child.mat);
            let material = material.or(child.material);
            self.value(&child.value, matrix, material, depth)?;
            self.placements(&child.children, &matrix, material, depth + 1)?;
        }
        Ok(())
    }
}

pub(super) struct ProxySource<'source, 'ledger, 'control> {
    pub(super) positions: Vec<Vec3D>,
    pub(super) faces: Vec<Face>,
    pub(super) face_materials: Vec<SourceMaterial>,
    pub(super) votes: BTreeMap<SourceMaterial, usize>,
    pub(super) assets: Vec<&'source Scene>,
    pub(super) asset_indices: BTreeMap<*const Scene, usize>,
    pub(super) needs_surface: bool,
    pub(super) ledger: &'ledger mut ModelLedger,
    pub(super) control: CsgControl<'control>,
}

impl<'source, 'ledger, 'control> ProxySource<'source, 'ledger, 'control> {
    pub(super) fn new(
        needs_surface: bool,
        ledger: &'ledger mut ModelLedger,
        control: CsgControl<'control>,
    ) -> Self {
        Self {
            positions: Vec::new(),
            faces: Vec::new(),
            face_materials: Vec::new(),
            votes: BTreeMap::new(),
            assets: Vec::new(),
            asset_indices: BTreeMap::new(),
            needs_surface,
            ledger,
            control,
        }
    }

    pub(super) fn value(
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
                self.polygon(mesh, *triangles, &matrix, key)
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
                            key,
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
                key,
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

    pub(super) fn preferred_material(
        &mut self,
        scene: &mut Scene,
    ) -> Result<MaterialSlotId, ModelError> {
        self.ledger.charge_work(self.votes.len())?;
        let mut best = None;
        for (&key, &count) in &self.votes {
            self.control.check()?;
            let material = self.material(scene, key);
            let rank = (
                material.physics.is_some_and(|physics| !physics.is_empty()),
                count,
                Reverse(key),
            );
            best = best.max(Some(rank));
        }
        best.map_or(Ok(MaterialSlotId::default()), |(_, _, Reverse(key))| {
            self.resolve_material(scene, key)
        })
    }

    fn material<'a>(&'a self, scene: &'a Scene, key: SourceMaterial) -> &'a baozi_core::Material {
        match key {
            SourceMaterial::Recipe(slot) => &scene.materials[slot.0 as usize],
            SourceMaterial::External(asset, slot) => &self.assets[asset].materials[slot.0 as usize],
        }
    }

    pub(super) fn heterogeneous_friction(&mut self, scene: &Scene) -> Result<bool, ModelError> {
        self.ledger.charge_work(self.votes.len())?;
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for &key in self.votes.keys() {
            self.control.check()?;
            if let Some(physics) = self.material(scene, key).physics {
                for (i, value) in [physics.static_friction, physics.dynamic_friction]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(value) = value {
                        min[i] = min[i].min(value);
                        max[i] = max[i].max(value);
                    }
                }
            }
        }
        Ok((0..2).any(|i| max[i] - min[i] > 0.15))
    }

    pub(super) fn resolve_material(
        &mut self,
        scene: &mut Scene,
        key: SourceMaterial,
    ) -> Result<MaterialSlotId, ModelError> {
        match key {
            SourceMaterial::Recipe(slot) => Ok(slot),
            SourceMaterial::External(asset, slot) => import_material(
                scene,
                self.assets[asset],
                MaterialId::new(slot.0),
                self.ledger,
                self.control,
            ),
        }
    }

    fn polygon(
        &mut self,
        mesh: &PolyMesh,
        triangles: usize,
        matrix: &Mat4D,
        material: impl Fn(MaterialSlotId) -> SourceMaterial,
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
        reserve(&mut self.face_materials, triangles, self.ledger)?;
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
                self.face_materials.push(material(face.meta.material));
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

pub(super) fn search_cost(len: usize) -> usize {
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
