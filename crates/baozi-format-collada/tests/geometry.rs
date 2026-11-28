use baozi_core::{AttributeDomain, MorphDelta, TangentBasis, TexcoordValues, TopologyKind};
use baozi_format_collada::ColladaImporter;
use baozi_import::{ImportErrorKind, ImportLimits, ImportMode, Importer};

const POSITION: &str = r##"
  <source id="positions">
    <float_array id="position-data" count="12">0 0 0  1 0 0  1 1 0  0 1 0</float_array>
    <technique_common><accessor source="#position-data" count="4" stride="3">
      <param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/>
    </accessor></technique_common>
  </source>
  <vertices id="vertices"><input semantic="POSITION" source="#positions"/></vertices>
"##;
const VERTEX: &str = r##"<input semantic="VERTEX" source="#vertices" offset="0"/>"##;

fn document(mesh: &str) -> String {
    format!(
        r##"<COLLADA xmlns="http://www.collada.org/2008/03/COLLADASchema" version="1.5.0">
  <asset><up_axis>Y_UP</up_axis></asset>
  <library_geometries><geometry id="mesh"><mesh>{mesh}</mesh></geometry></library_geometries>
  <library_visual_scenes><visual_scene id="scene"><node id="node"><instance_geometry url="#mesh"/>
  </node></visual_scene></library_visual_scenes><scene><instance_visual_scene url="#scene"/></scene>
</COLLADA>"##
    )
}

fn importer(mode: ImportMode) -> Importer {
    Importer::default()
        .with_format(ColladaImporter)
        .with_mode(mode)
}

#[test]
fn decodes_sparse_offsets_shared_lanes_and_corner_attributes() {
    let mesh = r##"
  <source id="positions">
    <technique_common><accessor source="#shared-data" count="2" offset="1" stride="5">
      <param name="Y" type="float"/><param name="X" type="float"/>
      <param type="float"/><param name="Z" type="float"/>
    </accessor></technique_common>
  </source>
  <source id="normal">
    <float_array id="shared-data" count="17">
      99  0 1.00000000000001 0.25 0 0.5  0 2 0.75 0 1
      0 0 1  0 1 0
    </float_array>
    <technique_common><accessor source="#shared-data" count="2" offset="11" stride="3">
      <param name="NORMAL" type="float3"/>
    </accessor></technique_common>
  </source>
  <source id="uv">
    <technique_common><accessor source="#shared-data" count="2" offset="3" stride="5">
      <param name="U" type="float"/><param type="float"/><param name="T" type="float"/>
    </accessor></technique_common>
  </source>
  <source id="rgb">
    <float_array id="rgb-data" count="6">1 0 0  0 1 0</float_array>
    <technique_common><accessor source="#rgb-data" count="2" stride="3">
      <param name="R" type="float"/><param name="G" type="float"/><param name="B" type="float"/>
    </accessor></technique_common>
  </source>
  <source id="tangent">
    <float_array id="tangent-data" count="6">1 0 0  0 0 1</float_array>
    <technique_common><accessor source="#tangent-data" count="2" stride="3"/></technique_common>
  </source>
  <vertices id="vertices">
    <input semantic="POSITION" source="#positions"/><input semantic="COLOR" source="#rgb"/>
  </vertices>
  <triangles count="1">
    <input semantic="VERTEX" source="#vertices" offset="2"/>
    <input semantic="NORMAL" source="#normal" offset="0"/>
    <input semantic="TEXCOORD" source="#uv" offset="3" set="2"/>
    <input semantic="TEXTANGENT" source="#tangent" offset="0"/>
    <input semantic="TEXBINORMAL" source="#normal" offset="3"/>
    <p>0 99 1 1  1 99 0 0  1 99 1 0</p>
  </triangles>"##;
    let report = importer(ImportMode::Strict)
        .read_bytes("corners.dae", document(mesh).as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene.validate().unwrap();
    let part = &report.scene.meshes[0].primitives[0];
    assert_eq!(
        part.positions.as_f64().unwrap(),
        &[[2., 0., 0.], [1.00000000000001, 0., 0.]]
    );
    assert_eq!(part.indices.as_deref().unwrap(), &[0, 1, 0]);
    let normals = part.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Corner);
    assert_eq!(normals.values, [[0., 0., 1.], [0., 1., 0.], [0., 1., 0.]]);
    let uv = &part.texcoords[0];
    assert_eq!(uv.name.as_deref(), Some("TEXCOORD_2"));
    assert_eq!(uv.domain, AttributeDomain::Corner);
    assert!(matches!(&uv.values, TexcoordValues::Vec2(uvs)
        if uvs == &[[0.75, 1.], [0.25, 0.5], [0.25, 0.5]]));
    let color = &part.colors[0];
    assert_eq!(color.domain, AttributeDomain::Corner);
    assert_eq!(
        color.values,
        [[0., 1., 0., 1.], [1., 0., 0., 1.], [0., 1., 0., 1.]]
    );
    let tangents = part.tangents.as_ref().unwrap();
    assert_eq!(tangents.domain, AttributeDomain::Corner);
    assert_eq!(tangents.basis, TangentBasis::Unknown);
    assert_eq!(tangents.values[0], [1., 0., 0., 1.]);
    let bitangents = part.bitangents.as_ref().unwrap();
    assert_eq!(bitangents.domain, AttributeDomain::Corner);
    assert_eq!(bitangents.values[0], [0., 1., 0.]);
}

#[test]
fn morph_target_positions_can_use_an_array_in_another_mesh() {
    let source = format!(
        r##"<COLLADA xmlns="http://www.collada.org/2008/03/COLLADASchema" version="1.5.0">
  <asset><up_axis>Y_UP</up_axis></asset>
  <library_geometries>
    <geometry id="base"><mesh>{POSITION}
      <triangles count="1">{VERTEX}<p>2 0 1</p></triangles>
    </mesh></geometry>
    <geometry id="target"><mesh>
      <source id="target-positions">
        <technique_common><accessor source="#position-data" count="4" stride="3">
          <param name="Z" type="float"/><param name="Y" type="float"/><param name="X" type="float"/>
        </accessor></technique_common>
      </source>
      <vertices id="target-vertices"><input semantic="POSITION" source="#target-positions"/></vertices>
    </mesh></geometry>
  </library_geometries>
  <library_controllers><controller id="morph"><morph source="#base">
    <source id="targets">
      <IDREF_array id="target-ids" count="1">target</IDREF_array>
      <technique_common><accessor source="#target-ids" count="1">
        <param name="MORPH_TARGET" type="IDREF"/>
      </accessor></technique_common>
    </source>
    <source id="weights">
      <float_array id="weight-data" count="1">0.5</float_array>
      <technique_common><accessor source="#weight-data" count="1">
        <param name="MORPH_WEIGHT" type="float"/>
      </accessor></technique_common>
    </source>
    <targets><input semantic="MORPH_TARGET" source="#targets"/>
      <input semantic="MORPH_WEIGHT" source="#weights"/></targets>
  </morph></controller></library_controllers>
  <library_visual_scenes><visual_scene id="scene"><node id="node"><instance_controller url="#morph"/>
  </node></visual_scene></library_visual_scenes><scene><instance_visual_scene url="#scene"/></scene>
</COLLADA>"##
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("shared-morph.dae", source.as_bytes())
        .unwrap();
    report.scene.validate().unwrap();
    let mesh = &report.scene[report.scene.mesh_instances[0].mesh];
    let primitive = &mesh.primitives[0];
    assert_eq!(
        primitive.positions.as_f64().unwrap(),
        &[[1., 1., 0.], [0., 0., 0.], [1., 0., 0.]]
    );
    let Some(MorphDelta::Sparse { indices, values }) = &primitive.morph_deltas[0].positions else {
        panic!("expected sparse target positions");
    };
    assert_eq!(indices, &[0, 2]);
    assert_eq!(values, &[[0., 1., 1.], [0., 0., 1.]]);
}

#[test]
fn repeated_parameters_can_be_read_positionally() {
    let positions = POSITION
        .replace(r#"name="X""#, r#"name="VALUE""#)
        .replace(r#"name="Y""#, r#"name="VALUE""#)
        .replace(r#"name="Z""#, r#"name="VALUE""#);
    let mesh = format!(r#"{positions}<triangles count="1">{VERTEX}<p>0 1 2</p></triangles>"#);
    let report = importer(ImportMode::Strict)
        .read_bytes("positional.dae", document(&mesh).as_bytes())
        .unwrap();
    assert_eq!(
        report.scene.meshes[0].primitives[0]
            .positions
            .as_f64()
            .unwrap(),
        &[[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]]
    );
}

#[test]
fn rejects_ambiguous_named_components_including_aliases() {
    let positions = POSITION.replace(r#"name="Z""#, r#"name="X""#);
    let ambiguous_position =
        format!(r#"{positions}<triangles count="1">{VERTEX}<p>0 1 2</p></triangles>"#);
    let ambiguous_uv = format!(
        r##"{POSITION}
  <source id="uv">
    <float_array id="uv-data" count="3">0.25 0.5 0.75</float_array>
    <technique_common><accessor source="#uv-data" count="1" stride="3">
      <param name="U" type="float"/><param name="U" type="float"/><param name="V" type="float"/>
    </accessor></technique_common>
  </source>
  <triangles count="1">{VERTEX}<input semantic="TEXCOORD" source="#uv" offset="1"/>
    <p>0 0  1 0  2 0</p>
  </triangles>"##
    );
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        for (mesh, name) in [(&ambiguous_position, "X"), (&ambiguous_uv, "U")] {
            let error = importer(mode)
                .read_bytes("ambiguous.dae", document(mesh).as_bytes())
                .unwrap_err();
            assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
            assert!(
                error
                    .to_string()
                    .contains(&format!("parameter {name} is ambiguous")),
                "{error}"
            );
        }
    }
}

#[test]
fn preserves_face_boundaries_and_keeps_strip_runs_separate() {
    let mesh = format!(
        r#"{POSITION}
        <triangles count="1">{VERTEX}<p>0 1 2</p></triangles>
        <polylist count="2">{VERTEX}<vcount>4 3</vcount><p>0 1 2 3 3 2 1</p></polylist>
        <polygons count="2">{VERTEX}<p>0 1 2</p><p>3 2 1 0</p></polygons>
        <lines count="2">{VERTEX}<p>0 1 2 3</p></lines>
        <linestrips count="2">{VERTEX}<p>0 1 2</p><p>2 3</p></linestrips>
        <trifans count="2">{VERTEX}<p>0 1 2 3</p><p>1 3 2</p></trifans>
        <tristrips count="2">{VERTEX}<p>0 1 2 3</p><p>1 3 2</p></tristrips>"#
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("topologies.dae", document(&mesh).as_bytes())
        .unwrap();
    report.scene.validate().unwrap();
    let parts = &report.scene.meshes[0].primitives;
    assert_eq!(
        parts
            .iter()
            .map(|p| (p.topology, p.face_count()))
            .collect::<Vec<_>>(),
        [
            (TopologyKind::Triangles, 1),
            (TopologyKind::Polygons, 2),
            (TopologyKind::Polygons, 2),
            (TopologyKind::Lines, 2),
            (TopologyKind::LineStrip, 2),
            (TopologyKind::LineStrip, 1),
            (TopologyKind::TriangleFan, 2),
            (TopologyKind::TriangleFan, 1),
            (TopologyKind::TriangleStrip, 2),
            (TopologyKind::TriangleStrip, 1),
        ]
    );
    assert_eq!(parts[1].polygon_face_sizes.as_deref().unwrap(), &[4, 3]);
    assert_eq!(parts[2].polygon_face_sizes.as_deref().unwrap(), &[3, 4]);
    assert_eq!(parts[8].triangle_corners(1), Some([2, 1, 3]));
}

#[test]
fn rejects_inconsistent_tuple_face_and_accessor_counts_in_both_modes() {
    let malformed = [
        format!(r#"{POSITION}<triangles count="2">{VERTEX}<p>0 1 2</p></triangles>"#),
        format!(
            r#"{POSITION}<polylist count="1">{VERTEX}<vcount>4</vcount><p>0 1 2</p></polylist>"#
        ),
        format!(r#"{POSITION}<polygons count="2">{VERTEX}<p>0 1 2</p></polygons>"#),
        format!(r#"{POSITION}<tristrips count="1">{VERTEX}<p>0 1</p></tristrips>"#),
        format!(r#"{POSITION}<triangles count="1">{VERTEX}<p>0 -1 2</p></triangles>"#),
        format!(r#"{POSITION}<triangles count="1">{VERTEX}<p>0 4 2</p></triangles>"#),
        format!(
            r#"{POSITION}<triangles count="1">{}<p>0 1 2</p></triangles>"#,
            VERTEX.replace(r#"offset="0""#, r#"offset="2""#)
        ),
        POSITION.replace(r#"count="12""#, r#"count="1000000000""#),
        POSITION.replace(r#"stride="3""#, r#"stride="0""#),
        POSITION.replace(r#"count="4""#, r#"count="1000000000""#),
    ];
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        for mesh in &malformed {
            let error = importer(mode)
                .read_bytes("invalid.dae", document(mesh).as_bytes())
                .unwrap_err();
            assert!(
                matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
                "{error}"
            );
        }
    }
}

#[test]
fn reports_polygon_holes_and_keeps_other_faces_in_lenient_mode() {
    let mesh = format!(
        r#"{POSITION}<polygons count="2">{VERTEX}<p>0 1 2</p>
        <ph><p>0 1 2 3</p><h>0 1 2</h></ph></polygons>"#
    );
    let source = document(&mesh);
    let error = importer(ImportMode::Strict)
        .read_bytes("holes.dae", source.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("holes"), "{error}");
    let report = importer(ImportMode::Lenient)
        .read_bytes("holes.dae", source.as_bytes())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "collada.polygon_holes")
    );
    report.scene.validate().unwrap();
    assert_eq!(report.scene.meshes[0].primitives[0].face_count(), 1);
}

#[test]
fn charges_geometry_counts_for_each_part() {
    let mesh =
        format!(r#"{POSITION}<tristrips count="2">{VERTEX}<p>0 1 2</p><p>1 2 3</p></tristrips>"#);
    let document = document(&mesh);
    for (limits, resource) in [
        (
            ImportLimits {
                max_vertices: 5,
                ..ImportLimits::default()
            },
            "vertices",
        ),
        (
            ImportLimits {
                max_indices: 5,
                ..ImportLimits::default()
            },
            "indices",
        ),
    ] {
        let error = importer(ImportMode::Lenient)
            .with_limits(limits)
            .read_bytes("limits.dae", document.as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: found, .. } if *found == resource),
            "{error}"
        );
    }
}
