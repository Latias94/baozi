use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::Scene;

use super::{
    Evaluated, Evaluator, ExternalShape, Placement, Shape, matrix, primitive_budget, union_bounds,
    unknown,
};
use crate::budget::overflow;
use crate::csg::{CsgEngineKind, ManifoldSolid};
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    ExternalAssetRequest, convert_external_material_uvs, external_scene_bounds,
    extract_closed_solid_with_control,
};
use crate::lower::scene_error;
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, Vec3D, mul, mul_scalar, normalize, scale, translate};
use crate::mesh::PolyMesh;
use crate::ops::{self, DeformKind};
use crate::recipe::{AttachToParent, MirrorAxis, NodeDef};
use crate::socket::Socket;

type NamedSockets = Arc<BTreeMap<String, Socket>>;

impl Evaluator<'_, '_> {
    pub(super) fn eval(&mut self, name: &str) -> Result<Arc<Evaluated>, ModelError> {
        self.control.check()?;
        if let Some(value) = self.memo.get(name) {
            return Ok(Arc::clone(value));
        }
        self.ledger
            .enter_node(name)
            .map_err(|error| error.at_definition(name))?;
        let result = self.eval_node(name);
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
        if let Some(mesh) = primitive_budget::build(op, &mut self.ledger, self.control)? {
            return Ok(polygon(mesh));
        }
        match op {
            NodeDef::Transform { source, transform } => {
                self.transformed(source, matrix(*transform))
            }
            NodeDef::Mirror { source, axis } => {
                let mut factors = [1.0; 3];
                factors[match axis {
                    MirrorAxis::X => 0,
                    MirrorAxis::Y => 1,
                    MirrorAxis::Z => 2,
                }] = -1.0;
                self.transformed(source, scale(factors))
            }
            NodeDef::Shell {
                source,
                thickness,
                direction,
                open_faces,
                assertion,
            } => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let mesh = ops::shell::make_shell_with_control(
                    &mesh,
                    *thickness,
                    *direction,
                    open_faces.as_ref(),
                    assertion,
                    &mut self.ledger,
                    self.control,
                )?;
                Ok(Evaluated {
                    sockets,
                    ..polygon(mesh)
                })
            }
            NodeDef::Deform {
                source,
                deform,
                segments,
            } => {
                let (mesh, sockets) = self.modifier_input(source, Some(*deform))?;
                let mesh = ops::deform::make_deform_with_control(
                    &mesh,
                    *deform,
                    *segments,
                    &mut self.ledger,
                    self.control,
                )?;
                Ok(Evaluated {
                    sockets,
                    ..polygon(mesh)
                })
            }
            NodeDef::BevelEdges {
                source,
                selector,
                width,
                segments,
                assertion,
            } => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let replacement = ops::bevel_edges::bevel_replacement_with_control(
                    &mesh,
                    selector,
                    *width,
                    *segments,
                    assertion,
                    &mut self.ledger,
                    self.control,
                )?;
                let value = match replacement {
                    Some(mesh) => polygon(mesh),
                    None => polygon_arc(mesh),
                };
                Ok(Evaluated { sockets, ..value })
            }
            NodeDef::Subdivide {
                source,
                levels,
                scheme,
                creases,
                smooth_normals,
            } => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let mesh = ops::subdivide::subdivide_with_control(
                    &mesh,
                    *levels,
                    *scheme,
                    creases,
                    *smooth_normals,
                    &mut self.ledger,
                    self.control,
                )?;
                Ok(Evaluated {
                    sockets,
                    ..polygon(mesh)
                })
            }
            NodeDef::PaintMaterial {
                source,
                selector,
                material,
                assertion,
            } => {
                let slot = self.material(material)?;
                let mut value = self.eval(source)?.as_ref().clone();
                let Shape::Polygon(mesh, counts) = &mut value.shape else {
                    return Err(needs_polygon());
                };
                let faces = selector.select_with_control(mesh, &mut self.ledger, self.control)?;
                assertion.check(faces.len())?;
                if faces.is_empty() {
                    return Ok(value);
                }
                bill_mesh_copy(&mut self.ledger, *counts)?;
                let mesh = Arc::make_mut(mesh);
                for id in faces {
                    self.control.check()?;
                    mesh.faces[id.0 as usize].meta.material = slot;
                }
                Ok(value)
            }
            NodeDef::TagFaces {
                source,
                selector,
                tag,
                assertion,
            } => {
                let mut value = self.eval(source)?.as_ref().clone();
                let Shape::Polygon(mesh, counts) = &mut value.shape else {
                    return Err(needs_polygon());
                };
                let faces = selector.select_with_control(mesh, &mut self.ledger, self.control)?;
                assertion.check(faces.len())?;
                if faces.is_empty() {
                    return Ok(value);
                }
                bill_mesh_copy(&mut self.ledger, *counts)?;
                let mesh = Arc::make_mut(mesh);
                let tag = mesh.tags.intern(tag);
                for id in faces {
                    self.control.check()?;
                    let tags = &mut mesh.faces[id.0 as usize].meta.tags;
                    if !tags.contains(&tag) {
                        tags.push(tag);
                    }
                }
                Ok(value)
            }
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
                let bounds = external_scene_bounds(&scene, &mut self.ledger, self.control)?;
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
                self.condition_external(source, steps, name)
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
                let left = self.eval(left)?;
                let right = self.eval(right)?;
                let left = self.solid(&left, &IDENTITY, None, engine, 1)?;
                let right = self.solid(&right, &IDENTITY, None, engine, 1)?;
                let solid = left.boolean(&right, *op, engine, &mut self.ledger, self.control)?;
                let bounds = solid.bounds();
                Ok(Evaluated::new(Shape::Solid(Arc::new(solid)), bounds))
            }
            _ => unreachable!("primitive operations are handled before graph operations"),
        }
    }

    fn modifier_input(
        &mut self,
        source: &str,
        deform: Option<DeformKind>,
    ) -> Result<(Arc<PolyMesh>, NamedSockets), ModelError> {
        let source = self.eval(source)?;
        let Shape::Polygon(mesh, counts) = &source.shape else {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                "modifier requires a Track A polygon solid",
            ));
        };
        let mut mesh = Arc::clone(mesh);
        if source.mat != IDENTITY {
            bill_mesh_copy(&mut self.ledger, *counts)?;
            // transform stages a second set of faces and may rebuild reflected adjacency.
            let corners = mesh.half_edges().len();
            self.ledger.charge_buffer(corners, 192)?;
            self.ledger.charge_work(crate::budget::product(
                corners,
                1 + corners.checked_ilog2().unwrap_or(0) as usize,
            )?)?;
            for face in &mesh.faces {
                self.control.check()?;
                self.ledger.charge_buffer(face.meta.tags.len(), 8)?;
            }
            for name in mesh.tags.names() {
                self.control.check()?;
                self.ledger.charge_buffer(name.len(), 2)?;
            }
            Arc::make_mut(&mut mesh).transform(&source.mat)?;
            self.control.check()?;
        }
        if source.sockets.is_empty() || (source.mat == IDENTITY && deform.is_none()) {
            return Ok((mesh, Arc::clone(&source.sockets)));
        }
        let count = source.sockets.len();
        self.ledger.charge_work(count)?;
        self.ledger
            .charge_buffer(count, size_of::<Socket>() * 3 + size_of::<String>())?;
        let mut sockets = Vec::with_capacity(count);
        for socket in source.sockets.values() {
            self.control.check()?;
            self.ledger.charge_buffer(socket.name.len(), 3)?;
            sockets.push(socket.transform(&source.mat)?);
        }
        if let Some(deform) = deform {
            let bounds = mesh.aabb().ok_or_else(|| {
                ModelError::new(ModelErrorKind::InvalidRecipe, "empty deform source")
            })?;
            sockets =
                ops::deform::deform_sockets_with_control(&sockets, bounds, deform, self.control)?;
        }
        let sockets = sockets.into_iter().map(|s| (s.name.clone(), s)).collect();
        Ok((mesh, Arc::new(sockets)))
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

    fn solid(
        &mut self,
        value: &Evaluated,
        parent: &Mat4D,
        material: Option<MaterialSlotId>,
        engine: CsgEngineKind,
        depth: usize,
    ) -> Result<ManifoldSolid, ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        let mat = mul(parent, &value.mat);
        match &value.shape {
            Shape::Polygon(mesh, _) => {
                ManifoldSolid::from_mesh(mesh, &mat, material, &mut self.ledger, self.control)
            }
            Shape::Solid(solid) => {
                let (vertices, triangles) = solid.geometry_counts();
                self.ledger.charge_geometry(vertices, triangles)?;
                self.ledger.charge_buffer(
                    solid.provenance().runs.len(),
                    size_of::<crate::csg::InstanceRunRecord>(),
                )?;
                let mut placed = if mat == IDENTITY {
                    solid.as_ref().clone()
                } else {
                    solid.transform(&mat)?
                };
                if let Some(material) = material {
                    placed.apply_material_override(material);
                }
                Ok(placed)
            }
            Shape::Group(_) | Shape::External(_) => Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                format!("boolean operand must be a solid, not an assembly ({engine:?})"),
            )),
        }
    }
}

fn bill_mesh_copy(
    ledger: &mut crate::ModelLedger,
    (vertices, triangles): (usize, usize),
) -> Result<(), ModelError> {
    ledger.charge_geometry(vertices, triangles)?;
    ledger.charge_buffer(vertices, 40)?;
    ledger.charge_buffer(triangles, 192)
}

fn needs_polygon() -> ModelError {
    ModelError::new(
        ModelErrorKind::InvalidRecipe,
        "logical face selection requires a polygonal solid before CSG lowering",
    )
}

pub(super) fn polygon(mesh: PolyMesh) -> Evaluated {
    polygon_arc(Arc::new(mesh))
}

fn polygon_arc(mesh: Arc<PolyMesh>) -> Evaluated {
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

fn group(children: Vec<Placement>) -> Evaluated {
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
