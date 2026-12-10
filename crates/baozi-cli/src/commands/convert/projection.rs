use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use baozi::image_codec::{
    DecodeLimits, DecodedImage, ImageContainerFormat, decode_image_rgba8, inspect_image_data,
};
use baozi::postprocess::ProjectedViewImage;
use baozi::postprocess::{MultiviewViewInput, ProjectMultiviewConfig, ProjectMultiviewPass};
use baozi::scene::{Image, ImageData, ortho_camera::OrthoView};
use baozi::{CancellationToken, ImportLimits, PostProcessError, PostProcessErrorKind};

use crate::cli::{
    ConvertArgs,
    convert::{ProjectionInput, ProjectionInputView},
};

type ViewImages = HashMap<OrthoView, ProjectedViewImage>;

pub(super) fn check_flags(args: &ConvertArgs) -> Result<(), &'static str> {
    if args.project_albedo.is_empty() {
        if !args.project_normal.is_empty() {
            return Err("--project-normal requires --project-albedo.");
        }
        if !args.project_roughness.is_empty() {
            return Err("--project-roughness requires --project-albedo.");
        }
        if args.project_resolution.is_some() {
            return Err("--project-resolution requires --project-albedo.");
        }
        return Ok(());
    }
    if !args.is_gltf_output() {
        return Err("--project-albedo requires .gltf or .glb output.");
    }
    if args.simplify.is_some() {
        return Err("--simplify cannot be combined with --project-albedo.");
    }
    let albedo = unique_views(&args.project_albedo, "duplicate --project-albedo view")?;
    let normal = unique_views(&args.project_normal, "duplicate --project-normal view")?;
    let roughness = unique_views(
        &args.project_roughness,
        "duplicate --project-roughness view",
    )?;
    if !normal.is_subset(&albedo) {
        return Err("Each --project-normal view requires a matching --project-albedo view.");
    }
    if !roughness.is_subset(&albedo) {
        return Err("Each --project-roughness view requires a matching --project-albedo view.");
    }
    Ok(())
}

fn unique_views(
    inputs: &[ProjectionInput],
    duplicate: &'static str,
) -> Result<HashSet<OrthoView>, &'static str> {
    let mut seen = HashSet::new();
    for &view in inputs.iter().flat_map(|input| input.view.views()) {
        if !seen.insert(view) {
            return Err(duplicate);
        }
    }
    Ok(seen)
}

pub(super) fn input_paths(args: &ConvertArgs) -> impl Iterator<Item = &Path> {
    args.project_albedo
        .iter()
        .chain(&args.project_normal)
        .chain(&args.project_roughness)
        .map(|input| input.path.as_path())
}

pub(super) fn load(
    args: &ConvertArgs,
    limits: ImportLimits,
    cancellation: &CancellationToken,
) -> Result<Option<ProjectMultiviewPass>, Box<dyn Error>> {
    use OrthoView::{Back, Bottom, Front, Left, Right, Top};

    check_flags(args)?;
    if args.project_albedo.is_empty() {
        return Ok(None);
    }
    let mut config = ProjectMultiviewConfig::new();
    if let Some(resolution) = args.project_resolution {
        config = config.with_resolution(resolution);
    }
    let import_bytes =
        usize::try_from(limits.max_total_bytes.min(limits.max_image_bytes)).unwrap_or(usize::MAX);
    let peak_bytes = config.max_peak_bytes().min(import_bytes);
    let decode = DecodeLimits::from_import_limits(limits);
    let decode = decode.with_max_pixel_bytes(decode.max_pixel_bytes.min(peak_bytes));
    let mut loader = ViewLoader {
        decode,
        remaining_peak: peak_bytes,
        remaining_encoded: import_bytes,
        cancellation,
    };
    let mut albedo = loader.load_channel(&args.project_albedo)?;
    let mut normal = loader.load_channel(&args.project_normal)?;
    let mut roughness = loader.load_channel(&args.project_roughness)?;
    let views = [Front, Back, Left, Right, Top, Bottom]
        .into_iter()
        .filter_map(|view| {
            let mut input = MultiviewViewInput::new(view, albedo.remove(&view)?);
            if let Some(image) = normal.remove(&view) {
                input = input.with_normal(image);
            }
            if let Some(image) = roughness.remove(&view) {
                input = input.with_roughness(image);
            }
            Some(input)
        });

    check_cancelled(cancellation)?;
    let cancellation = cancellation.clone();
    let pass = ProjectMultiviewPass::new(config.with_views(views)).with_image_decoder(
        move |image, remaining, context| {
            context.check_cancelled()?;
            let limits = decode.with_max_pixel_bytes(decode.max_pixel_bytes.min(remaining));
            let decoded = decode_image_rgba8(image, limits, &cancellation)?;
            context.check_cancelled()?;
            ProjectedViewImage::from_rgba8(decoded.width, decoded.height, decoded.bytes)
        },
    );
    Ok(Some(pass))
}

struct ViewLoader<'a> {
    decode: DecodeLimits,
    remaining_peak: usize,
    remaining_encoded: usize,
    cancellation: &'a CancellationToken,
}

impl ViewLoader<'_> {
    fn load_channel(&mut self, inputs: &[ProjectionInput]) -> Result<ViewImages, Box<dyn Error>> {
        let mut views = HashMap::new();
        for input in inputs {
            self.load_input(input, &mut views)
                .map_err(|error| format!("projection image {}: {error}", input.path.display()))?;
        }
        Ok(views)
    }

    fn load_input(
        &mut self,
        input: &ProjectionInput,
        views: &mut ViewImages,
    ) -> Result<(), Box<dyn Error>> {
        let max_input = self
            .decode
            .max_input_bytes
            .min(self.remaining_encoded)
            .min(self.remaining_peak);
        let bytes = read_source(&input.path, max_input, self.cancellation)?;
        self.remaining_encoded -= bytes.len();
        let pixel_budget = self
            .decode
            .max_pixel_bytes
            .min(self.remaining_peak - bytes.len());
        let image = Image::new(ImageData::Encoded {
            bytes: bytes.into(),
            media_type: None,
            uri: None,
        });
        let metadata = inspect_image_data(&image.data);
        if !matches!(
            metadata.format,
            ImageContainerFormat::Png | ImageContainerFormat::Jpeg | ImageContainerFormat::WebP
        ) {
            return Err("expected a PNG, JPEG, or WebP image".into());
        }
        if matches!(input.view, ProjectionInputView::Grid4) {
            if let Some((width, height)) = metadata.width.zip(metadata.height) {
                check_grid_size(width, height)?;
            }
            if let Some(bytes) = metadata.decoded_rgba_bytes_estimate {
                check_grid_peak(bytes, self.remaining_peak)?;
            }
        }
        let limits = self.decode.with_max_pixel_bytes(pixel_budget);
        let decoded = decode_image_rgba8(&image, limits, self.cancellation)?;
        drop(image);

        let stored = decoded.bytes.len();
        ImportLimits::check_bytes(
            "decoded projection image bytes",
            stored as u64,
            self.remaining_peak as u64,
        )?;
        match input.view {
            ProjectionInputView::Single(view) => {
                views.insert(
                    view,
                    ProjectedViewImage::from_rgba8(decoded.width, decoded.height, decoded.bytes)?,
                );
            }
            ProjectionInputView::Grid4 => {
                check_grid_size(decoded.width, decoded.height)?;
                check_grid_peak(stored as u64, self.remaining_peak)?;
                split_grid(decoded, input.view.views(), views, self.cancellation)?;
            }
        }
        self.remaining_peak -= stored;
        Ok(())
    }
}

fn read_source(
    path: &Path,
    max_bytes: usize,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, Box<dyn Error>> {
    check_cancelled(cancellation)?;
    if !fs::metadata(path)?.is_file() {
        return Err("expected a regular image file".into());
    }
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err("expected a regular image file".into());
    }
    ImportLimits::check_bytes(
        "encoded projection image bytes",
        metadata.len(),
        max_bytes as u64,
    )?;
    let len = usize::try_from(metadata.len()).map_err(|_| "image is too large")?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len)?;
    bytes.resize(len, 0);
    for chunk in bytes.chunks_mut(64 * 1024) {
        check_cancelled(cancellation)?;
        file.read_exact(chunk)?;
    }
    if file.read(&mut [0])? != 0 {
        return Err("image grew while reading".into());
    }
    Ok(bytes)
}

fn check_grid_size(width: u32, height: u32) -> Result<(), &'static str> {
    if width.is_multiple_of(2) && height.is_multiple_of(2) {
        Ok(())
    } else {
        Err("grid4 requires even image width and height")
    }
}

fn check_grid_peak(bytes: u64, available: usize) -> Result<(), baozi::ImportError> {
    ImportLimits::check_bytes(
        "grid4 split peak bytes",
        bytes.saturating_mul(2),
        available as u64,
    )
}

fn split_grid(
    decoded: DecodedImage,
    quadrants: &[OrthoView],
    views: &mut ViewImages,
    cancellation: &CancellationToken,
) -> Result<(), PostProcessError> {
    let width = decoded.width / 2;
    let height = decoded.height / 2;
    let row_bytes = width as usize * 4;
    for (index, &view) in quadrants.iter().enumerate() {
        check_cancelled(cancellation)?;
        let first_row = (index / 2) * height as usize;
        let first_byte = (index % 2) * row_bytes;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(decoded.bytes.len() / 4)?;
        for row in decoded
            .bytes
            .chunks_exact(row_bytes * 2)
            .skip(first_row)
            .take(height as usize)
        {
            check_cancelled(cancellation)?;
            pixels.extend_from_slice(&row[first_byte..first_byte + row_bytes]);
        }
        views.insert(
            view,
            ProjectedViewImage::from_rgba8(width, height, pixels.into())?,
        );
    }
    Ok(())
}

fn check_cancelled(cancellation: &CancellationToken) -> Result<(), PostProcessError> {
    if cancellation.is_cancelled() {
        return Err(PostProcessErrorKind::Cancelled.into());
    }
    Ok(())
}
