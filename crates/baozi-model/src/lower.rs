//! Deterministic Scene lowering and export precision validation.

use std::collections::BTreeMap;

use baozi_core::{
    AuthoredTransform, Mat4, MeshId, Node, NodeId, Quat, Scene, ValidationError, Vec3,
};

use crate::budget::{ModelLedger, overflow};
use crate::compile::{Placement, Shape};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::core_affine_to_row_major;
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, Vec3D, invert_affine, mul};
use crate::recipe::TransformDef;
use crate::socket::Socket;

mod animation;
mod assembly;
mod geometry;
mod normals;
mod precision;

pub(crate) use normals::smooth_corner_normals;
pub use precision::validate_f32_quantization_safety;
pub(crate) use precision::validate_quantization;

pub(crate) struct SceneLowerer<'control> {
    pub(crate) scene: Scene,
    pub(crate) ledger: ModelLedger,
    pub(crate) sockets: BTreeMap<String, Socket>,
    pub(crate) seams: usize,
    control: CsgControl<'control>,
    smooth_angle_deg: f64,
    named: BTreeMap<String, NodeId>,
}

struct Context<'a> {
    parent: Option<NodeId>,
    exact: Mat4D,
    actual: Mat4D,
    inherited_material: Option<MaterialSlotId>,
    path: &'a str,
    depth: usize,
}

impl<'control> SceneLowerer<'control> {
    pub(crate) fn new(
        scene: Scene,
        ledger: ModelLedger,
        control: CsgControl<'control>,
        smooth_angle_deg: f64,
    ) -> Self {
        Self {
            scene,
            ledger,
            sockets: BTreeMap::new(),
            seams: 0,
            control,
            smooth_angle_deg,
            named: BTreeMap::new(),
        }
    }

    pub(crate) fn root(&mut self, root: &Placement, index: usize) -> Result<(), ModelError> {
        let path = format!("@{index}");
        self.placement(
            root,
            &Context {
                parent: None,
                exact: IDENTITY,
                actual: IDENTITY,
                inherited_material: None,
                path: &path,
                depth: 1,
            },
        )
    }

    fn placement(
        &mut self,
        placement: &Placement,
        context: &Context<'_>,
    ) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.check_depth(context.depth)?;
        self.ledger.charge_instances(1)?;
        self.ledger.charge_buffer(1, size_of::<Node>())?;
        let mut node = Node::new();
        node.name.clone_from(&placement.name);
        let path = if let Some(name) = &placement.name {
            if name.is_empty() || name.contains('/') || name.starts_with('@') {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    "placement name must be nonempty, contain no slash, and not start with '@'",
                )
                .at_node(name));
            }
            if context.parent.is_none() {
                name.clone()
            } else {
                format!("{}/{name}", context.path)
            }
        } else {
            context.path.to_owned()
        };
        if let Some(authored) = placement.authored {
            node.transform = core_trs(authored)?;
        }
        let local_actual = core_affine_to_row_major(node.transform.to_matrix());
        let actual = mul(&context.actual, &local_actual);
        let exact = mul(&context.exact, &placement.mat);
        let geometry_exact = mul(&exact, &placement.value.mat);
        let residual = mul(&invert_affine(&actual)?, &geometry_exact);
        let material = context.inherited_material.or(placement.material);
        let id = if let Some(parent) = context.parent {
            self.scene
                .add_child_node(parent, node)
                .map_err(scene_error)?
        } else {
            self.scene.add_root_node(node)
        };
        if let Some(name) = &placement.name
            && self.named.insert(name.clone(), id).is_some()
        {
            return Err(ModelError::new(
                ModelErrorKind::DuplicateName,
                format!("duplicate placement {name:?}"),
            ));
        }
        self.ledger
            .charge_buffer(placement.value.sockets.len(), size_of::<Socket>())?;
        for (name, socket) in placement.value.sockets.iter() {
            let socket = socket.transform(&geometry_exact)?;
            let socket_path = format!("{path}/{name}");
            match self.sockets.entry(socket_path) {
                std::collections::btree_map::Entry::Vacant(entry) => entry.insert(socket),
                std::collections::btree_map::Entry::Occupied(entry) => {
                    return Err(ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate socket path {:?}", entry.key()),
                    ));
                }
            };
        }
        match &placement.value.shape {
            Shape::Polygon(mesh, counts) => {
                self.bill_surface(*counts)?;
                let logical = geometry::polygon_mesh(
                    mesh,
                    &residual,
                    &geometry_exact,
                    material,
                    self.smooth_angle_deg,
                    self.control,
                )?;
                self.add_mesh(id, logical)?;
            }
            Shape::Solid(solid) => {
                self.bill_surface(solid.geometry_counts())?;
                let mut surface = solid
                    .transform(&geometry_exact)?
                    .reconstruct_surface(self.smooth_angle_deg)?;
                self.seams = self
                    .seams
                    .checked_add(surface.boolean_seam_edge_count)
                    .ok_or_else(overflow)?;
                if !surface.triangles.is_empty() {
                    geometry::rebase_surface(&mut surface, &actual)?;
                    self.add_mesh(id, geometry::surface_mesh(surface, material)?)?;
                }
            }
            Shape::Group(_) => {}
            Shape::External(scene) => self.external(scene, id, &residual, material)?,
        }
        let group_children = match &placement.value.shape {
            Shape::Group(children) => children.as_ref(),
            _ => &[],
        };
        let children = group_children
            .iter()
            .enumerate()
            .map(|(index, child)| (index, child, geometry_exact))
            .chain(
                placement
                    .children
                    .iter()
                    .enumerate()
                    .map(|(index, child)| (index, child, exact)),
            );
        let mut anonymous_index = 0;
        for (index, child, exact) in children {
            let index = if child.name.is_none() {
                let next = anonymous_index;
                anonymous_index += 1;
                next
            } else {
                index
            };
            let child_path = format!("{path}/@{index}");
            self.placement(
                child,
                &Context {
                    parent: Some(id),
                    exact,
                    actual,
                    inherited_material: material,
                    path: &child_path,
                    depth: context.depth + 1,
                },
            )?;
        }
        Ok(())
    }

    fn bill_surface(&mut self, (vertices, triangles): (usize, usize)) -> Result<(), ModelError> {
        self.ledger.charge_geometry(vertices, triangles)?;
        self.ledger.charge_buffer(vertices, 72)?;
        self.ledger.charge_buffer(triangles, 256)
    }

    fn add_mesh(
        &mut self,
        node: NodeId,
        mut mesh: baozi_core::LogicalMesh,
    ) -> Result<(), ModelError> {
        mesh.name.clone_from(&self.scene[node].name);
        let id = MeshId::new(u32::try_from(self.scene.meshes.len()).map_err(|_| overflow())?);
        self.scene.meshes.push(mesh);
        self.scene
            .add_mesh_instance(node, id)
            .map_err(scene_error)?;
        Ok(())
    }
}

pub(crate) fn scene_error(err: ValidationError) -> ModelError {
    ModelError::new(ModelErrorKind::SceneValidation, err.to_string())
}

fn core_trs(def: TransformDef) -> Result<AuthoredTransform, ModelError> {
    if def == TransformDef::default() {
        return Ok(AuthoredTransform::IDENTITY);
    }
    let [translation, scaling] = [def.translate, def.scale].map(narrow);
    let [(sx, cx), (sy, cy), (sz, cz)] = def
        .rotate_deg
        .map(|angle| (angle.to_radians() * 0.5).sin_cos());
    let transform = AuthoredTransform::Trs {
        translation: Vec3::from_array(translation),
        rotation: Quat::from_array(
            [
                sx * cy * cz - cx * sy * sz,
                cx * sy * cz + sx * cy * sz,
                cx * cy * sz - sx * sy * cz,
                cx * cy * cz + sx * sy * sz,
            ]
            .map(|value| value as f32),
        ),
        scale: Vec3::from_array(scaling),
    };
    if !transform.is_valid() {
        return Err(ModelError::singular_transform(
            "scene node TRS is not representable in core",
        ));
    }
    Ok(transform)
}

fn core_matrix(mat: &Mat4D) -> Result<AuthoredTransform, ModelError> {
    let transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d(std::array::from_fn(|j| {
        std::array::from_fn(|i| mat[i][j] as f32)
    })));
    if !transform.is_valid() {
        return Err(ModelError::singular_transform(
            "scene node matrix is not representable in core",
        ));
    }
    Ok(transform)
}

fn narrow(value: Vec3D) -> [f32; 3] {
    value.map(|v| v as f32)
}
