use baozi_import::{AssetDependency, DependencyKind, ImportContext, ImportError, SceneSummary};

use crate::{
    copy_text, fragment, invalid, materials, push,
    xml::{Document, Element},
};

fn scene_reference<'a>(doc: &'a Document<'a>) -> Option<&'a str> {
    doc.root()
        .child("scene")?
        .child("instance_visual_scene")?
        .attr("url")
}

pub(crate) fn visual_scenes<'a>(doc: &'a Document<'a>) -> impl Iterator<Item = Element<'a>> {
    doc.root()
        .children_named("library_visual_scenes")
        .flat_map(|library| library.children_named("visual_scene"))
}

pub(crate) fn active<'a>(
    doc: &'a Document<'a>,
    context: &mut ImportContext<'_>,
) -> Result<Option<Element<'a>>, ImportError> {
    let Some(uri) = scene_reference(doc) else {
        return Ok(visual_scenes(doc).next());
    };
    let selected = fragment(uri)
        .ok()
        .and_then(|id| doc.get(id))
        .filter(|element| element.name() == "visual_scene");
    if selected.is_none() {
        context.recover(
            "collada.visual_scene",
            format!("cannot resolve visual scene {uri:?}"),
            None,
        )?;
    }
    Ok(selected.or_else(|| visual_scenes(doc).next()))
}

pub(crate) fn scenes(
    doc: &Document<'_>,
    context: &ImportContext<'_>,
) -> Result<Vec<SceneSummary>, ImportError> {
    let default = scene_reference(doc).and_then(|uri| fragment(uri).ok());
    let mut summaries = Vec::new();
    for (index, scene) in visual_scenes(doc).enumerate() {
        context.check_cancelled()?;
        let name = scene
            .attr("name")
            .or_else(|| scene.attr("id"))
            .map(|name| copy_text(name, context))
            .transpose()?;
        let is_default = default.map_or(index == 0, |id| scene.attr("id") == Some(id));
        push(
            &mut summaries,
            SceneSummary {
                index,
                name,
                is_default,
            },
            context,
        )?;
    }
    Ok(summaries)
}

pub(crate) fn dependencies(
    doc: &Document<'_>,
    context: &ImportContext<'_>,
) -> Result<Vec<AssetDependency>, ImportError> {
    let libraries = doc.root().children_named("library_images");
    let inline_scopes = doc
        .root()
        .children_named("library_effects")
        .flat_map(|library| library.children_named("effect"))
        .flat_map(|effect| materials::EffectScopes::new(effect).elements());
    let mut paths = Vec::new();
    for scope in libraries.chain(inline_scopes) {
        context.check_cancelled()?;
        for image in scope.children_named("image") {
            context.check_cancelled()?;
            if let Some(reference) = materials::image_reference(image) {
                push(&mut paths, reference, context)?;
            }
        }
    }
    paths.sort_unstable();
    paths.dedup();
    let mut result = Vec::new();
    for reference in paths {
        let resolved = match materials::normalize_image_reference(reference, context) {
            Ok(reference) => context
                .resolve_reference(context.source_path(), &reference)
                .ok(),
            Err(error)
                if matches!(
                    error.kind(),
                    baozi_import::ImportErrorKind::InvalidData { .. }
                ) =>
            {
                None
            }
            Err(error) => return Err(error),
        };
        context.check_cancelled()?;
        if let Some(path) = &resolved {
            context
                .reserve_bytes("COLLADA resolved paths", path.as_str().len() as u64)?
                .commit();
        }
        let reference = copy_text(reference, context)?;
        push(
            &mut result,
            AssetDependency {
                reference,
                resolved,
                kind: DependencyKind::Image,
                required: false,
            },
            context,
        )?;
    }
    Ok(result)
}

pub(crate) fn target<'a>(
    doc: &'a Document<'a>,
    uri: &str,
    kind: &str,
) -> Result<Element<'a>, ImportError> {
    doc.get(fragment(uri)?)
        .filter(|target| target.name() == kind)
        .ok_or_else(|| invalid(format_args!("{uri:?} does not resolve to a {kind} element")))
}
