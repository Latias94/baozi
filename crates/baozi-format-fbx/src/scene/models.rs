use baozi_core::{AuthoredTransform, Node, NodeId, Quat, Scene, Vec3};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::document::Document;
use crate::hierarchy::{InheritanceScale, ModelTransform};
use crate::properties::PropertySet;
use crate::tree::push;
use crate::{animation, copy_string, invalid};

use super::child_node;

pub(crate) struct Model {
    pub(crate) source: i64,
    pub(crate) node: NodeId,
    pub(crate) transform: ModelTransform,
    pub(crate) targets: [NodeId; 3],
    pub(crate) translation_offset: [f64; 3],
    anchor: NodeId,
    animated: bool,
    rotation_animated: bool,
    scale_animated: bool,
}

impl Model {
    pub(crate) fn animate(
        &mut self,
        component: animation::Component,
        scene: &mut Scene,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if !self.animated && self.transform.has_pivot_chain() {
            expand_animated_pivots(self, scene, context)?;
        }
        self.animated = true;
        self.rotation_animated |= component == animation::Component::Rotation;
        self.scale_animated |= component == animation::Component::Scale;
        Ok(())
    }
}

pub(crate) struct Models {
    pub(crate) entries: Vec<Model>,
    by_source: Vec<usize>,
}

impl Models {
    pub(crate) fn get(&self, source: i64) -> Option<&Model> {
        self.index(source).map(|index| &self.entries[index])
    }

    pub(crate) fn get_mut(&mut self, source: i64) -> Option<&mut Model> {
        self.index(source).map(|index| &mut self.entries[index])
    }

    fn index(&self, source: i64) -> Option<usize> {
        let position = self
            .by_source
            .binary_search_by_key(&source, |&i| self.entries[i].source)
            .ok()?;
        Some(self.by_source[position])
    }
}

pub(super) fn read_models(
    doc: &Document<'_, '_>,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Models, ImportError> {
    let count = doc.objects("Model").count();
    ImportLimits::check_count("nodes", count, context.limits().max_nodes)?;
    let mut entries = budget.array(count, "FBX model projections")?;
    let mut by_source = budget.array(count, "FBX model lookup")?;
    scene.nodes = budget.array(count, "FBX scene nodes")?;
    let template = doc
        .template("Model", Some("FbxNode"))
        .or_else(|| doc.template("Model", None));
    for object in doc.objects("Model") {
        context.check_cancelled()?;
        let properties = PropertySet::new(object.element, template);
        let transform = ModelTransform::read(properties, context)?;
        let mut node = Node::new();
        node.name = object
            .name()
            .map(|name| copy_string(name, context))
            .transpose()?;
        node.transform = transform.local();
        properties.capture_user_metadata(&mut node.metadata, budget, context)?;
        let id = NodeId::try_from(scene.nodes.len()).map_err(|_| invalid("node ID exceeds u32"))?;
        scene.nodes.push(node);
        by_source.push(entries.len());
        entries.push(Model {
            source: object.id,
            node: id,
            transform,
            targets: [id; 3],
            translation_offset: [0.0; 3],
            anchor: id,
            animated: false,
            rotation_animated: false,
            scale_animated: false,
        });
    }
    by_source.sort_unstable_by_key(|&i| entries[i].source);
    Ok(Models { entries, by_source })
}

pub(super) fn place_models(
    doc: &Document<'_, '_>,
    models: &Models,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for model in &models.entries {
        context.check_cancelled()?;
        let mut parent = None;
        for link in doc
            .outgoing(model.source)
            .filter(|link| link.property.is_none())
        {
            let candidate = if link.target == 0 {
                None
            } else if let Some(target) = models.get(link.target) {
                Some(target.node)
            } else {
                continue;
            };
            match parent {
                None => parent = Some(candidate),
                Some(existing) if existing == candidate => {}
                Some(_) => context.recover(
                    "fbx.multiple_model_parents",
                    format!("FBX model {} has more than one parent", model.source),
                    None,
                )?,
            }
        }
        if let Some(parent) = parent.flatten() {
            scene[model.anchor].parent = Some(parent);
            push(&mut scene[parent].children, model.anchor, context)?;
        } else {
            push(&mut scene.roots, model.anchor, context)?;
        }
    }
    resolve_inheritance(scene, models, budget, context)
}

fn resolve_inheritance(
    scene: &mut Scene,
    models: &Models,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut stack = budget.array(models.entries.len(), "FBX inheritance traversal")?;
    stack.extend(
        scene
            .roots
            .iter()
            .map(|&node| (node, None::<InheritanceScale>)),
    );
    let mut visited = 0usize;
    while let Some((anchor, inherited)) = stack.pop() {
        context.check_cancelled()?;
        let model = &models.entries[anchor.index()];
        let (local, mut scale, animated_compensation) = model.transform.resolve_inheritance(
            inherited,
            model.rotation_animated,
            model.scale_animated,
            context,
        )?;
        let compensated = local != model.transform.local();
        if animated_compensation || (model.animated && compensated) {
            context.recover(
                "fbx.animated_inheritance",
                format!(
                    "FBX model {} requires dynamic scale inheritance compensation",
                    model.source
                ),
                None,
            )?;
            if model.animated || !compensated {
                // Descendants inherit the authored scale when no compensation is applied.
                scale = model.transform.uncompensated_scale(model.scale_animated);
            }
        }
        if !model.animated && compensated {
            scene[anchor].transform = local;
        }
        visited += 1;
        stack.extend(
            scene[model.node]
                .children
                .iter()
                .map(|&node| (node, Some(scale))),
        );
    }
    if visited != models.entries.len() {
        return Err(invalid("model hierarchy contains a cycle"));
    }
    check_depth(scene, budget, context)
}

fn expand_animated_pivots(
    model: &mut Model,
    scene: &mut Scene,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    fn trs(translation: Vec3, rotation: Quat, scale: Vec3) -> AuthoredTransform {
        AuthoredTransform::Trs {
            translation,
            rotation,
            scale,
        }
    }

    let transform = &model.transform;
    let base = model.anchor;
    let wide = |value: Vec3| value.to_array().map(f64::from);
    let translation = wide(transform.translation);
    let rotation_offset = wide(transform.rotation_offset);
    let rotation_pivot = wide(transform.rotation_pivot);
    let scaling_offset = wide(transform.scaling_offset);
    let scaling_pivot = wide(transform.scaling_pivot);
    let offset = std::array::from_fn(|axis| rotation_offset[axis] + rotation_pivot[axis]);
    let base_translation = Vec3::from_array(std::array::from_fn(|axis| {
        (translation[axis] + offset[axis]) as f32
    }));
    let scaling_translation = Vec3::from_array(std::array::from_fn(|axis| {
        (-rotation_pivot[axis] + scaling_offset[axis] + scaling_pivot[axis]) as f32
    }));
    let base_transform = trs(base_translation, transform.pre_rotation, Vec3::ONE);
    let scale_transform = trs(scaling_translation, Quat::IDENTITY, transform.scale);
    if ![base_transform, scale_transform]
        .into_iter()
        .all(|transform| transform.is_valid() && transform.to_matrix().is_finite())
    {
        return Err(invalid(format_args!(
            "animated pivot transform for model {} exceeds the supported finite range",
            model.source
        )));
    }
    scene[base].transform = base_transform;
    let angles = transform.rotation_degrees.to_array().map(f32::to_radians);
    let rotation = child_node(
        scene,
        base,
        trs(Vec3::ZERO, transform.order.to_quat(angles), Vec3::ONE),
        context,
    )?;
    let post = if transform.post_rotation_inverse == Quat::IDENTITY {
        rotation
    } else {
        child_node(
            scene,
            rotation,
            trs(Vec3::ZERO, transform.post_rotation_inverse, Vec3::ONE),
            context,
        )?
    };
    let scale = child_node(scene, post, scale_transform, context)?;
    let host = if transform.scaling_pivot == Vec3::ZERO {
        scale
    } else {
        child_node(
            scene,
            scale,
            trs(-transform.scaling_pivot, Quat::IDENTITY, Vec3::ONE),
            context,
        )?
    };
    scene[host].name = scene[base].name.take();
    scene[host].metadata = std::mem::take(&mut scene[base].metadata);
    model.node = host;
    model.targets = [base, rotation, scale];
    model.translation_offset = offset;
    Ok(())
}

pub(super) fn check_depth(
    scene: &Scene,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut stack = budget.array(scene.nodes.len(), "FBX hierarchy traversal")?;
    stack.extend(scene.roots.iter().map(|&node| (node, 1)));
    let mut visited = 0usize;
    while let Some((node, depth)) = stack.pop() {
        context.check_cancelled()?;
        visited += 1;
        ImportLimits::check_count("node depth", depth, context.limits().max_depth)?;
        stack.extend(scene[node].children.iter().map(|&child| (child, depth + 1)));
    }
    if visited != scene.nodes.len() {
        return Err(invalid("model hierarchy contains a cycle"));
    }
    Ok(())
}
