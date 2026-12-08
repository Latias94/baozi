use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::ColorInterpretation;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    ExternalAssetRequest, ExternalAssetResolver, ResolvedImageAsset, ResolvedImageSource,
};
use crate::recipe::TextureDef;

use super::baked::RawPixels;
use super::invalid;
use super::png::{Format, Layout, buffer};

pub(crate) struct BuildAssets<'a> {
    pub(crate) resolver: &'a mut dyn ExternalAssetResolver,
    pub(crate) dependencies: BTreeMap<String, String>,
    images: BTreeMap<String, Arc<ResolvedImageSource>>,
    image_bytes: usize,
}

impl<'a> BuildAssets<'a> {
    pub(crate) fn new(resolver: &'a mut dyn ExternalAssetResolver) -> Self {
        Self {
            resolver,
            dependencies: BTreeMap::new(),
            images: BTreeMap::new(),
            image_bytes: 0,
        }
    }

    pub(crate) fn record(&mut self, logical_ref: String, digest: String) -> Result<(), ModelError> {
        use std::collections::btree_map::Entry;
        match self.dependencies.entry(logical_ref) {
            Entry::Vacant(entry) => {
                entry.insert(digest);
            }
            Entry::Occupied(entry) if *entry.get() != digest => {
                return Err(ModelError::new(
                    ModelErrorKind::ExternalAssetError,
                    format!("asset {:?} changed during compilation", entry.key()),
                ));
            }
            Entry::Occupied(_) => {}
        }
        Ok(())
    }

    pub(crate) fn image(
        &mut self,
        logical_ref: &str,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Arc<ResolvedImageSource>, ModelError> {
        control.check()?;
        if let Some(source) = self.images.get(logical_ref) {
            return Ok(Arc::clone(source));
        }
        ledger.charge_memory(logical_ref.len())?;
        let request = ExternalAssetRequest {
            logical_ref: logical_ref.to_owned(),
            declaring_asset: None,
        };
        let ResolvedImageAsset {
            source,
            content_digest,
            logical_ref,
        } = self.resolver.resolve_image(&request, ledger)?;
        control.check()?;
        source.validate()?;
        self.record(logical_ref, content_digest)?;
        let overhead = size_of::<ResolvedImageSource>() + 5 * size_of::<usize>();
        ledger.charge_memory(overhead)?;
        self.image_bytes += source.byte_len() + request.logical_ref.len() + overhead;
        let source = Arc::new(source);
        self.images.insert(request.logical_ref, Arc::clone(&source));
        Ok(source)
    }

    pub(crate) fn finish(self, ledger: &mut ModelLedger) -> BTreeMap<String, String> {
        drop(self.images);
        ledger.release_memory(self.image_bytes);
        self.dependencies
    }
}

pub(super) fn texture_pixels(
    definition: &TextureDef,
    assets: &mut BuildAssets<'_>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<RawPixels, ModelError> {
    let source = assets.image(
        definition.image_ref().expect("external texture"),
        ledger,
        control,
    )?;
    match (definition, source.as_ref()) {
        (
            TextureDef::ExternalImage { .. },
            ResolvedImageSource::Rgba8 {
                width,
                height,
                pixels,
            },
        ) => {
            ledger.check_texture_dimensions(*width, *height)?;
            let layout = Layout::new(*width, *height, Format::Rgba)?;
            ledger.charge_texture_scratch(layout.pixel_bytes)?;
            let mut bytes = buffer(layout.pixel_bytes)?;
            for row in pixels.chunks_exact(*width as usize * 4) {
                control.check()?;
                bytes.extend_from_slice(row);
            }
            Ok(RawPixels::authored(layout, bytes))
        }
        (
            TextureDef::ExternalSvg {
                width,
                height,
                background,
                ..
            },
            ResolvedImageSource::Svg(text),
        ) => super::svg::rasterize(text, *width, *height, *background, ledger, control)
            .map(RawPixels::authored_rgba),
        (TextureDef::ExternalImage { .. }, _) => {
            Err(invalid("external_image requires RGBA8 image pixels"))
        }
        _ => Err(invalid("external_svg requires SVG source text")),
    }
}

// Interpolating premultiplied linear components keeps transparent edge texels from
// bleeding a hidden color into visible image samples. The result uses straight alpha.
pub(crate) fn sample_rgba(pixels: &[u8], [width, height]: [u32; 2], [u, v]: [f64; 2]) -> [f32; 4] {
    let axis = |coord: f64, size: u32| {
        let index = (coord * f64::from(size) - 0.5).clamp(0.0, f64::from(size - 1));
        let start = index as usize;
        (
            [start, (start + 1).min((size - 1) as usize)],
            index.fract() as f32,
        )
    };
    let ([x0, x1], x) = axis(u, width);
    let ([y0, y1], y) = axis(1.0 - v, height);
    let mut result = [0.0; 4];
    for (row, wy) in [(y0, 1.0 - y), (y1, y)] {
        for (column, wx) in [(x0, 1.0 - x), (x1, x)] {
            let at = (row * width as usize + column) * 4;
            let alpha = f32::from(pixels[at + 3]) / 255.0 * wx * wy;
            for lane in 0..3 {
                result[lane] += ColorInterpretation::srgb_to_linear_channel(
                    f32::from(pixels[at + lane]) / 255.0,
                ) * alpha;
            }
            result[3] += alpha;
        }
    }
    if result[3] > 0.0 {
        let alpha = result[3];
        for channel in &mut result[..3] {
            *channel = (*channel / alpha).clamp(0.0, 1.0);
        }
        result[3] = alpha.min(1.0);
    }
    result
}
