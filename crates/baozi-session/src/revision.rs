use std::collections::BTreeMap;

use baozi_import::GltfStrictPreset;
use baozi_model::csg::CsgEngineKind;
use baozi_model::recipe::text::{
    TextParseBudget, format_recipe_bzi, format_template_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{ParamValue, TemplateBudget};
use baozi_model::{CompileOptions, ModelBudget, ModelError, ModelErrorKind, Recipe};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::{
    AssetLockManifest, CheckoutRecipeFormat, ImportPolicyRecord, SessionError, SessionErrorKind,
};

mod checkout;
mod diff;
mod params;
#[cfg(test)]
mod tests;

pub use diff::{AssetChanges, ChangedParts, KeyChanges, ParamChange, ParamChanges};
pub(crate) use params::{deserialize_float, deserialize_override, deserialize_overrides};

/// Numeric preset recorded for Strict glTF imports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
            GltfStrictPreset::Exact => Self::Exact,
        }
    }
}

/// Serializable options that affect the model compiler's output or build identity.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
        }
    }
}

impl From<CompileProfile> for CompileOptions {
    fn from(profile: CompileProfile) -> Self {
        Self {
            default_engine: profile.default_engine,
            validate_f32_export_precision: profile.validate_f32_export_precision,
            smooth_angle_deg: profile.smooth_angle_deg,
            check_coarse_overlap: profile.check_coarse_overlap,
            embed_mating_metadata: profile.embed_mating_metadata,
        }
    }
}

impl PartialEq for CompileProfile {
    fn eq(&self, other: &Self) -> bool {
        self.default_engine == other.default_engine
            && self.validate_f32_export_precision == other.validate_f32_export_precision
            && self.smooth_angle_deg.to_bits() == other.smooth_angle_deg.to_bits()
            && self.check_coarse_overlap == other.check_coarse_overlap
            && self.embed_mating_metadata == other.embed_mating_metadata
    }
}

impl Eq for CompileProfile {}

/// Immutable authoring state, dependency snapshot, and compilation settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeRevision {
    /// Canonical Recipe v1 JSON with all template expressions resolved.
    pub recipe_canonical_json: String,
    /// Legacy recipe digest over the canonical JSON bytes.
    pub recipe_digest: String,
    /// Exact attached template source, when the author supplied template markers.
    pub template_source_json: Option<String>,
    /// Explicit overrides with the caller's original types and values.
    #[serde(with = "params::map")]
    pub param_overrides: BTreeMap<String, ParamValue>,
    /// Effective values for all declared parameters, including unused defaults.
    #[serde(with = "params::map")]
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

impl RecipeRevision {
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
    /// An envelope's `template_json` and `param_overrides` can be used as the
    /// `recipe` and `params` payload of a `replace_recipe` operation. Unsigned
    /// overrides that also fit in a signed integer use a `kind` and `value` tag.
    pub fn checkout(&self, template: bool) -> Result<Vec<u8>, SessionError> {
        self.checkout_json(template, usize::MAX)
    }

    /// Exports the expanded recipe or attached template in the selected encoding.
    /// BZI checkout uses the tighter of the supplied model limits and the default
    /// readback limits, including the default template limits.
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
        )
    }

    pub(crate) fn checkout_with_budgets(
        &self,
        template: bool,
        format: CheckoutRecipeFormat,
        model: &ModelBudget,
        templates: &TemplateBudget,
        max_artifact_bytes: usize,
    ) -> Result<Vec<u8>, SessionError> {
        if format.is_json() {
            return self.checkout_json(template, max_artifact_bytes);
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
        } else {
            format_recipe_bzi(&self.recipe(model)?, model, &limits)
        }
        .map_err(invalid_model)?;
        // The formatter checks the caller's model and default template limits.
        if &readback_model != model || templates != &TemplateBudget::default() {
            parse_recipe_bzi(
                &text,
                &readback_model,
                &TextParseBudget::for_model(&readback_model),
                templates,
            )
            .map_err(|error| invalid_model(error.into_model_error()))?;
        }
        Ok(text.into_bytes())
    }

    fn checkout_json(
        &self,
        template: bool,
        max_artifact_bytes: usize,
    ) -> Result<Vec<u8>, SessionError> {
        let check_size = |len| {
            if len <= max_artifact_bytes {
                Ok(())
            } else {
                Err(SessionError::new(
                    SessionErrorKind::BudgetExceeded,
                    "generated output budget exceeded",
                ))
            }
        };
        if !template {
            check_size(self.recipe_canonical_json.len())?;
            return Ok(self.recipe_canonical_json.as_bytes().to_vec());
        }
        #[derive(Serialize)]
        struct Checkout<'a> {
            template_json: &'a RawValue,
            #[serde(serialize_with = "params::serialize_checkout_overrides")]
            param_overrides: &'a BTreeMap<String, ParamValue>,
        }

        let source = self
            .template_source_json
            .as_deref()
            .ok_or_else(crate::edit::detached)?;
        let template_json: &RawValue = serde_json::from_str(source).map_err(store_error)?;
        check_size(template_json.get().len())?;
        let bytes = serde_json::to_vec(&Checkout {
            template_json,
            param_overrides: &self.param_overrides,
        })
        .map_err(store_error)?;
        check_size(bytes.len())?;
        Ok(bytes)
    }
}

pub(crate) fn digest_recipe_json(json: &str) -> String {
    crate::store::sha256_hex(json.as_bytes())
}

pub(crate) fn invalid_model(error: ModelError) -> SessionError {
    let kind = if error.kind == ModelErrorKind::BudgetExceeded {
        SessionErrorKind::BudgetExceeded
    } else {
        SessionErrorKind::InvalidRecipe
    };
    SessionError::new(kind, error)
}

fn store_error(error: serde_json::Error) -> SessionError {
    SessionError::new(SessionErrorKind::StoreCorrupted, error)
}
