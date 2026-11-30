use baozi_core::{MetadataMap, MetadataValue, Scene};
use baozi_format_collada::ColladaImporter;
use baozi_import::{
    CustomPropertiesOptions, ImportErrorKind, ImportLimits, ImportMode, ImportOptions, Importer,
};

const KEY: &str = "collada.extra";
const PATH: &str = "models/custom-properties.dae";

const SOURCE: &str = r##"<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema"
 xmlns:studio="urn:studio" version="1.4.1">
 <library_effects><effect id="fx"><profile_COMMON><technique sid="common">
  <lambert><diffuse><color>1 1 1 1</color></diffuse></lambert>
 </technique></profile_COMMON></effect></library_effects>
 <library_materials>
  <material id="Paint"><instance_effect url="#fx"/>
   <extra><technique profile="DCC"><keep_owner>paint</keep_owner></technique></extra>
  </material>
  <material id="Primer"><instance_effect url="#fx"/>
   <extra><technique profile="DCC"><keep_owner>primer</keep_owner></technique></extra>
  </material>
 </library_materials>
 <library_geometries><geometry id="Triangle"><mesh>
  <source id="p"><float_array id="p-data" count="9">0 0 0 1 0 0 0 1 0</float_array>
   <technique_common><accessor source="#p-data" count="3" stride="3">
    <param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/>
   </accessor></technique_common>
  </source>
  <vertices id="verts"><input semantic="POSITION" source="#p"/></vertices>
  <triangles count="1"><input semantic="VERTEX" source="#verts" offset="0"/><p>0 1 2</p></triangles>
  <extra><technique profile="DCC"><keep_owner>mesh</keep_owner></technique></extra>
 </mesh>
  <extra><technique profile="DCC"><keep_owner>geometry</keep_owner></technique></extra>
 </geometry></library_geometries>
 <library_visual_scenes><visual_scene id="Main"><node id="Root">
  <instance_geometry url="#Triangle"/>
  <extra>
   <technique profile="DCC">
    <nested>mixed content<keep_text>  001 &amp; <![CDATA[<raw>]]> é  </keep_text><keep_text>second</keep_text></nested>
    <other><keep_text/></other>
    <keep_text><drop>plain</drop></keep_text>
    <studio:panel id="Root"><studio:keep_flag>true</studio:keep_flag></studio:panel>
   </technique>
   <technique profile="ALT"><nested><keep_text>alternate</keep_text></nested></technique>
  </extra>
  <extra><technique profile="DCC"><nested><keep_text>third</keep_text></nested></technique></extra>
 </node></visual_scene></library_visual_scenes>
 <scene><instance_visual_scene url="#Main"/></scene>
 <extra><technique profile="DCC"><keep_owner>document</keep_owner></technique></extra>
</COLLADA>"##;

fn importer() -> Importer {
    Importer::default().with_format(ColladaImporter)
}

fn options() -> ImportOptions {
    ImportOptions::new().with_mode(ImportMode::Strict)
}

fn properties<'a>(metadata: &'a MetadataMap, profile: &str) -> &'a MetadataMap {
    let Some(MetadataValue::Map(profiles)) = metadata.get(KEY) else {
        panic!("missing {KEY} in {metadata:?}");
    };
    let Some(MetadataValue::Map(paths)) = profiles.get(profile) else {
        panic!("missing {profile} in {profiles:?}");
    };
    paths
}

fn assert_values(paths: &MetadataMap, path: &str, expected: &[&str]) {
    let Some(MetadataValue::Array(values)) = paths.get(path) else {
        panic!("missing {path} in {paths:?}");
    };
    assert_eq!(values.len(), expected.len());
    for (value, text) in values.iter().zip(expected) {
        assert!(
            matches!(value, MetadataValue::String(value) if value == text),
            "{value:?}"
        );
    }
}

fn assert_uncaptured(scene: &Scene) {
    assert_eq!(scene.nodes.len(), 1);
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.materials.len(), 2);
    assert!(!scene.metadata.contains_key(KEY));
    assert!(!scene.nodes[0].metadata.contains_key(KEY));
    assert!(!scene.meshes[0].metadata.contains_key(KEY));
    assert!(
        scene
            .materials
            .iter()
            .all(|mat| !mat.metadata.contains_key(KEY))
    );
}

#[test]
fn captured_text_normalizes_literal_line_endings_and_preserves_character_references() {
    let text = "<keep_text>a\r\nb\rc<![CDATA[\r\nd\re]]>&#13;f</keep_text>";
    let source = SOURCE.replace("<keep_text>second</keep_text>", text);
    let options = options().with_option(CustomPropertiesOptions::CaptureAll);
    let scene = importer()
        .read_bytes_with(PATH, source.as_bytes(), &options)
        .unwrap()
        .scene;
    assert_values(
        properties(&scene.nodes[0].metadata, "DCC"),
        "nested/keep_text",
        &["  001 & <raw> é  ", "a\nb\nc\nd\ne\rf", "third"],
    );
}

#[test]
fn capture_is_disabled_by_default_and_empty_matches_spend_no_quota() {
    let options = options().with_limits(
        ImportLimits::default()
            .with_max_custom_properties(0)
            .with_max_custom_property_bytes(0),
    );
    let importer = importer();
    let report = importer
        .read_bytes_with(PATH, SOURCE.as_bytes(), &options)
        .unwrap();
    assert_uncaptured(&report.scene);
    for selection in [
        CustomPropertiesOptions::Disabled,
        CustomPropertiesOptions::PrefixAllowlist(Vec::new()),
        CustomPropertiesOptions::PrefixAllowlist(vec!["absent".into()]),
    ] {
        let report = importer
            .read_bytes_with(
                PATH,
                SOURCE.as_bytes(),
                &options.clone().with_option(selection),
            )
            .unwrap();
        assert_uncaptured(&report.scene);
    }
}

#[test]
fn capture_all_projects_leaves_to_their_entities_in_authored_order() {
    let report = importer()
        .read_bytes_with(
            PATH,
            SOURCE.as_bytes(),
            &options().with_option(CustomPropertiesOptions::CaptureAll),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    assert_eq!(scene.nodes.len(), 1);
    let node = properties(&scene.nodes[0].metadata, "DCC");
    assert_eq!(node.len(), 4);
    assert_values(
        node,
        "nested/keep_text",
        &["  001 & <raw> é  ", "second", "third"],
    );
    assert_values(node, "other/keep_text", &[""]);
    assert_values(node, "keep_text/drop", &["plain"]);
    assert_values(node, "studio:panel/studio:keep_flag", &["true"]);
    assert_values(
        properties(&scene.nodes[0].metadata, "ALT"),
        "nested/keep_text",
        &["alternate"],
    );
    assert_values(
        properties(&scene.meshes[0].metadata, "DCC"),
        "keep_owner",
        &["mesh", "geometry"],
    );
    assert_values(
        properties(&scene.metadata, "DCC"),
        "keep_owner",
        &["document"],
    );
    assert_values(
        properties(&scene.materials[0].metadata, "DCC"),
        "keep_owner",
        &["paint"],
    );
    assert_values(
        properties(&scene.materials[1].metadata, "DCC"),
        "keep_owner",
        &["primer"],
    );
    assert_eq!(scene.materials[0].legacy, scene.materials[1].legacy);
}

#[test]
fn allowlist_matches_authored_leaf_names_instead_of_profile_or_path() {
    let scene = importer()
        .read_bytes_with(
            PATH,
            SOURCE.as_bytes(),
            &options().with_option(CustomPropertiesOptions::PrefixAllowlist(vec![
                "keep_".into(),
                "studio:keep_".into(),
                "DCC".into(),
                "nested/".into(),
            ])),
        )
        .unwrap()
        .scene;
    let node = properties(&scene.nodes[0].metadata, "DCC");
    assert_eq!(node.len(), 3);
    assert_values(
        node,
        "nested/keep_text",
        &["  001 & <raw> é  ", "second", "third"],
    );
    assert_values(node, "other/keep_text", &[""]);
    assert_values(node, "studio:panel/studio:keep_flag", &["true"]);
    assert!(!node.contains_key("keep_text/drop"));
    assert_values(
        properties(&scene.metadata, "DCC"),
        "keep_owner",
        &["document"],
    );
}

#[test]
fn quota_counts_duplicate_leaves_and_other_entities_together() {
    let source = br#"<COLLADA version="1.4.1">
 <library_visual_scenes><visual_scene id="Main"><node id="Root">
  <extra><technique profile="DCC"><tag/><tag/></technique></extra>
 </node></visual_scene></library_visual_scenes>
 <extra><technique profile="DCC"><tag/></technique></extra>
</COLLADA>"#;
    let options = options().with_option(CustomPropertiesOptions::CaptureAll);
    let importer = importer();
    importer
        .read_bytes_with(
            PATH,
            source,
            &options
                .clone()
                .with_limits(ImportLimits::default().with_max_custom_properties(3)),
        )
        .unwrap();
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer
            .read_bytes_with(
                PATH,
                source,
                &options
                    .clone()
                    .with_mode(mode)
                    .with_limits(ImportLimits::default().with_max_custom_properties(2)),
            )
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: "custom properties",
                    maximum: 2,
                    actual: 3,
                }
            ),
            "{error}"
        );
        assert_eq!(error.asset_path().unwrap().as_str(), PATH);
    }
}

#[test]
fn projected_node_copies_each_spend_quota() {
    let source = br##"<COLLADA version="1.4.1">
 <library_nodes><node id="Shared"><extra><technique profile="DCC"><tag>x</tag></technique></extra></node></library_nodes>
 <library_visual_scenes><visual_scene id="Main"><node id="Root">
  <instance_node url="#Shared"/><instance_node url="#Shared"/>
 </node></visual_scene></library_visual_scenes>
</COLLADA>"##;
    let options = options().with_option(CustomPropertiesOptions::CaptureAll);
    let importer = importer();
    let report = importer.read_bytes_with(PATH, source, &options).unwrap();
    assert_eq!(report.scene.nodes.len(), 3);
    for node in &report.scene.nodes[1..] {
        assert_values(properties(&node.metadata, "DCC"), "tag", &["x"]);
    }
    let error = importer
        .read_bytes_with(
            PATH,
            source,
            &options.with_limits(ImportLimits::default().with_max_custom_properties(1)),
        )
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "custom properties",
                maximum: 1,
                actual: 2,
            }
        ),
        "{error}"
    );
}

#[test]
fn byte_quota_counts_profile_path_and_utf8_value() {
    const LIMIT: u64 = 8192;
    let long_key = "k".repeat(LIMIT as usize);
    let long_text = "é".repeat(LIMIT as usize / 2);
    let options = options()
        .with_option(CustomPropertiesOptions::CaptureAll)
        .with_limits(ImportLimits::default().with_max_custom_property_bytes(LIMIT));
    let importer = importer();
    for (profile, parent, text) in [
        ("DCC", "group", "short"),
        (&long_key, "group", ""),
        ("DCC", &long_key, ""),
        ("DCC", "group", &long_text),
    ] {
        let source = format!(
            r#"<COLLADA version="1.4.1"><extra><technique profile="{profile}">
         <{parent}><tag>{text}</tag></{parent}>
        </technique></extra></COLLADA>"#
        );
        let result = importer.read_bytes_with(PATH, source.as_bytes(), &options);
        if text == "short" {
            assert_values(
                properties(&result.unwrap().scene.metadata, "DCC"),
                "group/tag",
                &["short"],
            );
        } else {
            let error = result.unwrap_err();
            assert!(
                matches!(error.kind(), ImportErrorKind::LimitExceeded {
                resource: "custom property bytes", maximum: LIMIT, actual,
            } if *actual > LIMIT),
                "{error}"
            );
            assert_eq!(error.asset_path().unwrap().as_str(), PATH);
        }
    }
}

#[test]
fn custom_property_storage_also_spends_the_import_byte_budget() {
    let source = format!(
        r#"<COLLADA version="1.4.1"><extra><technique profile="DCC">
     <large>{}</large></technique></extra></COLLADA>"#,
        "x".repeat(32 * 1024)
    );
    let options = options()
        .with_limits(ImportLimits::default().with_max_total_bytes(source.len() as u64 + 16 * 1024));
    let importer = importer();
    importer
        .read_bytes_with(PATH, source.as_bytes(), &options)
        .unwrap();
    let error = importer
        .read_bytes_with(
            PATH,
            source.as_bytes(),
            &options.with_option(CustomPropertiesOptions::CaptureAll),
        )
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::LimitExceeded {
        resource: "custom property bytes", maximum, ..
    } if *maximum == source.len() as u64 + 16 * 1024),
        "{error}"
    );
}
