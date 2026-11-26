use baozi::import::{AssetHandle, ImportErrorKind, IoError, PathError};
use baozi::scene::{
    AlphaMode, BlendMode, ColorInterpretation, ImageData, Material, MetadataValue, ShadingModel,
    TextureAddressMode, TextureChannel, TextureChannelSwizzle, TextureRole,
};
use baozi::{
    AssetIo, AssetPath, ImportError, ImportLimits, ImportMode, ImportReport, Importer,
    MemoryAssetIo, Vec2,
};

const OBJ_PATH: &str = "models/model.obj";
const MTL_PATH: &str = "models/materials/paint.mtl";
const OBJ: &[u8] = b"mtllib materials/paint.mtl\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0.25 0.75\nf 1/1 2/1 3/1\n";
const TILE: &[u8] = b"encoded tile";

fn import_mtl(
    importer: Importer,
    mtl: &[u8],
    sidecars: &[(&str, &[u8])],
) -> Result<ImportReport, ImportError> {
    import_obj(importer, OBJ, mtl, sidecars)
}

fn import_obj(
    importer: Importer,
    obj: &[u8],
    mtl: &[u8],
    sidecars: &[(&str, &[u8])],
) -> Result<ImportReport, ImportError> {
    importer.read_asset(
        &bundle(obj, mtl, sidecars),
        &AssetPath::new(OBJ_PATH).unwrap(),
    )
}

fn bundle(obj: &[u8], mtl: &[u8], sidecars: &[(&str, &[u8])]) -> MemoryAssetIo {
    let mut io = MemoryAssetIo::new();
    for (path, bytes) in [(OBJ_PATH, obj), (MTL_PATH, mtl)]
        .into_iter()
        .chain(sidecars.iter().copied())
    {
        io.insert(AssetPath::new(path).unwrap(), bytes);
    }
    io
}

fn material<'a>(report: &'a ImportReport, name: &str) -> &'a Material {
    report
        .scene
        .materials
        .iter()
        .find(|material| material.name.as_deref() == Some(name))
        .unwrap()
}

#[test]
fn color_shorthand_preserves_legacy_factors_and_last_valid_opacity() {
    let mtl = b"\xef\xbb\xbfnewmtl paint\r\nKa 0.125 0.5\rKd 0.25 0.5\nKs 0.75\nKe 0.125\nNs 16\nNi 1.4\nillum 2\nd 0.5\nTr 0\n";
    let report = import_mtl(Importer::default().with_mode(ImportMode::Strict), mtl, &[]).unwrap();
    assert!(report.diagnostics.is_empty());
    let paint = material(&report, "paint");
    let legacy = paint.legacy.unwrap();
    assert_eq!(paint.shading_model, ShadingModel::LegacyPhong);
    assert_eq!(legacy.ambient, [0.125, 0.5, 0.125]);
    assert_eq!(legacy.diffuse, [0.25, 0.5, 0.25]);
    assert_eq!(legacy.specular, [0.75; 3]);
    assert_eq!(legacy.emissive, [0.125; 3]);
    assert_eq!(paint.emissive, legacy.emissive);
    assert_eq!(legacy.shininess, 16.0);
    assert_eq!(legacy.opacity, 1.0);
    assert_eq!(legacy.optical_density, Some(1.4));
    assert_eq!(paint.ior, Some(1.4));
    assert_eq!(paint.alpha_mode, AlphaMode::Opaque);
    assert_eq!(
        paint.metadata.get("obj:illum"),
        Some(&MetadataValue::Int(2))
    );
}

#[test]
fn lenient_declarations_keep_preceding_values_and_strict_errors_point_to_mtl() {
    let mtl = b"newmtl paint\nKd 0.125 0.25 0.375\nKd 0.5 NaN\nmap_Kd -clamp maybe unused.png\nunknown declaration\n";
    let report = import_mtl(Importer::default(), mtl, &[]).unwrap();
    let paint = material(&report, "paint");
    assert_eq!(paint.legacy.unwrap().diffuse, [0.125, 0.25, 0.375]);
    assert!(paint.bindings.is_empty());
    assert_eq!(report.diagnostics.len(), 3);
    for (diagnostic, (line, code)) in report.diagnostics.iter().zip([
        (3, "obj.mtl_bad_float"),
        (4, "obj.mtl_bad_map"),
        (5, "obj.mtl_unknown_statement"),
    ]) {
        let location = diagnostic.location.as_ref().unwrap();
        assert_eq!(location.path.as_ref().unwrap().as_str(), MTL_PATH);
        assert_eq!(location.line, Some(line));
        assert_eq!(diagnostic.code, code);
    }

    let error =
        import_mtl(Importer::default().with_mode(ImportMode::Strict), mtl, &[]).unwrap_err();
    let ImportErrorKind::InvalidData {
        location: Some(location),
        ..
    } = error.kind()
    else {
        panic!("unexpected error: {error}");
    };
    assert_eq!(location.path.as_ref().unwrap().as_str(), MTL_PATH);
    assert_eq!(location.line, Some(3));
}

#[test]
fn maps_use_typed_roles_with_a_shared_image_and_two_sampling_states() {
    let mtl = br#"newmtl paint
Kd 0.25 0.5
Pr 0.35
Pm 0.65
Ps 0.2
map_Ka ../textures/tile.png
map_Kd -o 4 8 0 -o -0.25 -s -2 0.5 1 -clamp on \
 ../textures/tile.png
map_Ks ../textures/tile.png
map_Ke ../textures/./tile.png
map_d -imfchan m ../textures/tile.png
map_bump discarded.png
bump -bm -0.5 -imfchan b ../textures/tile.png
norm discarded.png
map_Kn -clamp on ../textures/tile.png
map_Ns -imfchan g ../textures/tile.png
map_Pr ../textures/tile.png
map_Pm ../textures/tile.png
disp ../textures/tile.png
"#;
    let report = import_mtl(
        Importer::default().with_mode(ImportMode::Strict),
        mtl,
        &[("models/textures/tile.png", TILE)],
    )
    .unwrap();
    assert!(report.diagnostics.is_empty());
    let paint = material(&report, "paint");
    assert_eq!(paint.shading_model, ShadingModel::PbrMetallicRoughness);
    let pbr = paint.pbr_metallic_roughness.unwrap();
    assert_eq!(pbr.base_color, [0.25, 0.5, 0.25, 1.0]);
    assert_eq!(pbr.roughness, 0.35);
    assert_eq!(pbr.metallic, 0.65);
    assert_eq!(paint.sheen.unwrap().color, [0.2; 3]);
    assert_eq!(paint.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));

    let roles = [
        TextureRole::Ambient,
        TextureRole::BaseColor,
        TextureRole::Specular,
        TextureRole::Emissive,
        TextureRole::Opacity,
        TextureRole::Height,
        TextureRole::Normal,
        TextureRole::Shininess,
        TextureRole::Roughness,
        TextureRole::Metallic,
        TextureRole::Displacement,
    ];
    assert!(paint.bindings.iter().map(|binding| binding.role).eq(roles));
    let [ambient, base, _, _, opacity, height, normal, shine, ..] = paint.bindings.as_slice()
    else {
        panic!("expected all MTL map roles");
    };
    assert_eq!(base.transform.offset, Vec2::new(-0.25, 0.0));
    assert_eq!(base.transform.scale, Vec2::new(-2.0, 0.5));
    assert_eq!(base.color_interpretation, ColorInterpretation::SrgbColor);
    assert_eq!(normal.color_interpretation, ColorInterpretation::Data);
    assert_eq!(height.strength, -0.5);
    assert_eq!(
        height.swizzle,
        TextureChannelSwizzle::One([TextureChannel::Blue])
    );
    assert_eq!(
        opacity.swizzle,
        TextureChannelSwizzle::One([TextureChannel::Alpha])
    );
    assert_eq!(
        shine.swizzle,
        TextureChannelSwizzle::One([TextureChannel::Green])
    );

    let scene = &report.scene;
    assert_eq!(
        (
            scene.images.len(),
            scene.samplers.len(),
            scene.textures.len()
        ),
        (1, 2, 2)
    );
    assert_eq!(opacity.texture, ambient.texture);
    assert_eq!(normal.texture, base.texture);
    assert_ne!(base.texture, ambient.texture);
    let clamped = &scene[scene[base.texture].sampler.unwrap()];
    assert_eq!(clamped.address_u, TextureAddressMode::Decal);
    assert_eq!(clamped.address_v, TextureAddressMode::Decal);
    assert_eq!(clamped.address_w, TextureAddressMode::Repeat);
    let ImageData::Encoded {
        bytes,
        uri,
        media_type,
    } = &scene.images[0].data
    else {
        panic!("expected encoded image data");
    };
    assert_eq!(bytes.as_ref(), TILE);
    assert_eq!(uri.as_deref(), Some("../textures/tile.png"));
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert_eq!(report.loaded_assets.len(), 3);
}

#[test]
fn libraries_share_resolved_resources_and_keep_the_first_definition() {
    let obj = b"mtllib materials/paint.mtl\nmtllib alternatives/second.mtl\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nusemtl trim\nf 1 3 2\n";
    let mtl =
        b"newmtl paint\nmap_d discarded.png\nnewmtl paint\nKd 0.25\nmap_Kd ../textures/tile.png\n";
    let other = b"newmtl paint\nmap_Ks shadowed.png\nnewmtl trim\nmap_Pm ../textures/tile.png\n";
    let report = import_obj(
        Importer::default(),
        obj,
        mtl,
        &[
            ("models/alternatives/second.mtl", other),
            ("models/textures/tile.png", TILE),
        ],
    )
    .unwrap();
    let paint = material(&report, "paint");
    let trim = material(&report, "trim");
    assert_eq!(paint.legacy.unwrap().diffuse, [0.25; 3]);
    assert_eq!(paint.alpha_mode, AlphaMode::Opaque);
    assert_eq!(paint.bindings.len(), 1);
    assert_eq!(paint.bindings[0].role, TextureRole::Diffuse);
    assert_eq!(trim.bindings[0].texture, paint.bindings[0].texture);
    assert_eq!(trim.pbr_metallic_roughness.unwrap().metallic, 1.0);
    assert_eq!(
        (report.scene.images.len(), report.scene.samplers.len()),
        (1, 1)
    );
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "obj.mtl_duplicate_material");
}

#[test]
fn missing_images_are_external_only_in_lenient_mode() {
    let mtl = b"newmtl paint\nmap_Kd ../textures/missing.png\nmap_d ../textures/./missing.png\n";
    let report = import_mtl(Importer::default(), mtl, &[]).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "obj.mtl_missing_image");
    assert_eq!(report.scene.images.len(), 1);
    assert_eq!(
        report.scene.images[0].data,
        ImageData::External {
            uri: "models/textures/missing.png".to_owned(),
            media_type: Some("image/png".to_owned()),
        }
    );
    let paint = material(&report, "paint");
    assert_eq!(paint.bindings.len(), 2);
    assert_eq!(paint.bindings[0].texture, paint.bindings[1].texture);

    let error =
        import_mtl(Importer::default().with_mode(ImportMode::Strict), mtl, &[]).unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::Asset { source: IoError::Io(io), .. } if io.kind() == std::io::ErrorKind::NotFound)
    );
}

#[test]
fn lenient_unrepresentable_map_options_keep_supported_values() {
    let mtl = br#"newmtl paint
map_d -o 0.25 0 2 -imfchan l "../textures/tile #1.png" # comment
"#;
    let sidecars = [("models/textures/tile #1.png", TILE)];
    let report = import_mtl(Importer::default(), mtl, &sidecars).unwrap();
    let binding = &material(&report, "paint").bindings[0];
    assert_eq!(binding.transform.offset, Vec2::new(0.25, 0.0));
    assert_eq!(binding.swizzle, TextureChannelSwizzle::RED);
    assert!(report.diagnostics.iter().map(|item| item.code).eq([
        "obj.mtl_texture_w_omitted",
        "obj.mtl_texture_channel_omitted",
    ]));
    let error = import_mtl(
        Importer::default().with_mode(ImportMode::Strict),
        mtl,
        &sidecars,
    )
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
}

#[test]
fn lenient_images_propagate_paths_and_resource_limits() {
    let escape = b"newmtl paint\nmap_Kd ../../../escape.png\n";
    let error = import_mtl(Importer::default(), escape, &[]).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::Reference {
            source: IoError::Path(PathError::Escape),
            ..
        }
    ));

    let mtl = b"newmtl paint\nmap_Kd ../textures/tile.png\n";
    let sidecars = [("models/textures/tile.png", TILE)];
    struct DenyReferences(MemoryAssetIo, &'static str);
    impl AssetIo for DenyReferences {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            self.0.open(path)
        }

        fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
            if origin.as_str() == self.1 {
                return Err(IoError::ExternalDenied);
            }
            self.0.resolve(origin, reference)
        }
    }
    for origin in [OBJ_PATH, MTL_PATH] {
        let error = Importer::default()
            .read_asset(
                &DenyReferences(bundle(OBJ, mtl, &sidecars), origin),
                &AssetPath::new(OBJ_PATH).unwrap(),
            )
            .unwrap_err();
        assert!(matches!(error.io_error(), Some(IoError::ExternalDenied)));
    }
    let detached = Importer::default().read_bytes(OBJ_PATH, OBJ).unwrap();
    assert!(
        detached
            .diagnostics
            .iter()
            .any(|warning| warning.code == "obj.mtl_unavailable")
    );

    for (limits, resource) in [
        (
            ImportLimits {
                max_image_bytes: TILE.len() as u64 - 1,
                ..ImportLimits::default()
            },
            "image bytes",
        ),
        (
            ImportLimits {
                max_files: 2,
                ..ImportLimits::default()
            },
            "files",
        ),
    ] {
        let error =
            import_mtl(Importer::default().with_limits(limits), mtl, &sidecars).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: actual, .. } if *actual == resource)
        );
    }
}
