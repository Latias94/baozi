use std::{fmt::Write as _, fs, io::Write, path::Path};

use baozi_core::{
    AttributeDomain, Axis, ColorInterpretation, FrontFaceWinding, Handedness, MetadataValue,
    NodeId, Primitive, TexcoordValues, TextureAddressMode, TextureChannelSwizzle, TextureRole,
    UvOrigin, Vec3,
};
use baozi_format_3mf::ThreeMfImporter;
use baozi_import::{
    FormatImporter, FormatRegistry, ImportError, ImportErrorKind, ImportLimits, ImportMode,
    Importer, MatchConfidence, ProbeInput,
};
use rawzip::{CompressionMethod, ZipArchiveWriter};

const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const MATERIAL: &str = "http://schemas.microsoft.com/3dmanufacturing/material/2015/02";
const PRODUCTION: &str = "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";
const MODEL_REL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const IMAGE_REL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dtexture";
const MODEL_TYPE: &str = "application/vnd.ms-package.3dmanufacturing-3dmodel+xml";
const MODEL_PATH: &str = "3D/3dmodel.model";
const CONTENT_TYPES_PATH: &str = "[Content_Types].xml";
const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
  <Default Extension="png" ContentType="image/png"/>
</Types>"#;
const CONTENT_TYPES_RETAINED_BYTES: usize = "rels".len()
    + "application/vnd.openxmlformats-package.relationships+xml".len()
    + "model".len()
    + MODEL_TYPE.len()
    + "png".len()
    + "image/png".len();

const VERTICES: &str = r#"<vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices>"#;
const TRIANGLE: &str = r#"<triangle v1="0" v2="1" v3="2"/>"#;
const TRIANGLE_STAGING_BYTES: u64 =
    (3 * size_of::<[f64; 3]>() + size_of::<[u32; 3]>() + 4 * size_of::<Option<u32>>()) as u64;
const TRIANGLE_DECODED_BYTES: u64 =
    (size_of::<Primitive>() + 3 * size_of::<[f64; 3]>() + size_of::<[u32; 3]>()) as u64;
const TRIANGLE_REMAP_BYTES: u64 = (3 * size_of::<(u32, u32)>()) as u64;

// The index lives for the entire import, while XML namespaces are scoped to parsing.
fn index_bytes(bytes: &[u8]) -> u64 {
    use baozi_import::{AssetHandle, CancellationToken, SharedByteBudget, ZipAssetIo};
    let budget = SharedByteBudget::new(u64::MAX);
    let _archive = ZipAssetIo::with_budget(
        AssetHandle::Bytes(bytes.into()),
        &ImportLimits::default(),
        CancellationToken::new(),
        budget.clone(),
    )
    .unwrap();
    budget.used()
}
const MODEL_BINDINGS: u64 =
    (CORE.len() + "materials".len() + MATERIAL.len() + "prod".len() + PRODUCTION.len()) as u64;

fn importer(mode: ImportMode) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(ThreeMfImporter).unwrap();
    Importer::new(registry).with_mode(mode)
}

fn zip(files: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    let manifest = (!files.iter().any(|(name, _)| *name == CONTENT_TYPES_PATH))
        .then_some((CONTENT_TYPES_PATH, CONTENT_TYPES.as_bytes()));
    zip_parts(files.iter().copied().chain(manifest), deflate)
}

#[test]
fn probe_checks_the_zip_entry_range_against_the_source_length() {
    let bytes = zip(&[(MODEL_PATH, b"model")], false);
    let header = &bytes[..30 + MODEL_PATH.len()];
    let total_len = Some(bytes.len() as u64);
    for (extension_hint, expected) in [
        (None, MatchConfidence::Medium),
        (Some("3MF"), MatchConfidence::High),
    ] {
        assert_eq!(
            ThreeMfImporter.can_read(&ProbeInput::new(header, extension_hint, total_len)),
            expected
        );
        assert_eq!(
            ThreeMfImporter.can_read(&ProbeInput::new(header, extension_hint, None)),
            expected
        );
        assert_eq!(
            ThreeMfImporter.can_read(&ProbeInput::new(
                header,
                extension_hint,
                Some(header.len() as u64),
            )),
            MatchConfidence::None
        );
    }
    let error = importer(ImportMode::Strict)
        .read_bytes("probe.3mf", header)
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::UnknownFormat(_)));

    let mut header = header.to_vec();
    header[18..22].copy_from_slice(&4096u32.to_le_bytes());
    assert_eq!(
        ThreeMfImporter.can_read(&ProbeInput::new(&header, Some("3mf"), total_len)),
        MatchConfidence::None
    );
}

fn zip_parts<'data>(
    files: impl IntoIterator<Item = (&'data str, &'data [u8])>,
    deflate: bool,
) -> Vec<u8> {
    let method = if deflate {
        CompressionMethod::DEFLATE
    } else {
        CompressionMethod::STORE
    };
    let mut writer = ZipArchiveWriter::new(Vec::new());
    for (path, contents) in files {
        let (mut entry, config) = writer
            .new_file(path)
            .compression_method(method)
            .start()
            .unwrap();
        let descriptor = if deflate {
            let encoder =
                flate2::write::DeflateEncoder::new(&mut entry, flate2::Compression::fast());
            let mut data = config.wrap(encoder);
            data.write_all(contents).unwrap();
            let (encoder, descriptor) = data.finish().unwrap();
            encoder.finish().unwrap();
            descriptor
        } else {
            let mut data = config.wrap(&mut entry);
            data.write_all(contents).unwrap();
            data.finish().unwrap().1
        };
        entry.finish(descriptor).unwrap();
    }
    writer.finish().unwrap()
}

fn relationships(entries: &[(&str, &str)]) -> String {
    let mut xml = String::from(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for (index, (target, kind)) in entries.iter().enumerate() {
        xml.push_str(&format!(
            r#"<Relationship Target="{target}" Type="{kind}" Id="rel{index}"/>"#
        ));
    }
    xml + "</Relationships>"
}

fn model(unit: &str, metadata: &str, resources: &str, build: &str) -> String {
    format!(
        r#"<model xmlns="{CORE}" xmlns:materials="{MATERIAL}" xmlns:prod="{PRODUCTION}" unit="{unit}">
          {metadata}<resources>{resources}</resources><build>{build}</build>
        </model>"#
    )
}

fn mesh(id: u32, object_properties: &str, triangles: &str) -> String {
    format!(
        r#"<object id="{id}" type="surface" {object_properties}><mesh>
          {VERTICES}<triangles>{triangles}</triangles>
        </mesh></object>"#
    )
}

fn package(xml: &str, other: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    let rels = relationships(&[("/3D/3dmodel.model", MODEL_REL)]);
    let mut inputs = vec![
        ("_rels/.rels", rels.as_bytes()),
        (MODEL_PATH, xml.as_bytes()),
    ];
    inputs.extend_from_slice(other);
    zip(&inputs, deflate)
}

fn assert_limit(error: &ImportError, resource: &str, actual: u64, maximum: u64) {
    let expected = (resource, actual, maximum);
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { resource, actual, maximum }
                if (*resource, *actual, *maximum) == expected
        ),
        "expected {expected:?}, got {error}"
    );
}

#[test]
fn strict_import_accepts_utf8_bom_in_package_xml_parts() {
    let xml = model(
        "meter",
        "",
        &mesh(1, "", TRIANGLE),
        r#"<item objectid="1"/>"#,
    );
    let model = format!("\u{feff}{xml}");
    let rels = relationships(&[("/3D/3dmodel.model", MODEL_REL)]);
    let rels = format!("\u{feff}{rels}");
    let types = format!("\u{feff}{CONTENT_TYPES}");
    let bytes = zip_parts(
        [
            (MODEL_PATH, model.as_bytes()),
            ("_rels/.rels", rels.as_bytes()),
            (CONTENT_TYPES_PATH, types.as_bytes()),
        ],
        false,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("bom.3mf", &bytes)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.scene.meshes.len(), 1);
}

#[test]
fn preserves_units_axes_metadata_and_non_symmetric_affine_placement() {
    let importer = importer(ImportMode::Strict);
    for (unit, expected) in [("millimeter", 0.001), ("inch", 0.0254), ("meter", 1.0)] {
        let xml = model(
            unit,
            r#"<metadata name="Title">One &amp; Two <![CDATA[<3]]></metadata>"#,
            &mesh(1, r#"name="Surface""#, TRIANGLE),
            r#"<item objectid="1" transform="0 1 0 -2 0 0 0 0 3 4 5 6"/>"#,
        );
        let scene = importer
            .read_bytes("model.3mf", &package(&xml, &[], false))
            .unwrap()
            .scene;
        assert_eq!(scene.space.unit_scale_to_meters, Some(expected));
        assert_eq!(scene.space.handedness, Some(Handedness::RightHanded));
        assert_eq!(scene.space.up_axis, Some(Axis::PosZ));
        assert_eq!(scene.space.front_axis, Some(Axis::NegY));
        assert_eq!(
            scene.space.front_face_winding,
            Some(FrontFaceWinding::CounterClockwise)
        );
        assert_eq!(scene.space.uv_origin, Some(UvOrigin::BottomLeft));
        assert_eq!(
            scene.metadata["Title"],
            MetadataValue::String("One & Two <3".into())
        );
        let node = &scene[scene.roots[0]];
        assert_eq!(node.name.as_deref(), Some("Surface"));
        assert_eq!(
            node.transform
                .to_matrix()
                .transform_point3(Vec3::new(2.0, 3.0, 4.0)),
            Vec3::new(-2.0, 7.0, 18.0)
        );
    }
}

#[test]
fn imports_the_surface_corpus_model_without_requiring_a_closed_mesh() {
    let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
    let xml = if fuzz.join("Cargo.toml").is_file() {
        fs::read_to_string(fuzz.join("corpus/threemf_import/surface.model")).unwrap()
    } else {
        // The published crate does not include the workspace fuzz corpus.
        model(
            "millimeter",
            "",
            &mesh(1, "", TRIANGLE),
            r#"<item objectid="1"/>"#,
        )
    };
    let scene = importer(ImportMode::Strict)
        .read_bytes("surface.3mf", &package(&xml, &[], false))
        .unwrap()
        .scene;
    let [root] = scene.roots.as_slice() else {
        panic!("expected one surface build item");
    };
    assert_eq!(
        scene[*root].metadata["3mf:type"],
        MetadataValue::String("surface".into())
    );
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!((primitive.positions.len(), primitive.face_count()), (3, 1));
    assert_eq!(primitive.indices.as_deref(), Some([0, 1, 2].as_slice()));
}

#[test]
fn scopes_external_objects_to_their_parts_and_shares_repeated_geometry() {
    let assembly = r#"<object id="2" name="Assembly"><components>
      <component objectid="1" prod:path="/3D/parts/a.model" transform="1 0 0 0 1 0 0 0 1 2 0 0"/>
      <component objectid="1" prod:path="/3D/parts/b.model"/>
      <component objectid="1" prod:path="/3D/parts/a.model"/>
    </components></object>"#;
    let xml = model(
        "millimeter",
        "",
        assembly,
        r#"<item objectid="2"/><item objectid="1" prod:path="/3D/parts/a.model"/>"#,
    );
    let part_a = model("inch", "", &mesh(1, r#"name="A""#, TRIANGLE), "");
    let part_b = model("millimeter", "", &mesh(1, r#"name="B""#, TRIANGLE), "");
    let rels = relationships(&[
        ("parts/a.model", MODEL_REL),
        ("/3D/parts/b.model", MODEL_REL),
    ]);
    let bytes = package(
        &xml,
        &[
            ("3D/_rels/3dmodel.model.rels", rels.as_bytes()),
            ("3D/parts/a.model", part_a.as_bytes()),
            ("3D/parts/b.model", part_b.as_bytes()),
        ],
        true,
    );
    let scene = importer(ImportMode::Strict)
        .read_bytes("assembly.3mf", &bytes)
        .unwrap()
        .scene;
    assert_eq!(
        (
            scene.roots.len(),
            scene.meshes.len(),
            scene.mesh_instances.len()
        ),
        (2, 2, 4)
    );
    let children = &scene[scene.roots[0]].children;
    assert_eq!(children.len(), 3);
    let mesh_id = |node: NodeId| scene.mesh_instances[scene[node].mesh_instances[0].index()].mesh;
    assert_eq!(mesh_id(children[0]), mesh_id(children[2]));
    assert_eq!(mesh_id(children[0]), mesh_id(scene.roots[1]));
    assert_ne!(mesh_id(children[0]), mesh_id(children[1]));
    let bounds = scene.compute_bounds().unwrap();
    assert!((bounds.max.x - 27.4).abs() < 1e-5);
    assert_eq!(scene[children[0]].name.as_deref(), Some("A"));
    assert_eq!(scene[children[1]].name.as_deref(), Some("B"));
}

#[test]
fn partitions_materials_without_losing_corner_values_or_sharing_images_incorrectly() {
    let resources = r##"
      <basematerials id="5"><base name="Tint" displaycolor="#80800080"/></basematerials>
      <materials:colorgroup id="6"><materials:color color="#FF0000"/>
        <materials:color color="#008000"/><materials:color color="#0000FF"/>
      </materials:colorgroup>
      <materials:texture2d id="7" path="/3D/a.png" contenttype="image/png" tilestyleu="mirror"/>
      <materials:texture2d id="8" path="/3D/a.png" contenttype="image/png" tilestyleu="clamp" tilestylev="none"/>
      <materials:texture2dgroup id="9" texid="7"><materials:tex2coord u="0" v="0"/>
        <materials:tex2coord u="1" v="0"/><materials:tex2coord u="0" v="1"/>
      </materials:texture2dgroup>
      <materials:texture2dgroup id="10" texid="8"><materials:tex2coord u="0.25" v="1.5"/>
      </materials:texture2dgroup>"##;
    let faces = format!(
        r#"{TRIANGLE}
          <triangle v1="0" v2="1" v3="2" pid="6" p1="0" p2="1" p3="2"/>
          <triangle v1="0" v2="1" v3="2" pid="9" p1="2" p2="0" p3="1"/>
          <triangle v1="0" v2="1" v3="2" pid="10" p1="0"/>"#
    );
    let xml = model(
        "millimeter",
        "",
        &(resources.to_owned() + &mesh(1, r#"pid="5" pindex="0""#, &faces)),
        r#"<item objectid="1"/>"#,
    );
    let rels = relationships(&[("a.png", IMAGE_REL)]);
    let image = b"\x89PNG\r\n\x1a\n";
    let bytes = package(
        &xml,
        &[
            ("3D/_rels/3dmodel.model.rels", rels.as_bytes()),
            ("3D/a.png", image),
        ],
        true,
    );
    let limits = ImportLimits::default().with_max_image_bytes(image.len() as u64);
    let scene = importer(ImportMode::Strict)
        .with_limits(limits)
        .read_bytes("materials.3mf", &bytes)
        .unwrap()
        .scene;
    let [base, colors, texture, second_texture] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected four property styles");
    };
    let factors = scene.materials[base.material.unwrap().index()]
        .pbr_metallic_roughness
        .unwrap();
    assert!((factors.base_color[0] - 0.215_860_5).abs() < 1e-6);
    assert_eq!(factors.base_color[3], 128.0 / 255.0);
    assert_eq!(colors.colors[0].domain, AttributeDomain::Corner);
    assert_eq!(colors.colors[0].values[0], [1.0, 0.0, 0.0, 1.0]);
    assert!((colors.colors[0].values[1][1] - 0.215_860_5).abs() < 1e-6);
    assert_eq!(texture.texcoords[0].domain, AttributeDomain::Corner);
    assert_eq!(
        texture.texcoords[0].values,
        TexcoordValues::Vec2(vec![[0., 1.], [0., 0.], [1., 0.]])
    );
    assert_eq!(
        second_texture.texcoords[0].values,
        TexcoordValues::Vec2(vec![[0.25, 1.5]; 3])
    );
    assert_eq!(scene.images.len(), 1);
    assert_eq!(scene.textures.len(), 2);
    assert_eq!(scene.textures[0].image, scene.textures[1].image);
    let [binding] = scene[texture.material.unwrap()].bindings.as_slice() else {
        panic!("expected one base color binding");
    };
    assert_eq!(binding.role, TextureRole::BaseColor);
    assert_eq!(binding.swizzle, TextureChannelSwizzle::RGB);
    assert_eq!(binding.color_interpretation, ColorInterpretation::SrgbColor);
    assert_eq!(
        scene.samplers[0].address_u,
        TextureAddressMode::MirroredRepeat
    );
    assert_eq!(scene.samplers[1].address_u, TextureAddressMode::ClampToEdge);
    assert_eq!(scene.samplers[1].address_v, TextureAddressMode::ClampToEdge);
    let error = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_vertices(3))
        .read_bytes("partitioned.3mf", &bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "vertices",
            actual: 4,
            maximum: 3
        }
    ));
    let error = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_image_bytes(image.len() as u64 - 1))
        .read_bytes("materials.3mf", &bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "image bytes",
            ..
        }
    ));
}

#[test]
fn omitting_a_corner_property_uses_the_object_or_first_property_uniformly() {
    let colors = r##"<materials:colorgroup id="2">
      <materials:color color="#FF0000"/><materials:color color="#00FF00"/>
      <materials:color color="#0000FF"/>
    </materials:colorgroup>
    <materials:colorgroup id="3">
      <materials:color color="#FF0000"/><materials:color color="#0000FF"/>
    </materials:colorgroup>"##;
    let faces = r#"
      <triangle v1="0" v2="1" v3="2" p2="0" p3="2"/>
      <triangle v1="0" v2="1" v3="2" pid="3" p2="0" p3="1"/>
      <triangle v1="0" v2="1" v3="2" pid="2" p1="1" p3="2"/>
      <triangle v1="0" v2="1" v3="2" pid="2" p1="0" p2="2"/>
      <triangle v1="0" v2="1" v3="2" pid="2" p1="2" p2="1" p3="0"/>"#;
    let xml = model(
        "millimeter",
        "",
        &(colors.to_owned() + &mesh(1, r#"pid="2" pindex="1""#, faces)),
        r#"<item objectid="1"/>"#,
    );
    let bytes = package(&xml, &[], false);
    let scene = importer(ImportMode::Strict)
        .read_bytes("triangle-properties.3mf", &bytes)
        .unwrap()
        .scene;
    let red = [1., 0., 0., 1.];
    let green = [0., 1., 0., 1.];
    let blue = [0., 0., 1., 1.];
    let [painted] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected one contiguous color run");
    };
    assert_eq!(
        painted.colors[0].values,
        [
            [green; 3],
            [green; 3],
            [green; 3],
            [red; 3],
            [blue, green, red]
        ]
        .concat()
    );
}

#[test]
fn overlapping_triangles_keep_contiguous_material_runs_in_source_order() {
    let materials = r##"<basematerials id="2"><base name="Red" displaycolor="#FF0000"/>
      <base name="Blue" displaycolor="#0000FF"/></basematerials>"##;
    let faces = format!(
        r#"{TRIANGLE}
          <triangle v1="1" v2="2" v3="0"/>
          <triangle v1="0" v2="1" v3="2" p1="1"/>
          <triangle v1="2" v2="0" v3="1"/>"#
    );
    let xml = model(
        "millimeter",
        "",
        &(materials.to_owned() + &mesh(1, r#"pid="2" pindex="0""#, &faces)),
        r#"<item objectid="1"/>"#,
    );
    let bytes = package(&xml, &[], false);
    let scene = importer(ImportMode::Strict)
        .read_bytes("overlap.3mf", &bytes)
        .unwrap()
        .scene;
    let runs = &scene.meshes[0].primitives;
    let materials: Vec<_> = runs
        .iter()
        .map(|run| {
            (
                scene[run.material.unwrap()].name.as_deref(),
                run.face_count(),
            )
        })
        .collect();
    assert_eq!(
        materials,
        [(Some("Red"), 2), (Some("Blue"), 1), (Some("Red"), 1)]
    );
    let positions: Vec<_> = runs
        .iter()
        .flat_map(|run| {
            (0..run.face_count()).map(move |face| {
                run.triangle_corners(face)
                    .unwrap()
                    .map(|corner| run.positions.get_f64(run.vertex_index(corner)))
            })
        })
        .collect();
    let origin = [0., 0., 0.];
    let east = [1., 0., 0.];
    let north = [0., 1., 0.];
    assert_eq!(
        positions,
        [
            [origin, east, north],
            [east, north, origin],
            [origin, east, north],
            [north, origin, east],
        ]
    );
}

#[test]
fn lenient_triangles_inherit_an_object_group_without_a_default_index() {
    let colors = r##"<materials:colorgroup id="2">
      <materials:color color="#FF0000"/><materials:color color="#00FF00"/>
      <materials:color color="#0000FF"/>
    </materials:colorgroup>"##;
    let faces = format!(r#"{TRIANGLE}<triangle v1="0" v2="1" v3="2" p1="2" p2="0" p3="1"/>"#);
    let xml = model(
        "millimeter",
        "",
        &(colors.to_owned() + &mesh(1, r#"pid="2""#, &faces)),
        r#"<item objectid="1"/>"#,
    );
    let bytes = package(&xml, &[], false);
    let error = importer(ImportMode::Strict)
        .read_bytes("partial-properties.3mf", &bytes)
        .unwrap_err();
    assert!(error.to_string().contains("requires both pid and pindex"));

    let scene = importer(ImportMode::Lenient)
        .read_bytes("partial-properties.3mf", &bytes)
        .unwrap()
        .scene;
    let [plain, colored] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected plain and colored triangles");
    };
    assert!(plain.colors.is_empty());
    assert_eq!(plain.material, None);
    assert_eq!(colored.colors[0].domain, AttributeDomain::Corner);
    assert_eq!(
        colored.colors[0].values,
        [[0., 0., 1., 1.], [1., 0., 0., 1.], [0., 1., 0., 1.]]
    );
}

#[test]
fn separates_3mf_from_other_zips_and_only_recovers_missing_start_parts_in_lenient_mode() {
    let xml = model(
        "meter",
        "",
        &mesh(1, "", TRIANGLE),
        r#"<item objectid="1"/>"#,
    );
    let custom = relationships(&[("payload/custom.model", MODEL_REL)]);
    let bytes = zip(
        &[
            ("_rels/.rels", custom.as_bytes()),
            ("payload/custom.model", xml.as_bytes()),
        ],
        false,
    );
    assert_eq!(
        importer(ImportMode::Strict)
            .read_bytes("untitled.zip", &bytes)
            .unwrap()
            .format
            .id,
        "3mf"
    );
    let unrelated = zip(
        &[
            ("_rels/.rels", relationships(&[]).as_bytes()),
            ("note.txt", b"hello"),
        ],
        false,
    );
    assert!(matches!(
        importer(ImportMode::Strict)
            .read_bytes("ordinary.zip", &unrelated)
            .unwrap_err()
            .kind(),
        ImportErrorKind::UnknownFormat(_)
    ));
    let missing = zip(&[(MODEL_PATH, xml.as_bytes())], false);
    let recovered = importer(ImportMode::Lenient)
        .read_bytes("compat.3mf", &missing)
        .unwrap();
    assert!(
        recovered
            .diagnostics
            .iter()
            .any(|item| item.code == "3mf.missing_start_part")
    );
    assert!(
        importer(ImportMode::Strict)
            .read_bytes("compat.3mf", &missing)
            .is_err()
    );
    let escape = relationships(&[("/%2e%2e/outside.model", MODEL_REL)]);
    let bytes = zip(
        &[
            ("_rels/.rels", escape.as_bytes()),
            (MODEL_PATH, xml.as_bytes()),
        ],
        false,
    );
    assert!(
        importer(ImportMode::Lenient)
            .read_bytes("escape.3mf", &bytes)
            .is_err()
    );
}

#[test]
fn resolves_ascii_case_and_percent_encoded_opc_names_without_ambiguous_parts() {
    let xml = model(
        "meter",
        "",
        &mesh(1, "", TRIANGLE),
        r#"<item objectid="1"/>"#,
    );
    let rels = relationships(&[("/3d/hello%20world.model", MODEL_REL)]);
    let importer = importer(ImportMode::Strict);
    let mut parts = vec![
        ("_RELS/.RELS", rels.as_bytes()),
        ("3D/Hello%20World.MODEL", xml.as_bytes()),
    ];
    let report = importer
        .read_bytes("upper.zip", &zip(&parts, false))
        .unwrap();
    assert_eq!(report.scene.meshes.len(), 1);
    parts.push(("3D/HELLO%20WORLD.MODEL", xml.as_bytes()));
    let error = importer
        .read_bytes("alias.3mf", &zip(&parts, false))
        .unwrap_err();
    assert!(error.to_string().contains("equivalent OPC part"), "{error}");
}

#[test]
fn charges_parsed_and_projected_geometry_against_the_same_byte_limit() {
    let xml = model(
        "meter",
        "",
        &mesh(1, "", TRIANGLE),
        r#"<item objectid="1"/>"#,
    );
    let rels = relationships(&[("/3D/3dmodel.model", MODEL_REL)]);
    let bytes = package(&xml, &[], true);
    let package_bytes =
        (bytes.len() + rels.len() + CONTENT_TYPES.len() + xml.len() + CONTENT_TYPES_RETAINED_BYTES)
            as u64;
    let package_bytes = package_bytes + index_bytes(&bytes);
    let parse_bytes = package_bytes + MODEL_BINDINGS;
    let peak =
        package_bytes + TRIANGLE_STAGING_BYTES + TRIANGLE_DECODED_BYTES + TRIANGLE_REMAP_BYTES;
    let read = |maximum| {
        importer(ImportMode::Strict)
            .with_limits(ImportLimits::new().with_max_total_bytes(maximum))
            .read_bytes("budget.3mf", &bytes)
    };
    assert_limit(
        &read(parse_bytes).unwrap_err(),
        "3MF geometry staging bytes",
        parse_bytes + size_of::<[f64; 3]>() as u64,
        parse_bytes,
    );
    assert_limit(
        &read(peak - 1).unwrap_err(),
        "3MF decoded geometry bytes",
        peak,
        peak - 1,
    );
    assert_eq!(
        read(peak).unwrap().scene.meshes[0].primitives[0].face_count(),
        1
    );
}

#[test]
fn repeated_instances_cannot_amplify_large_authored_names_past_the_byte_limit() {
    let name = "x".repeat(4096);
    let resources = mesh(1, &format!(r#"name="{name}""#), TRIANGLE);
    let xml = model(
        "meter",
        "",
        &resources,
        r#"<item objectid="1"/><item objectid="1"/>"#,
    );
    let relationships = relationships(&[("/3D/3dmodel.model", MODEL_REL)]);
    let bytes = package(&xml, &[], true);
    let parsed_parts_total = (bytes.len()
        + relationships.len()
        + CONTENT_TYPES.len()
        + xml.len()
        + CONTENT_TYPES_RETAINED_BYTES) as u64;
    let parsed_parts_total = parsed_parts_total + index_bytes(&bytes);
    let exact_total = parsed_parts_total
        + TRIANGLE_STAGING_BYTES
        + TRIANGLE_DECODED_BYTES
        + 4 * name.len() as u64;
    let scene = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_total_bytes(exact_total))
        .read_bytes("names.3mf", &bytes)
        .unwrap()
        .scene;
    assert_eq!(scene.meshes[0].name.as_deref(), Some(name.as_str()));
    assert_eq!(scene.nodes.len(), 2);
    assert!(
        scene
            .nodes
            .iter()
            .all(|node| node.name.as_deref() == Some(name.as_str()))
    );
    for (total, expected) in [
        (parsed_parts_total, "ZIP total bytes"),
        (exact_total, "total bytes"),
    ] {
        let error = importer(ImportMode::Strict)
            .with_limits(ImportLimits::default().with_max_total_bytes(total - 1))
            .read_bytes("names.3mf", &bytes)
            .unwrap_err();
        assert_limit(&error, expected, total, total - 1);
    }
}

#[test]
fn charges_unreferenced_material_entries_and_resource_strings() {
    let resources = r##"
          <object id="2" name="A&amp;B" partnumber="P0007"><components>
            <component objectid="1" prod:path=" /3D/sp&#97;re.model "/>
          </components></object>
          <basematerials id="3"><base name="Ink&amp;Co" displaycolor="#123456"/></basematerials>
          <materials:colorgroup id="4"><materials:color color="#123456"/></materials:colorgroup>
          <materials:texture2d id="5" path=" /3D/unused.png " contenttype="image/png"/>
          <materials:texture2dgroup id="6" texid="5"><materials:tex2coord u="0" v="0"/>
          </materials:texture2dgroup>"##;
    let xml = model("meter", "", resources, "");
    let rels = relationships(&[("/3D/3dmodel.model", MODEL_REL)]);
    let bytes = package(&xml, &[], true);
    let exact_total = (bytes.len()
        + rels.len()
        + CONTENT_TYPES.len()
        + xml.len()
        + CONTENT_TYPES_RETAINED_BYTES
        + "A&B".len()
        + "P0007".len()
        + "/3D/spare.model".len()
        + "/3D/unused.png".len()
        + "Ink&Co".len()
        + size_of::<String>()
        + 2 * size_of::<[f32; 4]>()
        + size_of::<[f32; 2]>()) as u64;
    let exact_total = exact_total + index_bytes(&bytes) + MODEL_BINDINGS;
    let report = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_total_bytes(exact_total))
        .read_bytes("unused.3mf", &bytes)
        .unwrap();
    assert!(report.scene.nodes.is_empty());
    assert!(report.scene.materials.is_empty());
    let error = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_total_bytes(exact_total - 1))
        .read_bytes("unused.3mf", &bytes)
        .unwrap_err();
    assert_limit(&error, "total bytes", exact_total, exact_total - 1);
}

#[test]
fn material_property_entries_do_not_consume_the_geometry_index_limit() {
    let main = model(
        "meter",
        "",
        r##"<basematerials id="1"><base name="Ink" displaycolor="#123456"/></basematerials>
          <materials:colorgroup id="2"><materials:color color="#123456"/></materials:colorgroup>
          <materials:unknown/>"##,
        r#"<item objectid="1" prod:path="/3D/child.model"/>"#,
    );
    let child_resources = mesh(1, "", TRIANGLE)
        + r#"<materials:texture2d id="2" path="/3D/unused.png" contenttype="image/png"/>
          <materials:texture2dgroup id="3" texid="2"><materials:tex2coord u="0" v="0"/>
            <materials:tex2coord u="1" v="1"/></materials:texture2dgroup>"#;
    let child = model("meter", "", &child_resources, "");
    let rels = relationships(&[("child.model", MODEL_REL)]);
    let bytes = package(
        &main,
        &[
            ("3D/_rels/3dmodel.model.rels", rels.as_bytes()),
            ("3D/child.model", child.as_bytes()),
        ],
        false,
    );
    let report = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_indices(3))
        .read_bytes("properties.3mf", &bytes)
        .unwrap();
    assert_eq!(report.scene.meshes.len(), 1);
}

#[test]
fn known_resources_require_ids_before_reading_children() {
    for (tag, attrs) in [
        ("object", ""),
        ("basematerials", ""),
        ("materials:colorgroup", ""),
        (
            "materials:texture2d",
            r#"path="/3D/a.png" contenttype="image/png""#,
        ),
        ("materials:texture2dgroup", r#"texid="1""#),
    ] {
        let resources = format!("<{tag} {attrs}><undeclared:child/></{tag}>");
        let xml = model("meter", "", &resources, "");
        let error = importer(ImportMode::Strict)
            .read_bytes("missing-id.3mf", &package(&xml, &[], false))
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::InvalidData { message, .. } if message.ends_with("missing resource id")
            ),
            "{tag}: {error}"
        );
    }
}

#[test]
fn counts_unreferenced_and_unknown_resource_slots_across_parsed_parts() {
    let maximum = 128 * 1024;
    let mut main_resources = String::new();
    for id in 1..=maximum / 2 {
        write!(main_resources, r#"<materials:unknown id="{id}"/>"#).unwrap();
    }
    let main = model(
        "meter",
        "",
        &main_resources,
        r#"<item objectid="1" prod:path="/3D/child.model"/>"#,
    );
    let mut child_resources = mesh(1, "", TRIANGLE);
    for id in 2..=maximum / 2 + 1 {
        write!(child_resources, r#"<materials:unknown id="{id}"/>"#).unwrap();
    }
    let child = model("meter", "", &child_resources, "");
    let rels = relationships(&[("child.model", MODEL_REL)]);
    let bytes = package(
        &main,
        &[
            ("3D/_rels/3dmodel.model.rels", rels.as_bytes()),
            ("3D/child.model", child.as_bytes()),
        ],
        true,
    );
    let error = importer(ImportMode::Strict)
        .read_bytes("resources.3mf", &bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "3MF resource slots",
            maximum: limit,
            actual,
        } if *limit == maximum && *actual == maximum + 1
    ));
}

#[test]
fn counts_unreferenced_component_placements_across_parsed_parts() {
    let resources = mesh(1, "", TRIANGLE)
        + r#"<object id="2"><components><component objectid="1"/>
          <component objectid="1"/></components></object>"#;
    let main = model(
        "meter",
        "",
        &resources,
        r#"<item objectid="1" prod:path="/3D/child.model"/>"#,
    );
    let child = model("meter", "", &resources, "");
    let rels = relationships(&[("child.model", MODEL_REL)]);
    let bytes = package(
        &main,
        &[
            ("3D/_rels/3dmodel.model.rels", rels.as_bytes()),
            ("3D/child.model", child.as_bytes()),
        ],
        false,
    );
    let report = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_nodes(5))
        .read_bytes("placements.3mf", &bytes)
        .unwrap();
    assert_eq!(report.scene.nodes.len(), 1);
    let error = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_nodes(4))
        .read_bytes("placements.3mf", &bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "3MF parsed placements",
            maximum: 4,
            actual: 5,
        }
    ));
}

#[test]
fn normalized_metadata_charges_key_value_and_temporary_storage() {
    let text = "a\r\nb\rc";
    let xml = model(
        "meter",
        &format!("<metadata name='Title'>{text}</metadata>"),
        "",
        "",
    );
    let bytes = package(&xml, &[], true);
    let rels = relationships(&[("/3D/3dmodel.model", MODEL_REL)]);
    let peak = index_bytes(&bytes)
        + MODEL_BINDINGS
        + (bytes.len()
            + rels.len()
            + CONTENT_TYPES.len()
            + CONTENT_TYPES_RETAINED_BYTES
            + xml.len()
            + "Title".len()
            + text.len()
            + "a\nb\nc".len()) as u64;
    let read = |limit| {
        importer(ImportMode::Strict)
            .with_limits(ImportLimits::default().with_max_total_bytes(limit))
            .read_bytes("metadata.3mf", &bytes)
    };
    assert_limit(&read(peak - 1).unwrap_err(), "total bytes", peak, peak - 1);
    assert_eq!(
        read(peak).unwrap().scene.metadata["Title"],
        MetadataValue::String("a\nb\nc".into())
    );
}

#[test]
fn bounds_the_number_and_combined_text_size_of_model_metadata() {
    let mut empty = String::new();
    for index in 0..=4096 {
        write!(empty, r#"<metadata name="X{index}"/>"#).unwrap();
    }
    let half = 512 * 1024;
    let text = format!(
        r#"<metadata name="A">{}</metadata><metadata name="B"><![CDATA[{}]]>&amp;</metadata>"#,
        "x".repeat(half),
        "y".repeat(half - 2),
    );
    for (metadata, expected, maximum) in [
        (empty, "3MF metadata entries", 4096),
        (text, "3MF metadata bytes", 1024 * 1024),
    ] {
        let xml = model(
            "meter",
            &metadata,
            &mesh(1, "", TRIANGLE),
            r#"<item objectid="1"/>"#,
        );
        let error = importer(ImportMode::Lenient)
            .read_bytes("metadata.3mf", &package(&xml, &[], true))
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { resource, maximum: limit, actual }
                if *resource == expected && *limit == maximum && *actual == maximum + 1
        ));
    }
}

#[test]
fn rejects_cycles_and_checks_expanded_nodes_and_depth_before_projection() {
    let cycle = r#"<object id="1"><components><component objectid="2"/></components></object>
                   <object id="2"><components><component objectid="1"/></components></object>"#;
    let xml = model("millimeter", "", cycle, r#"<item objectid="1"/>"#);
    let error = importer(ImportMode::Strict)
        .read_bytes("cycle.3mf", &package(&xml, &[], false))
        .unwrap_err();
    assert!(error.to_string().contains("cycle"), "{error}");
    let parts = mesh(1, "", TRIANGLE)
        + r#"<object id="2"><components>
      <component objectid="1"/><component objectid="1"/>
    </components></object>"#;
    let xml = model(
        "millimeter",
        "",
        &parts,
        r#"<item objectid="2"/><item objectid="2"/>"#,
    );
    let bytes = package(&xml, &[], false);
    for (limits, expected) in [
        (ImportLimits::default().with_max_nodes(5), "nodes"),
        (ImportLimits::default().with_max_depth(1), "node depth"),
        (ImportLimits::default().with_max_vertices(2), "vertices"),
        (ImportLimits::default().with_max_indices(2), "indices"),
    ] {
        let error = importer(ImportMode::Strict)
            .with_limits(limits)
            .read_bytes("limits.3mf", &bytes)
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource, .. } if *resource == expected),
            "{error}"
        );
    }
}

#[test]
fn production_only_opens_models_reached_from_build_items() {
    let resources = mesh(1, "", TRIANGLE)
        + r#"<object id="2"><components>
        <component objectid="1" prod:path="/3D/unused.model"/>
    </components></object>"#;
    let xml = model("meter", "", &resources, r#"<item objectid="1"/>"#);
    let unused = model("meter", "", &mesh(1, "", TRIANGLE), "");
    let rels = relationships(&[("unused.model", MODEL_REL)]);
    let bytes = package(
        &xml,
        &[
            ("3D/_rels/3dmodel.model.rels", rels.as_bytes()),
            ("3D/unused.model", unused.as_bytes()),
        ],
        true,
    );
    let report = importer(ImportMode::Strict)
        .with_limits(
            ImportLimits::default()
                .with_max_vertices(3)
                .with_max_meshes(1),
        )
        .read_bytes("selected.3mf", &bytes)
        .unwrap();
    assert_eq!(report.scene.meshes.len(), 1);
}

#[test]
fn rejects_dangling_supported_relationships() {
    let xml = model(
        "meter",
        "",
        &mesh(1, "", TRIANGLE),
        r#"<item objectid="1"/>"#,
    );
    let rels = relationships(&[("does-not-exist.model", MODEL_REL)]);
    let bytes = package(
        &xml,
        &[("3D/_rels/3dmodel.model.rels", rels.as_bytes())],
        false,
    );
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer(mode)
            .read_bytes("dangling.3mf", &bytes)
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::Asset { path, .. } if path.as_str() == "3D/does-not-exist.model"),
            "{error}"
        );
    }
}

#[test]
fn strict_checks_package_content_types_and_lenient_diagnoses_compatibility() {
    let xml = model(
        "meter",
        "",
        &mesh(1, "", TRIANGLE),
        r#"<item objectid="1"/>"#,
    );
    let rels = relationships(&[("/3D/3dmodel.model", MODEL_REL)]);
    let parts = [
        ("_rels/.rels", rels.as_bytes()),
        (MODEL_PATH, xml.as_bytes()),
    ];
    let strict = importer(ImportMode::Strict);
    let lenient = importer(ImportMode::Lenient);

    let missing = zip_parts(parts, false);
    let Err(error) = strict.read_bytes("missing.3mf", &missing) else {
        panic!("missing type manifest")
    };
    assert!(error.to_string().contains(CONTENT_TYPES_PATH), "{error}");
    let report = lenient.read_bytes("missing.3mf", &missing).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.code == "3mf.missing_content_types")
    );

    let override_type = |type_name| {
        CONTENT_TYPES.replace(
            "</Types>",
            &format!(
                r#"<Override PartName="/3d/3DMODEL.model" ContentType="{type_name}"/></Types>"#
            ),
        )
    };
    let mismatch = override_type("text/plain");
    let bytes = zip_parts(
        parts
            .into_iter()
            .chain([(CONTENT_TYPES_PATH, mismatch.as_bytes())]),
        false,
    );
    let error = strict.read_bytes("mismatch.3mf", &bytes).unwrap_err();
    assert!(error.to_string().contains("content type"), "{error}");
    let report = lenient.read_bytes("mismatch.3mf", &bytes).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.code == "3mf.content_type_mismatch")
    );

    let correct = override_type("application/vnd.ms-package.3dmanufacturing-3dmodel+xml");
    let bytes = zip_parts(
        parts
            .into_iter()
            .chain([(CONTENT_TYPES_PATH, correct.as_bytes())]),
        false,
    );
    assert_eq!(
        strict
            .read_bytes("override.3mf", &bytes)
            .unwrap()
            .scene
            .meshes
            .len(),
        1
    );
}

#[test]
fn bounds_package_content_type_mappings_and_string_bytes() {
    let xml = model("meter", "", "", "");
    let types = format!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
          <Default Extension="model" ContentType="{MODEL_TYPE}"/>
          <Default Extension="sp&#97;re" ContentType="text/&#112;lain"/>
          <Default Extension="png" ContentType="image/png"/>
          <Override PartName="/{MODEL_PATH}" ContentType="{MODEL_TYPE}"/>
        </Types>"#
    );
    let archive = |types: &str| package(&xml, &[(CONTENT_TYPES_PATH, types.as_bytes())], true);
    let bytes = archive(&types);
    let extra = types.replace(
        "</Types>",
        r#"<Default Extension="extra" ContentType="text/plain"/></Types>"#,
    );
    let rels = relationships(&[("/3D/3dmodel.model", MODEL_REL)]);
    let exact_total = (bytes.len()
        + rels.len()
        + xml.len()
        + types.len()
        + "model".len()
        + "spare".len()
        + "text/plain".len()
        + "png".len()
        + "image/png".len()
        + MODEL_PATH.len()
        + 2 * MODEL_TYPE.len()) as u64;
    let parsed_parts_total = exact_total + index_bytes(&bytes);
    let exact_total = parsed_parts_total + MODEL_BINDINGS;
    let limits = ImportLimits::default()
        .with_max_files(3)
        .with_max_total_bytes(exact_total);
    importer(ImportMode::Strict)
        .with_limits(limits)
        .read_bytes("content-types.3mf", &bytes)
        .unwrap();
    let error = importer(ImportMode::Strict)
        .with_limits(limits.with_max_total_bytes(exact_total - 1))
        .read_bytes("content-types.3mf", &bytes)
        .unwrap_err();
    assert_limit(&error, "XML namespace bytes", exact_total, exact_total - 1);
    let error = importer(ImportMode::Strict)
        .with_limits(limits.with_max_total_bytes(parsed_parts_total - 1))
        .read_bytes("content-types.3mf", &bytes)
        .unwrap_err();
    assert_limit(
        &error,
        "ZIP total bytes",
        parsed_parts_total,
        parsed_parts_total - 1,
    );
    let error = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_files(limits.max_files))
        .read_bytes("content-types.3mf", &archive(&extra))
        .unwrap_err();
    assert_limit(&error, "OPC default content types", 4, 3);
    let overrides = types.replace(
        "</Types>",
        r#"
        <Override PartName="/_rels/.rels" ContentType="text/plain"/>
        <Override PartName="/[Content_Types].xml" ContentType="text/plain"/>
        <Override PartName="/extra" ContentType="text/plain"/>
    </Types>"#,
    );
    let error = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_files(3))
        .read_bytes("content-types.3mf", &archive(&overrides))
        .unwrap_err();
    assert_limit(&error, "OPC override content types", 4, 3);
}

#[test]
fn bounds_encoded_xml_attributes_in_skipped_elements_before_normalization() {
    let max = 64 * 1024;
    let at_limit = "&amp;".repeat(max / 5) + &"x".repeat(max % 5);
    let archive = |key: &str, attribute: &str| {
        let xml = model(
            "meter",
            &format!(r#"<ignored><nested {key}="{attribute}"/></ignored>"#),
            &mesh(1, "", TRIANGLE),
            r#"<item objectid="1"/>"#,
        );
        package(&xml, &[], true)
    };
    let importer = importer(ImportMode::Lenient);
    importer
        .read_bytes("attributes.3mf", &archive("value", &at_limit))
        .unwrap();
    let over_limit = at_limit + "&unknown;";
    for key in ["value", "xmlns:xml"] {
        let error = importer
            .read_bytes("attributes.3mf", &archive(key, &over_limit))
            .unwrap_err();
        assert_limit(
            &error,
            "XML attribute bytes",
            over_limit.len() as u64,
            max as u64,
        );
    }
}

#[test]
fn rejects_invalid_xml_and_bounds_decompression_before_parsing() {
    let valid = model(
        "millimeter",
        "",
        &mesh(1, "", TRIANGLE),
        r#"<item objectid="1"/>"#,
    );
    for broken in [
        format!("<!DOCTYPE model [<!ENTITY x SYSTEM 'file:///not-read'>]>{valid}"),
        valid.replace("</vertices>", "</triangles>"),
        format!("{valid}<another-root/>"),
        valid.replace("v3=\"2\"", "v3=\"3\""),
        valid.replace("<resources>", "<resources vendor=broken>"),
        valid.replace(
            "</model>",
            "<ignored><tag vendor=broken /></ignored></model>",
        ),
        valid.replace("</model>", "<ignored vendor='&nbsp;'/></model>"),
        valid.replace("<resources>", "<resources undeclared:vendor=\"value\">"),
    ] {
        assert!(
            importer(ImportMode::Lenient)
                .read_bytes("invalid.3mf", &package(&broken, &[], true))
                .is_err()
        );
    }
    let broken = valid.replace("</model>", "<ignored>&unknown;</ignored></model>");
    let error = importer(ImportMode::Lenient)
        .read_bytes("invalid.3mf", &package(&broken, &[], true))
        .unwrap_err();
    assert!(
        error.to_string().contains("unknown XML entity reference"),
        "{error}"
    );
    let location = error.location().unwrap();
    assert_eq!(location.path.as_ref().unwrap().as_str(), MODEL_PATH);
    let after_reference = broken.find("</ignored>").unwrap();
    assert_eq!(location.byte_span, Some(after_reference..after_reference));

    let xml = valid.replace(
        "</model>",
        &format!("<!--{}--></model>", "x".repeat(16_384)),
    );
    let bytes = package(&xml, &[], true);
    assert!(bytes.len() < 2_048);
    let error = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_file_bytes(2_048))
        .read_bytes("oversize.3mf", &bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "ZIP entry bytes",
            maximum: 2_048,
            actual,
        } if *actual == xml.len() as u64
    ));

    let mut forged = bytes;
    let directory_entry = forged
        .windows(4)
        .enumerate()
        .find_map(|(offset, signature)| {
            (signature == b"PK\x01\x02"
                && forged
                    .get(offset + 46..)?
                    .starts_with(MODEL_PATH.as_bytes()))
            .then_some(offset)
        })
        .expect("model central directory entry");
    forged[directory_entry + 24..directory_entry + 28].copy_from_slice(&64u32.to_le_bytes());
    let error = importer(ImportMode::Strict)
        .read_bytes("forged.3mf", &forged)
        .unwrap_err();
    assert!(error.to_string().contains("expected 64, got 65"), "{error}");
}

#[test]
#[ignore = "requires the local Assimp reference fixtures"]
fn assimp_reference_fixtures() {
    let directory = std::env::var_os("BAOZI_ASSIMP_3MF_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../repo-ref/assimp/test/models/3MF")
        });
    let load = |name| {
        std::fs::read(directory.join(name))
            .expect("set BAOZI_ASSIMP_3MF_DIR to Assimp's 3MF fixtures")
    };
    let importer = importer(ImportMode::Strict);
    let name = "box.3mf";
    let report = importer.read_bytes(name, &load(name)).unwrap();
    let cube = &report.scene.meshes[0].primitives[0];
    assert_eq!((cube.positions.len(), cube.face_count()), (8, 12));
    let bounds = report.scene.compute_bounds().unwrap();
    assert_eq!(bounds.min, Vec3::ZERO);
    assert_eq!(bounds.max, Vec3::new(10.0, 20.0, 30.0));

    for (name, meshes, roots, instances) in [
        ("production_components.3mf", 2, 1, 2),
        ("cube_gears_prod_req.3mf", 17, 17, 17),
    ] {
        let scene = importer.read_bytes(name, &load(name)).unwrap().scene;
        assert_eq!(
            (
                scene.meshes.len(),
                scene.roots.len(),
                scene.mesh_instances.len()
            ),
            (meshes, roots, instances)
        );
    }
    let name = "malformed_property_index_oob.3mf";
    let error = importer.read_bytes(name, &load(name)).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("property index is out of bounds"),
        "{error}"
    );
}
