use std::collections::BTreeMap;

use super::{BTreeSet, CsgControl, InstanceNode, ModelError, ModelErrorKind, ModelLedger, NodeDef};
use crate::csg::BooleanOp;
use crate::error::PLACEMENT_NAME_HINT;
use crate::recipe::text::span::placement_indices;
use crate::recipe::text::{PathSegment, TextError, TextSourceMap, charge_map_entry, push};
use crate::recipe::{FaceFeatureOp, Recipe};

enum Reachable<'a, 'recipe> {
    Node {
        node: &'recipe InstanceNode,
        group: Option<&'a str>,
        indices: &'a [usize],
    },
    PairName {
        def_name: &'recipe str,
        field: &'static str,
        name: &'recipe str,
    },
}

pub(in crate::recipe::text) fn validate_placement_symbols(
    recipe: &Recipe,
    map: &TextSourceMap,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), TextError> {
    let before = ledger.usage().memory_bytes;
    let mut nodes = BTreeSet::new();
    let mut joints = BTreeSet::new();
    visit_reachable(recipe, ledger, control, &mut |event, ledger| match event {
        Reachable::Node {
            node,
            group,
            indices,
        } => {
            for (name, names, field) in [
                (node.name.as_deref(), &mut nodes, &["name"][..]),
                (
                    node.joint.as_ref().map(|joint| joint.name.as_str()),
                    &mut joints,
                    &["joint", "name"][..],
                ),
            ] {
                if let Some(name) = name {
                    register_name(names, name, ledger, || {
                        let kind = if field.len() == 1 { "node" } else { "joint" };
                        let error = placement_error(
                            map,
                            group,
                            indices,
                            field,
                            None,
                            duplicate(kind, name),
                        );
                        if kind == "node" {
                            error.with_hint(PLACEMENT_NAME_HINT)
                        } else {
                            error
                        }
                    })?;
                }
            }
            Ok(())
        }
        Reachable::PairName {
            def_name,
            field,
            name,
        } => register_name(&mut nodes, name, ledger, || {
            let path = ["defs", def_name, field]
                .into_iter()
                .map(|key| PathSegment::Key(key.into()))
                .collect();
            located_symbol_error(map, duplicate("node", name), path).with_hint(PLACEMENT_NAME_HINT)
        }),
    })?;
    visit_reachable(recipe, ledger, control, &mut |event, ledger| {
        let Reachable::Node {
            node,
            group,
            indices,
        } = event
        else {
            return Ok(());
        };
        if let Some(mimic) = node.joint.as_ref().and_then(|joint| joint.mimic.as_ref())
            && !joints.contains(mimic.joint.as_str())
        {
            return Err(placement_error(
                map,
                group,
                indices,
                &["joint", "mimic", "joint"],
                None,
                ModelError::new(
                    ModelErrorKind::UnknownReference,
                    format!("mimic.joint references unknown joint {:?}", mimic.joint),
                ),
            ));
        }
        if let Some(body) = &node.rigid_body {
            ledger.charge_work(body.disable_collision_with.len())?;
            for (index, name) in body.disable_collision_with.iter().enumerate() {
                control.check()?;
                if !nodes.contains(name.as_str()) {
                    return Err(placement_error(
                        map,
                        group,
                        indices,
                        &["rigid_body", "disable_collision_with"],
                        Some(index),
                        ModelError::new(
                            ModelErrorKind::UnknownReference,
                            format!("disable_collision_with references unknown node {name:?}"),
                        ),
                    ));
                }
            }
        }
        Ok(())
    })?;
    drop((nodes, joints));
    ledger.release_memory(ledger.usage().memory_bytes - before);
    super::decals::validate_placements(recipe, Some(map), ledger, control)
}

struct ReachableWalker<'recipe, 'ledger, 'control, F> {
    recipe: &'recipe Recipe,
    visited: BTreeMap<&'recipe str, u8>,
    active: BTreeSet<&'recipe str>,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
    visit: F,
}

fn visit_reachable<'recipe>(
    recipe: &'recipe Recipe,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    visit: &mut impl FnMut(Reachable<'_, 'recipe>, &mut ModelLedger) -> Result<(), TextError>,
) -> Result<(), TextError> {
    let mut indices = Vec::new();
    let mut walker = ReachableWalker {
        recipe,
        visited: BTreeMap::new(),
        active: BTreeSet::new(),
        ledger,
        control,
        visit,
    };
    walker.walk(&recipe.roots, None, &mut indices, 1)?;
    walker
        .ledger
        .release_memory(indices.capacity() * size_of::<usize>());
    Ok(())
}

impl<'recipe, F> ReachableWalker<'recipe, '_, '_, F>
where
    F: FnMut(Reachable<'_, 'recipe>, &mut ModelLedger) -> Result<(), TextError>,
{
    fn walk(
        &mut self,
        nodes: &'recipe [InstanceNode],
        group: Option<&str>,
        indices: &mut Vec<usize>,
        depth: usize,
    ) -> Result<(), TextError> {
        for (index, node) in nodes.iter().enumerate() {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            push(indices, index, self.ledger)?;
            (self.visit)(
                Reachable::Node {
                    node,
                    group,
                    indices,
                },
                self.ledger,
            )?;
            if let Some(source) = node.source.as_deref() {
                self.visit_def(source, depth + 1)?;
            }
            self.walk(&node.children, group, indices, depth + 1)?;
            indices.pop();
        }
        Ok(())
    }

    fn visit_def(&mut self, name: &'recipe str, depth: usize) -> Result<(), TextError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        if depth > self.ledger.budget().max_depth || !self.active.insert(name) {
            return Ok(());
        }
        let Some((def_name, def)) = self.recipe.defs.get_key_value(name) else {
            self.active.remove(name);
            return Ok(());
        };
        let count = self.visited.get(def_name.as_str()).copied().unwrap_or(0);
        if count >= 2 {
            self.active.remove(name);
            return Ok(());
        }
        if count == 0 {
            charge_map_entry::<&str, u8>(self.ledger)?;
        }
        self.visited.insert(def_name.as_str(), count + 1);
        let result = match def {
            NodeDef::Group { children } => {
                let mut nested = Vec::new();
                let res = self.walk(children, Some(def_name), &mut nested, depth + 1);
                self.ledger
                    .release_memory(nested.capacity() * size_of::<usize>());
                res
            }
            NodeDef::PlaceOnTop {
                target,
                child,
                target_name,
                child_name,
                ..
            }
            | NodeDef::AttachSocket {
                target,
                child,
                target_name,
                child_name,
                ..
            } => {
                if let Some(name) = target_name.as_deref() {
                    (self.visit)(
                        Reachable::PairName {
                            def_name,
                            field: "target_name",
                            name,
                        },
                        self.ledger,
                    )?;
                }
                self.visit_def(target, depth + 1)?;
                if let Some(name) = child_name.as_deref() {
                    (self.visit)(
                        Reachable::PairName {
                            def_name,
                            field: "child_name",
                            name,
                        },
                        self.ledger,
                    )?;
                }
                self.visit_def(child, depth + 1)
            }
            NodeDef::ArrayLinear { source, count, .. }
            | NodeDef::ArrayRadial { source, count, .. } => {
                for _ in 0..(*count).min(2) {
                    self.visit_def(source, depth + 1)?;
                }
                Ok(())
            }
            NodeDef::Boolean {
                op: BooleanOp::Difference | BooleanOp::Intersection,
                left,
                ..
            } => self.visit_def(left, depth + 1),
            NodeDef::Transform { source, .. }
            | NodeDef::Align { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::PaintMaterial { source, .. }
            | NodeDef::TagFaces { source, .. }
            | NodeDef::AsOrigin { source, .. }
            | NodeDef::DefineSockets { source, .. }
            | NodeDef::FaceFeature {
                source,
                operation: FaceFeatureOp::DefineSockets { .. },
                ..
            }
            | NodeDef::ProjectDecal { source, .. }
            | NodeDef::FitBounds { source, .. } => self.visit_def(source, depth + 1),
            _ => Ok(()),
        };
        self.active.remove(name);
        result
    }
}

fn register_name<'a>(
    names: &mut BTreeSet<&'a str>,
    name: &'a str,
    ledger: &mut ModelLedger,
    on_duplicate: impl FnOnce() -> TextError,
) -> Result<(), TextError> {
    if names.contains(name) {
        return Err(on_duplicate());
    }
    charge_map_entry::<&str, ()>(ledger)?;
    names.insert(name);
    Ok(())
}

fn duplicate(kind: &str, name: &str) -> ModelError {
    ModelError::new(
        ModelErrorKind::DuplicateName,
        format!("duplicate {kind} name {name:?} after expansion"),
    )
}

fn placement_error(
    map: &TextSourceMap,
    group: Option<&str>,
    indices: &[usize],
    field: &[&str],
    element: Option<usize>,
    error: ModelError,
) -> TextError {
    let mut path = placement_indices(group, indices);
    path.extend(field.iter().map(|key| PathSegment::Key((*key).into())));
    path.extend(element.map(PathSegment::Index));
    located_symbol_error(map, error, path)
}

fn located_symbol_error(
    map: &TextSourceMap,
    error: ModelError,
    path: Vec<PathSegment>,
) -> TextError {
    let code = if error.kind == ModelErrorKind::DuplicateName {
        "bzi.duplicate_name"
    } else {
        "bzi.unknown_reference"
    };
    map.located_error(error, path, None, false).with_code(code)
}
