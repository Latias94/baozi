//! Run cleanup on the resolver-owned scene before extracting a single closed solid.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{CancellationToken, Scene, TopologyKind};

use crate::budget::{ModelBudget, ModelLedger, overflow};
use crate::compile::{CompileOptions, CompiledModel, compile_recipe};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::external::{
    ExternalAssetRequest, ExternalAssetResolver, ExternalCleanupControl, ExternalCleanupReport,
    ResolvedExternalAsset, ResolvedImageAsset, validate_cleanup_steps,
};
use crate::recipe::{ExternalCleanupStep, NodeDef, Recipe, canonical, compute_build_key};

use super::{charge_map_entry, check::refine_mesh_error, check_recipe_graph, push};

/// Compiles a resolved recipe from a file, including cleanup directly after `external_solid`.
/// Cleanup runs in the source scene's coordinates before closed-solid extraction and fitting.
pub fn compile_recipe_with_conditioned_imports(
    recipe: &Recipe,
    budget: &ModelBudget,
    options: &CompileOptions,
    resolver: &mut dyn ExternalAssetResolver,
    control: CsgControl<'_>,
) -> Result<CompiledModel, ModelError> {
    compile(recipe, budget, options, resolver, control)
        .map_err(|error| refine_mesh_error(recipe, error, budget, control))
}

fn compile(
    recipe: &Recipe,
    budget: &ModelBudget,
    options: &CompileOptions,
    resolver: &mut dyn ExternalAssetResolver,
    control: CsgControl<'_>,
) -> Result<CompiledModel, ModelError> {
    let mut ledger = ModelLedger::new(budget);
    let mut chains = Vec::new();
    for (name, node) in &recipe.defs {
        control.check()?;
        if let NodeDef::ConditionExternal { source, .. } = node
            && let Some(import) = solid_source(recipe, source, &mut ledger, control)?
        {
            push(&mut chains, (name, import), &mut ledger)?;
        }
    }
    if chains.is_empty() {
        return compile_recipe(recipe, budget, options, resolver, control);
    }

    check_recipe_graph(recipe, &mut ledger, control)?;
    let json = recipe.canonical_json_with_ledger(&mut ledger)?;
    let recipe_digest = canonical::sha256_hex(json.as_bytes());
    let mut executable = canonical::finish(canonical::parse_raw_unbilled(
        json.as_bytes(),
        &mut ledger,
        canonical::ZeroSign::Normalize,
        true,
    )?)?;
    ledger.release_memory(json.len());
    drop(json);

    let mut authored_refs = BTreeSet::new();
    for node in recipe.defs.values() {
        if let NodeDef::ExternalPart { logical_ref } | NodeDef::ExternalSolid { logical_ref, .. } =
            node
        {
            charge_map_entry::<&str, ()>(&mut ledger)?;
            authored_refs.insert(logical_ref.as_str());
        }
    }
    let mut sources = BTreeMap::new();
    for (index, (name, import)) in chains.into_iter().enumerate() {
        control.check()?;
        let NodeDef::ExternalSolid {
            logical_ref,
            node_filter,
            material,
        } = import
        else {
            unreachable!("solid_source only returns external_solid definitions");
        };
        // This name lives only in the executable graph and is never sent to the asset store.
        let mut reference = format!("\0conditioned_solid/{index}");
        while authored_refs.contains(reference.as_str()) {
            ledger.charge_work(1)?;
            ledger.charge_memory(1)?;
            reference.push('\0');
        }
        ledger.charge_memory(
            reference.len() * 2
                + node_filter.as_ref().map_or(0, String::len)
                + material.as_ref().map_or(0, String::len),
        )?;
        charge_map_entry::<String, (&str, &str)>(&mut ledger)?;
        *executable
            .defs
            .get_mut(name)
            .expect("canonical recipe retains definitions") = NodeDef::ExternalSolid {
            logical_ref: reference.clone(),
            node_filter: node_filter.clone(),
            material: material.clone(),
        };
        sources.insert(reference, (name.as_str(), logical_ref.as_str()));
    }

    let mut resolver = ConditioningResolver {
        recipe,
        host: resolver,
        sources,
        control,
        events: RefCell::default(),
        reported: BTreeSet::new(),
    };
    let preparation = ledger.usage().memory_bytes;
    let mut remaining = budget.clone();
    remaining.max_memory_bytes -= preparation;
    let mut compiled = compile_recipe(&executable, &remaining, options, &mut resolver, control)?;
    compiled.stats.usage.memory_bytes += preparation;
    compiled.stats.usage.recipe_bytes = ledger.usage().recipe_bytes;
    compiled.recipe_digest = recipe_digest;

    let mut scene_reports = std::mem::take(&mut compiled.cleanup_reports).into_iter();
    compiled.cleanup_reports = resolver
        .events
        .into_inner()
        .into_iter()
        .map(|event| match event {
            CleanupEvent::Scene => scene_reports.next().expect("scene cleanup report"),
            CleanupEvent::Solid(report) => report,
        })
        .collect();
    let adapters = compiled
        .cleanup_reports
        .iter()
        .map(|report| (report.def_name.clone(), report.adapter_tag.clone()))
        .collect();
    compiled.build_key = compute_build_key(&compiled.recipe_digest, &adapters, &compiled.build_key);
    Ok(compiled)
}

fn solid_source<'a>(
    recipe: &'a Recipe,
    mut source: &'a str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<&'a NodeDef>, ModelError> {
    // Leave missing references, cycles and excessive depth to graph validation.
    for _ in 0..ledger.budget().max_depth.min(recipe.defs.len()) {
        control.check()?;
        ledger.charge_work(1)?;
        match recipe.defs.get(source) {
            Some(NodeDef::ConditionExternal { source: next, .. }) => source = next,
            node @ Some(NodeDef::ExternalSolid { .. }) => return Ok(node),
            _ => break,
        }
    }
    Ok(None)
}

enum CleanupEvent {
    Scene,
    Solid(ExternalCleanupReport),
}

struct ConditioningResolver<'a, 'host, 'control> {
    recipe: &'a Recipe,
    host: &'host mut dyn ExternalAssetResolver,
    sources: BTreeMap<String, (&'a str, &'a str)>,
    control: CsgControl<'control>,
    events: RefCell<Vec<CleanupEvent>>,
    reported: BTreeSet<&'a str>,
}

impl ExternalAssetResolver for ConditioningResolver<'_, '_, '_> {
    fn resolve_image(
        &mut self,
        req: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedImageAsset, ModelError> {
        self.host.resolve_image(req, ledger)
    }

    fn resolve(
        &mut self,
        req: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        let Some(&(definition, logical_ref)) = self.sources.get(&req.logical_ref) else {
            return self.host.resolve(req, ledger);
        };
        let fallback = CancellationToken::new();
        let control = ExternalCleanupControl {
            cancellation: self.control.cancel.unwrap_or(&fallback),
            #[cfg(not(target_arch = "wasm32"))]
            deadline: self.control.deadline,
        };
        let mut stages = Vec::new();
        let mut name = definition;
        while let NodeDef::ConditionExternal { source, steps } = &self.recipe.defs[name] {
            control.check()?;
            ledger.charge_work(steps.len())?;
            validate_cleanup_steps(steps).map_err(|error| error.at_definition(name))?;
            push(&mut stages, (name, steps), ledger)?;
            name = source;
        }
        let mut asset = self.host.resolve(
            &ExternalAssetRequest {
                logical_ref: logical_ref.to_owned(),
                declaring_asset: req.declaring_asset.clone(),
            },
            ledger,
        )?;
        for primitive in asset.scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            control.check()?;
            let triangles = match primitive.topology {
                TopologyKind::Triangles
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan => primitive.face_count(),
                _ => 0,
            };
            ledger.charge_geometry(primitive.positions.len(), triangles)?;
            ledger.charge_work(
                primitive
                    .positions
                    .len()
                    .checked_add(primitive.corner_count())
                    .ok_or_else(overflow)?,
            )?;
        }

        for (name, steps) in stages.into_iter().rev() {
            let mut report = self.host.condition_external(
                &mut asset.scene,
                steps,
                name,
                logical_ref,
                ledger,
                &control,
            )?;
            control.check()?;
            if !self.reported.contains(name) {
                charge_map_entry::<&str, ()>(ledger)?;
                self.reported.insert(name);
                for (actual, expected) in [
                    (&mut report.def_name, name),
                    (&mut report.logical_ref, logical_ref),
                ] {
                    if actual != expected {
                        ledger.charge_memory(expected.len())?;
                        *actual = expected.to_owned();
                    }
                }
                push(self.events.get_mut(), CleanupEvent::Solid(report), ledger)?;
            }
        }
        Ok(asset)
    }

    fn condition_external(
        &self,
        scene: &mut Scene,
        steps: &[ExternalCleanupStep],
        def_name: &str,
        logical_ref: &str,
        ledger: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<ExternalCleanupReport, ModelError> {
        let report =
            self.host
                .condition_external(scene, steps, def_name, logical_ref, ledger, control)?;
        push(&mut self.events.borrow_mut(), CleanupEvent::Scene, ledger)?;
        Ok(report)
    }
}
