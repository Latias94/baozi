use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::Scene;

use super::{
    Evaluated, Evaluator, ExternalShape, Placement, Shape, matrix, primitive_budget, union_bounds,
    unknown,
};
use crate::budget::overflow;
use crate::csg::{BooleanOp, CsgEngineKind, ManifoldSolid};
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    ExternalAssetRequest, convert_external_material_uvs, extract_closed_solid_with_control,
    transformed_external_scene_bounds,
};
use crate::lower::scene_error;
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, Vec3D, mul, mul_scalar, normalize, scale, translate};
use crate::mesh::PolyMesh;
use crate::recipe::{AttachToParent, MirrorAxis, NodeDef, UpAxis};
use crate::selector::with_recipe_up_axis;

impl Evaluator<'_, '_> {
    pub(super) fn eval(&mut self, name: &str) -> Result<Arc<Evaluated>, ModelError> {
        self.control.check()?;
        if let Some(value) = self.surface_memo.get(name) {
            return Ok(Arc::clone(value));
        }
        let value = self.eval_deferred(name)?;
        if value.surface.is_none() {
            return Ok(value);
        }
        let materialized = with_recipe_up_axis(self.recipe.up_axis, || {
            self.materialize_surface(&value, name)
        })
        .map_err(|error| error.at_definition(name))?;
        let materialized = Arc::new(materialized);
        self.surface_memo
            .insert(name.to_owned(), Arc::clone(&materialized));
        Ok(materialized)
    }

    pub(super) fn eval_deferred(&mut self, name: &str) -> Result<Arc<Evaluated>, ModelError> {
        self.control.check()?;
        self.scene.space = self.recipe.up_axis.scene_space();
        if let Some(value) = self.memo.get(name) {
            return Ok(Arc::clone(value));
        }
        self.ledger
            .enter_node(name)
            .map_err(|error| error.at_definition(name))?;
        let result = with_recipe_up_axis(self.recipe.up_axis, || self.eval_node(name));
        self.ledger.exit_node();
        let value = Arc::new(result.map_err(|err| err.at_definition(name))?);
        self.memo.insert(name.to_owned(), Arc::clone(&value));
        Ok(value)
    }

    fn eval_node(&mut self, name: &str) -> Result<Evaluated, ModelError> {
        let recipe = self.recipe;
        let op = recipe
            .defs
            .get(name)
            .ok_or_else(|| unknown("definition", name))?;
        if let Some(mut mesh) = primitive_budget::build(op, &mut self.ledger, self.control)? {
            if recipe.up_axis == UpAxis::PosZ {
                let basis = match op {
                    NodeDef::Extrude { .. } => Some(SWAP_YZ),
                    NodeDef::Cylinder { .. }
                    | NodeDef::Cone { .. }
                    | NodeDef::Capsule { .. }
                    | NodeDef::Revolve { .. }
                    | NodeDef::Torus { .. } => Some(Y_UP_TO_Z_UP),
                    _ => None,
                };
                if let Some(basis) = basis {
                    self.transform_polygon(&mut mesh, &basis)?;
                }
            }
            return Ok(polygon(mesh));
        }
        match op {
            NodeDef::Transform { source, transform } => {
                self.transformed(source, matrix(*transform))
            }
            NodeDef::Mirror { source, axis } => {
                // Polygon materialization and Manifold both reverse winding when
                // applying a reflected placement, including composed transforms.
                let mut factors = [1.0; 3];
                factors[match axis {
                    MirrorAxis::X => 0,
                    MirrorAxis::Y => 1,
                    MirrorAxis::Z => 2,
                }] = -1.0;
                self.transformed(source, scale(factors))
            }
            NodeDef::Align {
                source,
                target,
                x,
                y,
                z,
            } => self.align(source, target, [*x, *y, *z]),
            NodeDef::InsetFaces { .. }
            | NodeDef::ExtrudeFaces { .. }
            | NodeDef::Shell { .. }
            | NodeDef::Deform { .. }
            | NodeDef::BevelEdges { .. }
            | NodeDef::Subdivide { .. }
            | NodeDef::PaintMaterial { .. }
            | NodeDef::AsOrigin { .. }
            | NodeDef::TagFaces { .. } => self.eval_modifier(op, name),
            NodeDef::FaceFeature { .. } => self.eval_face_feature(op, name),
            NodeDef::AutoUv { .. }
            | NodeDef::BakeSurfaceMaps { .. }
            | NodeDef::ProjectDecal { .. } => self.eval_surface(op, name),
            NodeDef::DefineSockets { source, sockets } => {
                let mut value = self.eval(source)?.as_ref().clone();
                self.ledger
                    .charge_buffer(sockets.len(), size_of::<crate::socket::Socket>())?;
                let mut named = BTreeMap::new();
                for socket in sockets {
                    if socket.name.is_empty() || socket.name.contains('/') {
                        return Err(ModelError::new(
                            ModelErrorKind::InvalidSocket,
                            "socket name must be nonempty and contain no path separator",
                        ));
                    }
                    socket.frame()?;
                    if named.insert(socket.name.clone(), socket.clone()).is_some() {
                        return Err(ModelError::new(
                            ModelErrorKind::DuplicateName,
                            format!("duplicate socket {:?}", socket.name),
                        ));
                    }
                }
                value.sockets = Arc::new(named);
                Ok(value)
            }
            NodeDef::ArrayLinear {
                source,
                count,
                step,
            } => self.array(source, *count, |i| translate(mul_scalar(*step, i as f64))),
            NodeDef::ArrayRadial {
                source,
                count,
                axis,
                angle_deg,
            } => {
                let axis = normalize(*axis).ok_or_else(|| {
                    ModelError::new(
                        ModelErrorKind::InvalidRecipe,
                        "radial array requires a finite nonzero axis",
                    )
                })?;
                self.array(source, *count, |i| {
                    rotation_about(axis, angle_deg.to_radians() * (i as f64 / *count as f64))
                })
            }
            NodeDef::Group { children } => {
                self.ledger.charge_instances(children.len())?;
                let children = self.instances(children, 1, None, Some(name), None)?;
                self.check_overlap(&children);
                Ok(group(children))
            }
            NodeDef::PlaceOnTop {
                target,
                child,
                gap,
                target_name,
                child_name,
            } => {
                let target = self.eval(target)?;
                let child = self.eval(child)?;
                self.pair(
                    target,
                    child,
                    &AttachToParent::OnTop { gap: *gap },
                    [target_name.as_deref(), child_name.as_deref()],
                )
            }
            NodeDef::AttachSocket {
                target,
                target_socket,
                child,
                child_socket,
                target_name,
                child_name,
            } => {
                let target = self.eval(target)?;
                let child = self.eval(child)?;
                self.pair(
                    target,
                    child,
                    &AttachToParent::Socket {
                        parent_socket: target_socket.clone(),
                        child_socket: child_socket.clone(),
                        gap: 0.0,
                    },
                    [target_name.as_deref(), child_name.as_deref()],
                )
            }
            NodeDef::ExternalPart { logical_ref } => {
                let scene = self.external(logical_ref)?;
                let bounds = transformed_external_scene_bounds(
                    &scene,
                    &self.external_basis(),
                    &mut self.ledger,
                    self.control,
                )?;
                self.ledger.charge_memory(logical_ref.len())?;
                Ok(Evaluated::new(
                    Shape::External(Arc::new(ExternalShape {
                        scene,
                        logical_ref: logical_ref.as_str().into(),
                    })),
                    bounds,
                ))
            }
            NodeDef::ConditionExternal { source, steps } => {
                let mut value = self.condition_external(source, steps, name)?;
                if recipe.up_axis == UpAxis::PosZ {
                    value.bounds = value.bounds.map(|bounds| bounds.transform(&Y_UP_TO_Z_UP));
                }
                Ok(value)
            }
            NodeDef::FitBounds {
                source,
                target_extent_m,
                fit_box_m,
                center_xz,
                ground_y,
            } => self.fit_bounds(source, *target_extent_m, *fit_box_m, *center_xz, *ground_y),
            NodeDef::CollisionProxy {
                source,
                kind,
                margin_m,
                segments,
            } => self.collision_proxy(source, *kind, *margin_m, *segments),
            NodeDef::ExternalSolid {
                logical_ref,
                node_filter,
                material,
            } => {
                let scene = self.external(logical_ref)?;
                let override_slot = material
                    .as_deref()
                    .map(|name| self.material(name))
                    .transpose()?;
                let mut mesh = extract_closed_solid_with_control(
                    &scene,
                    node_filter.as_deref(),
                    override_slot,
                    &mut self.ledger,
                    self.control,
                )?;
                if recipe.up_axis == UpAxis::PosZ {
                    self.transform_polygon(&mut mesh, &Y_UP_TO_Z_UP)?;
                }
                if override_slot.is_none() && !scene.materials.is_empty() {
                    let offset = self.import_materials(scene)?;
                    for face in &mut mesh.faces {
                        if face.meta.material.0 == u32::MAX {
                            face.meta.material = MaterialSlotId(0);
                        } else {
                            face.meta.material.0 = offset
                                .checked_add(face.meta.material.0)
                                .ok_or_else(overflow)?;
                        }
                    }
                } else if override_slot.is_none() {
                    for face in &mut mesh.faces {
                        face.meta.material = MaterialSlotId(0);
                    }
                }
                Ok(polygon(mesh))
            }
            NodeDef::Boolean {
                op,
                left,
                right,
                engine,
            } => {
                if !crate::has_csg_backend() {
                    return Err(ModelError::new(
                        ModelErrorKind::CsgBackendUnavailable,
                        "enable the csg feature to evaluate booleans",
                    ));
                }
                let engine = engine.unwrap_or(self.options.default_engine);
                let left_value = self.eval(left)?;
                let right_value = self.eval(right)?;
                let mut placed_left = self.boolean_operand(&left_value, engine)?;
                let mut placed_right = self.boolean_operand(&right_value, engine)?;
                placed_left.stamp_origin(left, &mut self.ledger, self.control)?;
                placed_right.stamp_origin(right, &mut self.ledger, self.control)?;
                let solid = placed_left.boolean(
                    &placed_right,
                    *op,
                    engine,
                    &mut self.ledger,
                    self.control,
                )?;
                let bounds = solid.bounds();
                Ok(Evaluated::new(Shape::Solid(Arc::new(solid)), bounds))
            }
            _ => unreachable!("primitive operations are handled before graph operations"),
        }
    }

    fn external(&mut self, logical_ref: &str) -> Result<Scene, ModelError> {
        self.control.check()?;
        let asset = self.resolver.resolve(
            &ExternalAssetRequest {
                logical_ref: logical_ref.to_owned(),
                declaring_asset: None,
            },
            &mut self.ledger,
        )?;
        self.control.check()?;
        if let Some(old) = self
            .dependencies
            .insert(asset.logical_ref, asset.content_digest.clone())
            && old != asset.content_digest
        {
            return Err(ModelError::new(
                ModelErrorKind::ExternalAssetError,
                format!("asset {logical_ref:?} changed during compilation"),
            ));
        }
        Ok(asset.scene)
    }

    fn import_materials(&mut self, mut source: Scene) -> Result<u32, ModelError> {
        convert_external_material_uvs(source.space, &mut source.materials, self.control)?;
        let mut library = Scene::new();
        library.space = self.scene.space;
        std::mem::swap(&mut library.materials, &mut source.materials);
        std::mem::swap(&mut library.images, &mut source.images);
        std::mem::swap(&mut library.samplers, &mut source.samplers);
        std::mem::swap(&mut library.textures, &mut source.textures);
        let offset = u32::try_from(self.scene.materials.len()).map_err(|_| overflow())?;
        self.scene.append(library).map_err(scene_error)?;
        Ok(offset)
    }

    fn transformed(&mut self, source: &str, mat: Mat4D) -> Result<Evaluated, ModelError> {
        self.eval(source)?.as_ref().clone().transformed(&mat)
    }

    fn array(
        &mut self,
        source: &str,
        count: usize,
        transform: impl Fn(usize) -> Mat4D,
    ) -> Result<Evaluated, ModelError> {
        self.ledger.charge_instances(count)?;
        self.ledger.charge_buffer(count, size_of::<Placement>())?;
        let source = self.eval(source)?;
        let mut children = Vec::with_capacity(count);
        for i in 0..count {
            if i.is_multiple_of(256) {
                self.control.check()?;
            }
            let mat = transform(i);
            crate::math::invert_affine(&mat)?;
            children.push(Placement::implicit(Arc::clone(&source), mat));
        }
        self.check_overlap(&children);
        Ok(group(children))
    }

    fn boolean_operand(
        &mut self,
        value: &Evaluated,
        engine: CsgEngineKind,
    ) -> Result<ManifoldSolid, ModelError> {
        self.control.check()?;
        self.ledger.check_depth(1)?;
        let Shape::Group(children) = &value.shape else {
            return self.place_solid(&value.shape, &value.mat, None);
        };
        let mut leaves = Vec::new();
        self.collect_operand_solids(children, &value.mat, None, 2, &mut leaves)?;
        let count = leaves.len();
        if count == 0 {
            return Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "boolean operand group contains no solids",
            ));
        }
        self.union_solids(&mut leaves.into_iter(), count, engine)
    }

    fn collect_operand_solids(
        &mut self,
        placements: &[Placement],
        parent: &Mat4D,
        material: Option<MaterialSlotId>,
        depth: usize,
        leaves: &mut Vec<ManifoldSolid>,
    ) -> Result<(), ModelError> {
        if placements.is_empty() {
            return Ok(());
        }
        self.ledger.check_depth(depth)?;
        self.ledger.charge_instances(placements.len())?;
        for placement in placements {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            let mat = mul(parent, &placement.mat);
            let source_mat = mul(&mat, &placement.value.mat);
            let material = material.or(placement.material);
            match &placement.value.shape {
                Shape::Group(children) => {
                    self.collect_operand_solids(
                        children,
                        &source_mat,
                        material,
                        depth + 1,
                        leaves,
                    )?;
                }
                shape => {
                    let solid = self.place_solid(shape, &source_mat, material)?;
                    if leaves.len() == leaves.capacity() {
                        let additional = leaves.capacity().max(1);
                        self.ledger
                            .charge_buffer(additional, size_of::<ManifoldSolid>())?;
                        leaves
                            .try_reserve_exact(additional)
                            .map_err(|_| overflow())?;
                    }
                    leaves.push(solid);
                }
            }
            // Authored children inherit the placement frame, independently of its source.
            self.collect_operand_solids(&placement.children, &mat, material, depth + 1, leaves)?;
        }
        Ok(())
    }

    fn union_solids(
        &mut self,
        leaves: &mut std::vec::IntoIter<ManifoldSolid>,
        count: usize,
        engine: CsgEngineKind,
    ) -> Result<ManifoldSolid, ModelError> {
        self.control.check()?;
        if count == 1 {
            return Ok(leaves.next().expect("counted solid leaves"));
        }
        let half = count / 2;
        let left = self.union_solids(leaves, half, engine)?;
        let right = self.union_solids(leaves, count - half, engine)?;
        left.boolean(
            &right,
            BooleanOp::Union,
            engine,
            &mut self.ledger,
            self.control,
        )
    }

    pub(super) fn place_solid(
        &mut self,
        shape: &Shape,
        mat: &Mat4D,
        material: Option<MaterialSlotId>,
    ) -> Result<ManifoldSolid, ModelError> {
        match shape {
            Shape::Polygon(mesh, _) => {
                ManifoldSolid::from_mesh(mesh, mat, material, &mut self.ledger, self.control)
            }
            Shape::Solid(solid) => {
                let (vertices, triangles) = solid.geometry_counts();
                self.ledger.charge_geometry(vertices, triangles)?;
                self.ledger.charge_buffer(
                    solid.provenance().runs.len(),
                    size_of::<crate::csg::InstanceRunRecord>(),
                )?;
                let mut placed = if *mat == IDENTITY {
                    solid.as_ref().clone()
                } else {
                    solid.transform(mat)?
                };
                if let Some(material) = material {
                    placed.apply_material_override(material);
                }
                Ok(placed)
            }
            Shape::External(_) => Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "Boolean operands require closed solids; import the mesh with external_solid(...) instead of external_part(...)",
            )),
            Shape::Group(_) => unreachable!("boolean operand groups are flattened before import"),
        }
    }
}

// A proper rotation from +Y up/+Z front to the Blender scene basis.
const Y_UP_TO_Z_UP: Mat4D = [IDENTITY[0], [0.0, 0.0, -1.0, 0.0], IDENTITY[1], IDENTITY[3]];
// Extrusion sketches are stored in (X, Z). Preserve both sketch coordinates and
// the positive height cap. PolyMesh::transform reverses winding for this swap.
const SWAP_YZ: Mat4D = [IDENTITY[0], IDENTITY[2], IDENTITY[1], IDENTITY[3]];

impl Evaluator<'_, '_> {
    pub(super) fn external_basis(&self) -> Mat4D {
        match self.recipe.up_axis {
            UpAxis::PosY => IDENTITY,
            UpAxis::PosZ => Y_UP_TO_Z_UP,
        }
    }
}

pub(super) fn polygon(mesh: PolyMesh) -> Evaluated {
    polygon_arc(Arc::new(mesh))
}

pub(super) fn polygon_arc(mesh: Arc<PolyMesh>) -> Evaluated {
    let counts = (
        mesh.positions.len(),
        mesh.faces
            .iter()
            .map(|face| face.corners.len().saturating_sub(2))
            .sum(),
    );
    let bounds = mesh.aabb();
    Evaluated::new(Shape::Polygon(mesh, counts), bounds)
}

pub(super) fn group(children: Vec<Placement>) -> Evaluated {
    let bounds = union_bounds(children.iter().filter_map(|child| child.bounds));
    Evaluated::new(Shape::Group(children.into()), bounds)
}

fn rotation_about([x, y, z]: Vec3D, angle: f64) -> Mat4D {
    let (s, c) = angle.sin_cos();
    let d = 1.0 - c;
    [
        [c + x * x * d, x * y * d - z * s, x * z * d + y * s, 0.0],
        [y * x * d + z * s, c + y * y * d, y * z * d - x * s, 0.0],
        [z * x * d - y * s, z * y * d + x * s, c + z * z * d, 0.0],
        IDENTITY[3],
    ]
}
