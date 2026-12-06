use std::collections::BTreeMap;

use baozi::model::csg::CsgControl;
use baozi::model::recipe::text::{TextCheckReport, TextCheckStats};
use baozi::model::recipe::{InstanceNode, NodeDef, TemplateBudget};
use baozi::model::{ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe};

pub(super) fn check(
    bytes: &[u8],
    pairs: &[(String, String)],
    budget: &ModelBudget,
    templates: &TemplateBudget,
    control: CsgControl<'_>,
) -> Result<TextCheckReport, ModelError> {
    control.check()?;
    let resolved = Recipe::from_json_with_cli_params(bytes, pairs, budget, templates)?;
    let mut graph = Graph {
        recipe: &resolved.recipe,
        control,
        ledger: ModelLedger::new(budget),
        depths: BTreeMap::new(),
    };
    graph.ledger.charge_recipe_bytes(bytes.len())?;
    for material in graph.recipe.materials.values() {
        control.check()?;
        for binding in [
            &material.base_color_texture,
            &material.metallic_roughness_texture,
            &material.normal_texture,
            &material.emissive_texture,
            &material.occlusion_texture,
        ]
        .into_iter()
        .flatten()
        {
            require(&graph.recipe.textures, "texture", &binding.texture)?;
        }
    }
    for name in graph.recipe.defs.keys() {
        graph.definition(name, 1)?;
    }
    graph.placements(&graph.recipe.roots, 1)?;
    control.check()?;
    Ok(TextCheckReport {
        lowered_digest: Some(resolved.recipe.digest()?),
        stats: TextCheckStats {
            usage: graph.ledger.usage(),
            ..TextCheckStats::default()
        },
        ..TextCheckReport::default()
    })
}

struct Graph<'a> {
    recipe: &'a Recipe,
    control: CsgControl<'a>,
    ledger: ModelLedger,
    // Active definitions have no cached descendant depth yet.
    depths: BTreeMap<&'a str, Option<usize>>,
}

impl<'a> Graph<'a> {
    fn step(&mut self, depth: usize) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        self.ledger.check_depth(depth)
    }

    fn definition(&mut self, name: &'a str, depth: usize) -> Result<usize, ModelError> {
        self.step(depth)?;
        if let Some(cached) = self.depths.get(name) {
            let height = cached.ok_or_else(|| {
                ModelError::new(ModelErrorKind::CycleDetected, "definition cycle").at_node(name)
            })?;
            self.ledger.check_depth(depth + height)?;
            return Ok(height);
        }
        let node = require(&self.recipe.defs, "definition", name)?;
        self.ledger.charge_nodes(1)?;
        self.ledger
            .charge_buffer(12, size_of::<(&str, Option<usize>)>())?;
        self.depths.insert(name, None);
        let height = self.dependencies(node, depth + 1).map_err(|error| {
            if error.node.is_none() {
                error.at_node(name)
            } else {
                error
            }
        })?;
        self.depths.insert(name, Some(height));
        Ok(height)
    }

    fn dependencies(&mut self, node: &'a NodeDef, depth: usize) -> Result<usize, ModelError> {
        let refs = match node {
            NodeDef::Group { children } => return self.placements(children, depth),
            NodeDef::PaintMaterial {
                source, material, ..
            } => {
                require(&self.recipe.materials, "material", material)?;
                [Some(source), None]
            }
            NodeDef::ExternalSolid { material, .. } => {
                if let Some(material) = material {
                    require(&self.recipe.materials, "material", material)?;
                }
                [None; 2]
            }
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Shell { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::TagFaces { source, .. }
            | NodeDef::ArrayLinear { source, .. }
            | NodeDef::ArrayRadial { source, .. }
            | NodeDef::DefineSockets { source, .. }
            | NodeDef::ConditionExternal { source, .. }
            | NodeDef::FitBounds { source, .. }
            | NodeDef::CollisionProxy { source, .. } => [Some(source), None],
            NodeDef::Boolean { left, right, .. }
            | NodeDef::PlaceOnTop {
                target: left,
                child: right,
                ..
            }
            | NodeDef::AttachSocket {
                target: left,
                child: right,
                ..
            } => [Some(left), Some(right)],
            NodeDef::Box { .. }
            | NodeDef::ChamferedBox { .. }
            | NodeDef::Cylinder { .. }
            | NodeDef::Cone { .. }
            | NodeDef::Sphere { .. }
            | NodeDef::Capsule { .. }
            | NodeDef::Torus { .. }
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. }
            | NodeDef::Sweep { .. }
            | NodeDef::Loft { .. }
            | NodeDef::ExternalPart { .. } => [None; 2],
        };
        let mut height = 0;
        for name in refs.into_iter().flatten() {
            height = height.max(self.definition(name, depth)? + 1);
        }
        Ok(height)
    }

    fn placements(&mut self, nodes: &'a [InstanceNode], depth: usize) -> Result<usize, ModelError> {
        let mut height = 0;
        for node in nodes {
            self.step(depth)?;
            self.ledger.charge_instances(1)?;
            if let Some(material) = &node.material {
                require(&self.recipe.materials, "material", material)?;
            }
            if let Some(skin) = &node.skin {
                require(&self.recipe.skeletons, "skeleton", &skin.skeleton)?;
            }
            height = height.max(self.definition(&node.source, depth)? + 1);
            if !node.children.is_empty() {
                height = height.max(self.placements(&node.children, depth + 1)? + 1);
            }
        }
        Ok(height)
    }
}

fn require<'a, T>(
    entries: &'a BTreeMap<String, T>,
    kind: &str,
    name: &str,
) -> Result<&'a T, ModelError> {
    entries.get(name).ok_or_else(|| {
        ModelError::new(
            ModelErrorKind::UnknownReference,
            format!("unknown {kind} {name:?}"),
        )
    })
}
