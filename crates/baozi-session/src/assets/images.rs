use std::collections::BTreeMap;
use std::path::Path;

use baozi_model::external::{ResolvedImageAsset, ResolvedImageSource};
use baozi_postprocess::{PostProcessError, PostProcessErrorKind, png};

use super::{
    AssetContext, AssetName, Kind, LockedAsset, PreparedAssets, ScopeIo, SessionError, lock,
    mismatch,
};

const PNG: &str = "baozi.image.png";
const SVG: &str = "baozi.image.svg";
const MAX_SVG_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn is_format(id: &str) -> bool {
    matches!(id, PNG | SVG)
}

pub(super) fn prepare(
    prepared: &mut PreparedAssets,
    reference: &str,
    io: &ScopeIo<'_>,
    saved: Option<&LockedAsset>,
    ctx: &AssetContext<'_>,
) -> Result<(), SessionError> {
    let primary = AssetName::parse(reference)?;
    let path = primary.path().as_str();
    let extension = Path::new(path).extension().and_then(|ext| ext.to_str());
    let format_id = match extension {
        Some(ext) if ext.eq_ignore_ascii_case("png") => PNG,
        Some(ext) if ext.eq_ignore_ascii_case("svg") => SVG,
        _ => {
            return Err(SessionError::new(
                Kind::UnsupportedFeature,
                format!("{reference:?} must refer to a .png or .svg image"),
            ));
        }
    };
    let max_bytes = if format_id == SVG {
        MAX_SVG_BYTES.min(ctx.budget.model.max_recipe_bytes)
    } else {
        usize::MAX
    };
    let bytes = io.primary_bytes(&primary, max_bytes)?;
    let entry = lock::file_entry(Some(&bytes), ctx.control)?;
    let content_digest = entry.sha256.as_ref().expect("image bytes have a digest");
    let scope = LockedAsset {
        format_id: format_id.into(),
        nested_format_ids: None,
        content_digest: content_digest.clone(),
        files: BTreeMap::from([(path.to_owned(), entry)]),
    };
    if saved.is_some_and(|saved| *saved != scope) {
        return Err(mismatch());
    }

    let available = ctx.budget.model.max_memory_bytes - prepared.resolver.retained_bytes;
    let overhead = path.len()
        + scope.content_digest.len()
        + reference.len()
        + size_of::<(String, ResolvedImageAsset, usize)>()
        + 32;
    let available = available
        .checked_sub(overhead)
        .ok_or_else(|| budget_error(reference))?;
    let source = if format_id == SVG {
        if bytes.len() > available {
            return Err(budget_error(reference));
        }
        let text = std::str::from_utf8(&bytes).map_err(|error| {
            SessionError::new(Kind::CompileFailed, format!("{reference:?}: {error}"))
        })?;
        ResolvedImageSource::Svg(text.to_owned())
    } else {
        let [width, height] = png::dimensions(&bytes).ok_or_else(|| {
            SessionError::new(
                Kind::CompileFailed,
                format!("{reference:?}: invalid PNG header"),
            )
        })?;
        let limit = available.min(ctx.budget.model.max_total_texture_bytes);
        let pixels = png::decode_rgba8(&bytes, limit, || {
            if ctx.control.cancellation.is_cancelled() {
                Err(PostProcessErrorKind::Cancelled.into())
            } else {
                Ok(())
            }
        })
        .map_err(|error| decode_error(reference, &error))?;
        ResolvedImageSource::Rgba8 {
            width,
            height,
            pixels,
        }
    };
    let clone_bytes = source.byte_len() + path.len() + scope.content_digest.len();
    prepared.resolver.retained_bytes += source.byte_len() + overhead;
    prepared.resolver.images.insert(
        reference.to_owned(),
        (
            ResolvedImageAsset {
                source,
                content_digest: scope.content_digest.clone(),
                logical_ref: path.to_owned(),
            },
            clone_bytes,
        ),
    );
    prepared.lock.assets.insert(reference.to_owned(), scope);
    Ok(())
}

fn budget_error(reference: &str) -> SessionError {
    SessionError::new(
        Kind::BudgetExceeded,
        format!("{reference:?}: image exceeds the asset byte budget"),
    )
}

fn decode_error(reference: &str, error: &PostProcessError) -> SessionError {
    let kind = match error.kind() {
        PostProcessErrorKind::Cancelled => Kind::Cancelled,
        PostProcessErrorKind::LimitExceeded(_) | PostProcessErrorKind::Allocation(_) => {
            Kind::BudgetExceeded
        }
        _ => Kind::CompileFailed,
    };
    SessionError::new(kind, format!("{reference:?}: {error}"))
}
