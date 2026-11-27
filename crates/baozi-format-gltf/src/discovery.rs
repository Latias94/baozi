use baozi_import::{AssetHandle, ImportContext, ImportError, SceneSummary, try_reserve};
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

pub(crate) fn list_scenes(ctx: &mut ImportContext<'_>) -> Result<Vec<SceneSummary>, ImportError> {
    match ctx.open_primary()? {
        AssetHandle::Bytes(bytes) => {
            let (json, _) = glb::split(&bytes, ctx)?;
            parse(json, ctx)
        }
        AssetHandle::Stream(mut stream) => {
            let json = glb::read_json(stream.as_mut(), ctx)?;
            parse(&json, ctx)
        }
    }
}

fn parse(bytes: &[u8], ctx: &mut ImportContext<'_>) -> Result<Vec<SceneSummary>, ImportError> {
    let json = json_payload(bytes, ctx)?;
    let doc: SceneCatalog = serde_json::from_slice(json).map_err(|error| json_error(ctx, error))?;
    ctx.check_cancelled()?;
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
