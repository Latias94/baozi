use std::collections::BTreeSet;

use baozi_model::Recipe;
use baozi_model::recipe::NodeDef;

use crate::{RecipeRevision, SessionError, SessionErrorKind};

use super::EditCandidate;

impl EditCandidate {
    pub(super) fn track_bzi_asset_activations(&mut self, expanded: &Recipe) {
        let previous = external_refs(&self.recipe).collect::<BTreeSet<_>>();
        self.bzi_activated_refs.extend(
            external_refs(expanded)
                .filter(|reference| !previous.contains(reference))
                .map(str::to_owned),
        );
    }

    pub(super) fn prune_bzi_asset_activations(&mut self) {
        if !self.bzi_activated_refs.is_empty() {
            let current = external_refs(&self.recipe).collect::<BTreeSet<_>>();
            self.bzi_activated_refs
                .retain(|reference| current.contains(reference.as_str()));
        }
    }

    pub(crate) fn check_bzi_asset_capture(
        &self,
        prior: Option<&RecipeRevision>,
    ) -> Result<(), SessionError> {
        // The usual locked replay checks every final reference. Also require an
        // explicit ingest for activations when this batch can capture from disk.
        if !self.bzi_activated_refs.is_empty()
            && (self.refresh_assets || prior.is_none())
            && let Some(reference) = external_refs(&self.recipe).find(|reference| {
                self.bzi_activated_refs.contains(*reference)
                    && prior.is_none_or(|rev| !rev.asset_lock.assets.contains_key(*reference))
            })
        {
            return Err(SessionError::new(
                SessionErrorKind::UnpinnedAssetAccess,
                format!("new BZI asset reference {reference:?} requires explicit asset_ingest"),
            ));
        }
        Ok(())
    }
}

fn external_refs(recipe: &Recipe) -> impl Iterator<Item = &str> {
    recipe.defs.values().filter_map(|def| match def {
        NodeDef::ExternalPart { logical_ref } | NodeDef::ExternalSolid { logical_ref, .. } => {
            Some(logical_ref.as_str())
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::{MemoryStore, Session, SessionControl};

    #[test]
    fn refresh_cannot_capture_newly_activated_bzi_assets_implicitly() {
        let session = Session::new(MemoryStore::new());
        let control = SessionControl {
            asset_root: Some(".".into()),
            ..SessionControl::default()
        };
        let request = json!({
            "tool":"edit", "request_id":"refresh", "expected_head":"force_latest",
            "ops":[
                {"op":"replace_recipe", "refresh_assets":true, "recipe":
                    "bzi 1\nparam enabled:bool = false\nif enabled { x = external_part(\"source.mesh\") }"},
                {"op":"set_param", "name":"enabled", "value":true}
            ],
        });
        let error = session
            .execute_json(&request.to_string(), &control)
            .unwrap_err();
        assert_eq!(error.kind, crate::SessionErrorKind::UnpinnedAssetAccess);
        assert_eq!(session.head(&control).unwrap().commit_seq, 0);
    }
}
