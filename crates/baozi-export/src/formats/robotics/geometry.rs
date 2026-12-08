use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use baozi_core::{
    AuthoredTransform, AuthoredTransform64, GeometryRoleFlags, Mat4, MaterialId, MeshInstance,
    MeshInstanceId, MetadataValue, Node, Primitive, Scene, TopologyKind,
    physics::robotics_geometry_parent,
};

use super::{MeshAsset, RoboticsSpaceMap, Target, base_color, geom_metadata};
#[cfg(feature = "format-mjcf")]
use super::{Names, geom_friction};
use crate::formats::stl;
use crate::{ExportContext, ExportError};

#[cfg(feature = "format-mjcf")]
mod convexity;
mod shells;

pub(super) struct Projection<'a> {
    scene: &'a Scene,
    map: RoboticsSpaceMap,
    target: Target,
    #[cfg(feature = "format-mjcf")]
    names: Names<'a>,
    pub(super) visual_materials: HashSet<MaterialId>,
}

pub(super) struct LinkGeometry {
    pub(super) visuals: Vec<MeshAsset>,
    pub(super) collisions: Vec<MeshAsset>,
    pub(super) has_explicit_collision: bool,
}

#[derive(Clone, Copy)]
struct Surface<'a> {
    primitive: &'a Primitive,
    transform: Mat4,
    instance: MeshInstanceId,
    placement_index: usize,
    contact: [i64; 2],
    can_fallback: bool,
}

impl<'a> Projection<'a> {
    pub(super) fn new(scene: &'a Scene, map: RoboticsSpaceMap, target: Target) -> Self {
        Self {
            scene,
            map,
            target,
            #[cfg(feature = "format-mjcf")]
            names: Names::new(scene.meshes.iter().filter_map(|mesh| mesh.name.as_deref())),
            visual_materials: HashSet::new(),
        }
    }

    pub(super) fn stage_link(
        &mut self,
        node: &Node,
        residual: Option<AuthoredTransform64>,
        link: &str,
        owner_has_explicit_collision: bool,
        ctx: &mut ExportContext<'_>,
    ) -> Result<LinkGeometry, ExportError> {
        let mut visuals = Vec::new();
        let mut collisions = Vec::new();
        let mut has_explicit_collision = false;
        let scene = self.scene;
        let geometry = std::iter::once((node, Mat4::IDENTITY)).chain(
            node.children
                .iter()
                .map(|&child| &scene[child])
                .filter(|child| robotics_geometry_parent(child).is_some())
                .map(|child| (child, child.local_transform_f64().to_f32().to_matrix())),
        );
        let basis = self.map.basis()
            * residual.map_or(Mat4::IDENTITY, |matrix| matrix.to_f32().to_matrix());
        for (node, local) in geometry {
            ctx.check_cancelled()?;
            let basis = basis * local;
            for &id in &node.mesh_instances {
                ctx.check_cancelled()?;
                let instance = &scene[id];
                let role = instance.collision_role;
                if role == GeometryRoleFlags::DECAL_OVERLAY {
                    ctx.warn_loss(
                        "robotics.decal_overlay_omitted",
                        format!(
                            "Robotics STL sidecars omit visual-only decal overlays on link {link:?}"
                        ),
                    )?;
                    continue;
                }
                let (contact, from_mjcf) = contact_masks(scene, instance);
                // A visible MJCF geom carries its own contact masks and can supply mass.
                let combined =
                    self.target.is_mjcf() && from_mjcf && role.is_visual() && role.is_collision();
                let collision_only =
                    self.target.is_mjcf() && !role.is_visual() && role.is_collision();
                let transforms = instance
                    .instance_transforms
                    .as_deref()
                    .unwrap_or(&[AuthoredTransform::IDENTITY]);
                for (placement_index, transform) in transforms.iter().enumerate() {
                    ctx.check_cancelled()?;
                    let transform = basis * transform.to_matrix();
                    for primitive in &scene[instance.mesh].primitives {
                        ctx.check_cancelled()?;
                        if primitive.face_count() == 0 {
                            continue;
                        }
                        if !matches!(
                            primitive.topology,
                            TopologyKind::Triangles
                                | TopologyKind::TriangleStrip
                                | TopologyKind::TriangleFan
                                | TopologyKind::Polygons
                        ) {
                            ctx.warn_loss(
                                "robotics.topology",
                                "STL companion meshes omit points and lines",
                            )?;
                            continue;
                        }
                        let surface = Surface {
                            primitive,
                            transform,
                            instance: id,
                            placement_index,
                            contact,
                            can_fallback: !from_mjcf && role.is_structural_mass(),
                        };
                        let active = surface.contact != [0, 0];
                        if role.is_visual() {
                            if !scene.animations.is_empty()
                                && let Some(material) = primitive.material
                            {
                                self.visual_materials.insert(material);
                            }
                            visuals.push(Surface {
                                contact: if combined { contact } else { [0, 0] },
                                ..surface
                            });
                        }
                        if !combined && (active || collision_only) {
                            collisions.push(surface);
                        }
                        has_explicit_collision |= active;
                    }
                }
            }
        }
        #[cfg(feature = "format-mjcf")]
        let fallback_start = collisions.len();
        if !has_explicit_collision && !owner_has_explicit_collision {
            collisions.extend(visuals.iter().filter(|surface| surface.can_fallback).map(
                |surface| Surface {
                    contact: [1, 1],
                    ..*surface
                },
            ));
        }
        let dominant_material = dominant_physics_material(scene, &visuals);
        Ok(LinkGeometry {
            visuals: self.stage_surfaces(&visuals, link, GeometryRole::Visual, ctx)?,
            collisions: self.stage_surfaces(
                &collisions,
                link,
                GeometryRole::Collision {
                    dominant_material,
                    #[cfg(feature = "format-mjcf")]
                    fallback_start,
                },
                ctx,
            )?,
            has_explicit_collision,
        })
    }

    fn stage_surfaces(
        &mut self,
        surfaces: &[Surface<'_>],
        link: &str,
        role: GeometryRole,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Vec<MeshAsset>, ExportError> {
        if surfaces.is_empty() {
            return Ok(Vec::new());
        }
        if self.scene.space.front_face_winding.is_none() {
            return Err(ExportError::invalid_data(
                "robotics STL sidecars require an explicit SceneSpace front_face_winding",
            ));
        }
        if !ctx.supports_sidecars() {
            return Err(ExportError::unsupported(
                "export.sidecars",
                "this output requires a sidecar sink",
            ));
        }
        let mut assets = Vec::with_capacity(surfaces.len());
        let stem = format!("{}_{link}_{}", ctx.sidecar_stem(), role.name());
        let mut first_index = 0;
        for placement in surfaces
            .chunk_by(|a, b| a.instance == b.instance && a.placement_index == b.placement_index)
        {
            let payloads = placement
                .iter()
                .map(|surface| {
                    ctx.report_progress("encode", None)?;
                    stl::encode_sidecar(
                        surface.primitive,
                        surface.transform,
                        self.scene.space,
                        self.map.units,
                        ctx,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            for shell in shells::join_fragments(payloads, ctx)? {
                ctx.check_cancelled()?;
                let source = shell.sources[0].primitive;
                let surface = &placement[source];
                let index = first_index + source;
                // Keep generated MJCF asset names independent of the portable STL filename.
                let candidate = if surfaces.len() == 1 {
                    stem.clone()
                } else {
                    format!("{stem}_{}", index + 1)
                };
                #[cfg(feature = "format-mjcf")]
                if self.target.is_mjcf()
                    && matches!(role, GeometryRole::Collision { fallback_start, .. } if index >= fallback_start)
                    && convexity::is_nonconvex(&shell.bytes, ctx)?
                {
                    ctx.warn_loss(
                        "mjcf.concave_fallback",
                        format!("MJCF collider on link {link:?} is non-convex without a convex decomposition proxy; MuJoCo will collide its convex hull and may seal cavities"),
                    )?;
                }
                let material = self.shell_material(&shell, placement, role, link, ctx)?;
                let prefix = self.target.sidecar_prefix();
                let filename = ctx.reserve_sidecar_name(&format!("{prefix}_{candidate}"), "stl");
                ctx.stage_sidecar(&filename, || shell.bytes)?;
                #[cfg(feature = "format-mjcf")]
                let name = self.target.is_mjcf().then(|| {
                    let mesh = &self.scene[self.scene[surface.instance].mesh];
                    self.names.allocate(mesh.name.as_deref(), &candidate)
                });
                assets.push(MeshAsset {
                    filename,
                    #[cfg(feature = "format-mjcf")]
                    name,
                    material,
                    #[cfg(feature = "format-mjcf")]
                    contact: surface.contact,
                    instance: surface.instance,
                });
            }
            first_index += placement.len();
        }
        Ok(assets)
    }

    fn shell_material(
        &self,
        shell: &shells::Shell,
        placement: &[Surface<'_>],
        role: GeometryRole,
        link: &str,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<MaterialId>, ExportError> {
        let resolve = |source: &shells::Source| {
            role.material(self.scene, placement[source.primitive].primitive.material)
        };
        if let [source] = shell.sources.as_slice() {
            return Ok(resolve(source));
        }

        // The XML formats can attach one material to each STL shell. Weight by emitted facets.
        let mut counts = HashMap::<_, u64>::new();
        let mut dominant = (0, None);
        for source in &shell.sources {
            ctx.check_cancelled()?;
            let id = resolve(source);
            let count = counts.entry(id).or_default();
            *count += u64::from(source.facets);
            dominant = dominant.max((*count, id.map(Reverse)));
        }
        let material = dominant.1.map(|Reverse(id)| id);
        let visual = matches!(role, GeometryRole::Visual);
        #[cfg(feature = "format-mjcf")]
        let geometry_instance = placement[0].instance;
        let settings = |id: Option<MaterialId>| {
            let material = id.map(|id| &self.scene[id]);
            let color = material.filter(|_| visual).and_then(base_color);
            let mut physics = material.and_then(|m| m.physics).unwrap_or_default();
            match self.target {
                #[cfg(feature = "format-urdf")]
                Target::Urdf if visual => physics = Default::default(),
                #[cfg(feature = "format-urdf")]
                Target::Urdf => physics.density_kg_m3 = None,
                #[cfg(feature = "format-mjcf")]
                Target::Mjcf => {
                    let massless = visual && placement[0].contact == [0, 0];
                    let friction = geom_friction(self.scene, geometry_instance, physics, massless);
                    physics.static_friction = None;
                    physics.dynamic_friction = friction.map(|values| values[0]);
                    physics.torsional_friction = friction.map(|values| values[1]);
                    physics.rolling_friction = friction.map(|values| values[2]);
                    if massless {
                        physics.density_kg_m3 = None;
                        physics.restitution = None;
                    }
                }
            }
            (color, physics)
        };
        let dominant_settings = settings(material);
        for id in counts.into_keys() {
            ctx.check_cancelled()?;
            if settings(id) != dominant_settings {
                ctx.warn_loss(
                    "robotics.mesh_materials",
                    format!(
                        "{} STL shell on link {link:?} combines facets with different color or contact settings and uses its dominant material",
                        role.name(),
                    ),
                )?;
                break;
            }
        }
        Ok(material)
    }
}

#[derive(Clone, Copy)]
enum GeometryRole {
    Visual,
    Collision {
        dominant_material: Option<MaterialId>,
        #[cfg(feature = "format-mjcf")]
        fallback_start: usize,
    },
}

impl GeometryRole {
    fn name(self) -> &'static str {
        match self {
            Self::Visual => "visual",
            Self::Collision { .. } => "collision",
        }
    }

    fn material(self, scene: &Scene, authored: Option<MaterialId>) -> Option<MaterialId> {
        match self {
            Self::Visual => authored,
            Self::Collision {
                dominant_material, ..
            } => authored
                .filter(|&id| has_physics(scene, id))
                .or(dominant_material),
        }
    }
}

fn has_physics(scene: &Scene, id: MaterialId) -> bool {
    scene[id].physics.is_some_and(|physics| !physics.is_empty())
}

fn dominant_physics_material(scene: &Scene, surfaces: &[Surface<'_>]) -> Option<MaterialId> {
    let mut faces = HashMap::<MaterialId, usize>::new();
    for surface in surfaces {
        if let Some(id) = surface
            .primitive
            .material
            .filter(|&id| has_physics(scene, id))
        {
            let count = faces.entry(id).or_default();
            *count = count.saturating_add(surface.primitive.face_count());
        }
    }
    faces
        .into_iter()
        .max_by_key(|&(id, count)| (count, std::cmp::Reverse(id)))
        .map(|(id, _)| id)
}

fn contact_masks(scene: &Scene, instance: &MeshInstance) -> ([i64; 2], bool) {
    let mut metadata = geom_metadata(scene, instance);
    let values = ["mjcf.geom.contype", "mjcf.geom.conaffinity"].map(|key| {
        metadata
            .clone()
            .find_map(|metadata| match metadata.get(key) {
                Some(MetadataValue::Int(value)) => Some(*value),
                _ => None,
            })
    });
    let from_mjcf = values.iter().any(Option::is_some)
        || metadata
            .any(|metadata| matches!(metadata.get("mjcf.geom.group"), Some(MetadataValue::Int(_))));
    let default = i64::from(instance.collision_role.is_collision());
    if default == 0 {
        return ([0, 0], from_mjcf);
    }
    (values.map(|value| value.unwrap_or(default)), from_mjcf)
}
