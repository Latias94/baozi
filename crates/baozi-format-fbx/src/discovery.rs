use baozi_import::{AssetDependency, DependencyKind, ImportContext, ImportError, SceneSummary};

use crate::copy_string;
use crate::document::{Document, Object};
use crate::tree::{FbxNode, FbxProperty, push};

pub(crate) fn scenes(
    doc: &Document<'_, '_>,
    context: &ImportContext<'_>,
) -> Result<Vec<SceneSummary>, ImportError> {
    let current = doc
        .root("Takes")
        .and_then(|root| root.child("Current"))
        .and_then(|node| node.text(0))
        .filter(|name| !name.is_empty());
    let mut results = Vec::new();
    let mut selected = None;
    for stack in doc.objects("AnimationStack") {
        context.check_cancelled()?;
        let index = results.len();
        let name = stack
            .name()
            .map(|name| copy_string(name, context))
            .transpose()?;
        if selected.is_none() && current.is_some_and(|current| name.as_deref() == Some(current)) {
            selected = Some(index);
        }
        push(
            &mut results,
            SceneSummary {
                index,
                name,
                is_default: false,
            },
            context,
        )?;
    }
    if results.is_empty() {
        let name = doc
            .root("Documents")
            .and_then(|root| root.child("Document"))
            .and_then(|node| node.text(1))
            .filter(|name| !name.is_empty())
            .map(|name| copy_string(name, context))
            .transpose()?;
        push(
            &mut results,
            SceneSummary {
                index: 0,
                name,
                is_default: true,
            },
            context,
        )?;
    } else {
        results[selected.unwrap_or(0)].is_default = true;
    }
    Ok(results)
}

pub(crate) fn dependencies(
    doc: &Document<'_, '_>,
    context: &ImportContext<'_>,
) -> Result<Vec<AssetDependency>, ImportError> {
    let mut references = Vec::new();
    for texture in doc.objects("Texture") {
        context.check_cancelled()?;
        let mut video = None;
        for link in doc.incoming(texture.id) {
            context.check_cancelled()?;
            if link.property.is_none()
                && let Some(source) = doc
                    .object(link.source)
                    .filter(|source| source.kind() == "Video")
            {
                video = Some(source);
                break;
            }
        }
        let sources = [video, Some(texture)];
        if sources
            .into_iter()
            .flatten()
            .any(|source| embedded(source.element).is_some())
        {
            continue;
        }
        if let Some((_, reference)) = relative_source(sources) {
            push(&mut references, reference, context)?;
        }
    }
    // Standalone videos still advertise their authored references, even unresolved ones.
    'videos: for video in doc.objects("Video") {
        context.check_cancelled()?;
        let Some(reference) = reference(video.element) else {
            continue;
        };
        if embedded(video.element).is_some() {
            continue;
        }
        for link in doc.outgoing(video.id) {
            context.check_cancelled()?;
            if link.property.is_none()
                && doc
                    .object(link.target)
                    .is_some_and(|target| target.kind() == "Texture")
            {
                continue 'videos;
            }
        }
        push(&mut references, reference, context)?;
    }
    references.sort_unstable();
    references.dedup();
    let mut result = Vec::new();
    for reference in references {
        context.check_cancelled()?;
        let resolved = if relative(reference) {
            context
                .resolve_reference(context.source_path(), reference)
                .ok()
        } else {
            None
        };
        context.check_cancelled()?;
        if let Some(path) = &resolved {
            context
                .reserve_bytes("FBX dependency path", path.as_str().len() as u64)?
                .commit();
        }
        let reference = copy_string(reference, context)?;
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

pub(crate) fn relative_source<'tree, 'source>(
    sources: [Option<Object<'tree, 'source>>; 2],
) -> Option<(Object<'tree, 'source>, &'tree str)> {
    sources.into_iter().flatten().find_map(|source| {
        let path = reference(source.element)?;
        relative(path).then_some((source, path))
    })
}

pub(crate) fn reference<'a>(element: &'a FbxNode<'_>) -> Option<&'a str> {
    let paths = [
        "RelativeFilename",
        "RelativeFileName",
        "Filename",
        "FileName",
    ]
    .into_iter()
    .filter_map(|name| element.child(name)?.text(0))
    .filter(|value| !value.is_empty());
    paths
        .clone()
        .find(|path| relative(path))
        .or_else(|| paths.into_iter().next())
}

fn relative(reference: &str) -> bool {
    !reference.starts_with(['/', '\\'])
        && !reference.contains('\0')
        && reference
            .split(['/', '\\'])
            .next()
            .is_some_and(|part| !part.contains(':'))
}

pub(crate) fn embedded<'a, 'source>(element: &'a FbxNode<'source>) -> Option<&'a FbxNode<'source>> {
    let content = element.child("Content")?;
    content
        .properties
        .iter()
        .any(|value| match value {
            FbxProperty::Raw(bytes) => !bytes.is_empty(),
            FbxProperty::Text(value) => !value.is_empty(),
            _ => false,
        })
        .then_some(content)
}
