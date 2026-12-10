use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use baozi_import::Diagnostic;
use baozi_model::csg::CsgControl;
use baozi_model::material::MaterialDef;
use baozi_model::recipe::text::{ParsedBziRecipe, TextError};
use baozi_model::recipe::{
    AnimationTrackDef, InstanceNode, MotionDef, NodeDef, ParamValue, TemplateBudget, TransformDef,
};
use baozi_model::rig::SkeletonDef;
use baozi_model::texture::TextureDef;
use baozi_model::{ModelError, ModelLedger, Recipe};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, value::RawValue};
use sha2::{Digest, Sha256};

use crate::revision::{
    BziBudget, deserialize_override, deserialize_overrides, digest_recipe_json, invalid_model,
};
use crate::session::RecipeErrorFormatter;
use crate::{
    AssetLockManifest, CompileProfile, ImportPolicyRecord, RecipeRevision, SessionBudget,
    SessionError, SessionErrorKind,
};

mod asset_changes;
pub(crate) mod patch;
mod recipe_source;
mod references;
mod slots;
#[cfg(test)]
pub(crate) mod tests;

pub use patch::apply_patch_def_field;
pub(crate) use recipe_source::{BziModules, WorkspaceSource, decode_bzi_source};
use slots::MaterialSlots;

/// Selects a root in the ordered list before the operation runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum RootTarget {
    /// Replace or remove the root at this zero-based index.
    Index(usize),
    /// Replace or remove the uniquely named root.
    Name(String),
    /// Add a new root at the end of the list.
    Append,
}

// Decode the tag independently so the payload can be deserialized from the original
// JSON stream. An internally tagged derive buffers fields and loses RawValue lexemes.
macro_rules! operations {
    ($($(#[$op_doc:meta])* $variant:ident {
        $($(#[$field_attr:meta])* $field:ident: $ty:ty),* $(,)?
    }),* $(,)?) => {
        /// One operation in an ordered recipe edit batch.
        #[derive(Debug, Clone, Serialize)]
        #[serde(tag = "op", rename_all = "snake_case")]
        #[non_exhaustive]
        pub enum EditOp {
            $($(#[$op_doc])* $variant { $($(#[$field_attr])* $field: $ty),* }),*
        }

        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Tag { $($variant),* }

        impl<'de> Deserialize<'de> for EditOp {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                #[derive(Deserialize)]
                struct Header { op: Tag }

                let raw = Box::<RawValue>::deserialize(deserializer)?;
                if !raw.get().starts_with('{') {
                    return Err(serde::de::Error::custom("an edit operation must be an object"));
                }
                let header: Header = serde_json::from_str(raw.get()).map_err(serde::de::Error::custom)?;
                match header.op {
                    $(Tag::$variant => {
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields)]
                        struct Payload {
                            #[serde(rename = "op")]
                            _op: Tag,
                            $($(#[$field_attr])* $field: $ty),*
                        }
                        let payload: Payload = serde_json::from_str(raw.get()).map_err(serde::de::Error::custom)?;
                        Ok(Self::$variant { $($field: payload.$field),* })
                    }),*
                }
            }
        }
    }
}

operations! {
    /// Replace the recipe and install its template, if present.
    ReplaceRecipe {
        /// Original recipe JSON object or a JSON string carrying BZI 1 source.
        recipe: Box<RawValue>,
        /// Explicit overrides. BZI also accepts non-negative integers for `uint` declarations.
        #[serde(default, deserialize_with = "deserialize_overrides")]
        params: BTreeMap<String, ParamValue>,
        /// Re-ingest the final recipe's external assets.
        #[serde(default)]
        refresh_assets: bool,
    },
    /// Write the entry or a local module through an authorized native host.
    WriteModule {
        /// Relative `.bzi` path inside the entry directory.
        path: String,
        /// Complete replacement BZI source.
        content: String,
    },
    /// Re-resolve the attached template with one changed parameter.
    SetParam {
        /// Declared parameter name.
        name: String,
        /// New parameter value. BZI also accepts non-negative integers for `uint` declarations.
        #[serde(deserialize_with = "deserialize_override")]
        value: ParamValue,
    },
    /// Replace the revision's compile options.
    SetCompileProfile {
        /// New compile options.
        profile: CompileProfile,
    },
    /// Change the recipe's display name.
    SetName {
        /// New name, or explicit `null` to clear it.
        #[serde(deserialize_with = "required_nullable")]
        name: Option<String>,
    },
    /// Insert or replace a named definition.
    UpsertDef {
        /// Definition name.
        name: String,
        /// New definition.
        def: NodeDef,
    },
    /// Remove a named definition.
    RemoveDef {
        /// Existing definition name.
        name: String,
    },
    /// Rename a definition without changing names in other namespaces.
    RenameDef {
        /// Existing definition name.
        from: String,
        /// Unused destination name.
        to: String,
        /// Rewrite typed references to this definition.
        #[serde(default)]
        rewrite_refs: bool,
    },
    /// Replace a value at a field path inside one definition.
    PatchDefField {
        /// Definition name, passed separately from the path.
        name: String,
        /// RFC 6901 JSON Pointer or dot-separated path inside the definition.
        path: String,
        /// Typed JSON at the field's canonical units.
        value: Value,
    },
    /// Replace an existing root or append a new one.
    UpsertRoot {
        /// Existing root selector or explicit append.
        target: RootTarget,
        /// New root placement.
        root: InstanceNode,
    },
    /// Remove an existing root.
    RemoveRoot {
        /// Existing root selector.
        #[serde(deserialize_with = "existing_root_target")]
        target: RootTarget,
    },
    /// Replace the local transform on a uniquely named authored placement.
    SetPlacementTransform {
        /// Authored placement name in the roots or any group definition.
        name: String,
        /// New local transform.
        transform: TransformDef,
    },
    /// Change the material override on a uniquely named authored placement.
    SetPlacementMaterial {
        /// Authored placement name in the roots or any group definition.
        name: String,
        /// Material name, or explicit `null` to clear the override.
        #[serde(deserialize_with = "required_nullable")]
        material: Option<String>,
    },
    /// Insert or replace a named material.
    UpsertMaterial {
        /// Material name.
        name: String,
        /// New material definition.
        material: MaterialDef,
    },
    /// Remove a named material.
    RemoveMaterial {
        /// Existing material name.
        name: String,
    },
    /// Insert or replace a named procedural texture.
    UpsertTexture {
        /// Texture name.
        name: String,
        /// New texture definition.
        texture: TextureDef,
    },
    /// Remove a named procedural texture.
    RemoveTexture {
        /// Existing texture name.
        name: String,
    },
    /// Insert or replace a named skeleton.
    UpsertSkeleton {
        /// Skeleton name.
        name: String,
        /// New skeleton definition.
        skeleton: SkeletonDef,
    },
    /// Remove a named skeleton.
    RemoveSkeleton {
        /// Existing skeleton name.
        name: String,
    },
    /// Replace an animation track or append one to the ordered list.
    UpsertAnimation {
        /// Existing zero-based track index, or absent or `null` to append.
        index: Option<usize>,
        /// New animation track.
        animation: AnimationTrackDef,
    },
    /// Remove an animation track.
    RemoveAnimation {
        /// Existing zero-based track index.
        index: usize,
    },
    /// Replace a procedural motion or append one to the ordered list.
    UpsertMotion {
        /// Existing zero-based motion index, or absent or `null` to append.
        index: Option<usize>,
        /// New procedural motion.
        motion: MotionDef,
    },
    /// Remove a procedural motion.
    RemoveMotion {
        /// Existing zero-based motion index.
        index: usize,
    },
}

fn required_nullable<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

fn existing_root_target<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<RootTarget, D::Error> {
    let target = RootTarget::deserialize(deserializer)?;
    if matches!(target, RootTarget::Append) {
        return Err(serde::de::Error::custom(
            "append is valid only when upserting a root",
        ));
    }
    Ok(target)
}

impl EditOp {
    pub(crate) fn has_bzi_payload(&self) -> bool {
        matches!(self, Self::ReplaceRecipe { recipe, .. } if recipe.get().trim_ascii_start().starts_with('"'))
    }

    pub(crate) fn intent(&self, hash: &mut Sha256) {
        fn param(hash: &mut Sha256, value: &ParamValue) {
            let tag: u8 = match value {
                ParamValue::Int(_) => 0,
                ParamValue::Uint(_) => 1,
                ParamValue::Float(_) => 2,
                ParamValue::Bool(_) => 3,
                ParamValue::String(_) => 4,
                _ => u8::MAX,
            };
            hash.update([tag]);
            if let ParamValue::Float(value) = value {
                hash.update(value.to_bits().to_le_bytes());
            }
        }

        match self {
            Self::ReplaceRecipe { params, .. } => {
                // The streaming JSON frame supplies the raw recipe bytes and keys in this order.
                for value in params.values() {
                    param(hash, value);
                }
            }
            Self::SetParam { value, .. } => param(hash, value),
            Self::SetCompileProfile { profile } => {
                hash.update(profile.smooth_angle_deg.to_bits().to_le_bytes());
                if profile.normal_weighting == baozi_model::NormalWeighting::FaceWeighted {
                    hash.update(b";normal_weighting=face_weighted");
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug)]
pub(crate) struct EditCandidate {
    pub(crate) recipe: Recipe,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) refresh_assets: bool,
    pub(crate) compile_profile: CompileProfile,
    template_source_json: Option<String>,
    pub(crate) template_bzi_source: Option<String>,
    pub(crate) bzi_modules: Option<BziModules>,
    template_detach_reason: Option<String>,
    pub(crate) bzi_expansion: Option<ParsedBziRecipe>,
    bzi_activated_refs: BTreeSet<String>,
    param_overrides: BTreeMap<String, ParamValue>,
    resolved_params: BTreeMap<String, ParamValue>,
    recipe_canonical_json: String,
}

impl EditCandidate {
    pub(crate) fn finish(
        self,
        asset_lock: AssetLockManifest,
        import_policy: ImportPolicyRecord,
    ) -> Result<RecipeRevision, SessionError> {
        Ok(RecipeRevision {
            recipe_digest: digest_recipe_json(&self.recipe_canonical_json),
            recipe_canonical_json: self.recipe_canonical_json,
            template_source_json: self.template_source_json,
            template_bzi_source: self.template_bzi_source,
            bzi_modules: self.bzi_modules,
            template_detach_reason: self.template_detach_reason,
            param_overrides: self.param_overrides,
            resolved_params: self.resolved_params,
            asset_lock,
            import_policy,
            model_kernel_version: baozi_model::CRATE_VERSION.to_owned(),
            csg_enabled: baozi_model::has_csg_backend(),
            compile_profile: self.compile_profile,
        })
    }

    fn resolve_json(
        &mut self,
        source: Cow<'_, str>,
        overrides: &BTreeMap<String, ParamValue>,
        templates: &TemplateBudget,
        bzi_budget: &mut BziBudget,
    ) -> Result<(), SessionError> {
        let resolved = bzi_budget.resolve_json(&source, overrides, templates)?;
        self.recipe = resolved.recipe;
        self.template_source_json = resolved.had_template_markers.then(|| source.into_owned());
        self.template_bzi_source = None;
        self.bzi_modules = None;
        self.template_detach_reason = None;
        self.bzi_expansion = None;
        self.param_overrides.clone_from(overrides);
        self.resolved_params = resolved.resolved_params;
        Ok(())
    }

    fn detach_template(&mut self) {
        const CODE: &str = "session.template_detached";
        let json = self.template_source_json.take();
        let bzi = self.template_bzi_source.take();
        self.bzi_modules = None;
        self.bzi_expansion = None;
        if json.is_some() || bzi.is_some() {
            self.template_detach_reason = Some("structural_edit".into());
            self.param_overrides.clear();
            self.resolved_params.clear();
            if !self
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == CODE)
            {
                self.diagnostics.push(Diagnostic::info(
                    CODE,
                    "Structural edits detached the recipe template",
                ));
            }
        }
    }
}

pub(crate) fn locate_bzi_error(
    parsed: &ParsedBziRecipe,
    source: &str,
    error: &ModelError,
) -> TextError {
    let mut error = parsed.annotate_error(error.clone());
    if error.position.is_none() && error.module_id().is_none() {
        error.position = error.span.and_then(|span| span.start_position(source));
    }
    error
}

#[cfg(test)]
pub(crate) fn apply_ops(
    baseline: Option<&RecipeRevision>,
    ops: &[EditOp],
    budget: &SessionBudget,
    format_recipe_error: Option<&RecipeErrorFormatter<'_>>,
) -> Result<EditCandidate, SessionError> {
    apply_ops_with_control(
        baseline,
        ops,
        budget,
        format_recipe_error,
        &mut BziBudget::for_session(budget),
        CsgControl::default(),
        None,
    )
}

pub(crate) fn apply_ops_with_control(
    baseline: Option<&RecipeRevision>,
    ops: &[EditOp],
    budget: &SessionBudget,
    format_recipe_error: Option<&RecipeErrorFormatter<'_>>,
    bzi_budget: &mut BziBudget,
    control: CsgControl<'_>,
    workspace: Option<&WorkspaceSource<'_>>,
) -> Result<EditCandidate, SessionError> {
    control.check().map_err(invalid_model)?;
    let mut candidate = EditCandidate {
        recipe: baseline.map_or_else(|| Ok(Recipe::default()), |rev| rev.recipe(&budget.model))?,
        diagnostics: Vec::new(),
        refresh_assets: false,
        compile_profile: baseline.map_or_else(CompileProfile::default, |rev| rev.compile_profile),
        template_source_json: baseline.and_then(|rev| rev.template_source_json.clone()),
        template_bzi_source: baseline.and_then(|rev| rev.template_bzi_source.clone()),
        bzi_modules: baseline.and_then(|rev| rev.bzi_modules.clone()),
        template_detach_reason: baseline.and_then(|rev| rev.template_detach_reason.clone()),
        bzi_expansion: None,
        bzi_activated_refs: BTreeSet::new(),
        param_overrides: baseline.map_or_else(BTreeMap::new, |rev| rev.param_overrides.clone()),
        resolved_params: baseline.map_or_else(BTreeMap::new, |rev| rev.resolved_params.clone()),
        recipe_canonical_json: String::new(),
    };
    let mut edit_ledger = ModelLedger::new(&budget.model);
    let mut slots = MaterialSlots::new(&mut candidate.recipe, &mut edit_ledger, control)?;
    for op in ops {
        control.check().map_err(invalid_model)?;
        match op {
            EditOp::ReplaceRecipe {
                recipe,
                params,
                refresh_assets,
            } => {
                candidate.bzi_activated_refs.clear();
                let raw = recipe.get();
                match raw.trim_ascii_start().as_bytes().first() {
                    Some(b'{') => {
                        candidate.resolve_json(raw.into(), params, &budget.templates, bzi_budget)?
                    }
                    Some(b'"') => {
                        let source = decode_bzi_source(recipe, budget.model.max_recipe_bytes)?;
                        candidate.replace_bzi(
                            source,
                            params,
                            &budget.templates,
                            bzi_budget,
                            control,
                            workspace,
                        )?;
                    }
                    _ => {
                        return Err(invalid_edit(
                            "recipe must be a JSON object or BZI source string",
                        ));
                    }
                }
                candidate.refresh_assets |= refresh_assets;
                slots = MaterialSlots::new(&mut candidate.recipe, &mut edit_ledger, control)?;
            }
            EditOp::SetParam { name, value } => {
                let mut overrides = candidate.param_overrides.clone();
                overrides.insert(name.clone(), value.clone());
                if candidate.template_bzi_source.is_some() {
                    candidate.set_bzi_params(
                        &overrides,
                        &budget.templates,
                        bzi_budget,
                        control,
                        workspace,
                    )?;
                } else {
                    let source = candidate.template_source_json.take().ok_or_else(|| {
                        detached_with_reason(
                            candidate
                                .template_detach_reason
                                .as_deref()
                                .unwrap_or(NO_TEMPLATE),
                        )
                    })?;
                    candidate.resolve_json(
                        source.into(),
                        &overrides,
                        &budget.templates,
                        bzi_budget,
                    )?;
                }
                slots = MaterialSlots::new(&mut candidate.recipe, &mut edit_ledger, control)?;
            }
            EditOp::SetCompileProfile { profile } => {
                if !(0.0..=180.0).contains(&profile.smooth_angle_deg) {
                    return Err(invalid_edit("smooth angle must be within 0..=180 degrees"));
                }
                candidate.compile_profile = *profile;
            }
            EditOp::WriteModule { .. } => {
                return Err(invalid_edit(
                    "write_module requires an authorized disk recipe",
                ));
            }
            structural => {
                apply_structural(
                    &mut candidate.recipe,
                    &mut slots,
                    structural,
                    &mut edit_ledger,
                    control,
                )?;
                candidate.detach_template();
            }
        }
        candidate.prune_bzi_asset_activations();
    }
    let remapped = slots.finish(&mut candidate.recipe, &mut edit_ledger, control)?;
    if remapped != 0 {
        candidate.diagnostics.push(Diagnostic::info(
            "session.material_slot_remapped",
            format!("Remapped {remapped} material selector slot(s) to preserve their bindings"),
        ));
    }
    control.check().map_err(invalid_model)?;
    candidate.recipe_canonical_json = candidate
        .recipe
        .to_canonical_json_bounded(&budget.model)
        .map_err(invalid_model)?;
    candidate.recipe =
        Recipe::from_json_bounded(candidate.recipe_canonical_json.as_bytes(), &budget.model)
            .map_err(invalid_model)?;
    if let Some((parsed, source)) = candidate
        .bzi_expansion
        .as_ref()
        .zip(candidate.template_bzi_source.as_deref())
    {
        references::validate(
            &candidate.recipe,
            &budget.model,
            Some(&|error| locate_bzi_error(parsed, source, error).to_string()),
        )?;
    } else {
        references::validate(&candidate.recipe, &budget.model, format_recipe_error)?;
    }
    Ok(candidate)
}

fn apply_structural(
    recipe: &mut Recipe,
    slots: &mut MaterialSlots,
    op: &EditOp,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), SessionError> {
    match op {
        EditOp::SetName { name } => recipe.name.clone_from(name),
        EditOp::UpsertDef { name, def } => {
            recipe.defs.insert(name.clone(), def.clone());
            slots.bind_edited(recipe, name, "", ledger, control)?;
        }
        EditOp::RemoveDef { name } => remove_key(&mut recipe.defs, name, "definition")?,
        EditOp::RenameDef {
            from,
            to,
            rewrite_refs,
        } => {
            references::rename_def(recipe, from, to, *rewrite_refs, ledger, control)?;
            if *rewrite_refs {
                slots.rewrite_refs(from, to, ledger, control)?;
            }
        }
        EditOp::PatchDefField { name, path, value } => {
            let def = recipe
                .defs
                .get_mut(name)
                .ok_or_else(|| missing("definition", name))?;
            let path = patch::parse_path(path)?;
            patch::apply(def, &path, value.clone())?;
            slots.bind_edited(recipe, name, &patch::pointer(&path), ledger, control)?;
        }
        EditOp::UpsertRoot { target, root } => {
            if matches!(target, RootTarget::Append) {
                recipe.roots.push(root.clone());
            } else {
                let index = root_index(&recipe.roots, target)?;
                recipe.roots[index] = root.clone();
            }
        }
        EditOp::RemoveRoot { target } => {
            let index = root_index(&recipe.roots, target)?;
            recipe.roots.remove(index);
        }
        EditOp::SetPlacementTransform { name, transform } => {
            references::authored_placement(recipe, name)?.transform = *transform;
        }
        EditOp::SetPlacementMaterial { name, material } => {
            references::authored_placement(recipe, name)?
                .material
                .clone_from(material);
        }
        EditOp::UpsertMaterial { name, material } => {
            if recipe
                .materials
                .insert(name.clone(), material.clone())
                .is_none()
            {
                slots.update_palette(&recipe.materials);
            }
        }
        EditOp::RemoveMaterial { name } => {
            remove_key(&mut recipe.materials, name, "material")?;
            slots.update_palette(&recipe.materials);
        }
        EditOp::UpsertTexture { name, texture } => {
            recipe.textures.insert(name.clone(), texture.clone());
        }
        EditOp::RemoveTexture { name } => remove_key(&mut recipe.textures, name, "texture")?,
        EditOp::UpsertSkeleton { name, skeleton } => {
            recipe.skeletons.insert(name.clone(), skeleton.clone());
        }
        EditOp::RemoveSkeleton { name } => remove_key(&mut recipe.skeletons, name, "skeleton")?,
        EditOp::UpsertAnimation { index, animation } => {
            upsert_index(&mut recipe.animations, *index, animation, "animation track")?;
        }
        EditOp::RemoveAnimation { index } => {
            remove_index(&mut recipe.animations, *index, "animation track")?
        }
        EditOp::UpsertMotion { index, motion } => {
            upsert_index(&mut recipe.motions, *index, motion, "motion")?;
        }
        EditOp::RemoveMotion { index } => remove_index(&mut recipe.motions, *index, "motion")?,
        EditOp::ReplaceRecipe { .. }
        | EditOp::WriteModule { .. }
        | EditOp::SetParam { .. }
        | EditOp::SetCompileProfile { .. } => {
            unreachable!("nonstructural operations are evaluated separately")
        }
    }
    Ok(())
}

fn root_index(roots: &[InstanceNode], target: &RootTarget) -> Result<usize, SessionError> {
    match target {
        RootTarget::Index(index) if *index < roots.len() => Ok(*index),
        RootTarget::Index(index) => Err(index_error("root", *index)),
        RootTarget::Name(name) => {
            let mut matches = roots
                .iter()
                .enumerate()
                .filter(|(_, root)| root.name.as_ref() == Some(name));
            let (index, _) = matches.next().ok_or_else(|| missing("root", name))?;
            if matches.next().is_some() {
                return Err(invalid_edit(format!("root name {name:?} is ambiguous")));
            }
            Ok(index)
        }
        RootTarget::Append => Err(invalid_edit("append is valid only when upserting a root")),
    }
}

fn remove_key<T>(
    map: &mut BTreeMap<String, T>,
    name: &str,
    kind: &str,
) -> Result<(), SessionError> {
    map.remove(name)
        .map(|_| ())
        .ok_or_else(|| missing(kind, name))
}

fn upsert_index<T: Clone>(
    values: &mut Vec<T>,
    index: Option<usize>,
    value: &T,
    kind: &str,
) -> Result<(), SessionError> {
    if let Some(index) = index {
        values
            .get_mut(index)
            .ok_or_else(|| index_error(kind, index))?
            .clone_from(value);
    } else {
        values.push(value.clone());
    }
    Ok(())
}

fn remove_index<T>(values: &mut Vec<T>, index: usize, kind: &str) -> Result<(), SessionError> {
    if index >= values.len() {
        return Err(index_error(kind, index));
    }
    values.remove(index);
    Ok(())
}

fn index_error(kind: &str, index: usize) -> SessionError {
    invalid_edit(format!("{kind} index {index} is out of range"))
}

fn missing(kind: &str, name: &str) -> SessionError {
    invalid_edit(format!("unknown {kind} {name:?}"))
}

fn invalid_edit(message: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::InvalidRequest, message)
}

pub(crate) fn detached() -> SessionError {
    detached_with_reason(NO_TEMPLATE)
}

pub(crate) const NO_TEMPLATE: &str = "no_authored_template";

fn detached_with_reason(reason: &str) -> SessionError {
    let cause = match reason {
        "structural_edit" => "Structural edits detached the recipe template.",
        _ => "The recipe has no authored template.",
    };
    SessionError::new(
        SessionErrorKind::TemplateDetached,
        format!(
            "{cause} Use replace_recipe with a BZI source or JSON template declaring the parameter, then retry."
        ),
    )
}
