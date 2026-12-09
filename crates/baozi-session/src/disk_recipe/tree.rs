use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::store::{Maintenance, ObjectKind};
use crate::{DiskRecipeBinding, SessionControl, SessionError};

/// Source and ownership state recorded at a commit. Keys are canonical root-relative paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "Source: Deserialize<'de>"))]
pub(crate) struct WorkspaceTree<Source = Vec<u8>> {
    pub(crate) binding: DiskRecipeBinding,
    pub(crate) sources: BTreeMap<String, Source>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) aliases: BTreeMap<String, String>,
    // The first observed bytes of an explicitly changed path, or None if it was created.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) originals: BTreeMap<String, Option<Source>>,
}

pub(crate) type SavedWorkspace = WorkspaceTree<SourceBlob>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct SourceBlob(String);

impl SavedWorkspace {
    pub(crate) fn mark(
        &self,
        store: &Maintenance<'_>,
        reachable: &mut BTreeSet<String>,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        for id in self
            .sources
            .values()
            .chain(self.originals.values().flatten())
        {
            control.check()?;
            if reachable.insert(id.0.clone()) {
                store.get_object(ObjectKind::RecipeSource, &id.0)?;
            }
        }
        Ok(())
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
impl WorkspaceTree {
    pub(crate) fn save(&self, store: &Maintenance<'_>) -> Result<SavedWorkspace, SessionError> {
        let put = |bytes: &[u8]| {
            store
                .put_object(ObjectKind::RecipeSource, bytes)
                .map(SourceBlob)
        };
        Ok(SavedWorkspace {
            binding: self.binding.clone(),
            aliases: self.aliases.clone(),
            sources: self
                .sources
                .iter()
                .map(|(path, source)| Ok((path.clone(), put(source)?)))
                .collect::<Result<_, SessionError>>()?,
            originals: self
                .originals
                .iter()
                .map(|(path, original)| {
                    Ok((path.clone(), original.as_deref().map(put).transpose()?))
                })
                .collect::<Result<_, SessionError>>()?,
        })
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
impl SavedWorkspace {
    pub(crate) fn load(&self, store: &Maintenance<'_>) -> Result<WorkspaceTree, SessionError> {
        let get = |id: &SourceBlob| store.get_object(ObjectKind::RecipeSource, &id.0);
        Ok(WorkspaceTree {
            binding: self.binding.clone(),
            aliases: self.aliases.clone(),
            sources: self
                .sources
                .iter()
                .map(|(path, id)| Ok((path.clone(), get(id)?.to_vec())))
                .collect::<Result<_, SessionError>>()?,
            originals: self
                .originals
                .iter()
                .map(|(path, id)| {
                    let bytes = id
                        .as_ref()
                        .map(get)
                        .transpose()?
                        .map(|bytes| bytes.to_vec());
                    Ok((path.clone(), bytes))
                })
                .collect::<Result<_, SessionError>>()?,
        })
    }
}
