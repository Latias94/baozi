use baozi::formats::obj::ObjMaterialOptions;
use baozi::import::{AssetHandle, ImportErrorKind, IoError, PathError};
use baozi::scene::{
    AlphaMode, BlendMode, ColorInterpretation, ImageData, LegacyMaterial, Material, MetadataValue,
    ShadingModel, TextureAddressMode, TextureChannel, TextureChannelSwizzle, TextureRole,
};
use baozi::{
    AssetIo, AssetPath, ImageLoadPolicy, ImportError, ImportLimits, ImportMode, ImportReport,
    Importer, MemoryAssetIo, Severity, Vec2,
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
    let mtl = b"\xef\xbb\xbfnewmtl paint\r\nKa 0.125 0.5\rKd 0.25 0.5\nKs 0.75\nKe 0.125\nTf 0.25 0.5 0.75\nNs 16\nNi 1.4\nillum 2\nd 0.5\nTr 0\n";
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
    assert_eq!(
        paint.metadata.get("obj:transmission_filter"),
        Some(&MetadataValue::Vec3([0.25, 0.5, 0.75]))
    );
}

#[test]
fn reflection_sharpness_is_preserved_without_changing_shading() {
    let importer = || Importer::default().with_mode(ImportMode::Strict);
    let mtl = "newmtl paint\nNs 16\nillum 2\n";
    let baseline = import_mtl(importer(), mtl.as_bytes(), &[]).unwrap();
    for (value, expected) in [("0", 0.0), ("60", 60.0), ("80.5", 80.5), ("1000", 1000.0)] {
        let mtl = format!("{mtl}sharpness {value}\n");
        let report = import_mtl(importer(), mtl.as_bytes(), &[]).unwrap();
        let mut paint = material(&report, "paint").clone();
        assert_eq!(
            paint.metadata.remove("obj:sharpness"),
            Some(MetadataValue::Float(expected))
        );
        assert_eq!(&paint, material(&baseline, "paint"));
        assert!(report.diagnostics.is_empty());
    }
}

#[test]
fn malformed_sharpness_and_unknown_statements_keep_located_diagnostics() {
    for statement in [
        "sharpness",
        "sharpness -0.25",
        "sharpness 1000.25",
        "sharpness NaN",
        "sharpness inf",
        "sharpness 60 80",
        "unsupported 60",
    ] {
        let mtl = format!("newmtl paint\nsharpness 60\n{statement}\n");
        let error = import_mtl(
            Importer::default().with_mode(ImportMode::Strict),
            mtl.as_bytes(),
            &[],
        )
        .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        let location = error.location().unwrap();
        assert_eq!(location.path.as_ref().unwrap().as_str(), MTL_PATH);
        assert_eq!(location.line, Some(3));

        let report = import_mtl(Importer::default(), mtl.as_bytes(), &[]).unwrap();
        assert_eq!(
            material(&report, "paint").metadata.get("obj:sharpness"),
            Some(&MetadataValue::Float(60.0))
        );
        assert_eq!(report.diagnostics.len(), 1);
        let warning = &report.diagnostics[0];
        let code = if statement.starts_with("sharpness") {
            "obj.mtl_bad_sharpness"
        } else {
            "obj.mtl_unknown_statement"
        };
        assert_eq!(warning.code, code);
        assert_eq!(warning.location.as_ref().unwrap(), location);
    }
}

#[test]
fn halo_dissolve_preserves_opacity_until_replaced() {
    let importer = || Importer::default().with_mode(ImportMode::Strict);
    let report = import_mtl(importer(), b"newmtl paint\nd -halo 0.375\n", &[]).unwrap();
    let paint = material(&report, "paint");
    assert_eq!(paint.legacy.unwrap().opacity, 0.375);
    assert_eq!(paint.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(
        paint.metadata.get("obj:dissolve_halo"),
        Some(&MetadataValue::Bool(true))
    );

    for replacement in ["d 1", "Tr 0"] {
        let mtl = format!("newmtl paint\nd -halo 0.375\n{replacement}\n");
        let report = import_mtl(importer(), mtl.as_bytes(), &[]).unwrap();
        let paint = material(&report, "paint");
        assert_eq!(paint.legacy.unwrap().opacity, 1.0);
        assert_eq!(paint.alpha_mode, AlphaMode::Opaque);
        assert!(!paint.metadata.contains_key("obj:dissolve_halo"));
    }
}

#[test]
fn pbr_fields_preserve_sheen_rgb_clearcoat_and_anisotropy() {
    let mtl = b"newmtl paint\nPs 0.125 0.25 0.5\nPc 0.75\nPcr 0.25\naniso 0.625\nanisor 0.25\n";
    let report = import_mtl(Importer::default().with_mode(ImportMode::Strict), mtl, &[]).unwrap();
    let paint = material(&report, "paint");
    assert_eq!(paint.shading_model, ShadingModel::PbrMetallicRoughness);
    assert_eq!(paint.sheen.unwrap().color, [0.125, 0.25, 0.5]);
    let clearcoat = paint.clearcoat.unwrap();
    assert_eq!(clearcoat.factor, 0.75);
    assert_eq!(clearcoat.roughness, 0.25);
    let anisotropy = paint.anisotropy.unwrap();
    assert_eq!(anisotropy.strength, 0.625);
    assert_eq!(anisotropy.rotation, std::f32::consts::FRAC_PI_2);
}

#[test]
fn lenient_clearcoat_preserves_thickness_above_the_supported_factor() {
    let mtl = b"newmtl paint\nPc 2\nPcr 0.25\n";
    let report = import_mtl(Importer::default(), mtl, &[]).unwrap();
    let paint = material(&report, "paint");
    let clearcoat = paint.clearcoat.unwrap();
    assert_eq!(clearcoat.factor, 1.0);
    assert_eq!(clearcoat.roughness, 0.25);
    assert_eq!(
        paint.metadata.get("obj:clearcoat_thickness"),
        Some(&MetadataValue::Float(2.0))
    );
    assert_eq!(report.diagnostics[0].code, "obj.mtl_clearcoat_clamped");

    let error =
        import_mtl(Importer::default().with_mode(ImportMode::Strict), mtl, &[]).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::InvalidData { location: Some(location), .. } if location.line == Some(2)
    ));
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
    assert_eq!(report.loaded_assets().count(), 3);
}

#[test]
fn maps_accept_numeric_prefixes_in_unquoted_filenames() {
    let mtl = b"newmtl paint\nmap_Kd 1001 diffuse.png\nmap_Ka 01 wood.png\n";
    let report = import_mtl(
        Importer::default().with_mode(ImportMode::Strict),
        mtl,
        &[
            ("models/materials/1001 diffuse.png", TILE),
            ("models/materials/01 wood.png", TILE),
        ],
    )
    .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = &report.scene;
    let paint = material(&report, "paint");
    for (binding, (role, name)) in paint.bindings.iter().zip([
        (TextureRole::Diffuse, "models/materials/1001 diffuse.png"),
        (TextureRole::Ambient, "models/materials/01 wood.png"),
    ]) {
        assert_eq!(binding.role, role);
        assert_eq!(
            scene[scene[binding.texture].image].name.as_deref(),
            Some(name)
        );
    }
    assert_eq!(paint.bindings.len(), 2);
}

#[test]
fn mixed_case_map_directives_bind_sheen_clearcoat_opacity_and_displacement() {
    use ColorInterpretation::{Data, SrgbColor};
    use TextureChannelSwizzle as Swizzle;
    use TextureRole::{
        BaseColor, Clearcoat, ClearcoatRoughness, Displacement, Opacity, SheenColor,
    };

    let mtl = b"newmtl paint\n\
        MaP_Kd tile.png\n\
        map_Ps tile.png\n\
        mAP_pc tile.png\n\
        MaP_PcR tile.png\n\
        map_d superseded.png\n\
        mAp_Tr -imfchan g tile.png\n\
        MAP_DISP tile.png\n";
    let report = import_mtl(
        Importer::default().with_mode(ImportMode::Strict),
        mtl,
        &[("models/materials/tile.png", TILE)],
    )
    .unwrap();
    assert!(report.diagnostics.is_empty());
    let paint = material(&report, "paint");
    assert_eq!(paint.shading_model, ShadingModel::PbrMetallicRoughness);
    assert_eq!(paint.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(paint.sheen.unwrap().color, [1.; 3]);
    assert_eq!(paint.clearcoat.unwrap().factor, 1.);
    let roles = paint
        .bindings
        .iter()
        .map(|binding| (binding.role, binding.color_interpretation, binding.swizzle));
    assert!(roles.eq([
        (BaseColor, SrgbColor, Swizzle::RGBA),
        (SheenColor, SrgbColor, Swizzle::RGB),
        (Clearcoat, Data, Swizzle::RED),
        (ClearcoatRoughness, Data, Swizzle::RED),
        (Opacity, Data, Swizzle::GREEN),
        (Displacement, Data, Swizzle::RED),
    ]));
    assert_eq!(report.scene.textures.len(), 1);
}

#[test]
fn reflection_maps_preserve_projection_and_reference_without_uv_binding() {
    let mtl = br#"newmtl paint
refl -type cube_top replaced.hdr
MaP_ReFl -type CuBe_ToP "bright top.hdr"
refl -type cube_bottom lower.hdr
refl -type sphere spherical.hdr
"#;
    let report = import_mtl(Importer::default().with_mode(ImportMode::Strict), mtl, &[]).unwrap();
    let paint = material(&report, "paint");
    for (key, reference) in [
        ("obj:reflection_cube_top", "bright top.hdr"),
        ("obj:reflection_cube_bottom", "lower.hdr"),
        ("obj:reflection_sphere", "spherical.hdr"),
    ] {
        assert_eq!(paint.metadata[key], MetadataValue::String(reference.into()));
    }
    assert!(paint.bindings.is_empty());
    assert!(report.scene.images.is_empty());
    assert_eq!(report.loaded_assets().count(), 2);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|warning| warning.code == "obj.mtl_reflection_unbound")
    );
    assert!(
        report
            .diagnostics
            .iter()
            .map(|warning| warning.location.as_ref().unwrap().line)
            .eq([Some(3), Some(4), Some(5)])
    );
}

#[test]
fn lenient_maps_skip_full_mm_and_t_tuples_before_resolving_the_filename() {
    let mtl = b"newmtl paint\nmap_Kd -mm -0.125 1.5 -t -1 0.25 -0.5 -clamp on 01 wood.png\n";
    let sidecars = [("models/materials/01 wood.png", TILE)];
    let report = import_mtl(Importer::default(), mtl, &sidecars).unwrap();
    let scene = &report.scene;
    let binding = &material(&report, "paint").bindings[0];
    let texture = &scene[binding.texture];
    assert_eq!(
        scene[texture.image].name.as_deref(),
        Some("models/materials/01 wood.png")
    );
    assert_eq!(
        scene[texture.sampler.unwrap()].address_u,
        TextureAddressMode::Decal
    );
    assert_eq!(report.loaded_assets().count(), 3);
    assert!(report.diagnostics.iter().map(|warning| warning.code).eq([
        "obj.mtl_unsupported_texture_option",
        "obj.mtl_unsupported_texture_option",
    ]));

    let error = import_mtl(
        Importer::default().with_mode(ImportMode::Strict),
        mtl,
        &sidecars,
    )
    .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::InvalidData { location: Some(location), .. } if location.line == Some(2)
    ));
}

#[test]
fn libraries_share_resolved_resources_and_keep_the_first_definition() {
    let obj = b"mtllib materials/paint.mtl\nmtllib alternatives/second.mtl\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nusemtl trim\nf 1 3 2\n";
    let mtl = b"newmtl paint\nmap_d discarded.png\nnewmtl paint\nKd 0.25\nmap_Kd ../textures/tile.png\nmap_Ks -clamp on ../textures/tile.png\nnewmtl unused\nmap_Kd ../textures/orphan.png\n";
    let other = b"newmtl paint\nmap_Ks shadowed.png\nnewmtl trim\nmap_Pm ../textures/./tile.png\nmap_Ns -clamp on ../textures/tile.png\n";
    let report = import_obj(
        Importer::default(),
        obj,
        mtl,
        &[
            ("models/alternatives/second.mtl", other),
            ("models/textures/tile.png", TILE),
            ("models/textures/orphan.png", TILE),
        ],
    )
    .unwrap();
    let paint = material(&report, "paint");
    let trim = material(&report, "trim");
    assert_eq!(paint.legacy.unwrap().diffuse, [0.25; 3]);
    assert_eq!(paint.alpha_mode, AlphaMode::Opaque);
    assert_eq!(paint.bindings.len(), 2);
    assert_eq!(paint.bindings[0].role, TextureRole::Diffuse);
    assert_eq!(trim.bindings[0].texture, paint.bindings[0].texture);
    assert_eq!(trim.bindings[1].texture, paint.bindings[1].texture);
    assert_ne!(paint.bindings[0].texture, paint.bindings[1].texture);
    assert_eq!(trim.pbr_metallic_roughness.unwrap().metallic, 1.0);
    assert_eq!(
        (
            report.scene.images.len(),
            report.scene.samplers.len(),
            report.scene.textures.len()
        ),
        (1, 2, 2)
    );
    assert_eq!(report.loaded_assets().count(), 4);
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "obj.mtl_duplicate_material");
}

#[test]
fn last_definition_wins_before_opening_any_texture() {
    let first = b"newmtl paint\nKd 0.25\nmap_Kd tile.png\n";
    let second =
        b"newmtl paint\nKd 0.5\nmap_Kd overwritten.png\nnewmtl paint\nKd 0.75\nmap_Kd tile.png\n";
    let importer = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(ObjMaterialOptions {
            last_definition_wins: true,
            ..Default::default()
        });
    for (repeat, diffuse, texture) in [
        (b"".as_slice(), 0.75, "models/overrides/tile.png"),
        (
            b"mtllib materials/./paint.mtl\n".as_slice(),
            0.25,
            "models/materials/tile.png",
        ),
    ] {
        let obj = [OBJ, b"mtllib overrides/second.mtl\n", repeat].concat();
        let io = bundle(
            &obj,
            first,
            &[("models/overrides/second.mtl", second), (texture, TILE)],
        );
        let report = importer
            .read_asset(&io, &AssetPath::new(OBJ_PATH).unwrap())
            .unwrap();
        let paint = material(&report, "paint");
        assert_eq!(paint.legacy.unwrap().diffuse, [diffuse; 3]);
        assert_eq!(paint.bindings.len(), 1);
        assert_eq!(paint.bindings[0].role, TextureRole::Diffuse);
        assert_eq!(
            report
                .loaded_assets()
                .map(AssetPath::as_str)
                .collect::<Vec<_>>(),
            [OBJ_PATH, MTL_PATH, "models/overrides/second.mtl", texture],
        );
        assert!(report.missing_assets().next().is_none());
        assert!(report.diagnostics.is_empty());
    }
}

#[test]
fn diffuse_only_skips_other_map_options_and_does_not_request_their_images() {
    let mtl = b"newmtl paint\nKa 0.25\nmap_Ka ambient.png\nmap_Ks specular.png\nmap_Pm metallic.png\nmap_d -clamp invalid opacity.png\nmap_Kd -o 0.125 0.25 tile.png\n";
    let io = bundle(OBJ, mtl, &[("models/materials/tile.png", TILE)]);
    let source = AssetPath::new(OBJ_PATH).unwrap();
    let importer = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(ObjMaterialOptions {
            diffuse_only_textures: true,
            ..Default::default()
        });
    let report = importer.read_asset(&io, &source).unwrap();
    let paint = material(&report, "paint");
    assert_eq!(paint.legacy.unwrap().ambient, [0.25; 3]);
    assert_eq!(paint.alpha_mode, AlphaMode::Opaque);
    assert_eq!(paint.shading_model, ShadingModel::LegacyPhong);
    let [binding] = paint.bindings.as_slice() else {
        panic!("expected a single diffuse texture");
    };
    assert_eq!(binding.role, TextureRole::Diffuse);
    assert_eq!(binding.transform.offset, Vec2::new(0.125, 0.25));
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.observed_assets.len(), 3);
    assert_eq!(
        report
            .loaded_assets()
            .map(AssetPath::as_str)
            .collect::<Vec<_>>(),
        [OBJ_PATH, MTL_PATH, "models/materials/tile.png"],
    );
    let dependencies = importer.list_dependencies_asset(&io, &source).unwrap();
    assert_eq!(
        dependencies
            .iter()
            .map(|dependency| dependency.reference.as_str())
            .collect::<Vec<_>>(),
        ["materials/paint.mtl", "tile.png"],
    );
}

#[test]
fn unused_mtl_maps_do_not_fail_import_or_consume_sidecar_budget() {
    let mtl = b"newmtl unused\nmap_Kd unreachable.png\nnewmtl paint\nKd 0.25\n";
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let importer = Importer::default()
            .with_mode(mode)
            .with_limits(ImportLimits {
                max_files: 2,
                ..Default::default()
            });
        let report = import_mtl(importer, mtl, &[]).unwrap();
        assert_eq!(report.loaded_assets().count(), 2);
        assert!(report.diagnostics.is_empty());
        assert_eq!(report.scene.materials.len(), 1);
        assert_eq!(
            material(&report, "paint").legacy.unwrap().diffuse,
            [0.25; 3]
        );
        assert!(report.scene.images.is_empty());
        assert!(report.scene.samplers.is_empty());
        assert!(report.scene.textures.is_empty());
    }
}

#[test]
fn missing_images_are_external_only_in_lenient_mode() {
    let mtl = b"newmtl paint\nmap_Kd ../textures/missing.png\nmap_d ../textures/./missing.png\n";
    let obj = [b"mtllib missing.mtl\n".as_slice(), OBJ].concat();
    let report = import_obj(Importer::default(), &obj, mtl, &[]).unwrap();
    assert_eq!(report.diagnostics.len(), 2);
    assert_eq!(report.diagnostics[1].code, "obj.mtl_missing_image");
    assert_eq!(
        report
            .missing_assets()
            .map(AssetPath::as_str)
            .collect::<Vec<_>>(),
        ["models/missing.mtl", "models/textures/missing.png"]
    );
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
fn undefined_materials_can_use_a_located_phong_fallback_in_strict_mode() {
    let mtl = b"newmtl another\nmap_Kd unused.png\n";
    let strict = || Importer::default().with_mode(ImportMode::Strict);
    let error = import_mtl(strict(), mtl, &[]).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    let location = error.location().unwrap();
    assert_eq!(location.path.as_ref().unwrap().as_str(), OBJ_PATH);
    assert_eq!(location.line, Some(2));

    for importer in [
        Importer::default(),
        strict().with_option(ObjMaterialOptions {
            allow_undefined_materials: true,
            ..Default::default()
        }),
        strict().with_option(ObjMaterialOptions {
            allow_undefined_materials: true,
            last_definition_wins: true,
            ..Default::default()
        }),
    ] {
        let report = import_mtl(importer, mtl, &[]).unwrap();
        let paint = material(&report, "paint");
        assert_eq!(paint.shading_model, ShadingModel::LegacyPhong);
        assert_eq!(paint.legacy, Some(LegacyMaterial::default()));
        assert!(paint.bindings.is_empty());
        assert_eq!(report.diagnostics.len(), 1);
        let warning = &report.diagnostics[0];
        assert_eq!(warning.severity, Severity::Warning);
        assert_eq!(warning.code, "obj.material_missing");
        assert_eq!(warning.location.as_ref().unwrap(), location);
        assert_eq!(report.observed_assets.len(), 2);
        assert_eq!(
            report
                .loaded_assets()
                .map(AssetPath::as_str)
                .collect::<Vec<_>>(),
            [OBJ_PATH, MTL_PATH]
        );
    }
}

#[test]
fn undefined_materials_can_fall_back_without_a_declared_library() {
    let obj = OBJ.strip_prefix(b"mtllib materials/paint.mtl\n").unwrap();
    let strict = || Importer::default().with_mode(ImportMode::Strict);
    let error = strict().read_bytes(OBJ_PATH, obj).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    let location = error.location().unwrap();
    assert_eq!(location.path.as_ref().unwrap().as_str(), OBJ_PATH);
    assert_eq!(location.line, Some(1));

    let report = strict()
        .with_option(ObjMaterialOptions {
            allow_undefined_materials: true,
            ..Default::default()
        })
        .read_bytes(OBJ_PATH, obj)
        .unwrap();
    let paint = material(&report, "paint");
    assert_eq!(paint.shading_model, ShadingModel::LegacyPhong);
    assert_eq!(paint.legacy, Some(LegacyMaterial::default()));
    assert_eq!(report.diagnostics.len(), 1);
    let warning = &report.diagnostics[0];
    assert_eq!(warning.severity, Severity::Warning);
    assert_eq!(warning.code, "obj.material_missing");
    assert_eq!(warning.location.as_ref().unwrap(), location);
    assert_eq!(report.observed_assets.len(), 1);
    assert_eq!(report.loaded_assets().next().unwrap().as_str(), OBJ_PATH);
}

#[test]
fn allowing_undefined_materials_preserves_the_companion_policy() {
    let importer = || {
        Importer::default()
            .with_mode(ImportMode::Strict)
            .with_option(ObjMaterialOptions {
                allow_undefined_materials: true,
                ..Default::default()
            })
    };
    let source = AssetPath::new(OBJ_PATH).unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), OBJ);
    let error = importer().read_asset(&io, &source).unwrap_err();
    assert!(error.is_not_found());
    assert_eq!(error.asset_path().unwrap().as_str(), MTL_PATH);

    let error = import_mtl(importer(), b"newmtl paint\nmap_Kd missing.png\n", &[]).unwrap_err();
    assert!(error.is_not_found());
    assert_eq!(
        error.asset_path().unwrap().as_str(),
        "models/materials/missing.png"
    );
}

#[test]
fn strict_can_recover_missing_companions_with_or_without_diagnostics() {
    let obj = [
        b"mtllib absent.mtl\n".as_slice(),
        OBJ,
        b"usemtl trim\nf 1/1 3/1 2/1\n",
    ]
    .concat();
    let mtl = b"newmtl paint\nKd 0.25\nmap_Kd missing.png\n";
    for max_diagnostics in [0, 3] {
        let report = import_obj(
            Importer::default()
                .with_mode(ImportMode::Strict)
                .with_limits(ImportLimits {
                    max_diagnostics,
                    ..Default::default()
                })
                .with_option(ObjMaterialOptions {
                    allow_missing_companions: true,
                    ..Default::default()
                }),
            &obj,
            mtl,
            &[],
        )
        .unwrap();
        assert_eq!(
            report
                .missing_assets()
                .map(AssetPath::as_str)
                .collect::<Vec<_>>(),
            ["models/absent.mtl", "models/materials/missing.png"],
        );
        assert_eq!(report.diagnostics.len(), max_diagnostics);
        assert_eq!(material(&report, "trim").legacy.unwrap().diffuse, [1.; 3]);
        let paint = material(&report, "paint");
        assert_eq!(paint.legacy.unwrap().diffuse, [0.25; 3]);
        assert_eq!(paint.bindings[0].role, TextureRole::Diffuse);
        assert_eq!(
            report.scene.images[0].data,
            ImageData::External {
                uri: "models/materials/missing.png".into(),
                media_type: Some("image/png".into()),
            },
        );
    }
}

#[test]
fn strict_optional_companions_still_reject_malformed_or_disallowed_inputs() {
    let importer = || {
        Importer::default()
            .with_mode(ImportMode::Strict)
            .with_limits(ImportLimits {
                max_diagnostics: 0,
                ..Default::default()
            })
            .with_option(ObjMaterialOptions {
                allow_missing_companions: true,
                ..Default::default()
            })
    };
    let obj = [b"mtllib absent.mtl\n".as_slice(), OBJ].concat();
    let error = import_obj(importer(), &obj, b"newmtl paint\nKd invalid\n", &[]).unwrap_err();
    let location = error.location().unwrap();
    assert_eq!(location.path.as_ref().unwrap().as_str(), MTL_PATH);
    assert_eq!(location.line, Some(2));
    assert!(error.diagnostics().is_empty());

    let error = import_mtl(
        importer(),
        b"newmtl paint\nmap_Kd tile.png\n",
        &[("models/materials/tile.png", b"")],
    )
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert_eq!(
        error.asset_path().unwrap().as_str(),
        "models/materials/tile.png"
    );

    let error =
        import_mtl(importer(), b"newmtl paint\nmap_Kd ../../../tile.png\n", &[]).unwrap_err();
    assert!(matches!(error.io_error(), Some(IoError::Path(_))));

    let error = import_mtl(importer(), b"newmtl another\n", &[]).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert_eq!(error.location().unwrap().line, Some(2));

    let error = importer().read_bytes(OBJ_PATH, OBJ).unwrap_err();
    assert!(matches!(error.io_error(), Some(IoError::NoBackend)));
}

#[test]
fn image_policy_does_not_open_texture_paths_or_skip_material_libraries() {
    use std::sync::Mutex;

    struct RecordedIo(MemoryAssetIo, Mutex<Vec<AssetPath>>);

    impl AssetIo for RecordedIo {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            self.1.lock().unwrap().push(path.clone());
            self.0.open(path)
        }
    }

    let files = RecordedIo(
        bundle(
            OBJ,
            b"newmtl paint\nKd 0.25 0.5 0.75\nmap_Kd ../textures/tile.png\n",
            &[],
        ),
        Mutex::new(Vec::new()),
    );
    let source = AssetPath::new(OBJ_PATH).unwrap();
    let importer = Importer::default().with_mode(ImportMode::Strict);
    for policy in [ImageLoadPolicy::ExternalRefOnly, ImageLoadPolicy::Skip] {
        let report = importer
            .read_asset_with(
                &files,
                &source,
                &importer.options().clone().with_image_load_policy(policy),
            )
            .unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(report.observed_assets.len(), 2);
        assert_eq!(
            material(&report, "paint").bindings.len(),
            usize::from(policy != ImageLoadPolicy::Skip)
        );
        assert_eq!(
            material(&report, "paint").legacy.as_ref().unwrap().diffuse,
            [0.25, 0.5, 0.75]
        );
        if policy == ImageLoadPolicy::Skip {
            assert!(report.scene.images.is_empty());
            assert!(report.scene.textures.is_empty());
            assert!(report.scene.samplers.is_empty());
        } else {
            assert_eq!(
                report.scene.images[0].data,
                ImageData::External {
                    uri: "models/textures/tile.png".into(),
                    media_type: Some("image/png".into()),
                }
            );
        }
        assert_eq!(
            std::mem::take(&mut *files.1.lock().unwrap()),
            [source.clone(), AssetPath::new(MTL_PATH).unwrap()]
        );
    }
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

#[test]
fn empty_textures_are_admitted_and_count_toward_the_file_quota() {
    use std::sync::Mutex;

    struct RecordedFiles {
        files: MemoryAssetIo,
        opened: Mutex<Vec<AssetPath>>,
    }

    impl AssetIo for RecordedFiles {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            self.opened.lock().unwrap().push(path.clone());
            self.files.open(path)
        }
    }

    let mtl = b"newmtl paint\nmap_Kd first.png\nmap_Ka second.png\n";
    let files = RecordedFiles {
        files: bundle(
            OBJ,
            mtl,
            &[
                ("models/materials/first.png", b""),
                ("models/materials/second.png", b""),
            ],
        ),
        opened: Mutex::new(Vec::new()),
    };
    let path = AssetPath::new(OBJ_PATH).unwrap();
    let limits = ImportLimits {
        max_files: 3,
        max_image_bytes: 0,
        ..ImportLimits::default()
    };
    let error = Importer::default()
        .with_limits(limits)
        .read_asset(&files, &path)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "files",
            actual: 4,
            maximum: 3,
        }
    ));
    let mut opened = files.opened.lock().unwrap();
    assert!(
        opened
            .iter()
            .any(|path| path.as_str() == "models/materials/first.png")
    );
    assert!(
        !opened
            .iter()
            .any(|path| path.as_str() == "models/materials/second.png")
    );
    opened.clear();
    drop(opened);

    let report = Importer::default()
        .with_limits(ImportLimits {
            max_files: 4,
            ..limits
        })
        .read_asset(&files, &path)
        .unwrap();
    assert_eq!(report.loaded_assets().count(), 2);
    assert_eq!(
        report
            .failed_assets()
            .map(AssetPath::as_str)
            .collect::<Vec<_>>(),
        ["models/materials/first.png", "models/materials/second.png"]
    );
    assert!(report.scene.images.is_empty());
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|warning| warning.code == "obj.mtl_empty_image")
            .count(),
        2
    );
}

#[test]
fn image_quota_checks_unique_sidecar_lengths_before_buffering() {
    use std::io::{Cursor, Read, Seek, SeekFrom};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use baozi::import::AssetStream;

    struct MeasuredImage {
        bytes: Cursor<&'static [u8]>,
        reads: Arc<AtomicUsize>,
    }

    impl Read for MeasuredImage {
        fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
            let read = self.bytes.read(dst)?;
            self.reads.fetch_add(read, Ordering::Relaxed);
            Ok(read)
        }
    }

    impl Seek for MeasuredImage {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.bytes.seek(to)
        }
    }

    impl AssetStream for MeasuredImage {}

    struct MeasureReads {
        files: MemoryAssetIo,
        images: [Arc<AtomicUsize>; 2],
    }

    impl AssetIo for MeasureReads {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            let index = match path.as_str() {
                "models/materials/first.png" => 0,
                "models/materials/second.png" => 1,
                _ => return self.files.open(path),
            };
            Ok(AssetHandle::Stream(Box::new(MeasuredImage {
                bytes: Cursor::new(TILE),
                reads: Arc::clone(&self.images[index]),
            })))
        }
    }

    let size = TILE.len();
    for (maps, quota, expected_reads, exceeded) in [
        ("map_Kd first.png", size - 1, [0, 0], Some(size)),
        (
            "map_Kd first.png\nmap_Ka second.png",
            size,
            [size, 0],
            Some(2 * size),
        ),
        (
            "map_Kd first.png\nmap_Ka ./first.png",
            size,
            [size, 0],
            None,
        ),
    ] {
        let mtl = format!("newmtl paint\n{maps}\n");
        let io = MeasureReads {
            files: bundle(OBJ, mtl.as_bytes(), &[]),
            images: Default::default(),
        };
        let result = Importer::default()
            .with_mode(ImportMode::Strict)
            .with_limits(ImportLimits {
                max_image_bytes: quota as u64,
                max_total_bytes: 4096,
                ..ImportLimits::default()
            })
            .read_asset(&io, &AssetPath::new(OBJ_PATH).unwrap());
        if let Some(exceeded) = exceeded {
            assert!(matches!(
                result.unwrap_err().kind(),
                ImportErrorKind::LimitExceeded { resource: "image bytes", actual, maximum }
                    if (*actual, *maximum) == (exceeded as u64, quota as u64)
            ));
        } else {
            assert_eq!(result.unwrap().scene.images.len(), 1);
        }
        assert_eq!(
            io.images.map(|read| read.load(Ordering::Relaxed)),
            expected_reads
        );
    }
}
