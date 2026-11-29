use std::{collections::HashMap, ops::Range};

use baozi_core::{
    AuthoredTransform, CameraId, LightId, LogicalMesh, MeshId, MeshInstanceId, NodeId, Scene, Skin,
    SkinId,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use super::{MorphPlacement, NodePlacement, add_node};
use crate::controllers::{Controller, JointKind, SkinBinding};
use crate::materials::{BoundMaterial, Materials, UvVariants};
use crate::xml::{Document, Element};
use crate::{
    copy_text, discovery::target, extra, fragment, geometry, invalid, push, reserve_map,
    reserve_one, visuals,
};

type Symbols<'a> = Vec<(&'a str, BoundMaterial)>;

struct MeshEntry<'a> {
    mesh: MeshId,
    skin: Option<SkinBinding<'a>>,
    morph: Option<&'a str>,
}

struct State<'a, 'b> {
    doc: &'a Document<'a>,
    nodes: &'b [NodePlacement<'a>],
    materials: &'b Materials<'a>,
    budget: &'b DecodeBudget,
    meshes: HashMap<(&'a str, Symbols<'a>), usize>,
    entries: Vec<MeshEntry<'a>>,
    cameras: HashMap<usize, CameraId>,
    lights: HashMap<usize, LightId>,
    joints: JointLookup<'a>,
    identity_joint: Option<NodeId>,
    skins: HashMap<(usize, Vec<NodeId>), SkinId>,
    uv_variants: UvVariants,
}

pub(super) fn read<'a>(
    doc: &'a Document<'a>,
    nodes: &[NodePlacement<'a>],
    materials: &Materials<'a>,
    has_scene: bool,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Vec<MorphPlacement<'a>>, ImportError> {
    let mut state = State {
        doc,
        nodes,
        materials,
        budget,
        meshes: HashMap::new(),
        entries: Vec::new(),
        cameras: HashMap::new(),
        lights: HashMap::new(),
        joints: JointLookup::default(),
        identity_joint: None,
        skins: HashMap::new(),
        uv_variants: UvVariants::default(),
    };
    let mut morphs = Vec::new();
    if !has_scene {
        for geometry in doc
            .root()
            .children_named("library_geometries")
            .flat_map(|library| library.children_named("geometry"))
        {
            state.add_mesh(geometry, &[], scene, context)?;
        }
    }
    for (index, placement) in nodes.iter().enumerate() {
        for element in placement.source.children() {
            context.check_cancelled()?;
            let kind = match element.name() {
                "instance_geometry" => "geometry",
                "instance_controller" => "controller",
                "instance_camera" => "camera",
                "instance_light" => "light",
                _ => continue,
            };
            let Some(source) = element
                .attr("url")
                .and_then(|uri| target(doc, uri, kind).ok())
            else {
                context.recover(
                    "collada.instance_target",
                    format!("cannot resolve instance of {kind} in this document"),
                    None,
                )?;
                continue;
            };
            let host = placement.host;
            match kind {
                "camera" => state.camera(scene, host, source, context)?,
                "light" => state.light(scene, host, source, context)?,
                _ => {
                    let symbols = symbols(element, &materials.ids, scene, context)?;
                    let mesh_entry = state.mesh(source, symbols, scene, context)?;
                    let projection = &state.entries[mesh_entry];
                    let mesh = projection.mesh;
                    let morph = projection.morph;
                    let skin = state.skin(mesh_entry, index, element, scene, context)?;
                    if MeshInstanceId::try_from(scene.mesh_instances.len()).is_err() {
                        return Err(invalid("mesh instance ID exceeds u32"));
                    }
                    reserve_one(&mut scene.mesh_instances, context)?;
                    reserve_one(&mut scene[host].mesh_instances, context)?;
                    let instance = scene.add_mesh_instance(host, mesh)?;
                    scene[instance].skin = skin;
                    if let Some(id) = morph {
                        push(&mut morphs, MorphPlacement { id, instance }, context)?;
                    }
                }
            }
        }
    }
    Ok(morphs)
}

impl<'a> State<'a, '_> {
    fn mesh(
        &mut self,
        source: Element<'a>,
        symbols: Symbols<'a>,
        scene: &mut Scene,
        context: &mut ImportContext<'_>,
    ) -> Result<usize, ImportError> {
        let id = source
            .attr("id")
            .ok_or_else(|| invalid("instanced element is missing its ID"))?;
        let key = (id, symbols);
        if let Some(&mesh) = self.meshes.get(&key) {
            return Ok(mesh);
        }
        let added = self.add_mesh(source, &key.1, scene, context)?;
        let index = self.entries.len();
        push(&mut self.entries, added, context)?;
        reserve_map(&mut self.meshes, self.budget, "COLLADA mesh variants")?;
        self.meshes.insert(key, index);
        Ok(index)
    }

    fn camera(
        &mut self,
        scene: &mut Scene,
        node: NodeId,
        source: Element<'a>,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let id = if let Some(&id) = self.cameras.get(&source.index()) {
            id
        } else {
            let camera = visuals::camera(source, context)?;
            let id = CameraId::try_from(scene.cameras.len())
                .map_err(|_| invalid("camera ID exceeds u32"))?;
            push(&mut scene.cameras, camera, context)?;
            reserve_map(&mut self.cameras, self.budget, "COLLADA camera IDs")?;
            self.cameras.insert(source.index(), id);
            id
        };
        if !scene[node].cameras.contains(&id) {
            push(&mut scene[node].cameras, id, context)?;
        }
        Ok(())
    }

    fn light(
        &mut self,
        scene: &mut Scene,
        node: NodeId,
        source: Element<'a>,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let id = if let Some(&id) = self.lights.get(&source.index()) {
            id
        } else {
            let light = visuals::light(source, context)?;
            let id = LightId::try_from(scene.lights.len())
                .map_err(|_| invalid("light ID exceeds u32"))?;
            push(&mut scene.lights, light, context)?;
            reserve_map(&mut self.lights, self.budget, "COLLADA light IDs")?;
            self.lights.insert(source.index(), id);
            id
        };
        if !scene[node].lights.contains(&id) {
            push(&mut scene[node].lights, id, context)?;
        }
        Ok(())
    }

    fn skin(
        &mut self,
        mesh_entry: usize,
        owner: usize,
        element: Element<'a>,
        scene: &mut Scene,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<SkinId>, ImportError> {
        let Some(binding) = self.entries[mesh_entry].skin.as_ref() else {
            return Ok(None);
        };
        let nodes = self.nodes;
        let budget = self.budget;
        if self.joints.ids.is_empty() && self.joints.sids.is_empty() {
            self.joints = JointLookup::new(nodes, budget, context)?;
        }
        let mut roots = Vec::new();
        for root in element.children_named("skeleton") {
            let resolved = self.joints.closest_id(fragment(root.text())?, owner, nodes);
            let Some(root) = resolved else {
                context.recover(
                    "collada.skeleton",
                    format!("cannot resolve skeleton {:?}", root.text().trim()),
                    None,
                )?;
                return Ok(None);
            };
            push(&mut roots, root, context)?;
        }
        roots.sort_unstable();
        roots.dedup();
        // Nested skeleton declarations do not change the scope of the outer one.
        let mut bound = 0;
        roots.retain(|&root| {
            if root < bound {
                return false;
            }
            bound = nodes[root].subtree_end;
            true
        });
        let count = binding.joints.len() + usize::from(binding.bind_shape_joint.is_some());
        let mut palette = budget.array(count, "COLLADA skin joints")?;
        for &joint in &binding.joints {
            context.check_cancelled()?;
            let Some(row) = self
                .joints
                .joint(joint, binding.joint_kind, &roots, owner, nodes)
            else {
                context.recover(
                    "collada.skin_joint",
                    format!("cannot resolve skin joint {joint:?} uniquely"),
                    None,
                )?;
                return Ok(None);
            };
            palette.push(nodes[row].host);
        }
        let mut unique = budget.array(count, "COLLADA unique skin joints")?;
        unique.extend_from_slice(&palette);
        unique.sort_unstable();
        if unique.windows(2).any(|pair| pair[0] == pair[1]) {
            context.recover(
                "collada.duplicate_joint",
                "skin references a joint node twice",
                None,
            )?;
            return Ok(None);
        }
        if binding.bind_shape_joint.is_some() {
            let node = match self.identity_joint {
                Some(node) => node,
                None => {
                    let node = add_node(scene, None, AuthoredTransform::IDENTITY, None, context)?;
                    self.identity_joint = Some(node);
                    node
                }
            };
            palette.push(node);
        }
        let key = (mesh_entry, palette);
        if let Some(&skin) = self.skins.get(&key) {
            return Ok(Some(skin));
        }
        let mut joints = budget.array(count, "COLLADA skin palette")?;
        joints.extend_from_slice(&key.1);
        let mut matrices = budget.array(count, "COLLADA inverse bind matrices")?;
        matrices.extend_from_slice(&binding.inverse_bind_matrices);
        matrices.extend(binding.bind_shape_joint);
        let mut skin = Skin::new(joints, matrices);
        if roots.len() == 1 && binding.bind_shape_joint.is_none() {
            skin.skeleton = Some(nodes[roots[0]].host);
        }
        let id = SkinId::try_from(scene.skins.len()).map_err(|_| invalid("skin ID exceeds u32"))?;
        push(&mut scene.skins, skin, context)?;
        reserve_map(&mut self.skins, budget, "COLLADA shared skins")?;
        self.skins.insert(key, id);
        Ok(Some(id))
    }

    fn add_mesh(
        &mut self,
        source: Element<'a>,
        symbols: &[(&'a str, BoundMaterial)],
        scene: &mut Scene,
        context: &mut ImportContext<'_>,
    ) -> Result<MeshEntry<'a>, ImportError> {
        let doc = self.doc;
        let budget = self.budget;
        ImportLimits::check_count(
            "meshes",
            scene.meshes.len().saturating_add(1),
            context.limits().max_meshes,
        )?;
        let controller = (source.name() == "controller")
            .then(|| Controller::read(source, doc, budget, context))
            .transpose()?;
        let geometry = if let Some(controller) = &controller {
            doc.get(controller.geometry_id())
                .ok_or_else(|| invalid("controller geometry is missing"))?
        } else {
            source
        };
        let mut parsed = geometry::read(geometry, doc, budget, context)?;
        let deformation = controller
            .map(|controller| controller.apply(&mut parsed, doc, budget, context))
            .transpose()?;
        let mut parts = budget.array(parsed.parts.len(), "COLLADA primitives")?;
        for part in parsed.parts {
            let mut primitive = part.primitive;
            if let Some(symbol) = part.material
                && let Ok(index) = symbols.binary_search_by_key(&symbol, |binding| binding.0)
            {
                primitive.material = Some(self.uv_variants.resolve(
                    symbols[index].1,
                    &primitive,
                    self.materials,
                    scene,
                    budget,
                    context,
                )?);
            }
            parts.push(primitive);
        }
        let mut logical = LogicalMesh::new(parts);
        logical.name = geometry
            .attr("name")
            .or_else(|| geometry.attr("id"))
            .map(|name| copy_text(name, context))
            .transpose()?;
        extra::capture(geometry, &mut logical.metadata, budget, context)?;
        let (skin, morph) = if let Some(deformation) = deformation {
            logical.morph_targets = deformation.morph_targets;
            logical.default_morph_weights = deformation.default_morph_weights;
            (deformation.skin, deformation.morph_id)
        } else {
            (None, None)
        };
        let mesh =
            MeshId::try_from(scene.meshes.len()).map_err(|_| invalid("mesh ID exceeds u32"))?;
        push(&mut scene.meshes, logical, context)?;
        Ok(MeshEntry { mesh, skin, morph })
    }
}

fn symbols<'a>(
    element: Element<'a>,
    materials: &HashMap<&'a str, baozi_core::MaterialId>,
    scene: &Scene,
    context: &mut ImportContext<'_>,
) -> Result<Symbols<'a>, ImportError> {
    let mut symbols = Vec::new();
    if let Some(common) = element
        .child("bind_material")
        .and_then(|bind| bind.child("technique_common"))
    {
        for instance in common.children_named("instance_material") {
            let symbol = instance
                .attr("symbol")
                .map(str::trim)
                .ok_or_else(|| invalid("instance_material has no symbol"))?;
            let id = fragment(
                instance
                    .attr("target")
                    .ok_or_else(|| invalid("instance_material has no target"))?,
            )?;
            if let Some(&material) = materials.get(id) {
                let bound = BoundMaterial::read(material, instance, scene, context)?;
                push(&mut symbols, (symbol, bound), context)?;
            } else {
                context.recover(
                    "collada.material_binding",
                    format!("cannot resolve material {id:?}"),
                    None,
                )?;
            }
        }
    }
    symbols.sort_unstable_by_key(|&(symbol, _)| symbol);
    if symbols.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(invalid("duplicate material binding symbol"));
    }
    Ok(symbols)
}

#[derive(Default)]
struct JointLookup<'a> {
    ids: HashMap<&'a str, Vec<usize>>,
    sids: HashMap<&'a str, Vec<usize>>,
}

impl<'a> JointLookup<'a> {
    fn new(
        nodes: &[NodePlacement<'a>],
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut lookup = Self::default();
        for (row, node) in nodes.iter().enumerate() {
            context.check_cancelled()?;
            for (key, lookup) in [("id", &mut lookup.ids), ("sid", &mut lookup.sids)] {
                if let Some(name) = node.source.attr(key) {
                    if !lookup.contains_key(name) {
                        reserve_map(lookup, budget, "COLLADA node identifier lookup")?;
                    }
                    push(lookup.entry(name).or_default(), row, context)?;
                }
            }
        }
        Ok(lookup)
    }

    fn closest_id(&self, id: &str, owner: usize, nodes: &[NodePlacement<'a>]) -> Option<usize> {
        let matches = self.ids.get(id)?;
        closest(matches, owner, nodes).unique()
    }

    fn joint(
        &self,
        name: &str,
        kind: JointKind,
        roots: &[usize],
        owner: usize,
        nodes: &[NodePlacement<'a>],
    ) -> Option<usize> {
        if kind == JointKind::IdRef {
            return scoped(self.ids.get(name)?, roots, owner, nodes).unique();
        }
        let mut path = name.split('/');
        let first = path.next()?;
        let sid = self
            .sids
            .get(first)
            .map_or(Match::Missing, |rows| scoped(rows, roots, owner, nodes));
        let mut selected = match sid {
            Match::Missing => scoped(self.ids.get(first)?, roots, owner, nodes).unique()?,
            Match::Unique(selected) => selected,
            Match::Ambiguous => return None,
        };
        for child in path {
            let candidates = self.sids.get(child)?;
            let [row] = matches_in_range(candidates, (selected + 1)..nodes[selected].subtree_end)
            else {
                return None;
            };
            selected = *row;
        }
        Some(selected)
    }
}

enum Match {
    Missing,
    Unique(usize),
    Ambiguous,
}

impl Match {
    fn unique(self) -> Option<usize> {
        if let Self::Unique(node) = self {
            Some(node)
        } else {
            None
        }
    }
}

fn matches_in_range(matches: &[usize], range: Range<usize>) -> &[usize] {
    let start = matches.partition_point(|&node| node < range.start);
    let end = matches.partition_point(|&node| node < range.end);
    &matches[start..end]
}

fn scoped(matches: &[usize], roots: &[usize], owner: usize, nodes: &[NodePlacement<'_>]) -> Match {
    if roots.is_empty() {
        return closest(matches, owner, nodes);
    }
    let mut selected = None;
    for &root in roots {
        match matches_in_range(matches, root..nodes[root].subtree_end) {
            [node] if selected.is_none() => selected = Some(*node),
            [] => {}
            _ => return Match::Ambiguous,
        }
    }
    selected.map_or(Match::Missing, Match::Unique)
}

fn closest(matches: &[usize], owner: usize, nodes: &[NodePlacement<'_>]) -> Match {
    let mut scope = Some(owner);
    while let Some(root) = scope {
        match matches_in_range(matches, root..nodes[root].subtree_end) {
            [node] => return Match::Unique(*node),
            [] => scope = nodes[root].parent,
            _ => return Match::Ambiguous,
        }
    }
    match matches {
        [] => Match::Missing,
        [node] => Match::Unique(*node),
        _ => Match::Ambiguous,
    }
}
