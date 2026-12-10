use std::collections::BTreeMap;

use baozi_import::GltfStrictPreset;
use baozi_model::csg::{CsgControl, CsgEngineKind};
use baozi_model::recipe::text::{
    ParsedBziRecipe, TextParseBudget, format_template_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{ParamValue, TemplateBudget};
use baozi_model::{
    CompileOptions, ModelBudget, ModelError, ModelErrorKind, NormalWeighting, Recipe,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::bounded_bytes::BoundedBytes;
use crate::edit::BziModules;
use crate::{
    AssetLockManifest, CheckoutRecipeFormat, ImportPolicyRecord, SessionBudget, SessionControl,
    SessionError, SessionErrorKind,
};

mod bzi;
mod checkout;
mod diff;
mod params;
#[cfg(test)]
mod tests;

pub(crate) use bzi::{BziBudget, bzi_control};
pub use diff::{AssetChanges, ChangedParts, KeyChanges, ParamChange, ParamChanges};
pub(crate) use params::{deserialize_float, deserialize_override, deserialize_overrides};

/// Numeric preset recorded for Strict glTF imports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum GltfStrictPresetRecord {
    /// Uses the Khronos glTF Validator numeric checks.
    KhronosValidator,
    /// Uses the Strict numeric checks from Baozi 0.1.x.
    Exact,
}

impl From<GltfStrictPresetRecord> for GltfStrictPreset {
    fn from(preset: GltfStrictPresetRecord) -> Self {
        match preset {
            GltfStrictPresetRecord::KhronosValidator => Self::KhronosValidator,
            GltfStrictPresetRecord::Exact => Self::Exact,
        }
    }
}

impl From<GltfStrictPreset> for GltfStrictPresetRecord {
    fn from(preset: GltfStrictPreset) -> Self {
        match preset {
            GltfStrictPreset::KhronosValidator => Self::KhronosValidator,
            _ => Self::Exact,
        }
    }
}

/// Serializable options that affect the model compiler's output or build identity.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct CompileProfile {
    /// Backend used when a Boolean operation omits its engine override.
    pub default_engine: CsgEngineKind,
    /// Reject geometry that cannot safely be quantized to single precision.
    pub validate_f32_export_precision: bool,
    /// Maximum dihedral angle in degrees for joining adjacent smooth fans.
    #[serde(deserialize_with = "deserialize_float")]
    pub smooth_angle_deg: f64,
    /// Emit coarse overlap warnings for sibling placements.
    pub check_coarse_overlap: bool,
    /// Serialize compiled mating declarations into scene metadata.
    pub embed_mating_metadata: bool,
    /// Weighting used to combine incident faces within a smooth corner fan.
    #[serde(default, skip_serializing_if = "is_legacy_triangle_area")]
    pub normal_weighting: NormalWeighting,
}

fn is_legacy_triangle_area(weighting: &NormalWeighting) -> bool {
    *weighting == NormalWeighting::TriangleArea
}

impl Default for CompileProfile {
    fn default() -> Self {
        CompileOptions::default().into()
    }
}

impl From<CompileOptions> for CompileProfile {
    fn from(options: CompileOptions) -> Self {
        Self {
            default_engine: options.default_engine,
            validate_f32_export_precision: options.validate_f32_export_precision,
            smooth_angle_deg: options.smooth_angle_deg,
            check_coarse_overlap: options.check_coarse_overlap,
            embed_mating_metadata: options.embed_mating_metadata,
            normal_weighting: options.normal_weighting,
        }
    }
}

impl From<CompileProfile> for CompileOptions {
    fn from(profile: CompileProfile) -> Self {
        let mut options = Self::default();
        options.default_engine = profile.default_engine;
        options.validate_f32_export_precision = profile.validate_f32_export_precision;
        options.smooth_angle_deg = profile.smooth_angle_deg;
        options.check_coarse_overlap = profile.check_coarse_overlap;
        options.embed_mating_metadata = profile.embed_mating_metadata;
        options.normal_weighting = profile.normal_weighting;
        options
    }
}

impl PartialEq for CompileProfile {
    fn eq(&self, other: &Self) -> bool {
        self.default_engine == other.default_engine
            && self.validate_f32_export_precision == other.validate_f32_export_precision
            && self.smooth_angle_deg.to_bits() == other.smooth_angle_deg.to_bits()
            && self.check_coarse_overlap == other.check_coarse_overlap
            && self.embed_mating_metadata == other.embed_mating_metadata
            && self.normal_weighting == other.normal_weighting
    }
}

impl Eq for CompileProfile {}

/// Immutable authoring state, dependency snapshot, and compilation settings.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeRevision {
    /// Canonical Recipe v1 JSON with all template expressions resolved.
    pub recipe_canonical_json: String,
    /// Legacy recipe digest over the canonical JSON bytes.
    pub recipe_digest: String,
    /// Exact attached template source, when the author supplied template markers.
    pub template_source_json: Option<String>,
    /// Exact attached BZI document, including trivia and embedded overrides.
    pub template_bzi_source: Option<String>,
    pub(crate) bzi_modules: Option<BziModules>,
    /// Reason recorded when an edit detached the authored template.
    pub template_detach_reason: Option<String>,
    /// Explicit overrides with the caller's original types and values.
    pub param_overrides: BTreeMap<String, ParamValue>,
    /// Effective values for all declared parameters, including unused defaults.
    pub resolved_params: BTreeMap<String, ParamValue>,
    /// Pinned external asset dependencies for this revision.
    pub asset_lock: AssetLockManifest,
    /// Import capabilities and options required for replay.
    pub import_policy: ImportPolicyRecord,
    /// Version of the model kernel used when this revision was created.
    pub model_kernel_version: String,
    /// Whether the creating kernel included a CSG backend.
    pub csg_enabled: bool,
    /// Options used for model compilation.
    pub compile_profile: CompileProfile,
}

#[derive(Serialize, Deserialize)]
#[serde(
    remote = "RecipeRevision",
    rename = "RecipeRevision",
    deny_unknown_fields
)]
struct RecipeRevisionWire {
    recipe_canonical_json: String,
    recipe_digest: String,
    template_source_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    template_bzi_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bzi_modules: Option<BziModules>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    template_detach_reason: Option<String>,
    #[serde(with = "params::map")]
    param_overrides: BTreeMap<String, ParamValue>,
    #[serde(with = "params::map")]
    resolved_params: BTreeMap<String, ParamValue>,
    asset_lock: AssetLockManifest,
    import_policy: ImportPolicyRecord,
    model_kernel_version: String,
    csg_enabled: bool,
    compile_profile: CompileProfile,
}

impl Serialize for RecipeRevision {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate_template_sources()
            .map_err(serde::ser::Error::custom)?;
        RecipeRevisionWire::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for RecipeRevision {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let revision = RecipeRevisionWire::deserialize(deserializer)?;
        revision
            .validate_template_sources()
            .map_err(serde::de::Error::custom)?;
        Ok(revision)
    }
}

impl RecipeRevision {
    fn validate_template_sources(&self) -> Result<(), SessionError> {
        if self.template_source_json.is_some() && self.template_bzi_source.is_some() {
            return Err(crate::error::corrupt(
                "recipe revision has both JSON and BZI templates",
            ));
        }
        if self.bzi_modules.is_some() && self.template_bzi_source.is_none() {
            return Err(crate::error::corrupt(
                "recipe revision has modules without a BZI template",
            ));
        }
        Ok(())
    }

    /// Returns whether an authored template is available for checkout or parameter edits.
    pub fn template_attached(&self) -> bool {
        self.template_source_json.is_some() || self.template_bzi_source.is_some()
    }

    /// Explains why the revision has no editable template, including legacy revisions.
    pub fn template_detach_reason(&self) -> Option<&str> {
        (!self.template_attached()).then(|| {
            self.template_detach_reason
                .as_deref()
                .unwrap_or(crate::edit::NO_TEMPLATE)
        })
    }

    /// Preview BZI re-expansion after applying explicit overrides to this revision's map.
    /// The result includes the expanded graph, effective parameters and source locations.
    pub fn preview_bzi_expansion(
        &self,
        overrides: &BTreeMap<String, ParamValue>,
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<ParsedBziRecipe, SessionError> {
        self.validate_template_sources()?;
        let source = self
            .template_bzi_source
            .as_deref()
            .ok_or_else(crate::edit::detached)?;
        let mut merged = self.param_overrides.clone();
        merged.extend(
            overrides
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        BziBudget::for_session(budget).expand(
            source,
            &merged,
            self.recipe(&budget.model)?.up_axis,
            &budget.templates,
            bzi_control(control),
            self.bzi_modules
                .as_ref()
                .map(|modules| modules as &dyn baozi_model::recipe::text::SourceResolver),
        )
    }

    /// Returns the stored import settings with `required_formats` set to the author's
    /// explicit requirements, ready to combine with the next revision's asset lock.
    ///
    /// Preserves recorded explicit requirements even when they also occur in the lock.
    /// Legacy records only store the union, so formats present in their lock are treated
    /// as inferred. An omitted Strict glTF preset retains its legacy replay behavior.
    pub fn import_policy_for_edit(&self) -> ImportPolicyRecord {
        self.import_policy.for_edit(&self.asset_lock)
    }

    pub(crate) fn effective_import_policy(&self) -> ImportPolicyRecord {
        self.import_policy.effective_policy(&self.asset_lock)
    }

    /// Decode the committed Recipe v1 graph under the supplied model budget.
    pub fn recipe(&self, budget: &ModelBudget) -> Result<Recipe, SessionError> {
        self.validate_template_sources()?;
        let recipe = Recipe::from_json_bounded(self.recipe_canonical_json.as_bytes(), budget)
            .map_err(|error| {
                if error.kind == ModelErrorKind::BudgetExceeded {
                    invalid_model(error)
                } else {
                    SessionError::new(SessionErrorKind::StoreCorrupted, error)
                }
            })?;
        if digest_recipe_json(&self.recipe_canonical_json) != self.recipe_digest {
            return Err(SessionError::new(
                SessionErrorKind::StoreCorrupted,
                "recipe revision digest does not match its canonical JSON",
            ));
        }
        Ok(recipe)
    }

    /// Export the canonical recipe or an envelope with the attached template and its overrides.
    ///
    /// An envelope's `template_json` or `template_bzi`, and `param_overrides`, can be used as the
    /// `recipe` and `params` payload of a `replace_recipe` operation. Unsigned
    /// overrides that also fit in a signed integer use a `kind` and `value` tag.
    pub fn checkout(&self, template: bool) -> Result<Vec<u8>, SessionError> {
        self.checkout_json(template, usize::MAX)
    }

    /// Exports the expanded recipe or attached template in the selected encoding.
    /// BZI template readback shares the supplied model budget with source patching.
    /// Generated BZI also respects the default readback limits.
    pub fn checkout_with_format(
        &self,
        template: bool,
        format: CheckoutRecipeFormat,
        budget: &ModelBudget,
        max_artifact_bytes: usize,
    ) -> Result<Vec<u8>, SessionError> {
        self.checkout_with_budgets(
            template,
            format,
            budget,
            &TemplateBudget::default(),
            max_artifact_bytes,
            (&mut BziBudget::new(budget), CsgControl::default()),
        )
    }

    pub(crate) fn checkout_with_budgets(
        &self,
        template: bool,
        format: CheckoutRecipeFormat,
        model: &ModelBudget,
        templates: &TemplateBudget,
        max_artifact_bytes: usize,
        (bzi_budget, control): (&mut BziBudget, CsgControl<'_>),
    ) -> Result<Vec<u8>, SessionError> {
        self.validate_template_sources()?;
        if format.is_json() {
            return self.checkout_json(template, max_artifact_bytes);
        }
        if template && let Some(source) = &self.template_bzi_source {
            return bzi_budget.checkout(self, source, templates, max_artifact_bytes, control);
        }
        if max_artifact_bytes < checkout::BZI_HEADER_BYTES {
            return Err(checkout::bzi_size_error(max_artifact_bytes));
        }

        let readback_model = checkout::readback_model_budget(model);
        let mut limits = TextParseBudget::for_model(model);
        limits.max_formatted_bytes = readback_model.max_recipe_bytes.min(max_artifact_bytes);
        let source = if template {
            self.template_source_json
                .as_deref()
                .ok_or_else(crate::edit::detached)?
        } else {
            &self.recipe_canonical_json
        };
        if source.len() <= model.max_recipe_bytes {
            checkout::check_bzi_output_budget(
                source,
                template.then_some(&self.param_overrides),
                limits.max_formatted_bytes,
            )?;
        }
        let text = if template {
            format_template_bzi(source, &self.param_overrides, model, &limits)
                .map_err(invalid_model)?
        } else {
            bzi_budget.format_expanded(&self.recipe(model)?, &limits, control)?
        };
        // The formatter checks the caller's model and default template limits.
        if &readback_model != model || templates != &TemplateBudget::default() {
            parse_recipe_bzi(
                &text,
                &readback_model,
                &TextParseBudget::for_model(&readback_model),
                templates,
            )
            .map_err(|error| checkout::legacy_readback_error(error.into_model_error()))?;
        }
        Ok(text.into_bytes())
    }

    fn checkout_json(
        &self,
        template: bool,
        max_artifact_bytes: usize,
    ) -> Result<Vec<u8>, SessionError> {
        self.validate_template_sources()?;
        if !template {
            if self.recipe_canonical_json.len() > max_artifact_bytes {
                return Err(checkout_size_error());
            }
            return Ok(self.recipe_canonical_json.as_bytes().to_vec());
        }
        #[derive(Serialize)]
        struct Checkout<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            template_json: Option<&'a RawValue>,
            #[serde(skip_serializing_if = "Option::is_none")]
            template_bzi: Option<&'a str>,
            #[serde(serialize_with = "params::serialize_checkout_overrides")]
            param_overrides: &'a BTreeMap<String, ParamValue>,
        }

        let template_bzi = self.template_bzi_source.as_deref();
        let template_json: Option<&RawValue> = self
            .template_source_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(store_error)?;
        let source = template_bzi
            .or_else(|| template_json.map(RawValue::get))
            .ok_or_else(crate::edit::detached)?;
        if source.len() > max_artifact_bytes {
            return Err(checkout_size_error());
        }
        let mut bytes = BoundedBytes::new(max_artifact_bytes);
        serde_json::to_writer(
            &mut bytes,
            &Checkout {
                template_json,
                template_bzi,
                param_overrides: &self.param_overrides,
            },
        )
        .map_err(|error| match error.io_error_kind() {
            Some(std::io::ErrorKind::FileTooLarge | std::io::ErrorKind::OutOfMemory) => {
                checkout_size_error()
            }
            _ => store_error(error),
        })?;
        Ok(bytes.into_vec())
    }
}

pub(crate) fn digest_recipe_json(json: &str) -> String {
    crate::store::sha256_hex(json.as_bytes())
}

pub(crate) fn invalid_model(error: ModelError) -> SessionError {
    let kind = match error.kind {
        ModelErrorKind::BudgetExceeded => SessionErrorKind::BudgetExceeded,
        ModelErrorKind::Cancelled | ModelErrorKind::DeadlineExceeded => SessionErrorKind::Cancelled,
        _ => SessionErrorKind::InvalidRecipe,
    };
    SessionError::new(kind, error)
}

fn store_error(error: serde_json::Error) -> SessionError {
    SessionError::new(SessionErrorKind::StoreCorrupted, error)
}

fn checkout_size_error() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "generated output budget exceeded",
    )
}
