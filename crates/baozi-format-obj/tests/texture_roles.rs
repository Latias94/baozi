mod common;

use baozi_core::{
    AlphaMode, ColorInterpretation, FormatId, MetadataValueRef, ShadingModel,
    TextureChannelSwizzle, TextureRole, Vec2, Vec3,
};
use baozi_format_obj::{FORMAT_ID, ObjFailureCode, ObjImporter};
use baozi_import::{
    ConformancePolicy, FormatSelection, ImportCause, ImportConfigOverlay, ImportLossKind,
    ImportOperationControl, ImportRequest, ImportRequestLayer, LossPolicy, OptionCompileLimits,
    RegistryBuildLimits, RegistryBuilder, ResourceLimits,
};
use baozi_io::{AssetIo, AssetOpenError, AssetPath, AuthorityDomain, MemoryAssetIo, OpenedAsset};
use common::{TestResult, expected_failure, expected_success, import_assets_result_with_policies};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const OBJ: &[u8] =
    b"mtllib materials/paint.mtl\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nf 1/1 2/1 3/1\n";
const IMAGE: &[u8] = b"shared-encoded-image-without-decoding";

fn import_maps(
    statements: &str,
    policy: LossPolicy,
) -> TestResult<Result<baozi_import::ImportReport, baozi_import::ImportFailure>> {
    let mtl = format!("newmtl paint\n{statements}\n");
    import_assets_result_with_policies(
        "model.obj",
        [
            ("model.obj", OBJ),
            ("materials/paint.mtl", mtl.as_bytes()),
            ("textures/shared.png", IMAGE),
        ],
        ResourceLimits::default(),
        None,
        ConformancePolicy::Strict,
        policy,
        ImportOperationControl::default(),
    )
}

#[test]
fn four_roles_share_one_encoded_image_and_keep_binding_interpretation() -> TestResult<()> {
    let report = expected_success(import_maps(
        "Kd 0.25 0.5 0.75\nKs 0.2 0.4 0.6\nmap_Kd ../textures/shared.png\nmap_Ks ../textures/shared.png\nmap_d ../textures/shared.png\nbump -bm 0.25 ../textures/shared.png",
        LossPolicy::preserve_or_fail(),
    )?);
    let scene = report.scene();
    assert!(report.diagnostics().is_empty());
    assert!(report.loss_evidence().is_empty());
    assert_eq!(scene.image_count(), 1);
    assert_eq!(scene.material_binding_count(), 4);
    let material = scene.materials().next().unwrap();
    assert_eq!(material.shading_model(), ShadingModel::Phong);
    assert_eq!(material.factors().legacy().unwrap().opacity(), 1.0);
    assert_eq!(material.alpha_mode(), AlphaMode::Blend);
    assert_eq!(
        material.factors().legacy().unwrap().specular(),
        Vec3::new(0.2, 0.4, 0.6)
    );
    assert!(material.factors().pbr_metallic_roughness().is_none());
    let image = scene.images().next().unwrap();
    assert_eq!(image.encoded_bytes(), IMAGE);
    for (binding, (role, channels, color, key, strength)) in material.bindings().zip([
        (
            TextureRole::Diffuse,
            TextureChannelSwizzle::RGBA,
            ColorInterpretation::SrgbColor,
            "map_Kd",
            1.0,
        ),
        (
            TextureRole::Specular,
            TextureChannelSwizzle::RGB,
            ColorInterpretation::SrgbColor,
            "map_Ks",
            1.0,
        ),
        (
            TextureRole::Opacity,
            TextureChannelSwizzle::RED,
            ColorInterpretation::Data,
            "map_d",
            1.0,
        ),
        (
            TextureRole::Height,
            TextureChannelSwizzle::RED,
            ColorInterpretation::Data,
            "bump",
            0.25,
        ),
    ]) {
        assert_eq!(binding.role(), role);
        assert_eq!(binding.channel_mapping(), channels);
        assert_eq!(binding.color_interpretation(), color);
        assert_eq!(binding.source_key(), Some(key));
        assert_eq!(binding.strength().get(), strength);
        assert_eq!(binding.texture().image().id(), image.id());
    }
    Ok(())
}

#[test]
fn effective_opacity_binding_blends_even_when_the_final_dissolve_is_one() -> TestResult<()> {
    for statements in [
        "map_d ../textures/shared.png",
        "d 1\nmap_d ../textures/shared.png",
        "map_d ../textures/shared.png\nd 1",
        "d 0.25\nmap_d ../textures/shared.png\nTr 0",
        "map_d missing.png\nmap_d ../textures/shared.png\nd 1",
    ] {
        let report = expected_success(import_maps(statements, LossPolicy::preserve_or_fail())?);
        let material = report.scene().materials().next().unwrap();
        assert!(report.diagnostics().is_empty(), "{statements}");
        assert_eq!(material.factors().legacy().unwrap().opacity(), 1.0);
        assert_eq!(material.alpha_mode(), AlphaMode::Blend, "{statements}");
        assert_eq!(material.binding_count(), 1);
        assert_eq!(
            material.bindings().next().unwrap().role(),
            TextureRole::Opacity
        );
    }
    for keyword in ["map_Kd", "map_Ks", "bump"] {
        let report = expected_success(import_maps(
            &format!("{keyword} ../textures/shared.png\nd 1"),
            LossPolicy::preserve_or_fail(),
        )?);
        let material = report.scene().materials().next().unwrap();
        assert_eq!(material.binding_count(), 1);
        assert_eq!(material.alpha_mode(), AlphaMode::Opaque, "{keyword}");
    }
    Ok(())
}

#[test]
fn height_strength_is_finite_signed_and_bump_aliases_replace_one_slot() -> TestResult<()> {
    let report = expected_success(import_maps(
        "bump -bm 0.25 missing.png\nmap_Kd ../textures/shared.png\nmap_bump -bm -2 -o 0.25 -s 2 ../textures/shared.png",
        LossPolicy::preserve_or_fail(),
    )?);
    let bindings = report
        .scene()
        .materials()
        .next()
        .unwrap()
        .bindings()
        .collect::<Vec<_>>();
    assert_eq!(bindings.len(), 2);
    assert_eq!(bindings[0].role(), TextureRole::Diffuse);
    let height = bindings[1];
    assert_eq!(height.role(), TextureRole::Height);
    assert_eq!(height.source_key(), Some("map_bump"));
    assert_eq!(height.strength().get(), -2.0);
    assert_eq!(height.transform().offset(), Vec2::new(0.25, 0.0));
    assert_eq!(height.transform().scale(), Vec2::new(2.0, 1.0));
    assert!(report.diagnostics().is_empty());
    assert!(report.loss_evidence().is_empty());
    for strength in ["-0", "0", "1e-45", "3.4028235e38", "-3.4028235e38"] {
        let report = expected_success(import_maps(
            &format!("bump -bm {strength} ../textures/shared.png"),
            LossPolicy::preserve_or_fail(),
        )?);
        let binding = report
            .scene()
            .materials()
            .next()
            .unwrap()
            .bindings()
            .next()
            .unwrap();
        assert_eq!(
            binding.strength().get().to_bits(),
            strength.parse::<f32>()?.to_bits()
        );
    }
    Ok(())
}

#[test]
fn last_map_wins_and_surviving_bindings_follow_statement_order() -> TestResult<()> {
    let report = expected_success(import_maps(
        "map_Kd missing.png\nmap_d ../textures/shared.png\nmap_Kd -s 2 ../textures/shared.png",
        LossPolicy::preserve_or_fail(),
    )?);
    assert!(report.diagnostics().is_empty());
    let material = report.scene().materials().next().unwrap();
    assert_eq!(
        material
            .bindings()
            .map(|binding| binding.role())
            .collect::<Vec<_>>(),
        [TextureRole::Opacity, TextureRole::Diffuse]
    );
    assert_eq!(report.scene().image_count(), 1);
    let metadata = report
        .scene()
        .metadata_entries()
        .find(|entry| entry.key() == "obj:map_kd")
        .unwrap();
    assert_eq!(
        metadata.value(),
        MetadataValueRef::String("-s 2 ../textures/shared.png")
    );
    Ok(())
}

#[test]
fn missing_images_need_loss_authority_for_each_new_role() -> TestResult<()> {
    for keyword in ["map_Ks", "map_d", "bump", "map_bump"] {
        let source = format!("{keyword} missing.png");
        let failure = expected_failure(import_maps(&source, LossPolicy::preserve_or_fail())?);
        assert!(matches!(failure.cause(), ImportCause::Scope(_)));
        let report = expected_success(import_maps(
            &source,
            LossPolicy::preserve_or_fail().allow(ImportLossKind::OptionalDependencyUnavailable),
        )?);
        assert_eq!(report.scene().image_count(), 0);
        assert_eq!(report.scene().material_binding_count(), 0);
        assert_eq!(
            report.scene().materials().next().unwrap().alpha_mode(),
            AlphaMode::Opaque
        );
        assert_eq!(report.optional_dependency_evidence().len(), 1);
        assert_eq!(
            report.optional_dependency_evidence()[0]
                .normalized_path()
                .as_str(),
            "materials/missing.png"
        );
    }
    Ok(())
}

#[test]
fn malformed_acquired_maps_are_terminal_before_any_omission() -> TestResult<()> {
    for source in [
        "map_Ks -s NaN x.png",
        "map_d -clamp maybe x.png",
        "bump -bm inf x.png",
        "map_bump -bm",
        "map_d",
    ] {
        let failure = expected_failure(import_maps(
            source,
            LossPolicy::preserve_or_fail()
                .allow(ImportLossKind::OptionalDependencyUnavailable)
                .allow(ImportLossKind::SourceSemanticLoss),
        )?);
        let ImportCause::Format(envelope) = failure.cause() else {
            panic!(
                "expected malformed acquired MTL failure for {source}: {:?}",
                failure.cause()
            );
        };
        assert_eq!(envelope.code(), ObjFailureCode::InvalidStatement.as_str());
        assert!(failure.loss_evidence().is_empty());
    }
    Ok(())
}

#[test]
fn other_recognized_map_options_keep_explicit_loss_policy() -> TestResult<()> {
    for keyword in ["map_Ks", "map_d", "bump", "map_bump"] {
        let source = format!("{keyword} -mm 0 1 ../textures/shared.png");
        let failure = expected_failure(import_maps(&source, LossPolicy::preserve_or_fail())?);
        assert_eq!(failure.loss_evidence().len(), 1);
        let report = expected_success(import_maps(
            &source,
            LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss),
        )?);
        assert_eq!(report.scene().material_binding_count(), 1);
        assert_eq!(report.loss_evidence().len(), 1);
        assert!(
            report
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code().as_str() == "obj.mtl_texture_range_omitted")
        );
    }
    Ok(())
}

#[derive(Debug)]
struct CountingIo {
    inner: MemoryAssetIo,
    image_opens: AtomicUsize,
}

impl AssetIo for CountingIo {
    fn authority_domain(&self) -> AuthorityDomain {
        self.inner.authority_domain()
    }
    fn open(&self, path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
        if path.as_str() == "textures/shared.png" {
            self.image_opens.fetch_add(1, Ordering::Relaxed);
        }
        self.inner.open(path)
    }
}

#[test]
fn shared_image_is_opened_and_retained_once_across_materials_and_roles() -> TestResult<()> {
    let obj = b"mtllib materials/paint.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl first\nf 1 2 3\nusemtl second\nf 1 2 3\n";
    let mtl = b"newmtl first\nmap_Kd ../textures/shared.png\nmap_d ../textures/shared.png\nnewmtl second\nmap_Ks ../textures/shared.png\nbump ../textures/shared.png\n";
    let io = CountingIo {
        inner: MemoryAssetIo::new(),
        image_opens: AtomicUsize::new(0),
    };
    for (path, bytes) in [
        ("model.obj", obj.as_slice()),
        ("materials/paint.mtl", mtl.as_slice()),
        ("textures/shared.png", IMAGE),
    ] {
        io.inner
            .try_insert(AssetPath::new(path)?, Arc::<[u8]>::from(bytes))?;
    }
    let mut registry = RegistryBuilder::new();
    registry.register(ObjImporter)?;
    let registry = registry.freeze(RegistryBuildLimits::default())?;
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default()
            .with_format_selection(FormatSelection::Forced(FormatId::new(FORMAT_ID)?)),
    ));
    let report = registry
        .plan(&request, OptionCompileLimits::default())?
        .read_asset(
            &io,
            AssetPath::new("model.obj")?,
            ImportOperationControl::default(),
        )?;
    assert_eq!(io.image_opens.load(Ordering::Relaxed), 1);
    assert_eq!(report.scene().image_count(), 1);
    assert_eq!(report.scene().material_binding_count(), 4);
    assert_eq!(
        report.scene().images().next().unwrap().encoded_bytes(),
        IMAGE
    );
    Ok(())
}
