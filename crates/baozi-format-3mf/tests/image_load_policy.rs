use std::io::Write;

use baozi_core::{ImageData, Scene};
use baozi_format_3mf::ThreeMfImporter;
use baozi_import::{ImageLoadPolicy, ImportLimits, ImportMode, Importer};
use rawzip::{CompressionMethod, ZipArchiveWriter};

const SOURCE: &str = "prints/plate.3mf";
const MODEL: &str = r##"<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"
    xmlns:m="http://schemas.microsoft.com/3dmanufacturing/material/2015/02">
    <resources>
        <basematerials id="1"><base name="Red" displaycolor="#FF0000"/></basematerials>
        <m:texture2d id="2" path="/Textures/Paint%20One.PNG" contenttype="image/png"/>
        <m:texture2dgroup id="3" texid="2">
            <m:tex2coord u="0" v="0"/><m:tex2coord u="1" v="0"/><m:tex2coord u="0" v="1"/>
        </m:texture2dgroup>
        <object id="4" type="surface">
            <mesh>
                <vertices>
                    <vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/>
                    <vertex x="0" y="1" z="0"/><vertex x="1" y="1" z="0"/>
                </vertices>
                <triangles>
                    <triangle v1="0" v2="1" v3="2" pid="1" p1="0"/>
                    <triangle v1="1" v2="3" v3="2" pid="3" p1="0" p2="1" p3="2"/>
                </triangles>
            </mesh>
        </object>
    </resources>
    <build><item objectid="4"/></build>
</model>"##;
const START_PART: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
    <Relationship Id="model" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/model.model"/>
</Relationships>"#;
const TEXTURE_RELATIONSHIP: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
    <Relationship Id="texture" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dtexture" Target="../Textures/Paint%20One.PNG"/>
</Relationships>"#;
const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
    <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
    <Override PartName="/Textures/Paint%20One.PNG" ContentType="image/png"/>
</Types>"#;
const MEMBER: &str = "Textures/Paint%20One.PNG";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0dIDAT\x78\x9c\x63\x50\x75\x68\x38\0\0\x03\x19\x01\xa6\xbe\xad\x8e\xd3\0\0\0\0IEND\xae\x42\x60\x82";

#[derive(Clone, Copy)]
enum Part {
    Valid,
    InvalidDeflate,
    Absent,
}

fn package(part: Part, relationships: &str) -> Vec<u8> {
    let mut zip = ZipArchiveWriter::new(Vec::new());
    for (path, xml) in [
        ("_rels/.rels", START_PART),
        ("[Content_Types].xml", CONTENT_TYPES),
        ("3D/model.model", MODEL),
        ("3D/_rels/model.model.rels", relationships),
    ] {
        let (mut entry, config) = zip.new_file(path).start().unwrap();
        let mut data = config.wrap(&mut entry);
        data.write_all(xml.as_bytes()).unwrap();
        let (_, descriptor) = data.finish().unwrap();
        entry.finish(descriptor).unwrap();
    }
    if !matches!(part, Part::Absent) {
        let (mut entry, config) = zip
            .new_file(MEMBER)
            .compression_method(CompressionMethod::DEFLATE)
            .start()
            .unwrap();
        let descriptor = if matches!(part, Part::Valid) {
            let encoder =
                flate2::write::DeflateEncoder::new(&mut entry, flate2::Compression::fast());
            let mut data = config.wrap(encoder);
            data.write_all(PNG).unwrap();
            let (encoder, descriptor) = data.finish().unwrap();
            encoder.finish().unwrap();
            descriptor
        } else {
            let mut data = config.wrap(&mut entry);
            data.write_all(b"\x07invalid raw DEFLATE block").unwrap();
            data.finish().unwrap().1
        };
        entry.finish(descriptor).unwrap();
    }
    zip.finish().unwrap()
}

fn importer(mode: ImportMode) -> Importer {
    Importer::default()
        .with_format(ThreeMfImporter)
        .with_mode(mode)
}

fn no_image_bytes() -> ImportLimits {
    ImportLimits {
        max_image_bytes: 0,
        ..ImportLimits::default()
    }
}

fn assert_surface(scene: &Scene) {
    scene.validate().unwrap();
    let [solid, textured] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected one solid and one textured triangle");
    };
    for primitive in [solid, textured] {
        assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
        assert_eq!(primitive.positions.len(), 3);
    }
    assert_eq!(textured.texcoords.len(), 1);
    let material = &scene[solid.material.unwrap()];
    assert_eq!(material.name.as_deref(), Some("Red"));
    assert_eq!(
        material.pbr_metallic_roughness.unwrap().base_color,
        [1.0, 0.0, 0.0, 1.0]
    );
}

#[test]
fn default_load_still_reads_and_checks_deflated_image_parts() {
    let importer = importer(ImportMode::Strict);
    let report = importer
        .read_bytes(SOURCE, &package(Part::Valid, TEXTURE_RELATIONSHIP))
        .unwrap();
    assert_surface(&report.scene);
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = &report.scene.images[0].data
    else {
        panic!("expected an encoded image");
    };
    assert_eq!(bytes.as_ref(), PNG);
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert_eq!(uri.as_deref(), Some("/Textures/Paint%20One.PNG"));

    let error = importer
        .read_bytes(SOURCE, &package(Part::InvalidDeflate, TEXTURE_RELATIONSHIP))
        .unwrap_err();
    assert_eq!(error.asset_path().unwrap().as_str(), MEMBER);
    assert!(!error.is_not_found());
}

#[test]
fn reference_only_keeps_the_opc_namespace_without_reading_the_member() {
    for part in [Part::InvalidDeflate, Part::Absent] {
        let report = importer(ImportMode::Strict)
            .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly)
            .with_limits(no_image_bytes())
            .read_bytes(SOURCE, &package(part, TEXTURE_RELATIONSHIP))
            .unwrap();
        assert!(report.diagnostics.is_empty());
        assert!(report.missing_assets().next().is_none());
        let scene = report.scene;
        assert_surface(&scene);
        assert_eq!(scene.images.len(), 1);
        assert_eq!(scene.textures.len(), 1);
        assert_eq!(scene.samplers.len(), 1);
        let ImageData::External { uri, media_type } = &scene.images[0].data else {
            panic!("expected an external image");
        };
        assert_eq!(uri, "prints/plate.3mf[/Textures/Paint%20One.PNG]");
        assert_eq!(media_type.as_deref(), Some("image/png"));
    }
}

#[test]
fn skip_keeps_the_surface_and_base_color_without_loading_images() {
    for part in [Part::InvalidDeflate, Part::Absent] {
        let report = importer(ImportMode::Strict)
            .with_image_load_policy(ImageLoadPolicy::Skip)
            .with_limits(no_image_bytes())
            .read_bytes(SOURCE, &package(part, TEXTURE_RELATIONSHIP))
            .unwrap();
        assert!(report.diagnostics.is_empty());
        assert!(report.missing_assets().next().is_none());
        let scene = report.scene;
        assert_surface(&scene);
        assert!(scene.images.is_empty());
        assert!(scene.textures.is_empty());
        assert!(scene.samplers.is_empty());
        assert!(
            scene
                .materials
                .iter()
                .all(|material| material.bindings.is_empty())
        );
    }
}

#[test]
fn deferring_payloads_does_not_bypass_opc_relationship_rules() {
    let undeclared = package(
        Part::InvalidDeflate,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#,
    );
    for policy in [ImageLoadPolicy::ExternalRefOnly, ImageLoadPolicy::Skip] {
        let error = importer(ImportMode::Strict)
            .with_image_load_policy(policy)
            .read_bytes(SOURCE, &undeclared)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("does not declare a relationship")
        );

        let report = importer(ImportMode::Lenient)
            .with_image_load_policy(policy)
            .read_bytes(SOURCE, &undeclared)
            .unwrap();
        assert_eq!(report.diagnostics[0].code, "3mf.missing_relationship");
        assert!(report.missing_assets().next().is_none());
        assert_surface(&report.scene);
    }
}
