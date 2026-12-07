use baozi::eval::preview::{
    PreviewClipPlane, PreviewConfig, PreviewError, PreviewInspection, PreviewLayout, PreviewMode,
    PreviewTexture, PreviewTextures, PreviewView, render_scene_preview_with_inspection,
};
use baozi::image_codec::{DecodeLimits, decode_image_rgba8, encode_rgba8_png};
use baozi::postprocess::PostProcessErrorKind;
use baozi::{CancellationToken, EvalError, Scene};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use crate::error;

pub(crate) struct PreviewOptions<'a> {
    pub mode: &'a str,
    pub width: u32,
    pub height: u32,
    pub show_overlay: bool,
    pub ssao: bool,
    pub show_dimensions: bool,
    pub studio_ibl: bool,
    pub orbit: Option<(f64, f64)>,
    pub focus_part: Option<&'a str>,
    pub ghost_alpha: f64,
    pub clip_plane: Option<([f64; 3], f64)>,
}

pub(crate) fn render_png<'py>(
    py: Python<'py>,
    scene: &Scene,
    options: PreviewOptions<'_>,
    cancellation: Option<&CancellationToken>,
) -> PyResult<Bound<'py, PyBytes>> {
    if cancellation.is_some_and(CancellationToken::is_cancelled) {
        return Err(error::preview(py, PreviewError::Cancelled));
    }
    let mode = match options.mode {
        "clay" => PreviewMode::Clay,
        "normals" => PreviewMode::Normals,
        "wireframe" => PreviewMode::Wireframe,
        "part_id" => PreviewMode::PartId,
        "shaded" => PreviewMode::Shaded,
        _ => {
            return Err(PyValueError::new_err(
                "mode must be 'clay', 'normals', 'wireframe', 'part_id', or 'shaded'",
            ));
        }
    };
    let mut config = PreviewConfig::default()
        .with_width(options.width)
        .with_height(options.height)
        .with_mode(mode)
        .with_show_overlay(options.show_overlay)
        .with_ssao(options.ssao)
        .with_show_dimensions(options.show_dimensions)
        .with_studio_ibl(options.studio_ibl);
    if let Some((azimuth_deg, elevation_deg)) = options.orbit {
        let view = PreviewView::orbit_deg(azimuth_deg, elevation_deg)
            .map_err(|err| error::preview(py, err))?;
        config = config.with_layout(PreviewLayout::Single(view));
    }
    if !(0.0..=1.0).contains(&options.ghost_alpha) {
        return Err(error::preview(
            py,
            PreviewError::InvalidConfig("ghost_alpha must be in [0, 1]".into()),
        ));
    }
    let limit = config.budget.max_memory_bytes;
    let focus_bytes = options.focus_part.map_or(0, str::len);
    let mut remaining = limit.checked_sub(focus_bytes).ok_or_else(|| {
        error::preview(
            py,
            PreviewError::BudgetExceeded {
                resource: "memory_bytes",
                requested: focus_bytes,
                limit,
            },
        )
    })?;
    let mut inspection = PreviewInspection::default().with_ghost_alpha(options.ghost_alpha as f32);
    inspection.focus_part = options.focus_part.map(str::to_owned);
    if let Some((normal, offset_m)) = options.clip_plane {
        let plane =
            PreviewClipPlane::new(normal, offset_m).map_err(|err| error::preview(py, err))?;
        inspection = inspection.with_clip_plane(plane);
    }
    let image = py
        .detach(|| {
            let textures = preview_textures(scene, mode, &mut remaining, cancellation)?;
            let config = config.with_budget(config.budget.with_max_memory_bytes(remaining));
            render_scene_preview_with_inspection(
                scene,
                &config,
                &textures,
                &inspection,
                cancellation,
            )
        })
        .map_err(|err| error::preview(py, err))?
        .image;
    let png = py
        .detach(|| encode_rgba8_png(image.width, image.height, &image.rgba))
        .map_err(|err| error::postprocess(py, err, Vec::new()))?;
    if cancellation.is_some_and(CancellationToken::is_cancelled) {
        return Err(error::preview(py, PreviewError::Cancelled));
    }
    Ok(PyBytes::new(py, &png))
}

fn preview_textures(
    scene: &Scene,
    mode: PreviewMode,
    remaining: &mut usize,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewTextures, PreviewError> {
    let mut textures = PreviewTextures::default();
    if mode != PreviewMode::Shaded {
        return Ok(textures);
    }
    let fallback = CancellationToken::new();
    let cancellation = cancellation.unwrap_or(&fallback);
    let limits = DecodeLimits::default();
    for id in PreviewTextures::required_image_ids_for_mode(scene, None, mode, Some(cancellation))? {
        let bounded = limits.with_max_pixel_bytes((*remaining).min(limits.max_pixel_bytes));
        let decoded = scene
            .image(id)
            .map(|image| decode_image_rgba8(image, bounded, cancellation));
        let image = match decoded {
            Some(Ok(image)) => image,
            Some(Err(error)) => match error.kind() {
                PostProcessErrorKind::Cancelled => return Err(PreviewError::Cancelled),
                PostProcessErrorKind::LimitExceeded(_) | PostProcessErrorKind::Allocation(_) => {
                    return Err(EvalError::LimitExceeded("preview texture decode").into());
                }
                _ => {
                    textures.unsupported_images.insert(id);
                    continue;
                }
            },
            None => {
                textures.unsupported_images.insert(id);
                continue;
            }
        };
        *remaining =
            remaining
                .checked_sub(image.bytes.len())
                .ok_or(PreviewError::BudgetExceeded {
                    resource: "memory_bytes",
                    requested: image.bytes.len(),
                    limit: *remaining,
                })?;
        let texture = PreviewTexture::new(image.width, image.height, image.bytes.into_vec())?;
        textures.images.insert(id, texture);
    }
    Ok(textures)
}

#[cfg(test)]
mod tests {
    use baozi::scene::{
        Image, ImageData, LogicalMesh, Material, PbrMetallicRoughness, PixelFormat, Primitive,
        Texture, TextureBinding, TextureRole, TopologyKind,
    };

    use super::*;

    #[test]
    fn valid_preview_textures_that_exceed_the_budget_return_an_error() {
        let mut scene = Scene::new();
        let image = scene.add_image(Image::new(ImageData::Pixels {
            width: 2,
            height: 2,
            format: PixelFormat::Rgba8,
            bytes: vec![255; 16].into(),
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        let mut triangle = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
        );
        triangle.material = Some(scene.add_material(material));
        scene.add_mesh(LogicalMesh::new(vec![triangle]));
        assert!(matches!(
            preview_textures(&scene, PreviewMode::Shaded, &mut 15, None),
            Err(PreviewError::Eval(EvalError::LimitExceeded(
                "preview texture decode"
            )))
        ));
        let textures = preview_textures(&scene, PreviewMode::Shaded, &mut 16, None).unwrap();
        assert!(textures.images.contains_key(&image));
    }
}
