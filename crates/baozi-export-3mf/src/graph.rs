use std::{io::Write, ops::Range};

use baozi_core::{Mat4, MeshId, MetadataValue, Node, NodeId, Scene};

use baozi_export::{ExportContext, ExportError};

use super::{
    MAX_COUNT, Mesh, ResourceIds, Space, Xml,
    geometry::{SolidTopology, Surface, WeldedVertices},
    xml::checked_attribute,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Model,
    SolidSupport,
    Support,
    Surface,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::SolidSupport => "solidsupport",
            Self::Support => "support",
            Self::Surface => "surface",
        }
    }

    fn solid(self) -> bool {
        matches!(self, Self::Model | Self::SolidSupport)
    }
}

#[derive(Clone, Default)]
struct MeshObjects {
    objects: Vec<(Kind, u32)>,
    open: bool,
}

impl MeshObjects {
    fn get(&self, kind: Kind) -> Option<u32> {
        self.objects
            .iter()
            .find_map(|&(output_kind, object)| (output_kind == kind).then_some(object))
    }
}

#[derive(Clone, Copy)]
struct ObjectAttrs<'a> {
    name: Option<&'a str>,
    kind: Option<Kind>,
    part: Option<&'a str>,
}

struct Placement {
    object: u32,
    transform: Option<Mat4>,
}

struct Object<'a> {
    id: u32,
    attrs: ObjectAttrs<'a>,
    shape: Shape,
}

enum Shape {
    Mesh {
        mesh: MeshId,
        range: Range<usize>,
        welded: Option<WeldedVertices>,
    },
    Components(Vec<Placement>),
}

#[derive(Default)]
pub(super) struct Graph<'a> {
    objects: Vec<Object<'a>>,
    build: Vec<Placement>,
}

impl<'a> Graph<'a> {
    pub(super) fn plan(
        scene: &'a Scene,
        meshes: &[Mesh<'a>],
        space: &Space,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Self, ExportError> {
        let mut graph = Self::default();
        let mut order = scene.roots.clone();
        let mut next = 0;
        while let Some(&node) = order.get(next) {
            ctx.check_cancelled()?;
            order.extend(&scene[node].children);
            next += 1;
        }
        let mut uses = vec![0_usize; scene.meshes.len()];
        for instance in &scene.mesh_instances {
            uses[instance.mesh.index()] += 1;
        }
        let mut placements: Vec<Option<Placement>> = (0..scene.nodes.len()).map(|_| None).collect();
        let mut mesh_objects = vec![MeshObjects::default(); scene.meshes.len()];
        for id in order.into_iter().rev() {
            ctx.check_cancelled()?;
            let node = &scene[id];
            let attrs = node_attrs(id, node, ctx)?;
            let mut components = Vec::new();
            let has_children = node
                .children
                .iter()
                .any(|child| placements[child.index()].is_some());
            let mut direct = None;
            for &instance in &node.mesh_instances {
                ctx.check_cancelled()?;
                let item = &scene[instance];
                if !item.collision_role.is_manufacturable() {
                    continue;
                }
                if !item.metadata.is_empty() {
                    ctx.warn_loss(
                        "3mf.metadata",
                        format!("mesh instance {instance}: 3MF omits instance metadata"),
                    )?;
                }
                if item
                    .morph_weights
                    .as_ref()
                    .is_some_and(|weights| !weights.is_empty())
                {
                    ctx.warn_loss(
                        "3mf.morph_targets",
                        format!("mesh instance {instance}: 3MF omits morph weights"),
                    )?;
                }
                if item.instance_transforms.as_ref().is_some_and(Vec::is_empty) {
                    ctx.warn_loss("3mf.empty_instance", format!("mesh instance {instance}: the empty placement list has no 3MF component"))?;
                    continue;
                }
                let mesh = &meshes[item.mesh.index()];
                if mesh.surfaces.is_empty() {
                    continue;
                }
                let direct_name = !has_children
                    && node.mesh_instances.len() == 1
                    && item.instance_transforms.is_none()
                    && attrs.name == mesh.name;
                let uniquely_numbered = direct_name && uses[item.mesh.index()] == 1;
                let geometry_attrs = ObjectAttrs {
                    name: mesh.name,
                    kind: attrs.kind,
                    part: attrs.part.filter(|_| uniquely_numbered),
                };
                let object = graph.mesh_object(
                    item.mesh,
                    mesh,
                    geometry_attrs,
                    &mut mesh_objects[item.mesh.index()],
                    ids,
                    ctx,
                )?;
                if direct_name && geometry_attrs.part == attrs.part {
                    direct = Some(object);
                } else if let Some(transforms) = &item.instance_transforms {
                    for &local in transforms {
                        ctx.check_cancelled()?;
                        components.push(Placement {
                            object,
                            transform: space.transform(local)?,
                        });
                    }
                } else {
                    components.push(Placement {
                        object,
                        transform: None,
                    });
                }
            }
            for &child in &node.children {
                if let Some(placement) = placements[child.index()].take() {
                    components.push(placement);
                }
            }
            let object = match direct {
                Some(id) => id,
                None if components.is_empty() => {
                    ctx.warn_loss(
                        "3mf.empty_node",
                        format!("node {id}: 3MF omits nodes without mesh components"),
                    )?;
                    continue;
                }
                None => graph.add_object(attrs, Shape::Components(components), ids)?,
            };
            placements[id.index()] = Some(Placement {
                object,
                transform: space.transform(node.transform)?,
            });
        }
        for &root in &scene.roots {
            if let Some(placement) = placements[root.index()].take() {
                graph.build.push(placement);
            }
        }
        for ((mesh_id, _), (mesh, uses)) in scene.meshes_iter().zip(meshes.iter().zip(uses)) {
            ctx.check_cancelled()?;
            if uses == 0 && !mesh.surfaces.is_empty() {
                let attrs = ObjectAttrs {
                    name: mesh.name,
                    kind: None,
                    part: None,
                };
                let object = graph.mesh_object(
                    mesh_id,
                    mesh,
                    attrs,
                    &mut mesh_objects[mesh_id.index()],
                    ids,
                    ctx,
                )?;
                graph.build.push(Placement {
                    object,
                    transform: None,
                });
            }
        }
        if graph.build.len() > MAX_COUNT {
            return Err(ExportError::invalid_data(
                "3MF build item count limit exceeded",
            ));
        }
        Ok(graph)
    }

    fn mesh_object(
        &mut self,
        id: MeshId,
        mesh: &Mesh<'a>,
        mut attrs: ObjectAttrs<'a>,
        cache: &mut MeshObjects,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<u32, ExportError> {
        // A scene without a manufacturing type can contain an arbitrary triangle surface.
        let mut output_kind = attrs.kind.unwrap_or(Kind::Surface);
        if output_kind.solid() && cache.open {
            output_kind = Kind::Surface;
        }
        if let Some(object) = cache.get(output_kind) {
            return Ok(object);
        }
        let count = Surface::check_counts(&mesh.surfaces)?;
        let welded = if output_kind.solid() {
            match Surface::solid_topology(&mesh.surfaces, count, ctx)? {
                SolidTopology::Closed => None,
                SolidTopology::Welded(vertices) => Some(vertices),
                SolidTopology::Open => {
                    ctx.warn_loss("3mf.object_type", format!("mesh {id}: 3MF solids require at least four triangles and paired, oppositely oriented edges, so the mesh is exported as a surface"))?;
                    cache.open = true;
                    output_kind = Kind::Surface;
                    if let Some(object) = cache.get(output_kind) {
                        return Ok(object);
                    }
                    None
                }
            }
        } else {
            None
        };
        if !cache.objects.is_empty() {
            ctx.warn_loss(
                "3mf.mesh_sharing",
                format!("mesh {id}: different manufacturing roles require separate 3MF objects"),
            )?;
        }
        attrs.kind = Some(output_kind);
        let style_runs: Vec<_> = mesh
            .surfaces
            .chunk_by(|a, b| a.default_property().is_some() == b.default_property().is_some())
            .map(<[_]>::len)
            .collect();
        let full_mesh = Shape::Mesh {
            mesh: id,
            range: 0..mesh.surfaces.len(),
            welded,
        };
        let object = match style_runs.as_slice() {
            [_] => self.add_object(attrs, full_mesh, ids)?,
            _ if output_kind.solid() => {
                ctx.warn_loss("3mf.mixed_properties", format!("mesh {id}: Core 3MF requires a default property on a styled solid, so its unstyled triangles inherit the default"))?;
                self.add_object(attrs, full_mesh, ids)?
            }
            _ => {
                // Keep plain triangles outside the scope of any inherited default property.
                let sub_attrs = ObjectAttrs {
                    name: attrs.name,
                    kind: attrs.kind,
                    part: None,
                };
                let mut start = 0;
                let mut components = Vec::with_capacity(style_runs.len());
                for len in style_runs {
                    ctx.check_cancelled()?;
                    let end = start + len;
                    let object = self.add_object(
                        sub_attrs,
                        Shape::Mesh {
                            mesh: id,
                            range: start..end,
                            welded: None,
                        },
                        ids,
                    )?;
                    components.push(Placement {
                        object,
                        transform: None,
                    });
                    start = end;
                }
                self.add_object(attrs, Shape::Components(components), ids)?
            }
        };
        cache.objects.push((output_kind, object));
        Ok(object)
    }

    fn add_object(
        &mut self,
        attrs: ObjectAttrs<'a>,
        shape: Shape,
        ids: &mut ResourceIds,
    ) -> Result<u32, ExportError> {
        if let Shape::Components(components) = &shape
            && components.len() > MAX_COUNT
        {
            return Err(ExportError::invalid_data(
                "3MF component count limit exceeded",
            ));
        }
        let id = ids.take()?;
        self.objects.push(Object { id, attrs, shape });
        Ok(id)
    }

    pub(super) fn write_objects<W: Write>(
        &self,
        meshes: &[Mesh<'_>],
        space: &Space,
        xml: &mut Xml<W>,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        for object in &self.objects {
            ctx.check_cancelled()?;
            let surfaces = match &object.shape {
                Shape::Mesh { mesh, range, .. } => &meshes[mesh.index()].surfaces[range.clone()],
                Shape::Components(_) => &[],
            };
            let id = object.id.to_string();
            let mut attrs = vec![
                ("id", id.as_str()),
                ("type", object.attrs.kind.unwrap_or(Kind::Model).label()),
            ];
            if let Some(name) = object.attrs.name {
                attrs.push(("name", name));
            }
            if let Some(part) = object.attrs.part {
                attrs.push(("partnumber", part));
            }
            let group;
            let index;
            if let Some(default) = surfaces.iter().find_map(Surface::default_property) {
                group = default.group.to_string();
                index = default.indices[0].to_string();
                attrs.extend([("pid", group.as_str()), ("pindex", index.as_str())]);
            }
            xml.start("object", &attrs)?;
            match &object.shape {
                Shape::Mesh { welded, .. } => {
                    Surface::write(surfaces, welded.as_ref(), space, xml, ctx)?
                }
                Shape::Components(components) => {
                    xml.start("components", &[])?;
                    for child in components {
                        ctx.check_cancelled()?;
                        child.write("component", xml)?;
                    }
                    xml.end("components")?;
                }
            }
            xml.end("object")?;
        }
        Ok(())
    }

    pub(super) fn write_build<W: Write>(
        &self,
        xml: &mut Xml<W>,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        xml.start("build", &[])?;
        for item in &self.build {
            ctx.check_cancelled()?;
            item.write("item", xml)?;
        }
        xml.end("build")
    }
}

impl Placement {
    fn write<W: Write>(&self, element: &str, xml: &mut Xml<W>) -> Result<(), ExportError> {
        let id = self.object.to_string();
        if let Some(transform) = self.transform {
            // 3MF uses row vectors. Baozi's columns become the four serialized rows.
            let [[a, b, c, _], [d, e, f, _], [g, h, i, _], [x, y, z, _]] =
                transform.to_cols_array_2d();
            let transform = format!("{a} {b} {c} {d} {e} {f} {g} {h} {i} {x} {y} {z}");
            xml.empty(element, &[("objectid", &id), ("transform", &transform)])
        } else {
            xml.empty(element, &[("objectid", &id)])
        }
    }
}

fn node_attrs<'a>(
    id: NodeId,
    node: &'a Node,
    ctx: &mut ExportContext<'_>,
) -> Result<ObjectAttrs<'a>, ExportError> {
    let mut kind = None;
    let mut part = None;
    let name = checked_attribute(
        node.name.as_deref(),
        ctx,
        "3mf.names",
        format_args!("node {id} name"),
    )?;
    for (key, value) in &node.metadata {
        ctx.check_cancelled()?;
        match (key.as_str(), value) {
            ("3mf:type", MetadataValue::String(value)) => {
                kind = match value.as_str() {
                    "model" => Some(Kind::Model),
                    "solidsupport" => Some(Kind::SolidSupport),
                    "support" => Some(Kind::Support),
                    "surface" => Some(Kind::Surface),
                    _ => {
                        ctx.warn_loss(
                            "3mf.object_type",
                            format!("node {id}: 3MF cannot build an object of type {value:?}"),
                        )?;
                        None
                    }
                };
            }
            ("3mf:partnumber", MetadataValue::String(value)) => {
                part = checked_attribute(
                    Some(value),
                    ctx,
                    "3mf.metadata",
                    format_args!("node {id} part number"),
                )?;
            }
            _ => ctx.warn_loss(
                "3mf.metadata",
                format!("node {id}: 3MF omits metadata key {key:?}"),
            )?,
        }
    }
    Ok(ObjectAttrs { name, kind, part })
}
