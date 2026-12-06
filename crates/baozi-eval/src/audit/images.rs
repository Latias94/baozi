use baozi_core::{CancellationToken, Image, ImageData, ImageId, Scene, ShadingModel, TextureRole};

use crate::{EvalError, checkpoint};

use super::{
    AuditConfig, AuditReport, AuditSeverity, AuditTarget, ImageAuditEntry, QUALITY_HINT,
    target_hint,
};

const IMAGE_BUDGET_HINT: &str = "baozi convert <in> <out> --target web --max-texture-size 2048";
const KTX2_IDENTIFIER: &[u8; 12] = b"\xabKTX 20\xbb\r\n\x1a\n";

/// Optional caller-supplied metadata for one image, typically from an image header probe.
///
/// Supply rows in scene image order. Each row supplies the reported format, dimensions, and
/// byte count for that image. For omitted rows the auditor reads metadata from [`ImageData`].
/// An external URI or known KTX2 payload in the scene also sets the corresponding flag.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageAuditInput {
    /// Image format name or media type, when known.
    pub format: Option<String>,
    /// Width in pixels, when known.
    pub width: Option<u32>,
    /// Height in pixels, when known.
    pub height: Option<u32>,
    /// Number of payload bytes to count toward image budgets.
    pub encoded_bytes: usize,
    /// Whether the image is only referenced by an external URI.
    pub is_external_uri: bool,
    /// Whether the image uses the KTX2 container format.
    pub is_ktx2: bool,
    /// Whether both dimensions are powers of two. The audit can infer this from known dimensions.
    pub is_power_of_two: Option<bool>,
}

impl ImageAuditInput {
    /// Creates an input with a known byte count and otherwise default metadata.
    pub fn new(encoded_bytes: usize) -> Self {
        Self {
            encoded_bytes,
            ..Self::default()
        }
    }

    /// Records a format name or media type.
    #[must_use]
    pub fn with_format(mut self, format: impl Into<String>) -> Self {
        self.format = Some(format.into());
        self
    }

    /// Records dimensions in pixels and derives the power-of-two status.
    #[must_use]
    pub fn with_dimensions(mut self, width: u32, height: u32) -> Self {
        self.width = Some(width);
        self.height = Some(height);
        self.is_power_of_two = Some(width.is_power_of_two() && height.is_power_of_two());
        self
    }

    /// Sets the number of payload bytes counted toward image budgets.
    #[must_use]
    pub fn with_encoded_bytes(mut self, encoded_bytes: usize) -> Self {
        self.encoded_bytes = encoded_bytes;
        self
    }

    /// Records whether the image is URI-only.
    #[must_use]
    pub fn with_external_uri(mut self, is_external_uri: bool) -> Self {
        self.is_external_uri = is_external_uri;
        self
    }

    /// Records whether the image uses the KTX2 container format.
    #[must_use]
    pub fn with_ktx2(mut self, is_ktx2: bool) -> Self {
        self.is_ktx2 = is_ktx2;
        self
    }

    /// Supplies the known power-of-two status of the dimensions.
    #[must_use]
    pub fn with_power_of_two(mut self, is_power_of_two: bool) -> Self {
        self.is_power_of_two = Some(is_power_of_two);
        self
    }

    fn from_data(data: &ImageData) -> Self {
        match data {
            ImageData::Encoded {
                bytes, media_type, ..
            } => Self {
                format: media_type.clone().or_else(|| {
                    bytes
                        .starts_with(KTX2_IDENTIFIER)
                        .then(|| String::from("image/ktx2"))
                }),
                encoded_bytes: bytes.len(),
                ..Self::default()
            },
            ImageData::Pixels {
                width,
                height,
                format,
                bytes,
            } => Self::new(bytes.len())
                .with_format(format!("{format:?}"))
                .with_dimensions(*width, *height),
            ImageData::External { media_type, .. } => Self {
                format: media_type.clone(),
                is_external_uri: true,
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}

pub(super) fn audit(
    scene: &Scene,
    config: &AuditConfig,
    image_inputs: Option<&[ImageAuditInput]>,
    report: &mut AuditReport,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    let usages = audit_materials(scene, report, cancellation)?;
    report.images.try_reserve_exact(scene.images.len())?;
    let inputs = image_inputs.unwrap_or_default();
    for (index, (image, mut usages)) in scene.images.iter().zip(usages).enumerate() {
        checkpoint(cancellation, index)?;
        if usages.is_empty() {
            usages.push("unbound");
        } else {
            usages.sort_unstable();
        }
        let entry = image_entry(index, image, inputs.get(index), usages);
        audit_image(&entry, config, report);
        report.metrics.total_image_bytes = report
            .metrics
            .total_image_bytes
            .saturating_add(entry.encoded_bytes);
        report.images.push(entry);
    }

    let bytes = report.metrics.total_image_bytes;
    let limit = config.total_image_byte_limit();
    if bytes > limit {
        report.push_finding(
            AuditSeverity::Warning,
            "image.total_byte_budget",
            format!("Image payloads total {bytes} bytes, exceeding the {limit}-byte scene budget."),
            Some(bytes as f64),
            Some(IMAGE_BUDGET_HINT.into()),
        );
    }
    Ok(())
}

fn image_entry(
    index: usize,
    image: &Image,
    input: Option<&ImageAuditInput>,
    usages: Vec<&'static str>,
) -> ImageAuditEntry {
    let input = input
        .cloned()
        .unwrap_or_else(|| ImageAuditInput::from_data(&image.data));
    let is_ktx2 = input.is_ktx2
        || is_ktx2_format(input.format.as_deref())
        || match &image.data {
            ImageData::Encoded {
                bytes, media_type, ..
            } => bytes.starts_with(KTX2_IDENTIFIER) || is_ktx2_format(media_type.as_deref()),
            ImageData::External { media_type, .. } => is_ktx2_format(media_type.as_deref()),
            _ => false,
        };
    ImageAuditEntry {
        index,
        name: image.name.clone(),
        format: input.format,
        width: input.width,
        height: input.height,
        encoded_bytes: input.encoded_bytes,
        is_external_uri: input.is_external_uri || matches!(image.data, ImageData::External { .. }),
        is_ktx2,
        is_power_of_two: input.is_power_of_two.or_else(|| {
            let (width, height) = input.width.zip(input.height)?;
            Some(width.is_power_of_two() && height.is_power_of_two())
        }),
        usages,
    }
}

fn is_ktx2_format(format: Option<&str>) -> bool {
    format.is_some_and(|format| {
        format.eq_ignore_ascii_case("ktx2") || format.eq_ignore_ascii_case("image/ktx2")
    })
}

fn audit_image(image: &ImageAuditEntry, config: &AuditConfig, report: &mut AuditReport) {
    let index = image.index;
    if image.is_external_uri {
        report.push_finding(
            AuditSeverity::Warning,
            "image.external_uri",
            format!("Image {index} is available only through an external URI."),
            None,
            Some(
                "Embed external textures or ensure the sibling paths are present in the delivery."
                    .into(),
            ),
        ).subject = Some(super::AuditSubject::Image(index));
    }
    if image.is_ktx2 {
        report.push_finding(
            AuditSeverity::Info,
            "image.ktx2_untranscodable",
            format!("Image {index} is KTX2 and cannot be decoded by the software codec or repacked on the CPU."),
            None,
            None,
        ).subject = Some(super::AuditSubject::Image(index));
    }
    if image.is_power_of_two == Some(false) {
        report
            .push_finding(
                AuditSeverity::Warning,
                "image.non_power_of_two",
                format!("Image {index} has non-power-of-two dimensions."),
                None,
                Some("Resize or pad the texture to power-of-two dimensions.".into()),
            )
            .subject = Some(super::AuditSubject::Image(index));
    }
    let max_dimension = config.texture_dimension_limit();
    if let Some(dimension) = image
        .width
        .into_iter()
        .chain(image.height)
        .max()
        .filter(|&dimension| dimension > max_dimension)
    {
        report.push_finding(
            AuditSeverity::Warning,
            "image.oversized_dimension",
            format!("Image {index} has a dimension of {dimension} px, exceeding the {max_dimension} px limit."),
            Some(f64::from(dimension)),
            Some(format!("baozi convert <in> <out> --max-texture-size {max_dimension}")),
        ).subject = Some(super::AuditSubject::Image(index));
    }
    let bytes = image.encoded_bytes;
    let limit = config.single_image_byte_limit();
    if bytes > limit {
        report
            .push_finding(
                AuditSeverity::Warning,
                "image.single_byte_budget",
                format!(
                    "Image {index} uses {bytes} bytes, exceeding the {limit}-byte image budget."
                ),
                Some(bytes as f64),
                Some(IMAGE_BUDGET_HINT.into()),
            )
            .subject = Some(super::AuditSubject::Image(index));
    }
    if image.usages == ["unbound"] {
        report
            .push_finding(
                AuditSeverity::Info,
                "image.unbound",
                format!("Image {index} has no material bindings."),
                None,
                None,
            )
            .subject = Some(super::AuditSubject::Image(index));
    }
}

#[derive(Default)]
struct RoleImages {
    first: Option<ImageId>,
    multiple: bool,
}

impl RoleImages {
    fn record(&mut self, image: ImageId) {
        self.multiple |= *self.first.get_or_insert(image) != image;
    }

    fn separate_from(&self, other: &Self) -> bool {
        self.first.is_some()
            && other.first.is_some()
            && (self.first != other.first || self.multiple || other.multiple)
    }
}

fn audit_materials(
    scene: &Scene,
    report: &mut AuditReport,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<Vec<&'static str>>, EvalError> {
    let mut usages = vec![Vec::new(); scene.images.len()];
    let target = report.target;
    for (index, material) in scene.materials.iter().enumerate() {
        checkpoint(cancellation, index)?;
        let mut occlusion = RoleImages::default();
        let mut metallic_roughness = RoleImages::default();
        let mut metallic = RoleImages::default();
        let mut roughness = RoleImages::default();
        for (binding_index, binding) in material.bindings.iter().enumerate() {
            checkpoint(cancellation, binding_index)?;
            let Some(texture) = scene.texture(binding.texture) else {
                continue;
            };
            let Some(image_usages) = usages.get_mut(texture.image.index()) else {
                continue;
            };
            let label = usage_label(binding.role);
            if !image_usages.contains(&label) {
                image_usages.push(label);
            }
            match binding.role {
                TextureRole::Occlusion => occlusion.record(texture.image),
                TextureRole::MetallicRoughness => metallic_roughness.record(texture.image),
                TextureRole::Metallic => metallic.record(texture.image),
                TextureRole::Roughness => roughness.record(texture.image),
                _ => {}
            }
        }

        if matches!(
            target,
            AuditTarget::Unreal | AuditTarget::Godot | AuditTarget::Bevy
        ) && (occlusion.separate_from(&metallic_roughness)
            || occlusion.separate_from(&metallic)
            || occlusion.separate_from(&roughness)
            || metallic.separate_from(&roughness))
        {
            report.push_finding(
                AuditSeverity::Warning,
                "material.unpacked_orm",
                format!("Material {index} uses separate images for channels that can share an occlusion, roughness, and metalness map."),
                None,
                Some(target_hint(target)),
            ).subject = Some(super::AuditSubject::Material(index));
        }
        if target != AuditTarget::None
            && matches!(
                material.shading_model,
                ShadingModel::LegacyPhong | ShadingModel::PbrSpecularGlossiness
            )
        {
            report.push_finding(
                AuditSeverity::Info,
                "material.non_pbr_shading",
                format!("Material {index} uses {:?} shading and may need conversion to metallic-roughness PBR for {target_name}.", material.shading_model, target_name = target.as_str()),
                None,
                Some(QUALITY_HINT.into()),
            ).subject = Some(super::AuditSubject::Material(index));
        }
    }
    Ok(usages)
}

fn usage_label(role: TextureRole) -> &'static str {
    match role {
        TextureRole::BaseColor => "base_color",
        TextureRole::Normal | TextureRole::ClearcoatNormal => "normal",
        TextureRole::MetallicRoughness => "metallic_roughness",
        TextureRole::Occlusion => "occlusion",
        TextureRole::Metallic => "metallic",
        TextureRole::Roughness => "roughness",
        TextureRole::Emissive => "emissive",
        _ => "other",
    }
}
