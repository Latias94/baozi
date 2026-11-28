use baozi_import::{AssetDependency, DependencyKind, ImportContext, ImportError, SceneSummary};

use crate::copy_string;
use crate::document::Document;
use crate::tree::{FbxNode, FbxProperty, push};

pub(crate) fn scenes(
    doc: &Document<'_, '_>,
    context: &ImportContext<'_>,
) -> Result<Vec<SceneSummary>, ImportError> {
    let current = doc
        .root("Takes")
        .and_then(|root| root.child("Current"))
        .and_then(|node| node.text(0));
    let mut results = Vec::new();
    for stack in doc.objects("AnimationStack") {
        context.check_cancelled()?;
        let index = results.len();
        let name = stack
            .name()
            .map(|name| copy_string(name, context))
            .transpose()?;
        let is_default = current
            .filter(|name| !name.is_empty())
            .map_or(index == 0, |current| name.as_deref() == Some(current));
        push(
            &mut results,
            SceneSummary {
                index,
                name,
                is_default,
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
    }
    Ok(results)
}

pub(crate) fn dependencies(
    doc: &Document<'_, '_>,
    context: &ImportContext<'_>,
) -> Result<Vec<AssetDependency>, ImportError> {
    let mut references = Vec::new();
    for object in doc.objects("Video").chain(doc.objects("Texture")) {
        context.check_cancelled()?;
        if embedded(object.element).is_some()
            || (object.kind() == "Texture"
                && doc.incoming(object.id).any(|link| {
                    doc.object(link.source)
                        .is_some_and(|source| source.kind() == "Video")
                }))
        {
            continue;
        }
        let Some(reference) = reference(object.element) else {
            continue;
        };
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

pub(crate) fn relative(reference: &str) -> bool {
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
