use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::{GeometryRoleFlags, MeshInstanceId, Node, NodeId, SceneSpace};

use super::{Context, LinkGeometryRole, PendingDecalCard};
use crate::budget::overflow;
use crate::compile::{Evaluated, Placement, Shape};
use crate::csg::ManifoldSolid;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::scene_space_matrix;
use crate::lower::{SceneLowerer, geometry, scene_error};
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, invert_affine, mul};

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

pub(super) struct ExternalMeshFrame {
    pub(super) host: NodeId,
    pub(super) node_to_bind: Mat4D,
}

impl SceneLowerer<'_> {
    pub(super) fn emit_geometry(
        &mut self,
        placement: MeshInput<'_>,
        context: &Context<'_>,
        geometry_exact: &Mat4D,
        link_role: Option<LinkGeometryRole>,
        external_frame: Option<&ExternalMeshFrame>,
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
        let node_to_bind = if let Some(frame) = external_frame {
            residual = mul(&frame.node_to_bind, &residual);
            if link_role.is_some() {
                geometry_exact = mul(actual, &geometry_exact);
            }
            geometry_actual = skin.expect("resolved external skin").world;
            frame.node_to_bind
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
                geometry::polygon_mesh(
                    healed.as_ref().unwrap_or(mesh),
                    geometry::PolygonPlacement {
                        residual: &residual,
                        world: &geometry_exact,
                        normal_space,
                        mesh_to_normal_space,
                    },
                    material,
                    (self.smooth_angle_deg, self.normal_weighting),
                    self.control,
                    skin.map(|skin| &skin.weights),
                    &mut self.ledger,
                )?
            }
            Shape::Solid(solid) => {
                self.bill_surface(solid.geometry_counts())?;
                let offset = if skin.is_some() && (link_role.is_none() || external_frame.is_some())
                {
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
                let skin_geometry = skin.map(|skin| geometry::SkinGeometry {
                    weights: &skin.weights,
                    provenance: Some(solid.provenance()),
                    ledger: &mut self.ledger,
                });
                geometry::surface_mesh(surface, material, self.control, skin_geometry)?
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
                let asset = if let Some(role) = link_role {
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
        let mesh_node = if let Some(frame) = external_frame {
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
        Ok(Some(instance))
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
