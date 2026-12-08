use super::{BTreeSet, CsgControl, ModelLedger, PlacementPath, charge_map_entry};
use crate::csg::BooleanOp;
use crate::recipe::text::{PathSegment, TextError, TextSourceMap};
use crate::recipe::{CollisionProxyKind, DecalMode, FaceFeatureOp, InstanceNode, NodeDef, Recipe};
use crate::rig::invalid;

pub(in crate::recipe::text::check) fn validate_placements(
    recipe: &Recipe,
    map: Option<&TextSourceMap>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), TextError> {
    if recipe.skeletons.is_empty() {
        return Ok(());
    }
    let before = ledger.usage().memory_bytes;
    let mut check = VisualDecals {
        recipe,
        map,
        ledger,
        control,
        visited: BTreeSet::new(),
    };
    check.placements(
        &recipe.roots,
        Context {
            group: None,
            path: None,
            skinned: false,
            projected: false,
            depth: 1,
        },
    )?;
    drop(check);
    ledger.release_memory(ledger.usage().memory_bytes - before);
    Ok(())
}

struct VisualDecals<'recipe, 'ledger, 'control> {
    recipe: &'recipe Recipe,
    map: Option<&'recipe TextSourceMap>,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
    visited: BTreeSet<(&'recipe str, bool, bool)>,
}

#[derive(Clone, Copy)]
struct Context<'path, 'recipe> {
    group: Option<&'recipe str>,
    path: Option<&'path PlacementPath<'path, 'recipe>>,
    skinned: bool,
    projected: bool,
    depth: usize,
}

impl<'recipe> VisualDecals<'recipe, '_, '_> {
    fn step(&mut self, depth: usize) -> Result<(), TextError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        self.ledger.charge_work(1)?;
        Ok(())
    }

    fn placements(
        &mut self,
        placements: &'recipe [InstanceNode],
        context: Context<'_, 'recipe>,
    ) -> Result<(), TextError> {
        for (index, instance) in placements.iter().enumerate() {
            self.step(context.depth)?;
            let path = PlacementPath {
                instance,
                index,
                parent: context.path,
            };
            let child = Context {
                path: Some(&path),
                skinned: instance.skin.is_some()
                    || context.skinned && (!instance.needs_link() || instance.site),
                ..context
            };
            // The collision field is evaluated in a separate geometry role.
            if let Some(source) = instance.source.as_deref() {
                self.definition(source, child)?;
            }
            self.placements(
                &instance.children,
                Context {
                    depth: child.depth + 1,
                    ..child
                },
            )?;
        }
        Ok(())
    }

    fn definition(
        &mut self,
        name: &'recipe str,
        context: Context<'_, 'recipe>,
    ) -> Result<(), TextError> {
        self.step(context.depth)?;
        let Some(node) = self.recipe.defs.get(name) else {
            return Ok(());
        };
        let key = (name, context.skinned, context.projected);
        if self.visited.contains(&key) {
            return Ok(());
        }
        charge_map_entry::<(&str, bool, bool), ()>(self.ledger)?;
        self.visited.insert(key);
        let nested = Context {
            depth: context.depth + 1,
            ..context
        };
        match node {
            NodeDef::Group { children } => self.placements(
                children,
                Context {
                    group: Some(name),
                    path: None,
                    ..nested
                },
            ),
            NodeDef::ArrayLinear { count, source, .. }
            | NodeDef::ArrayRadial { count, source, .. } => {
                if *count > 0 {
                    self.definition(source, nested)?;
                }
                Ok(())
            }
            NodeDef::AttachSocket { target, child, .. }
            | NodeDef::PlaceOnTop { target, child, .. } => {
                self.definition(target, nested)?;
                self.definition(child, nested)
            }
            NodeDef::Boolean {
                op: BooleanOp::Difference | BooleanOp::Intersection,
                left,
                ..
            } if self.is_group(left, nested.depth)? => self.definition(left, nested),
            NodeDef::ProjectDecal { source, mode, .. } => self.definition(
                source,
                Context {
                    projected: context.projected || *mode == DecalMode::MeshCard,
                    ..nested
                },
            ),
            NodeDef::ExternalPart { .. } => Ok(()),
            _ => {
                if let Some(source) = preserving_source(node) {
                    return self.definition(source, nested);
                }
                // Fresh geometry, including collision proxies, discards the source's cards.
                if context.skinned && context.projected {
                    return Err(self.placement_error(context));
                }
                Ok(())
            }
        }
    }

    fn is_group(&mut self, mut name: &'recipe str, mut depth: usize) -> Result<bool, TextError> {
        loop {
            self.step(depth)?;
            name = match self.recipe.defs.get(name) {
                Some(
                    NodeDef::Group { .. }
                    | NodeDef::ArrayLinear { .. }
                    | NodeDef::ArrayRadial { .. }
                    | NodeDef::AttachSocket { .. }
                    | NodeDef::PlaceOnTop { .. }
                    | NodeDef::CollisionProxy {
                        kind: CollisionProxyKind::ConvexDecomposition { .. },
                        ..
                    },
                ) => return Ok(true),
                Some(NodeDef::Boolean {
                    op: BooleanOp::Difference | BooleanOp::Intersection,
                    left,
                    ..
                }) => left,
                Some(NodeDef::ProjectDecal { source, .. }) => source,
                Some(node) => match preserving_source(node) {
                    Some(source) => source,
                    None => return Ok(false),
                },
                None => return Ok(false),
            };
            depth += 1;
        }
    }

    fn placement_error(&mut self, context: Context<'_, 'recipe>) -> TextError {
        let placement = context
            .path
            .expect("visual definition is reached from a placement");
        let error = placement.attribute(
            context.group,
            invalid("mesh_card decals require an unskinned placement. Use `mode: texture_bake` to bake the decal into the skinned mesh's texture."),
            self.ledger,
        );
        let Some(map) = self.map else {
            return error.into();
        };
        let mut path = map.error_path(&error).unwrap_or_default();
        if !path.is_empty() && placement.instance.skin.is_some() {
            path.push(PathSegment::Key("skin".into()));
        }
        map.located_error(error, path, None, false)
            .with_code("bzi.skinned_mesh_card")
    }
}

fn preserving_source(node: &NodeDef) -> Option<&str> {
    match node {
        NodeDef::Transform { source, .. }
        | NodeDef::Mirror { source, .. }
        | NodeDef::Align { source, .. }
        | NodeDef::FitBounds { source, .. }
        | NodeDef::ConditionExternal { source, .. }
        | NodeDef::PaintMaterial { source, .. }
        | NodeDef::TagFaces { source, .. }
        | NodeDef::AsOrigin { source, .. }
        | NodeDef::AutoUv { source, .. }
        | NodeDef::BakeSurfaceMaps { source, .. }
        | NodeDef::DefineSockets { source, .. }
        | NodeDef::FaceFeature {
            source,
            operation: FaceFeatureOp::DefineSockets { .. },
            ..
        } => Some(source),
        _ => None,
    }
}
