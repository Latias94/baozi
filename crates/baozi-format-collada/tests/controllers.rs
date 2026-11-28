use baozi_core::{
    AnimationTarget, AnimationValues, MeshInstanceId, MorphDelta, MorphMode, Scene, Vec3,
};
use baozi_format_collada::ColladaImporter;
use baozi_import::{FormatRegistry, ImportErrorKind, ImportMode, Importer};

const BASE: &str = "0 0 0  1 0 0  1 1 0  0 1 0";
const FACES: &str = r##"
    <triangles count="1"><input semantic="VERTEX" source="#base-vertices" offset="0"/><p>0 1 2</p></triangles>
    <triangles count="1"><input semantic="VERTEX" source="#base-vertices" offset="0"/><p>2 3 0</p></triangles>
"##;

const SKIN: &str = r##"
<controller id="skin"><skin source="#base">
  <bind_shape_matrix>2 0 0 3  0 1 0 0  0 0 1 0  0 0 0 1</bind_shape_matrix>
  <source id="palette">
    <Name_array id="palette-array" count="2">joint-A joint-B</Name_array>
    <technique_common><accessor source="#palette-array" count="2">
      <param name="JOINT" type="Name"/>
    </accessor></technique_common>
  </source>
  <source id="matrices">
    <float_array id="matrices-array" count="32">
      1 0 0 -5  0 1 0 0  0 0 1 0  0 0 0 1
      1 0 0 -7  0 1 0 0  0 0 1 0  0 0 0 1
    </float_array>
    <technique_common><accessor source="#matrices-array" count="2" stride="16">
      <param name="TRANSFORM" type="float4x4"/>
    </accessor></technique_common>
  </source>
  <source id="vertex-joints">
    <Name_array id="vertex-joints-array" count="3">unused joint-B joint-A</Name_array>
    <technique_common><accessor source="#vertex-joints-array" count="2" offset="1">
      <param name="JOINT" type="Name"/>
    </accessor></technique_common>
  </source>
  <source id="weights">
    <float_array id="weights-array" count="4">99 1 99 3</float_array>
    <technique_common><accessor source="#weights-array" count="2" offset="1" stride="2">
      <param name="WEIGHT" type="float"/>
    </accessor></technique_common>
  </source>
  <joints>
    <input semantic="JOINT" source="#palette"/>
    <input semantic="INV_BIND_MATRIX" source="#matrices"/>
  </joints>
  <vertex_weights count="4">
    <input semantic="JOINT" source="#vertex-joints" offset="2"/>
    <input semantic="WEIGHT" source="#weights" offset="0"/>
    <vcount>2 0 1 1</vcount><v>0 9 0  1 9 1  1 9 0  0 9 1</v>
  </vertex_weights>
</skin></controller>
"##;

const MORPH: &str = r##"
<controller id="morph"><morph source="#base" {method}>
  <source id="target-ids">
    <IDREF_array id="target-array" count="1">target</IDREF_array>
    <technique_common><accessor source="#target-array" count="1">
      <param name="MORPH_TARGET" type="IDREF"/>
    </accessor></technique_common>
  </source>
  <source id="morph-weights">
    <float_array id="morph-weight-array" count="2">99 0.5</float_array>
    <technique_common><accessor source="#morph-weight-array" count="1" offset="1">
      <param name="MORPH_WEIGHT" type="float"/>
    </accessor></technique_common>
  </source>
  <targets>
    <input semantic="MORPH_TARGET" source="#target-ids"/>
    <input semantic="MORPH_WEIGHT" source="#morph-weights"/>
  </targets>
</morph></controller>
"##;

fn geometry(id: &str, positions: &str, faces: &str) -> String {
    format!(
        r##"
<geometry id="{id}"><mesh>
  <source id="{id}-positions">
    <float_array id="{id}-positions-array" count="12">{positions}</float_array>
    <technique_common><accessor source="#{id}-positions-array" count="4" stride="3">
      <param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/>
    </accessor></technique_common>
  </source>
  <vertices id="{id}-vertices"><input semantic="POSITION" source="#{id}-positions"/></vertices>
  {faces}
</mesh></geometry>
"##
    )
}

fn fixture(controllers: &str, instance: &str, target_positions: &str) -> String {
    let base = geometry("base", BASE, FACES);
    let target = geometry("target", target_positions, "");
    format!(
        r##"<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
  <asset><created>2026-01-01T00:00:00Z</created><modified>2026-01-01T00:00:00Z</modified></asset>
  <library_geometries>{base}{target}</library_geometries>
  <library_controllers>{controllers}</library_controllers>
  <library_visual_scenes><visual_scene id="scene">
    <node id="outside"><node id="other-A" sid="joint-A" name="Unrelated" type="JOINT"/></node>
    <node id="rig">
      <node id="correct-A" sid="joint-A" name="A" type="JOINT"><translate>5 0 0</translate></node>
      <node id="correct-B" sid="joint-B" name="B" type="JOINT"><translate>7 0 0</translate></node>
    </node>
    <node id="draw"><instance_controller url="#{instance}"><skeleton>#rig</skeleton></instance_controller></node>
  </visual_scene></library_visual_scenes>
  <scene><instance_visual_scene url="#scene"/></scene>
</COLLADA>"##
    )
}

fn importer() -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(ColladaImporter).unwrap();
    Importer::new(registry).with_mode(ImportMode::Strict)
}

fn load(source: &str) -> Scene {
    let scene = importer()
        .read_bytes("rig.dae", source.as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();
    scene
}

#[test]
fn skin_maps_scoped_joints_and_offset_tuples_to_each_primitive() {
    let scene = load(&fixture(SKIN, "skin", BASE));
    let draw = &scene.mesh_instances[0];
    let skin = &scene[draw.skin.unwrap()];
    assert_eq!(scene[skin.joints[0]].name.as_deref(), Some("A"));
    assert_eq!(scene[skin.joints[1]].name.as_deref(), Some("B"));
    assert_eq!(
        skin.inverse_bind_matrices[0].transform_point3(Vec3::new(1.0, 0.0, 0.0)),
        Vec3::ZERO
    );
    assert_eq!(
        skin.inverse_bind_matrices[1].transform_point3(Vec3::ZERO),
        Vec3::new(-4.0, 0.0, 0.0)
    );

    let mesh = &scene[draw.mesh];
    assert_eq!(mesh.primitives.len(), 2);
    for primitive in &mesh.primitives {
        let rows = primitive.influences.as_ref().unwrap();
        for vertex in 0..primitive.positions.len() {
            let row = rows.row(vertex).unwrap();
            match primitive.positions.get_f32(vertex) {
                [0.0, 0.0, 0.0] => assert_eq!(row, (&[1, 0][..], &[0.25, 0.75][..])),
                [1.0, 0.0, 0.0] => assert_eq!(row, (&[][..], &[][..])),
                [1.0, 1.0, 0.0] => assert_eq!(row, (&[1][..], &[1.0][..])),
                [0.0, 1.0, 0.0] => assert_eq!(row, (&[0][..], &[1.0][..])),
                position => panic!("unexpected position {position:?}"),
            }
        }
    }
}

#[test]
fn idref_joints_resolve_node_ids_even_when_sids_collide() {
    let skin = SKIN
        .replace("Name_array", "IDREF_array")
        .replace("type=\"Name\"", "type=\"IDREF\"")
        .replace("joint-A", "correct-A")
        .replace("joint-B", "correct-B");
    let source = fixture(&skin, "skin", BASE).replace(
        "sid=\"joint-A\" name=\"Unrelated\"",
        "sid=\"correct-A\" name=\"Unrelated\"",
    );
    let scene = load(&source);
    let skin = &scene[scene.mesh_instances[0].skin.unwrap()];
    assert_eq!(scene[skin.joints[0]].name.as_deref(), Some("A"));
    assert_eq!(scene[skin.joints[1]].name.as_deref(), Some("B"));
}

fn sidref_fixture(joint_a: &str, joint_b: &str) -> String {
    let skin = SKIN
        .replace("Name_array", "SIDREF_array")
        .replace("type=\"Name\"", "type=\"SIDREF\"")
        .replace("joint-A", joint_a)
        .replace("joint-B", joint_b);
    fixture(&skin, "skin", BASE).replace(
        "2005/11/COLLADASchema\" version=\"1.4.1",
        "2008/03/COLLADASchema\" version=\"1.5.0",
    )
}

#[test]
fn collada_15_sidref_joints_resolve_scoped_paths() {
    let source = sidref_fixture("branch/joint-A", "branch/joint-B")
        .replace(
            "<node id=\"rig\">",
            "<node id=\"rig\"><node sid=\"branch\">",
        )
        .replace(
            "</node>\n    <node id=\"draw\">",
            "</node></node>\n    <node id=\"draw\">",
        );
    let scene = load(&source);
    let skin = &scene[scene.mesh_instances[0].skin.unwrap()];
    assert_eq!(scene[skin.joints[0]].name.as_deref(), Some("A"));
    assert_eq!(scene[skin.joints[1]].name.as_deref(), Some("B"));
}

#[test]
fn collada_15_sidref_child_segments_exclude_the_anchor() {
    let source = sidref_fixture("rig/joint-A", "rig/joint-B")
        .replace(r#"<node id="rig">"#, r#"<node id="rig" sid="joint-A">"#);
    let scene = load(&source);
    let skin = &scene[scene.mesh_instances[0].skin.unwrap()];
    assert_eq!(scene[skin.joints[0]].name.as_deref(), Some("A"));
    assert_eq!(scene[skin.joints[1]].name.as_deref(), Some("B"));

    let source = source.replace(r#"sid="joint-A" name="A""#, r#"sid="unused" name="A""#);
    let Err(error) = importer().read_bytes("rig.dae", source.as_bytes()) else {
        panic!("joint path unexpectedly selected its anchor");
    };
    assert!(
        error.to_string().contains("cannot resolve skin joint"),
        "{error}"
    );
}

#[test]
fn a_matching_node_id_cannot_resolve_an_ambiguous_sid() {
    let source = fixture(SKIN, "skin", BASE).replace(
        "<node id=\"correct-A\"",
        "<node id=\"joint-A\"/><node sid=\"joint-A\"/><node id=\"correct-A\"",
    );
    let error = importer()
        .read_bytes("ambiguous.dae", source.as_bytes())
        .unwrap_err();
    assert!(
        error.to_string().contains("cannot resolve skin joint"),
        "{error}"
    );
}

#[test]
fn negative_one_joint_uses_the_bind_shape_alongside_animated_joints() {
    let skin = SKIN.replace("<v>0 9 0", "<v>0 9 -1");
    let source = fixture(&skin, "skin", BASE).replace("<translate>5 0 0", "<translate>9 0 0");
    let scene = load(&source);
    let draw = &scene.mesh_instances[0];
    let skin = &scene[draw.skin.unwrap()];
    assert_eq!(skin.joints.len(), 3);
    let mut palette = Vec::new();
    skin.compute_palette(&scene.compute_world_transforms(), None, &mut palette)
        .unwrap();
    let primitive = &scene[draw.mesh].primitives[0];
    let vertex = (0..primitive.positions.len())
        .find(|&vertex| primitive.positions.get_f32(vertex) == [0.0; 3])
        .unwrap();
    let (joints, weights) = primitive.influences.as_ref().unwrap().row(vertex).unwrap();
    assert_eq!(joints, [2, 0]);
    assert_eq!(weights, [0.25, 0.75]);
    let x = joints
        .iter()
        .zip(weights)
        .map(|(&joint, &weight)| palette[joint as usize].transform_point3(Vec3::ZERO).x * weight)
        .sum::<f32>();
    assert_eq!(x, 6.0);
}

#[test]
fn morph_uses_target_control_points_for_absolute_and_relative_methods() {
    for (method, positions, mode) in [
        ("", "0 0 0  1 0 0  1 1 2  0 1 0", MorphMode::Absolute),
        (
            "method=\"RELATIVE\"",
            "0 0 0  0 0 0  0 0 2  0 0 0",
            MorphMode::Relative,
        ),
    ] {
        let morph = MORPH.replace("{method}", method);
        let scene = load(&fixture(&morph, "morph", positions));
        let mesh = &scene[scene.mesh_instances[0].mesh];
        assert_eq!(mesh.morph_targets[0].mode, mode);
        assert_eq!(mesh.default_morph_weights, [0.5]);
        assert_eq!(mesh.primitives.len(), 2);
        for primitive in &mesh.primitives {
            let Some(MorphDelta::Sparse { indices, values }) = &primitive.morph_deltas[0].positions
            else {
                panic!("single changed control point should stay sparse");
            };
            assert_eq!(indices.len(), 1);
            assert_eq!(
                primitive.positions.get_f32(indices[0] as usize),
                [1.0, 1.0, 0.0]
            );
            let expected = if mode == MorphMode::Absolute {
                [1.0, 1.0, 2.0]
            } else {
                [0.0, 0.0, 2.0]
            };
            assert_eq!(values, &[expected]);
        }
    }
}

#[test]
fn skin_can_wrap_an_animated_morph_controller() {
    let animation = r##"
    <library_animations><animation id="animate-morph">
      <source id="morph-times"><float_array id="morph-time-array" count="2">0 1</float_array>
        <technique_common><accessor source="#morph-time-array" count="2"><param name="TIME" type="float"/></accessor></technique_common>
      </source>
      <source id="morph-outputs"><float_array id="morph-output-array" count="2">0.25 1</float_array>
        <technique_common><accessor source="#morph-output-array" count="2"><param name="WEIGHT" type="float"/></accessor></technique_common>
      </source>
      <sampler id="morph-sampler"><input semantic="INPUT" source="#morph-times"/><input semantic="OUTPUT" source="#morph-outputs"/></sampler>
      <channel source="#morph-sampler" target="morph/weights(0)"/>
    </animation></library_animations>"##;
    let morph = MORPH.replace("{method}", "method=\"RELATIVE\"");
    let skin = SKIN.replace("<skin source=\"#base\">", "<skin source=\"#morph\">");
    let source = fixture(
        &format!("{morph}{skin}"),
        "skin",
        "0 0 0  0 0 0  0 0 2  0 0 0",
    )
    .replace(
        "<library_controllers>",
        &format!("{animation}<library_controllers>"),
    );
    let scene = load(&source);
    let draw = &scene.mesh_instances[0];
    assert!(draw.skin.is_some());
    assert_eq!(scene[draw.mesh].default_morph_weights, [0.5]);
    for primitive in &scene[draw.mesh].primitives {
        assert!(primitive.influences.is_some());
        assert!(primitive.morph_deltas[0].positions.is_some());
    }
    let channel = &scene.animations[0].channels[0];
    assert_eq!(
        channel.target,
        AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0))
    );
    assert_eq!(
        channel.values,
        AnimationValues::MorphWeights {
            target_count: 1,
            values: vec![0.25, 1.0]
        }
    );
}

#[test]
fn rejects_invalid_weight_counts_and_joint_ranges() {
    for skin in [
        SKIN.replace("<vcount>2 0 1 1", "<vcount>2 0 1"),
        SKIN.replace("<vcount>2 0 1 1", "<vcount>4294967295 1 1 1"),
        SKIN.replace("<v>0 9 0", "<v>0 9 -2"),
        SKIN.replace("9 0  1 9 1", "9 2  1 9 1"),
        SKIN.replace("0 9 1</v>", "0 9</v>"),
        SKIN.replace("0 9 1</v>", "0 9 1 0</v>"),
    ] {
        let error = importer()
            .read_bytes("invalid-rig.dae", fixture(&skin, "skin", BASE).as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
            "{error}"
        );
    }
}

#[test]
fn rejects_a_controller_self_reference() {
    let skin = SKIN.replace("<skin source=\"#base\">", "<skin source=\"#skin\">");
    let error = importer()
        .read_bytes("cycle.dae", fixture(&skin, "skin", BASE).as_bytes())
        .unwrap_err();
    assert!(
        error.to_string().contains("controller source cycle"),
        "{error}"
    );
}

#[test]
fn rejects_morph_target_with_a_different_control_point_count() {
    let morph = MORPH.replace("{method}", "");
    let source = fixture(&morph, "morph", "0 0 0  1 0 0  1 1 2")
        .replace(
            "id=\"target-positions-array\" count=\"12\"",
            "id=\"target-positions-array\" count=\"9\"",
        )
        .replace(
            "source=\"#target-positions-array\" count=\"4\"",
            "source=\"#target-positions-array\" count=\"3\"",
        );
    let error = importer()
        .read_bytes("short-target.dae", source.as_bytes())
        .unwrap_err();
    assert!(
        error.to_string().contains("control point count differs"),
        "{error}"
    );
}
