use baozi_core::{Axis, Vec3};
use baozi_format_collada::ColladaImporter;
use baozi_import::{FormatRegistry, ImportErrorKind, ImportLimits, ImportMode, Importer};

fn importer(mode: ImportMode) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(ColladaImporter).unwrap();
    Importer::new(registry).with_mode(mode)
}

#[test]
fn xml_namespace_version_and_discovery_preserve_authored_values() {
    let source = r##"<?xml version="1.0"?>
<c:COLLADA xmlns:c="http://www.collada.org/2008/03/COLLADASchema" version="1.5.0">
 <c:asset><c:unit meter=" 0.01 "/><c:up_axis>Z_UP</c:up_axis></c:asset>
 <c:library_visual_scenes>
  <c:visual_scene id="Scene1" name="First &amp; Last"/>
  <c:visual_scene id="Scene2" name="Second">
   <c:node id="A&#x31;"><c:translate>3 4 5</c:translate></c:node>
  </c:visual_scene>
 </c:library_visual_scenes>
 <c:scene><c:instance_visual_scene url="#Scene2"/></c:scene>
</c:COLLADA>"##;
    let bytes = ["\u{feff}".as_bytes(), source.as_bytes()].concat();
    let importer = importer(ImportMode::Strict);
    let catalog = importer.list_scenes_bytes("source.data", &bytes).unwrap();
    assert_eq!(catalog[0].name.as_deref(), Some("First & Last"));
    assert!(!catalog[0].is_default && catalog[1].is_default);
    let scene = importer.read_bytes("source.data", &bytes).unwrap().scene;
    assert_eq!(scene.space.up_axis, Some(Axis::PosZ));
    assert_eq!(scene.space.unit_scale_to_meters, Some(0.01));
    assert_eq!(scene.nodes[0].name.as_deref(), Some("A1"));
    assert_eq!(
        scene.nodes[0]
            .transform
            .to_matrix()
            .transform_point3(Vec3::ZERO),
        Vec3::new(3.0, 4.0, 5.0)
    );
}

#[test]
fn local_asset_units_scale_translations_and_follow_node_scope() {
    let source = br##"<COLLADA version="1.4.1">
<library_nodes><node id="Library"><translate>0 0 100</translate></node></library_nodes>
<library_visual_scenes><visual_scene id="Scene">
 <node id="Centimeters">
  <asset><unit meter="0.01"/></asset>
  <translate>100 0 0</translate>
  <node id="Matrix"><matrix>2 0 0 0  0 3 0 200  0 0 4 0  0 0 0 1</matrix></node>
  <node id="Eye"><lookat>0 0 300 0 0 0 0 1 0</lookat></node>
  <node id="Meters"><asset><unit name="meter"/></asset><translate>0 4 0</translate></node>
  <instance_node url="#Library"/>
 </node>
 <node id="Sibling"><translate>4 0 0</translate></node>
</visual_scene></library_visual_scenes>
</COLLADA>"##;
    let report = importer(ImportMode::Strict)
        .read_bytes("units.dae", source)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.space.unit_scale_to_meters, Some(1.0));
    let worlds = scene.compute_world_transforms();
    for (name, expected) in [
        ("Centimeters", [1.0, 0.0, 0.0]),
        ("Matrix", [1.0, 2.0, 0.0]),
        ("Eye", [1.0, 0.0, 3.0]),
        ("Meters", [1.0, 4.0, 0.0]),
        ("Library", [1.0, 0.0, 1.0]),
        ("Sibling", [4.0, 0.0, 0.0]),
    ] {
        let (id, _) = scene
            .nodes_iter()
            .find(|(_, node)| node.name.as_deref() == Some(name))
            .unwrap();
        assert_eq!(
            worlds[id].transform_point3(Vec3::ZERO),
            Vec3::from(expected)
        );
        if name == "Matrix" {
            assert_eq!(
                worlds[id].transform_vector3(Vec3::ONE),
                Vec3::new(2.0, 3.0, 4.0)
            );
        }
    }
}

#[test]
fn node_asset_converts_to_the_document_unit_before_narrowing() {
    let source = r#"<COLLADA version="1.4.1">
<asset><unit meter="0.1"/></asset>
<library_visual_scenes><visual_scene id="Scene">
 <node><asset><unit meter="1e-41"/></asset><translate>1e41 0 0</translate></node>
</visual_scene></library_visual_scenes>
</COLLADA>"#;
    let importer = importer(ImportMode::Strict);
    let scene = importer
        .read_bytes("units.dae", source.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.space.unit_scale_to_meters, Some(0.1));
    assert_eq!(
        scene.compute_world_transforms()[0].transform_point3(Vec3::ZERO),
        Vec3::new(10.0, 0.0, 0.0)
    );

    let overflow = source.replace("1e-41", "1");
    let error = importer
        .read_bytes("units.dae", overflow.as_bytes())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
}

#[test]
fn differing_node_asset_up_axis_is_reported_as_loss() {
    let source = br#"<COLLADA version="1.4.1">
<asset><up_axis>Z_UP</up_axis></asset>
<library_visual_scenes><visual_scene id="Scene">
 <node><asset><up_axis>Z_UP</up_axis></asset></node>
 <node><asset><up_axis>X_UP</up_axis></asset><translate>1 2 3</translate></node>
</visual_scene></library_visual_scenes>
</COLLADA>"#;
    let error = importer(ImportMode::Strict)
        .read_bytes("axis.dae", source)
        .unwrap_err();
    assert!(error.to_string().contains("node-local up_axis"));

    let report = importer(ImportMode::Lenient)
        .read_bytes("axis.dae", source)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "collada.asset");
    assert_eq!(report.scene.space.up_axis, Some(Axis::PosZ));
    assert_eq!(
        report.scene.compute_world_transforms()[1].transform_point3(Vec3::ZERO),
        Vec3::new(1.0, 2.0, 3.0)
    );
}

#[test]
fn xml_rejects_dtd_duplicate_ids_and_oversize_attributes() {
    let importer = importer(ImportMode::Lenient);
    for (xml, expected) in [
        (
            r#"<!DOCTYPE COLLADA><COLLADA version="1.4.1"/>"#.to_owned(),
            "document types",
        ),
        (
            r#"<COLLADA version="1.4.1"><extra id="duplicate"/><extra id="duplicate"/></COLLADA>"#
                .to_owned(),
            "duplicate XML ID",
        ),
        (
            r#"<COLLADA version="1.4.1"><extra>&unknown;</extra></COLLADA>"#.to_owned(),
            "unknown XML entity",
        ),
    ] {
        let error = importer
            .read_bytes("source.dae", xml.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    let xml = format!(
        r#"<COLLADA version="1.4.1"><extra xmlns:u="urn:unknown"><u:note text="{}&amp;"/></extra></COLLADA>"#,
        "0".repeat(64 * 1024)
    );
    let error = importer
        .read_bytes("source.dae", xml.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "COLLADA XML attribute bytes",
            ..
        }
    ));
}

#[test]
fn xml_honors_the_configured_import_depth() {
    let input = |children: usize| {
        format!(
            "<COLLADA version=\"1.4.1\">{}{}</COLLADA>",
            "<extra>".repeat(children),
            "</extra>".repeat(children)
        )
    };
    for maximum in [2, 260] {
        let limits = ImportLimits::default().with_max_depth(maximum);
        let permitted = input(maximum - 1);
        let rejected = input(maximum);
        let importer = importer(ImportMode::Strict).with_limits(limits);
        importer
            .read_bytes("nested.dae", permitted.as_bytes())
            .unwrap();
        let error = importer
            .read_bytes("nested.dae", rejected.as_bytes())
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "COLLADA XML depth",
                maximum: depth,
                actual,
            } if *depth == maximum as u64 && *actual == *depth + 1
        ));
    }
}

#[test]
fn xml_resolves_scoped_namespaces_and_validates_skipped_attributes() {
    let xml = r#"<c:COLLADA xmlns:c="http://www.collada.org/2005/11/COLLADASchem&#97;" version="1.4.1">
 <c:extra xmlns:c="urn:vendor" vendor:attribute="ignored"><c:asset><c:up_axis>X_UP</c:up_axis></c:asset></c:extra>
 <c:asset><c:up_axis>Z_UP</c:up_axis></c:asset>
</c:COLLADA>"#;
    let importer = importer(ImportMode::Strict);
    let scene = importer
        .read_bytes("namespace.dae", xml.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.space.up_axis, Some(Axis::PosZ));

    for (attribute, expected) in [
        ("vendor:bad='&unknown;'", "unrecognized entity"),
        ("xmlns:='urn:vendor'", "invalid qualified XML name"),
    ] {
        let malformed = xml.replace("<c:extra", &format!("<c:extra {attribute}"));
        let error = importer
            .read_bytes("namespace.dae", malformed.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
        let location = error.location().unwrap();
        assert_eq!(location.path.as_ref().unwrap().as_str(), "namespace.dae");
        let start = malformed.find("<c:asset>").unwrap();
        assert_eq!(location.byte_span, Some(start..start));
    }
}

#[test]
fn only_lenient_mode_retains_ids_with_spaces_for_local_references() {
    let source = br##"<COLLADA version="1.4.1">
<library_nodes><node id="Library node"><translate>1 2 3</translate></node></library_nodes>
<library_visual_scenes><visual_scene id="Scene"><node id="Root">
 <instance_node url="#Library node"/>
</node></visual_scene></library_visual_scenes></COLLADA>"##;
    let error = importer(ImportMode::Strict)
        .read_bytes("ids.dae", source)
        .unwrap_err();
    assert!(error.to_string().contains("XML ID contains whitespace"));
    let report = importer(ImportMode::Lenient)
        .read_bytes("ids.dae", source)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "collada.xml_id");
    assert_eq!(report.scene.nodes[1].name.as_deref(), Some("Library node"));
    assert_eq!(
        report.scene.compute_world_transforms()[1].transform_point3(Vec3::ZERO),
        Vec3::new(1.0, 2.0, 3.0),
    );
}

#[test]
fn graph_expansion_rejects_cycles_and_applies_occurrence_limits() {
    let source = r##"<COLLADA version="1.4.1">
<library_nodes>
 <node id="Branch"><instance_node url="#Leaf"/><instance_node url="#Leaf"/></node>
 <node id="Leaf"><translate>1 2 3</translate></node>
</library_nodes>
<library_visual_scenes><visual_scene id="Scene"><node id="Root">
 <instance_node url="#Branch"/><instance_node url="#Branch"/>
</node></visual_scene></library_visual_scenes>
<scene><instance_visual_scene url="#Scene"/></scene>
</COLLADA>"##;
    let importer = importer(ImportMode::Strict);
    let scene = importer
        .read_bytes("graph.dae", source.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.nodes.len(), 7);
    assert_eq!(scene.roots.len(), 1);
    assert_eq!(
        scene
            .nodes
            .iter()
            .filter(|node| node.name.as_deref() == Some("Leaf"))
            .count(),
        4
    );

    let cyclic = source.replace(
        "<translate>1 2 3</translate>",
        r##"<instance_node url="#Branch"/>"##,
    );
    let error = importer
        .read_bytes("cycle.dae", cyclic.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("instance_node cycle"), "{error}");

    let error = importer
        .with_limits(ImportLimits::default().with_max_nodes(6))
        .read_bytes("limited.dae", source.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "nodes",
            actual: 7,
            ..
        }
    ));
}

#[test]
fn ordered_transforms_keep_matrix_translation_and_shear() {
    let source = br#"<COLLADA version="1.4.1">
<library_visual_scenes><visual_scene id="Scene"><node id="Root">
 <translate>1 0 0</translate>
 <rotate>0 0 1 90</rotate>
 <matrix>1 0 0 2  0 1 0 0  0 0 1 0  0 0 0 1</matrix>
 <skew>45 1 0 0 0 1 0</skew>
 <node id="Eye"><lookat>0 0 3 0 0 0 0 1 0</lookat></node>
</node></visual_scene></library_visual_scenes></COLLADA>"#;
    let scene = importer(ImportMode::Strict)
        .read_bytes("transforms.dae", source)
        .unwrap()
        .scene;
    let worlds = scene.compute_world_transforms();
    let start = worlds[0].transform_point3(Vec3::ZERO);
    let tip = worlds[0].transform_point3(Vec3::new(1.0, 0.0, 0.0));
    assert!(
        (start - Vec3::new(1.0, 2.0, 0.0)).length() < 1e-5,
        "{start:?}"
    );
    assert!((tip - Vec3::new(0.0, 3.0, 0.0)).length() < 1e-5, "{tip:?}");
    let eye = worlds[1].transform_point3(Vec3::ZERO);
    assert!((eye - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-5, "{eye:?}");
}
