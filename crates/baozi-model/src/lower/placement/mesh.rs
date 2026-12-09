use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::{GeometryRoleFlags, MeshInstanceId, Node, NodeId, Primitive, SceneSpace};

use super::{Context, LinkGeometryRole, PendingDecalCard};
use crate::budget::{ModelLedger, overflow, product};
use crate::compile::{Evaluated, Placement, Shape};
use crate::csg::ManifoldSolid;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::scene_space_matrix;
use crate::lower::{SceneLowerer, geometry, scene_error};
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, Vec3D, invert_affine, mul, transform_point};
use crate::mesh::{FaceId, PolyMesh};
use crate::rig::{PreparedWeights, TransferWeights, WeightRow};

pub(super) struct MeshInput<'a> {
    pub(super) value: &'a Arc<Evaluated>,
    pub(super) name: Option<&'a str>,
    pub(super) baked_placement_material: bool,
    pub(super) morph_weights: Option<&'a BTreeMap<String, f64>>,
}

impl<'a> From<&'a Placement> for MeshInput<'a> {
    fn from(placement: &'a Placement) -> Self {
        Self {
            value: &placement.value,
            name: placement.name.as_deref(),
            baked_placement_material: placement.baked_placement_material,
            morph_weights: placement.morph_weights.as_deref(),
        }
    }
}

pub(super) struct DeferredMeshFrame<'a> {
    pub(super) host: NodeId,
    pub(super) node_to_bind: Option<Mat4D>,
    pub(super) transfer: Option<&'a TransferWeights>,
}

pub(in crate::lower) struct FaceRegions {
    provenance: RegionProvenance,
    spans: RegionSpans,
}

enum RegionProvenance {
    Polygon(Arc<PolyMesh>),
    Solid(Arc<Evaluated>),
}

#[derive(Default)]
struct RegionSpans(BTreeMap<MaterialSlotId, Vec<FaceSpan>>);

struct FaceSpan {
    end: usize,
    run: u32,
    face: FaceId,
}

impl RegionSpans {
    fn add(
        &mut self,
        material: MaterialSlotId,
        count: usize,
        run: u32,
        face: FaceId,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        use std::collections::btree_map::Entry;

        ledger.charge_work(1)?;
        let spans = match self.0.entry(material) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                ledger.charge_buffer(1, size_of::<(MaterialSlotId, Vec<FaceSpan>)>() + 24)?;
                entry.insert(Vec::new())
            }
        };
        let start = spans.last().map_or(0, |span| span.end);
        let end = start.checked_add(count).ok_or_else(overflow)?;
        if let Some(last) = spans
            .last_mut()
            .filter(|span| span.run == run && span.face == face)
        {
            last.end = end;
        } else {
            if spans.len() == spans.capacity() {
                let grow = spans.len().max(4);
                ledger.charge_buffer(grow, size_of::<FaceSpan>())?;
                spans.try_reserve_exact(grow).map_err(|_| overflow())?;
            }
            spans.push(FaceSpan { end, run, face });
        }
        Ok(())
    }
}

impl FaceRegions {
    pub(super) fn matches(
        &self,
        primitive: &Primitive,
        index: usize,
        region: &str,
        ledger: &mut ModelLedger,
    ) -> Result<bool, ModelError> {
        let missing = || {
            ModelError::new(
                ModelErrorKind::UnknownProvenance,
                "missing source face tag provenance for transfer",
            )
        };
        let material = primitive.material.ok_or_else(missing)?;
        let spans = self
            .spans
            .0
            .get(&MaterialSlotId(material.0))
            .ok_or_else(missing)?;
        ledger.charge_work(spans.len().ilog2() as usize + 1)?;
        let span = spans
            .get(spans.partition_point(|span| span.end <= index))
            .ok_or_else(missing)?;
        let (meta, tags) = match &self.provenance {
            RegionProvenance::Polygon(mesh) => (&mesh.faces[span.face.0 as usize].meta, &mesh.tags),
            RegionProvenance::Solid(value) => {
                let Shape::Solid(solid) = &value.shape else {
                    unreachable!("solid provenance")
                };
                let run = solid.provenance().runs.get(&span.run).ok_or_else(missing)?;
                ledger.charge_work(
                    run.leaf.triangles.len().checked_ilog2().unwrap_or(0) as usize + 1,
                )?;
                let index = run
                    .leaf
                    .triangles
                    .binary_search_by_key(&span.face, |tri| tri.face_id)
                    .map_err(|_| missing())?;
                (&run.leaf.triangles[index].meta, &run.leaf.tags)
            }
        };
        ledger.charge_work(meta.tags.len())?;
        Ok(tags.get(region).is_some_and(|id| meta.tags.contains(&id)))
    }
}

impl SceneLowerer<'_> {
    pub(super) fn emit_geometry(
        &mut self,
        placement: MeshInput<'_>,
        context: &Context<'_>,
        geometry_exact: &Mat4D,
        link_role: Option<LinkGeometryRole>,
        deferred: Option<&DeferredMeshFrame<'_>>,
    ) -> Result<Option<MeshInstanceId>, ModelError> {
        let material = context.inherited_material;
        let inherited = (!context.explicit_material || placement.baked_placement_material)
            && material.is_some();
        let material = if let Shape::Polygon(mesh, _) = &placement.value.shape {
            self.material_for_unpainted(
                material,
                inherited,
                mesh.faces.iter().map(|face| face.meta.material),
            )?
        } else {
            material
        };
        let needs_surface_material = match &placement.value.shape {
            Shape::Solid(solid) if inherited => self.solid_may_have_paint(solid)?,
            _ => false,
        };
        let node = context.parent.expect("placement has a scene node");
        let solid_role = link_role
            .unwrap_or(if context.has_collision_proxy {
                LinkGeometryRole::Visual
            } else {
                LinkGeometryRole::Preserve
            })
            .map_role(GeometryRoleFlags::SOLID_DEFAULT)
            .expect("procedural solid geometry is retained");
        let actual = &context.exact_node_frame;
        let mut geometry_actual = if link_role.is_some() {
            IDENTITY
        } else {
            *actual
        };
        let mut geometry_exact = *geometry_exact;
        let mut residual = if link_role.is_some() {
            geometry_exact
        } else {
            mul(&context.pending, &placement.value.mat)
        };
        let skin = context.skin.filter(|_| {
            link_role != Some(LinkGeometryRole::Collision)
                && !matches!(placement.value.shape, Shape::External(_))
        });
        let recipe_frame = skin.and_then(|skin| skin.recipe_frame);
        let unbaked_residual = residual;
        let external_bind = deferred.and_then(|frame| frame.node_to_bind);
        let node_to_bind = if let Some(node_to_bind) = external_bind {
            residual = mul(&node_to_bind, &residual);
            if link_role.is_some() {
                geometry_exact = mul(actual, &geometry_exact);
            }
            geometry_actual = skin.expect("resolved external skin").world;
            node_to_bind
        } else if let (Some(skin), Some(frame)) = (skin, recipe_frame)
            && link_role.is_none()
            && !matches!(placement.value.shape, Shape::Group(_))
        {
            let node_to_bind = self.node_to_ancestor(node, frame.bind_ancestor)?;
            residual = mul(&node_to_bind, &residual);
            geometry_actual = skin.world;
            node_to_bind
        } else {
            IDENTITY
        };
        if link_role != Some(LinkGeometryRole::Collision) && !placement.value.decal_cards.is_empty()
        {
            if skin.is_some() {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    "mesh_card decals require an unskinned placement",
                )
                .at_node(context.path));
            }
            for card in placement.value.decal_cards.iter() {
                self.control.check()?;
                if self.decal_cards.len() == self.decal_cards.capacity() {
                    let grow = self.decal_cards.len().max(4);
                    self.ledger
                        .charge_buffer(grow, size_of::<PendingDecalCard>())?;
                    self.decal_cards
                        .try_reserve_exact(grow)
                        .map_err(|_| overflow())?;
                }
                self.decal_cards.push(PendingDecalCard {
                    card: Arc::clone(&card.card),
                    mat: mul(&residual, &card.to_local),
                    node,
                });
            }
        }
        // Pending transforms still have to be baked into the mesh. In
        // particular, implicit array offsets have no corresponding node TRS.
        // A potentially painted solid needs its surviving faces before choosing
        // whether to apply an inherited slot or keep the surface materials.
        let key = if skin.is_none()
            && link_role.is_none()
            && context.pending == IDENTITY
            && !needs_surface_material
        {
            self.meshes_by_source.prepare(
                placement.value,
                material,
                &mut residual,
                &mut geometry_exact,
                &mut geometry_actual,
                &mut self.ledger,
            )?
        } else {
            None
        };
        if let Some(mesh) = key.as_ref().and_then(|key| self.meshes_by_source.get(key)) {
            let instance = self
                .scene
                .add_mesh_instance(node, mesh)
                .map_err(scene_error)?;
            self.scene[instance].collision_role = solid_role;
            return Ok(Some(instance));
        }
        let source_names = if let Some(skin) = skin {
            [
                placement.name,
                skin.transfer_owner
                    .as_deref()
                    .filter(|&name| Some(name) != placement.name),
            ]
        } else {
            [None; 2]
        };
        let capture_regions = source_names.into_iter().flatten().any(|name| {
            self.rig_targets
                .transfer_sources
                .get(name)
                .is_some_and(|source| source.collect_regions)
        });
        let mut regions = None;
        let transfer = deferred.and_then(|frame| frame.transfer);
        let mut mesh = match &placement.value.shape {
            Shape::Polygon(mesh, counts) => {
                self.bill_surface(*counts)?;
                let healed = if self.validate_f32_export_precision {
                    crate::lower::quantize_and_heal_f32_if_needed(
                        mesh,
                        &mut self.ledger,
                        self.control,
                    )
                    .map_err(|error| error.at_node(context.path))?
                } else {
                    None
                };
                let bind_to_node;
                let (normal_space, mesh_to_normal_space) =
                    if self.normal_weighting == crate::NormalWeighting::FaceWeighted {
                        (&geometry_exact, Some(&geometry_actual))
                    } else if node_to_bind != IDENTITY {
                        bind_to_node = invert_affine(&node_to_bind)?;
                        (&unbaked_residual, Some(&bind_to_node))
                    } else {
                        (&residual, None)
                    };
                let polygon = healed.as_ref().unwrap_or(mesh);
                let weights = skin.map(|skin| &skin.weights);
                let rows = self
                    .prepare_polygon_rows(polygon, &residual, weights, transfer)
                    .map_err(|error| error.at_node(context.path))?;
                let emitted = geometry::polygon_mesh(
                    polygon,
                    geometry::PolygonPlacement {
                        residual: &residual,
                        world: &geometry_exact,
                        normal_space,
                        mesh_to_normal_space,
                    },
                    material,
                    (self.smooth_angle_deg, self.normal_weighting),
                    self.control,
                    rows.as_ref().or(weights),
                    &mut self.ledger,
                )?;
                self.release_rows(rows);
                if capture_regions {
                    let mut spans = RegionSpans::default();
                    for (index, face) in polygon.faces.iter().enumerate() {
                        self.control.check()?;
                        spans.add(
                            material.unwrap_or(face.meta.material),
                            face.corners.len() - 2,
                            0,
                            FaceId(index as u32),
                            &mut self.ledger,
                        )?;
                    }
                    let polygon = if let Some(healed) = healed {
                        self.ledger
                            .charge_buffer(1, size_of::<PolyMesh>() + 2 * size_of::<usize>())?;
                        Arc::new(healed)
                    } else {
                        Arc::clone(mesh)
                    };
                    regions = Some(FaceRegions {
                        provenance: RegionProvenance::Polygon(polygon),
                        spans,
                    });
                }
                emitted
            }
            Shape::Solid(solid) => {
                self.bill_surface(solid.geometry_counts())?;
                let offset = if skin.is_some() && (link_role.is_none() || external_bind.is_some()) {
                    // Reconstruct using the world metric without losing local detail to its origin.
                    for (world, actual) in geometry_exact[..3].iter_mut().zip(&mut geometry_actual)
                    {
                        world[3] = 0.0;
                        actual[3] = 0.0;
                    }
                    std::array::from_fn(|axis| residual[axis][3])
                } else {
                    [0.0; 3]
                };
                let mut surface = solid
                    .transform(&geometry_exact)?
                    .reconstruct_surface_with_control(
                        self.smooth_angle_deg,
                        self.normal_weighting,
                        &mut self.ledger,
                        self.control,
                    )?;
                self.seams = self
                    .seams
                    .checked_add(surface.boolean_seam_edge_count)
                    .ok_or_else(overflow)?;
                if surface.triangles.is_empty() {
                    return if skin.is_some() {
                        Err(ModelError::new(
                            ModelErrorKind::InvalidRecipe,
                            "cannot skin an empty solid",
                        ))
                    } else {
                        Ok(None)
                    };
                }
                let material = self.material_for_unpainted(
                    material,
                    needs_surface_material,
                    surface.triangles.iter().map(|triangle| triangle.material),
                )?;
                geometry::rebase_surface(&mut surface, &geometry_actual, offset, self.control)?;
                let weights = skin.map(|skin| &skin.weights);
                let rows = self
                    .prepare_rows(
                        &surface.positions,
                        surface.triangles.iter().map(|tri| tri.vertices),
                        weights,
                        transfer,
                    )
                    .map_err(|error| error.at_node(context.path))?;
                if capture_regions {
                    let mut spans = RegionSpans::default();
                    for tri in &surface.triangles {
                        self.control.check()?;
                        spans.add(
                            material.unwrap_or(tri.material),
                            1,
                            tri.run_original_id,
                            tri.face_id,
                            &mut self.ledger,
                        )?;
                    }
                    regions = Some(FaceRegions {
                        provenance: RegionProvenance::Solid(Arc::clone(placement.value)),
                        spans,
                    });
                }
                let skin_geometry =
                    rows.as_ref()
                        .or(weights)
                        .map(|weights| geometry::SkinGeometry {
                            weights,
                            provenance: Some(solid.provenance()),
                            ledger: &mut self.ledger,
                        });
                let emitted =
                    geometry::surface_mesh(surface, material, self.control, skin_geometry)?;
                self.release_rows(rows);
                emitted
            }
            Shape::Group(_) => return Ok(None),
            Shape::External(external) => {
                let residual = if self.scene.space == SceneSpace::BLENDER {
                    mul(
                        &residual,
                        &invert_affine(&scene_space_matrix(self.scene.space)?)?,
                    )
                } else {
                    residual
                };
                let mut asset = if let Some(role) = link_role {
                    self.external_on_link(&external.scene, node, &residual, material, role)?
                } else {
                    self.external(
                        &external.scene,
                        node,
                        &residual,
                        material,
                        context.has_collision_proxy,
                    )?
                };
                if link_role != Some(LinkGeometryRole::Collision) {
                    let identity = placement.name.unwrap_or(context.path);
                    asset.meters_per_bind_unit =
                        external.scene.space.unit_scale_to_meters.unwrap_or(1.0);
                    self.register_external(identity, asset)?;
                    if let Some(weights) = placement.morph_weights {
                        self.apply_morph_weights(identity, weights)?;
                    }
                }
                return Ok(None);
            }
        };
        if link_role.is_some() || skin.is_some() {
            mesh.name = placement.name.map(str::to_owned);
        }
        let mesh_node = if let Some(frame) = deferred {
            frame.host
        } else if let Some(frame) = recipe_frame.filter(|_| link_role.is_none()) {
            // Keep the mesh host in bind space even when the original leaf has a different TRS.
            self.add_node(Some(frame.wrapper), Node::new())?
        } else {
            node
        };
        let animated_overrides = skin.is_some()
            && match &placement.value.shape {
                Shape::Polygon(mesh, _) => mesh.has_corner_normals(),
                Shape::Solid(solid) => solid.has_corner_normals(),
                _ => false,
            };
        let instance = self.add_mesh(mesh_node, mesh, animated_overrides)?;
        if let Some(key) = key {
            self.meshes_by_source
                .insert(key, self.scene[instance].mesh, &mut self.ledger)?;
        }
        self.scene[instance].skin = skin.map(|skin| skin.id);
        self.scene[instance].collision_role = solid_role;
        for name in source_names.into_iter().flatten() {
            if let Some(source) = self.rig_targets.transfer_sources.get_mut(name) {
                let meshes = &mut source.meshes;
                if meshes.len() == meshes.capacity() {
                    let grow = meshes.len().max(4);
                    self.ledger
                        .charge_buffer(grow, size_of::<MeshInstanceId>())?;
                    meshes.try_reserve_exact(grow).map_err(|_| overflow())?;
                }
                meshes.push(instance);
            }
        }
        if let Some(regions) = regions {
            self.ledger
                .charge_buffer(1, size_of::<(MeshInstanceId, FaceRegions)>() + 24)?;
            self.rig_targets.transfer_regions.insert(instance, regions);
        }
        Ok(Some(instance))
    }

    fn prepare_polygon_rows(
        &mut self,
        mesh: &PolyMesh,
        residual: &Mat4D,
        weights: Option<&PreparedWeights>,
        transfer: Option<&TransferWeights>,
    ) -> Result<Option<PreparedWeights>, ModelError> {
        if !matches!(
            weights,
            Some(PreparedWeights::BoneHeat(_) | PreparedWeights::Transfer)
        ) {
            return Ok(None);
        }
        let before = self.ledger.usage().memory_bytes;
        self.ledger
            .charge_buffer(mesh.positions.len(), size_of::<Vec3D>())?;
        self.ledger.charge_work(mesh.positions.len())?;
        let mut positions = Vec::with_capacity(mesh.positions.len());
        for chunk in mesh.positions.chunks(256) {
            self.control.check()?;
            positions.extend(chunk.iter().map(|&point| transform_point(residual, point)));
        }
        let mut triangles = Vec::new();
        if matches!(weights, Some(PreparedWeights::BoneHeat(_))) {
            let count = mesh.half_edges().len() - 2 * mesh.faces.len();
            self.ledger.charge_buffer(count, size_of::<[u32; 3]>())?;
            let max_corners = mesh
                .faces
                .iter()
                .map(|face| face.corners.len())
                .max()
                .unwrap_or(0);
            self.ledger.charge_buffer(max_corners, 256)?;
            triangles.reserve_exact(count);
            for (i, face) in mesh.faces.iter().enumerate() {
                self.control.check()?;
                let id = FaceId(i as u32);
                let n = face.corners.len();
                self.ledger.charge_work(if mesh.has_tessellation(id) {
                    n
                } else {
                    product(n, n)?
                })?;
                for tri in mesh.triangulate_face_with_control(id, self.control)? {
                    triangles.push(tri.map(|i| face.corners[i].vertex.0));
                }
            }
        }
        let rows = self.prepare_rows(&positions, triangles.iter().copied(), weights, transfer)?;
        let retained = positions.len() * size_of::<WeightRow>();
        drop((positions, triangles));
        self.ledger
            .release_memory(self.ledger.usage().memory_bytes - before - retained);
        Ok(rows)
    }

    fn prepare_rows(
        &mut self,
        positions: &[Vec3D],
        triangles: impl ExactSizeIterator<Item = [u32; 3]>,
        weights: Option<&PreparedWeights>,
        transfer: Option<&TransferWeights>,
    ) -> Result<Option<PreparedWeights>, ModelError> {
        let rows =
            match weights {
                Some(PreparedWeights::BoneHeat(heat)) => {
                    heat.rows(positions, triangles, &mut self.ledger, self.control)?
                }
                Some(PreparedWeights::Transfer) => transfer
                    .expect("ordered transfer binding")
                    .rows(positions, &self.scene, &mut self.ledger, self.control)?,
                _ => return Ok(None),
            };
        Ok(Some(PreparedWeights::Rows(rows)))
    }

    fn release_rows(&mut self, rows: Option<PreparedWeights>) {
        if let Some(PreparedWeights::Rows(rows)) = rows {
            self.ledger
                .release_memory(rows.len() * size_of::<WeightRow>());
        }
    }

    pub(super) fn material_for_unpainted(
        &mut self,
        material: Option<MaterialSlotId>,
        inherited: bool,
        slots: impl ExactSizeIterator<Item = MaterialSlotId>,
    ) -> Result<Option<MaterialSlotId>, ModelError> {
        if inherited && self.has_painted_slots(slots)? {
            return Ok(None);
        }
        Ok(material)
    }

    pub(super) fn has_painted_slots(
        &mut self,
        slots: impl ExactSizeIterator<Item = MaterialSlotId>,
    ) -> Result<bool, ModelError> {
        self.ledger.charge_work(slots.len())?;
        for (index, slot) in slots.enumerate() {
            if index.is_multiple_of(256) {
                self.control.check()?;
            }
            if slot != MaterialSlotId::default() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn solid_may_have_paint(
        &mut self,
        solid: &ManifoldSolid,
    ) -> Result<bool, ModelError> {
        if solid.is_empty() {
            return Ok(false);
        }
        self.ledger.charge_work(solid.provenance().runs.len())?;
        for run in solid.provenance().runs.values() {
            self.control.check()?;
            let painted = match run.material_override {
                Some(slot) => slot != MaterialSlotId::default(),
                None => self.has_painted_slots(
                    run.leaf
                        .triangles
                        .iter()
                        .map(|triangle| triangle.meta.material),
                )?,
            };
            if painted {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
