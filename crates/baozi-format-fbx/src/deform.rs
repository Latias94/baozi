use std::collections::HashMap;

use baozi_core::{MeshId, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::document::{Document, Object};
use crate::invalid;
use crate::scene::{MeshProjection, Models};

mod bind;
mod blend;
mod skin;

pub(crate) use blend::MorphInbetween;

pub(crate) struct MorphBinding {
    pub(crate) source: i64,
    pub(crate) mesh: MeshId,
    pub(crate) target_index: u32,
    pub(crate) inbetween: Option<MorphInbetween>,
}

struct MeshSource<'a, 'tree, 'source> {
    doc: &'a Document<'tree, 'source>,
    projection: &'a MeshProjection,
    budget: &'a DecodeBudget,
}

pub(crate) fn read(
    doc: &Document<'_, '_>,
    models: &Models,
    projected: &[MeshProjection],
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Vec<MorphBinding>, ImportError> {
    let mut bindings = Vec::new();
    let mut model_hosts = Vec::new();
    let mut bind_poses = bind::BindPoses::default();
    let blender_weights = doc.creator().is_some_and(|name| {
        [b"Blender-".as_slice(), b"Blender (stable FBX IO)"]
            .iter()
            .any(|prefix| {
                name.as_bytes()
                    .get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
            })
    });
    for projection in projected {
        context.check_cancelled()?;
        let mesh = MeshSource {
            doc,
            projection,
            budget,
        };
        let mut skin: Option<Object<'_, '_>> = None;
        let mut channels = HashMap::new();
        for link in doc.incoming(projection.source) {
            context.check_cancelled()?;
            let Some(object) = doc.object(link.source).filter(|_| link.property.is_none()) else {
                continue;
            };
            if is_deformer(object, "Skin") {
                if let Some(selected) = skin {
                    if selected.id != object.id {
                        context.recover(
                            "fbx.multiple_skins",
                            format!(
                                "FBX geometry {} has multiple skin deformers",
                                projection.source
                            ),
                            None,
                        )?;
                    }
                } else {
                    skin = Some(object);
                }
            } else if is_deformer(object, "BlendShape") {
                blend::read(
                    &mesh,
                    object,
                    blender_weights,
                    scene,
                    &mut channels,
                    &mut bindings,
                    context,
                )?;
            }
        }
        if let Some(skin) = skin {
            if model_hosts.is_empty() && !scene.nodes.is_empty() {
                model_hosts = budget.array(scene.nodes.len(), "FBX model hosts")?;
                model_hosts.resize(scene.nodes.len(), false);
                for model in &models.entries {
                    context.check_cancelled()?;
                    model_hosts[model.node.index()] = true;
                }
            }
            skin::read(
                &mesh,
                skin,
                models,
                &model_hosts,
                &mut bind_poses,
                scene,
                context,
            )?;
        }
    }
    Ok(bindings)
}

fn is_deformer(object: Object<'_, '_>, subtype: &str) -> bool {
    matches!(object.kind(), "Deformer" | "SubDeformer") && object.subtype() == subtype
}

fn control_point(index: i64, count: usize, field: &str) -> Result<u32, ImportError> {
    u32::try_from(index)
        .ok()
        .filter(|&point| (point as usize) < count)
        .ok_or_else(|| {
            invalid(format_args!(
                "{field} index {index} is outside the control points"
            ))
        })
}

fn checkpoint(index: usize, context: &ImportContext<'_>) -> Result<(), ImportError> {
    if index.is_multiple_of(1024) {
        context.check_cancelled()?;
    }
    Ok(())
}
