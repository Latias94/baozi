use std::collections::BTreeMap;

use baozi_model::recipe::ParamValue;
use baozi_model::{ModelBudget, Recipe};
use serde::{Deserialize, Serialize};

use crate::{RecipeRevision, SessionError};

use super::{params, store_error};

/// Added, removed, and modified keys, each sorted lexicographically.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyChanges {
    /// Keys present only in the newer revision.
    pub added: Vec<String>,
    /// Keys present only in the older revision.
    pub removed: Vec<String>,
    /// Keys present in both revisions whose content changed.
    pub modified: Vec<String>,
}

impl KeyChanges {
    /// Whether the collection's keys and values are identical.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.modified.is_empty()
    }

    fn between<T: Serialize>(
        old: &BTreeMap<String, T>,
        new: &BTreeMap<String, T>,
    ) -> Result<Self, SessionError> {
        let mut changes = Self::default();
        for (name, value) in new {
            if let Some(old_value) = old.get(name) {
                if differs(old_value, value)? {
                    changes.modified.push(name.clone());
                }
            } else {
                changes.added.push(name.clone());
            }
        }
        changes
            .removed
            .extend(old.keys().filter(|name| !new.contains_key(*name)).cloned());
        Ok(changes)
    }
}

/// One typed parameter change, including insertion and removal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamChange {
    /// Value in the older revision.
    #[serde(with = "params::optional")]
    pub before: Option<ParamValue>,
    /// Value in the newer revision.
    #[serde(with = "params::optional")]
    pub after: Option<ParamValue>,
}

/// Comparison of explicit overrides and effective parameter values.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParamChanges {
    /// Differences in the explicitly authored overrides.
    pub overrides: BTreeMap<String, ParamChange>,
    /// Differences in effective values, including declared defaults.
    pub resolved: BTreeMap<String, ParamChange>,
}

impl ParamChanges {
    /// Whether both parameter maps agree.
    pub fn is_empty(&self) -> bool {
        self.overrides.is_empty() && self.resolved.is_empty()
    }
}

/// Changes to pinned dependency scopes and import settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetChanges {
    /// Changed asset references, keyed by logical reference.
    pub scopes: KeyChanges,
    /// Whether the effective import policy changed.
    pub import_policy_changed: bool,
    /// Whether the native source subdirectory under the host's grant changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub authorized_root_prefix_changed: bool,
}

impl AssetChanges {
    /// Whether the dependency snapshot and import policy agree.
    pub fn is_empty(&self) -> bool {
        self.scopes.is_empty()
            && !self.import_policy_changed
            && !self.authorized_root_prefix_changed
    }
}

/// Structured changes to authoring data and replay settings between two revisions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangedParts {
    /// Whether the display name changed.
    pub name_changed: bool,
    /// Whether the exact template source or attachment state changed.
    pub template_changed: bool,
    /// Typed explicit and effective parameter changes.
    pub params: ParamChanges,
    /// Changes to definitions by name.
    pub defs: KeyChanges,
    /// Changes to materials by name.
    pub materials: KeyChanges,
    /// Changes to textures by name.
    pub textures: KeyChanges,
    /// Changes to skeletons by name.
    pub skeletons: KeyChanges,
    /// Changes to pinned dependencies and import settings.
    pub assets: AssetChanges,
    /// Whether the ordered scene root placements changed.
    pub roots_changed: bool,
    /// Whether the ordered animation tracks changed.
    pub animations_changed: bool,
    /// Whether the ordered procedural motions changed.
    pub motions_changed: bool,
    /// Whether the options used for compilation changed.
    pub profile_changed: bool,
}

impl ChangedParts {
    /// Compare two revisions using the model budget for each canonical recipe.
    ///
    /// A missing revision is treated as an empty recipe with default settings.
    pub fn between(
        old: Option<&RecipeRevision>,
        new: Option<&RecipeRevision>,
        budget: &ModelBudget,
    ) -> Result<Self, SessionError> {
        let old_recipe = old.map_or_else(|| Ok(Recipe::default()), |rev| rev.recipe(budget))?;
        let new_recipe = new.map_or_else(|| Ok(Recipe::default()), |rev| rev.recipe(budget))?;
        let defaults = BTreeMap::new();
        let params = ParamChanges {
            overrides: compare_params(
                old.map_or(&defaults, |rev| &rev.param_overrides),
                new.map_or(&defaults, |rev| &rev.param_overrides),
            ),
            resolved: compare_params(
                old.map_or(&defaults, |rev| &rev.resolved_params),
                new.map_or(&defaults, |rev| &rev.resolved_params),
            ),
        };
        let default_assets = crate::AssetLockManifest::default();
        let old_assets = old.map_or(&default_assets, |rev| &rev.asset_lock);
        let new_assets = new.map_or(&default_assets, |rev| &rev.asset_lock);
        let policy = |revision: Option<&RecipeRevision>| {
            revision
                .map(RecipeRevision::effective_import_policy)
                .unwrap_or_default()
        };
        Ok(Self {
            name_changed: old_recipe.name != new_recipe.name,
            template_changed: old.and_then(|rev| rev.template_source_json.as_ref())
                != new.and_then(|rev| rev.template_source_json.as_ref())
                || old.and_then(|rev| rev.template_bzi_source.as_ref())
                    != new.and_then(|rev| rev.template_bzi_source.as_ref()),
            params,
            defs: KeyChanges::between(&old_recipe.defs, &new_recipe.defs)?,
            materials: KeyChanges::between(&old_recipe.materials, &new_recipe.materials)?,
            textures: KeyChanges::between(&old_recipe.textures, &new_recipe.textures)?,
            skeletons: KeyChanges::between(&old_recipe.skeletons, &new_recipe.skeletons)?,
            assets: AssetChanges {
                scopes: KeyChanges::between(&old_assets.assets, &new_assets.assets)?,
                import_policy_changed: policy(old) != policy(new),
                authorized_root_prefix_changed: old_assets.authorized_root_prefix
                    != new_assets.authorized_root_prefix,
            },
            roots_changed: differs(&old_recipe.roots, &new_recipe.roots)?,
            animations_changed: differs(&old_recipe.animations, &new_recipe.animations)?,
            motions_changed: differs(&old_recipe.motions, &new_recipe.motions)?,
            profile_changed: old.map(|rev| rev.compile_profile).unwrap_or_default()
                != new.map(|rev| rev.compile_profile).unwrap_or_default(),
        })
    }

    /// Whether there are any authoring or replay changes.
    pub fn is_empty(&self) -> bool {
        !self.name_changed
            && !self.template_changed
            && self.params.is_empty()
            && self.defs.is_empty()
            && self.materials.is_empty()
            && self.textures.is_empty()
            && self.skeletons.is_empty()
            && self.assets.is_empty()
            && !self.roots_changed
            && !self.animations_changed
            && !self.motions_changed
            && !self.profile_changed
    }
}

fn compare_params(
    old: &BTreeMap<String, ParamValue>,
    new: &BTreeMap<String, ParamValue>,
) -> BTreeMap<String, ParamChange> {
    let mut changes = BTreeMap::new();
    for (name, value) in new {
        let before = old.get(name);
        let changed = match (before, value) {
            (Some(ParamValue::Float(before)), ParamValue::Float(after)) => {
                before.to_bits() != after.to_bits()
            }
            _ => before != Some(value),
        };
        if changed {
            changes.insert(
                name.clone(),
                ParamChange {
                    before: before.cloned(),
                    after: Some(value.clone()),
                },
            );
        }
    }
    for (name, value) in old {
        if !new.contains_key(name) {
            changes.insert(
                name.clone(),
                ParamChange {
                    before: Some(value.clone()),
                    after: None,
                },
            );
        }
    }
    changes
}

fn differs<T: Serialize>(old: &T, new: &T) -> Result<bool, SessionError> {
    let encode = |value| serde_json::to_vec(value).map_err(store_error);
    Ok(encode(old)? != encode(new)?)
}
