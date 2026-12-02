use std::collections::HashMap;

use baozi_core::{
    AuthoredTransform, Axis, Mat4, MeshInstanceId, Node, NodeId, Scene, SceneSpace, UvOrigin,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits, SourceLocation};

use crate::transform::Transform;
use crate::xml::{Document, Element};
use crate::{animation, copy_text, discovery, extra, invalid, materials, push, reserve_one};

mod attachments;

pub(crate) struct NodePlacement<'a> {
    pub(crate) source: Element<'a>,
    pub(crate) instance: Option<Element<'a>>,
    pub(crate) host: NodeId,
    pub(crate) parent: Option<usize>,
    pub(crate) slots: Vec<TransformSlot<'a>>,
    subtree_end: usize,
}

pub(crate) struct TransformSlot<'a> {
    pub(crate) source: Element<'a>,
    pub(crate) node: NodeId,
    pub(crate) transform: Transform,
}

pub(crate) struct MorphPlacement<'a> {
    pub(crate) id: &'a str,
    pub(crate) instance: MeshInstanceId,
}

pub(crate) fn read(
    doc: &Document<'_>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Scene, ImportError> {
    let mut scene = Scene::new();
    scene.space = scene_space(doc.root())?;
    extra::capture(doc.root(), &mut scene.metadata, budget, context)?;
    let source = discovery::active(doc, context)?;
    scene.name = source
        .and_then(|scene| scene.attr("name").or_else(|| scene.attr("id")))
        .map(|name| copy_text(name, context))
        .transpose()?;
    let animated = animation::animated_nodes(doc, budget, context)?;
    let mut placement = Expansion {
        nodes: Vec::new(),
        active: HashMap::new(),
        scene: &mut scene,
        budget,
        animated: &animated,
    };
    if let Some(source) = source {
        let mut stack = Vec::new();
        for node in source.children_named("node") {
            placement.expand(node, doc, &mut stack, context)?;
        }
    }
    let placements = placement.nodes;
    let materials = materials::read(doc, &mut scene, budget, context)?;
    let morphs = attachments::read(
        doc,
        &placements,
        &materials,
        source.is_some(),
        &mut scene,
        budget,
        context,
    )?;
    materials.capture_extras(&mut scene, budget, context)?;
    animation::read(doc, &placements, &morphs, &mut scene, budget, context)?;
    Ok(scene)
}

fn scene_space(root: Element<'_>) -> Result<SceneSpace, ImportError> {
    let asset = root.child("asset");
    let up = match asset_up_axis(asset) {
        Some(value) => up_axis(value).ok_or_else(|| invalid("unsupported up_axis"))?,
        None => Axis::PosY,
    };
    Ok(SceneSpace {
        up_axis: Some(up),
        front_axis: Some(if up == Axis::PosZ {
            Axis::NegY
        } else {
            Axis::PosZ
        }),
        unit_scale_to_meters: Some(asset_unit(asset)?.unwrap_or(1.0)),
        uv_origin: Some(UvOrigin::BottomLeft),
        ..SceneSpace::GLTF
    })
}

fn asset_up_axis<'a>(asset: Option<Element<'a>>) -> Option<&'a str> {
    asset
        .and_then(|asset| asset.child("up_axis"))
        .map(|axis| axis.text().trim())
}

fn up_axis(value: &str) -> Option<Axis> {
    match value {
        "X_UP" => Some(Axis::PosX),
        "Y_UP" => Some(Axis::PosY),
        "Z_UP" => Some(Axis::PosZ),
        _ => None,
    }
}

fn asset_unit(asset: Option<Element<'_>>) -> Result<Option<f64>, ImportError> {
    asset
        .and_then(|asset| asset.child("unit"))
        .map(|unit| {
            unit.attr("meter")
                .unwrap_or("1")
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value > 0.0)
                .ok_or_else(|| invalid("asset unit meter must be positive and finite"))
        })
        .transpose()
}

fn node_translation_scale(
    source: Element<'_>,
    space: SceneSpace,
    inherited: f64,
    context: &mut ImportContext<'_>,
) -> Result<f64, ImportError> {
    let asset = source.child("asset");
    if let Some(value) = asset_up_axis(asset)
        && up_axis(value) != space.up_axis
    {
        let location = SourceLocation::new(context.source_path().clone());
        context.recover(
            "collada.asset",
            "COLLADA node-local up_axis differs from the scene axis and is unsupported",
            Some(location),
        )?;
    }
    let Some(meters) = asset_unit(asset)? else {
        return Ok(inherited);
    };
    let scale = meters / space.unit_scale_to_meters.unwrap_or(1.0);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(invalid("node asset unit ratio is outside the finite range"));
    }
    Ok(scale)
}

struct Expansion<'a, 'scene> {
    nodes: Vec<NodePlacement<'a>>,
    active: HashMap<usize, ()>,
    scene: &'scene mut Scene,
    budget: &'scene DecodeBudget,
    animated: &'scene std::collections::HashSet<usize>,
}

struct Frame<'a> {
    next: Option<Element<'a>>,
    placement: usize,
    depth: usize,
    translation_scale: f64,
}

impl<'a> Expansion<'a, '_> {
    fn expand(
        &mut self,
        seed: Element<'a>,
        doc: &'a Document<'a>,
        stack: &mut Vec<Frame<'a>>,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let frame = self.enter(seed, None, None, 0, 1.0, context)?;
        push(stack, frame, context)?;
        while let Some(frame) = stack.last_mut() {
            context.check_cancelled()?;
            let Some(child) = frame.next.take() else {
                self.nodes[frame.placement].subtree_end = self.nodes.len();
                self.active
                    .remove(&self.nodes[frame.placement].source.index());
                stack.pop();
                continue;
            };
            frame.next = child.next_sibling();
            let target = match child.name() {
                "node" => child,
                "instance_node" => {
                    match child
                        .attr("url")
                        .and_then(|uri| discovery::target(doc, uri, "node").ok())
                    {
                        Some(node) => node,
                        None => {
                            context.recover(
                                "collada.instance_node",
                                "cannot resolve instance_node to a node in this document",
                                None,
                            )?;
                            continue;
                        }
                    }
                }
                _ => continue,
            };
            let instance = (child.name() == "instance_node").then_some(child);
            let child = self.enter(
                target,
                instance,
                Some(frame.placement),
                frame.depth,
                frame.translation_scale,
                context,
            )?;
            push(stack, child, context)?;
        }
        Ok(())
    }

    fn enter(
        &mut self,
        source: Element<'a>,
        instance: Option<Element<'a>>,
        parent: Option<usize>,
        parent_depth: usize,
        inherited_scale: f64,
        context: &mut ImportContext<'_>,
    ) -> Result<Frame<'a>, ImportError> {
        if self.active.contains_key(&source.index()) {
            return Err(invalid("instance_node cycle"));
        }
        crate::reserve_map(&mut self.active, self.budget, "COLLADA active node path")?;
        self.active.insert(source.index(), ());
        let root = parent.map(|parent| self.nodes[parent].host);
        let animated = self.animated.contains(&source.index());
        let mut depth = parent_depth;
        let mut slots = Vec::new();
        let mut matrix = Mat4::IDENTITY;
        let mut single = None;
        let mut transform_count = 0;
        let mut host = root;
        let translation_scale =
            node_translation_scale(source, self.scene.space, inherited_scale, context)?;
        for entry in source.children() {
            let Some(transform) = Transform::read(entry, translation_scale)? else {
                continue;
            };
            context.check_cancelled()?;
            let authored = transform.authored()?;
            if animated {
                depth += 1;
                ImportLimits::check_count("node depth", depth, context.limits().max_depth)?;
                let node = add_node(self.scene, host, authored, None, context)?;
                push(
                    &mut slots,
                    TransformSlot {
                        source: entry,
                        node,
                        transform,
                    },
                    context,
                )?;
                host = Some(node);
            } else {
                transform_count += 1;
                single = Some(authored);
                matrix = matrix * authored.to_matrix();
            }
        }
        let name = source
            .attr("name")
            .or_else(|| source.attr("id"))
            .or_else(|| source.attr("sid"));
        let host = if animated && !slots.is_empty() {
            let host = slots.last().unwrap().node;
            self.scene[host].name = name.map(|name| copy_text(name, context)).transpose()?;
            host
        } else {
            let authored = match transform_count {
                0 => AuthoredTransform::IDENTITY,
                1 => single.unwrap(),
                _ => AuthoredTransform::Matrix(matrix),
            };
            if !authored.is_valid() {
                return Err(invalid("transform stack exceeds the finite matrix range"));
            }
            depth += 1;
            ImportLimits::check_count("node depth", depth, context.limits().max_depth)?;
            add_node(self.scene, root, authored, name, context)?
        };
        extra::capture(source, &mut self.scene[host].metadata, self.budget, context)?;
        let placement = self.nodes.len();
        push(
            &mut self.nodes,
            NodePlacement {
                source,
                instance,
                host,
                parent,
                slots,
                subtree_end: 0,
            },
            context,
        )?;
        Ok(Frame {
            next: source.first_child(),
            placement,
            depth,
            translation_scale,
        })
    }
}

fn add_node(
    scene: &mut Scene,
    parent: Option<NodeId>,
    transform: AuthoredTransform,
    name: Option<&str>,
    context: &ImportContext<'_>,
) -> Result<NodeId, ImportError> {
    ImportLimits::check_count(
        "nodes",
        scene.nodes.len().saturating_add(1),
        context.limits().max_nodes,
    )?;
    NodeId::try_from(scene.nodes.len()).map_err(|_| invalid("node ID exceeds u32"))?;
    reserve_one(&mut scene.nodes, context)?;
    let mut node = Node::new();
    node.name = name.map(|name| copy_text(name, context)).transpose()?;
    node.transform = transform;
    if let Some(parent) = parent {
        reserve_one(&mut scene[parent].children, context)?;
        Ok(scene.add_child_node(parent, node)?)
    } else {
        reserve_one(&mut scene.roots, context)?;
        Ok(scene.add_root_node(node))
    }
}
