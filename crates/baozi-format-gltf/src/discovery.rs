use baozi_import::{
    AssetDependency, DependencyKind, ImportContext, ImportError, SceneSummary, try_reserve,
};
use serde::Deserialize;

use crate::{check_version, glb, integer, json_error, json_payload, schema};

#[derive(Deserialize)]
struct SceneCatalog {
    asset: AssetVersion,
    #[serde(default, deserialize_with = "integer::optional")]
    scene: Option<usize>,
    scenes: Option<Vec<SceneName>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssetVersion {
    version: String,
    min_version: Option<String>,
}

#[derive(Deserialize)]
struct SceneName {
    name: Option<String>,
}

#[derive(Deserialize)]
struct DependencyCatalog {
    asset: AssetVersion,
    buffers: Option<Vec<UriReference>>,
    images: Option<Vec<UriReference>>,
}

#[derive(Deserialize)]
struct UriReference {
    uri: Option<String>,
}

fn read_json<T: serde::de::DeserializeOwned>(
    ctx: &mut ImportContext<'_>,
) -> Result<T, ImportError> {
    let primary = ctx.primary_shared_bytes();
    let buffered;
    let bytes = if let Some(bytes) = &primary {
        glb::split(bytes, ctx)?.0
    } else {
        buffered = glb::read_json(ctx)?;
        &buffered
    };
    let json = json_payload(bytes, ctx)?;
    let doc = serde_json::from_slice(json).map_err(|error| json_error(ctx, error))?;
    ctx.check_cancelled()?;
    Ok(doc)
}

pub(crate) fn list_dependencies(
    ctx: &mut ImportContext<'_>,
) -> Result<Vec<AssetDependency>, ImportError> {
    let doc: DependencyCatalog = read_json(ctx)?;
    check_version(&doc.asset.version, doc.asset.min_version.as_deref())?;
    let mut dependencies = Vec::new();
    for (references, kind) in [
        (doc.buffers, DependencyKind::Buffer),
        (doc.images, DependencyKind::Image),
    ] {
        for reference in references
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.uri)
        {
            ctx.check_cancelled()?;
            if crate::resources::is_data_uri(&reference) {
                continue;
            }
            let resolved = crate::resources::external_reference(&reference, ctx)
                .and_then(|normalized| ctx.resolve_reference(ctx.source_path(), &normalized))
                .ok();
            ctx.check_cancelled()?;
            try_reserve(&mut dependencies, 1, "glTF dependencies")?;
            dependencies.push(AssetDependency {
                reference,
                resolved,
                kind,
                required: true,
            });
        }
    }
    Ok(dependencies)
}

pub(crate) fn list_scenes(ctx: &mut ImportContext<'_>) -> Result<Vec<SceneSummary>, ImportError> {
    let doc: SceneCatalog = read_json(ctx)?;
    check_version(&doc.asset.version, doc.asset.min_version.as_deref())?;
    let scenes = doc.scenes.unwrap_or_default();
    if let Some(index) = doc.scene {
        schema::item(&scenes, index, "default scene")?;
    }
    let mut summaries = Vec::new();
    try_reserve(&mut summaries, scenes.len(), "glTF scene summaries")?;
    for (index, scene) in scenes.into_iter().enumerate() {
        ctx.check_cancelled()?;
        summaries.push(SceneSummary {
            index,
            name: scene.name,
            is_default: doc.scene == Some(index),
        });
    }
    Ok(summaries)
}
