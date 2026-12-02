use baozi_core::{
    AnimationInterpolation, AnimationTarget, AnimationValues, Mat4, Quat, Scene, Vec3,
};
use baozi_format_collada::ColladaImporter;
use baozi_import::{
    FormatRegistry, ImportError, ImportErrorKind, ImportLimits, ImportMode, ImportReport, Importer,
};

fn fixture(animations: &str, libraries: &str, nodes: &str) -> String {
    format!(
        r##"<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
          <asset><up_axis>Y_UP</up_axis></asset>
          <library_animations>{animations}</library_animations>
          {libraries}
          <library_visual_scenes><visual_scene id="world">{nodes}</visual_scene></library_visual_scenes>
          <scene><instance_visual_scene url="#world"/></scene>
        </COLLADA>"##
    )
}

fn load(input: &str, mode: ImportMode) -> Result<ImportReport, ImportError> {
    load_with_limits(input, mode, ImportLimits::default())
}

fn load_with_limits(
    input: &str,
    mode: ImportMode,
    limits: ImportLimits,
) -> Result<ImportReport, ImportError> {
    let mut registry = FormatRegistry::new();
    registry.register(ColladaImporter).unwrap();
    Importer::new(registry)
        .with_mode(mode)
        .with_limits(limits)
        .read_bytes("animation.dae", input.as_bytes())
}

fn source(id: &str, array: &str, param: &str, rows: usize, width: usize, data: &str) -> String {
    let count = rows * width;
    format!(
        r##"<source id="{id}"><{array} id="{id}-array" count="{count}">{data}</{array}>
          <technique_common><accessor source="#{id}-array" count="{rows}" stride="{width}">{param}</accessor></technique_common>
        </source>"##
    )
}

fn animation(
    id: &str,
    target: &str,
    keys: (usize, &str),
    values: (usize, &str),
    modes: Option<&str>,
    tangents: &str,
) -> String {
    let (keys, times) = keys;
    let (width, values) = values;
    let time = source(
        &format!("{id}-time"),
        "float_array",
        r#"<param name="TIME" type="float"/>"#,
        keys,
        1,
        times,
    );
    let output = source(
        &format!("{id}-output"),
        "float_array",
        "",
        keys,
        width,
        values,
    );
    let (interpolation, mode_input) = modes.map_or_else(
        || (String::new(), String::new()),
        |modes| {
            (
                source(
                    &format!("{id}-mode"),
                    "Name_array",
                    r#"<param name="INTERPOLATION" type="name"/>"#,
                    keys,
                    1,
                    modes,
                ),
                format!(r##"<input semantic="INTERPOLATION" source="#{id}-mode"/>"##),
            )
        },
    );
    let tangent_input = if tangents.is_empty() {
        String::new()
    } else {
        format!(
            r##"<input semantic="IN_TANGENT" source="#{id}-in"/><input semantic="OUT_TANGENT" source="#{id}-out"/>"##
        )
    };
    format!(
        r##"<animation id="{id}">{time}{output}{interpolation}{tangents}
          <sampler id="{id}-sampler"><input semantic="INPUT" source="#{id}-time"/><input semantic="OUTPUT" source="#{id}-output"/>{mode_input}{tangent_input}</sampler>
          <channel source="#{id}-sampler" target="{target}"/>
        </animation>"##
    )
}

fn strict(input: &str) -> Scene {
    let report = load(input, ImportMode::Strict).unwrap();
    assert!(report.diagnostics.is_empty());
    report.scene.validate().unwrap();
    report.scene
}

#[test]
fn sid_components_bind_only_the_named_instance_edge() {
    let targets = r##"<library_nodes><node id="shared"><translate sid="place">1 2 3</translate>
                      <scale>2 2 2</scale></node></library_nodes>"##;
    let nodes = r##"<node id="rig" sid="rig-sid"><instance_node sid="first" url="#shared"/>
                   <instance_node sid="second" url="#shared"/></node>"##;
    let x = animation("x", "rig/second/place.X", (2, "0 2"), (1, "0 8"), None, "");
    let y = animation(
        "y",
        "world/rig-sid/second/place.Y",
        (2, "0 1"),
        (1, "2 6"),
        None,
        "",
    );
    let scene = strict(&fixture(&format!("{x}{y}"), targets, nodes));
    let [channel] = scene.animations[0].channels.as_slice() else {
        panic!("expected one translation channel")
    };
    let root = scene.roots[0];
    assert_eq!(
        channel.target,
        AnimationTarget::NodeTranslation(scene[root].children[1])
    );
    assert_eq!(channel.timestamps, [0.0, 1.0, 2.0]);
    assert_eq!(
        channel.values,
        AnimationValues::Vec3(vec![[0.0, 2.0, 3.0], [4.0, 6.0, 3.0], [8.0, 6.0, 3.0]])
    );
    let worlds = scene.compute_world_transforms();
    let first = scene[root].children[0];
    assert_eq!(
        worlds[first].transform_point3(Vec3::ZERO),
        Vec3::new(1.0, 2.0, 3.0)
    );
}

#[test]
fn sid_path_skips_intermediate_nodes_at_each_hop() {
    let libraries = r#"<library_nodes><node id="shared"><node><node name="tip" sid="tip">
          <translate sid="place">1 2 3</translate>
        </node></node></node></library_nodes>"#;
    let nodes = r##"<node id="rig"><node><node sid="branch"><node>
          <instance_node sid="chosen" url="#shared"/>
        </node></node></node><node><instance_node sid="other" url="#shared"/></node></node>"##;
    for address in [
        "rig/branch/chosen/tip/place.X",
        "world/branch/chosen/place.X",
    ] {
        let motion = animation("motion", address, (2, "0 1"), (1, "1 7"), None, "");
        let scene = strict(&fixture(&motion, libraries, nodes));
        let [channel] = scene.animations[0].channels.as_slice() else {
            panic!("expected a translation channel for a single instance")
        };
        let mut chosen = scene.roots[0];
        for _ in 0..6 {
            chosen = scene[chosen].children[0];
        }
        assert_eq!(scene[chosen].name.as_deref(), Some("tip"));
        assert_eq!(channel.target, AnimationTarget::NodeTranslation(chosen));
        assert_eq!(
            channel.values,
            AnimationValues::Vec3(vec![[1.0, 2.0, 3.0], [7.0, 2.0, 3.0]])
        );
    }
}

#[test]
fn descendant_sid_uses_the_unique_match_at_the_nearest_depth() {
    let motion = animation(
        "motion",
        "rig/joint/place.Z",
        (2, "0 1"),
        (1, "3 9"),
        None,
        "",
    );
    let joint = r#"<node sid="joint"><translate sid="place">1 2 3</translate></node>"#;
    let nodes = format!(
        r#"<node id="rig" sid="joint"><node><node>{joint}</node></node><node>{joint}</node></node>"#
    );
    let scene = strict(&fixture(&motion, "", &nodes));
    let shallow = scene[scene[scene.roots[0]].children[1]].children[0];
    assert_eq!(
        scene.animations[0].channels[0].target,
        AnimationTarget::NodeTranslation(shallow)
    );

    let tied = format!(r#"<node id="rig"><node>{joint}</node><node>{joint}</node></node>"#);
    let tied = fixture(&motion, "", &tied);
    assert!(
        load(&tied, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("animation SID is ambiguous")
    );
    let report = load(&tied, ImportMode::Lenient).unwrap();
    assert!(report.scene.animations.is_empty());
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "collada.animation_target");
}

#[test]
fn clips_trim_and_rebase_nested_animations_and_preserve_step_edges() {
    let x = animation(
        "move",
        "actor/motion.X",
        (3, "0 2 4"),
        (1, "0 4 8"),
        None,
        "",
    );
    let hold = animation(
        "hold",
        "actor/size(0)",
        (3, "0 2 4"),
        (1, "1 3 1"),
        Some("STEP STEP STEP"),
        "",
    );
    let unused = animation(
        "unused",
        "unused-actor/motion.X",
        (2, "0 1"),
        (1, "0 5"),
        Some("HERMITE HERMITE"),
        "",
    );
    let animations = format!(r#"<animation id="group">{x}{hold}</animation>{unused}"#);
    let clips = r##"<library_animation_clips>
        <animation_clip name="Trim" start="1" end="3"><instance_animation url="#group"/><instance_animation url="#move"/></animation_clip>
        <animation_clip id="hold-only" start="2"><instance_animation url="#hold"/></animation_clip>
      </library_animation_clips>"##;
    let scene = strict(&fixture(
        &animations,
        clips,
        r#"<node id="actor"><translate sid="motion">4 1 2</translate><scale sid="size">1 2 3</scale></node>
           <node id="unused-actor"><translate sid="motion">0 0 0</translate></node>"#,
    ));
    let [trim, hold] = scene.animations.as_slice() else {
        panic!("expected exactly the authored clips")
    };
    assert_eq!(trim.name.as_deref(), Some("Trim"));
    assert_eq!(trim.duration, 2.0);
    assert_eq!(trim.channels.len(), 2);
    assert_eq!(trim.channels[0].timestamps, [0.0, 1.0, 2.0]);
    assert_eq!(
        trim.channels[0].values,
        AnimationValues::Vec3(vec![[2.0, 1.0, 2.0], [4.0, 1.0, 2.0], [6.0, 1.0, 2.0]])
    );
    assert_eq!(trim.channels[1].interpolation, AnimationInterpolation::Step);
    assert_eq!(
        trim.channels[1].values,
        AnimationValues::Vec3(vec![[1.0, 2.0, 3.0], [3.0, 2.0, 3.0], [3.0, 2.0, 3.0]])
    );
    assert_eq!(hold.name.as_deref(), Some("hold-only"));
    assert_eq!(hold.duration, 2.0);
    assert_eq!(hold.channels.len(), 1);
    assert_eq!(
        hold.channels[0].values,
        AnimationValues::Vec3(vec![[3.0, 2.0, 3.0], [1.0, 2.0, 3.0]])
    );
}

#[test]
fn shared_clips_report_invalid_authored_channels_once() {
    let animations = r##"<animation id="shared"><channel source="#unused"/></animation>"##;
    let clips = repeated_clips(32);
    let report = load(&fixture(animations, &clips, ""), ImportMode::Lenient).unwrap();
    assert!(report.scene.animations.is_empty());
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "collada.animation_target");
}

#[test]
fn shared_clip_channel_evaluations_consume_the_import_budget() {
    let curve = animation(
        "curve",
        "actor/motion.X",
        (2, "0 1"),
        (2, "0 0 1 1"),
        None,
        "",
    );
    let channels = r##"<channel source="#curve-sampler" target="actor/motion.X"/>"##.repeat(128);
    let animations = format!(r#"<animation id="shared">{curve}{channels}</animation>"#);
    let input = fixture(
        &animations,
        &repeated_clips(512),
        r#"<node id="actor"><translate sid="motion">0 0 0</translate></node>"#,
    );
    let result = load_with_limits(
        &input,
        ImportMode::Lenient,
        ImportLimits::default()
            .with_max_total_bytes(1024 * 1024)
            .with_max_diagnostics(0),
    );
    assert!(
        matches!(
            result.as_ref().map_err(ImportError::kind),
            Err(ImportErrorKind::LimitExceeded {
                resource: "COLLADA clip-channel evaluations",
                ..
            })
        ),
        "expected the clip evaluation budget to be exhausted, got {:?}",
        result.err()
    );
}

#[test]
fn a_rejected_channel_does_not_extend_the_clip() {
    let good = animation("good", "actor/motion.X", (2, "0 2"), (1, "0 1"), None, "");
    let bad = animation(
        "bad",
        "actor/motion.Y",
        (2, "0 100"),
        (2, "0 0 1 1"),
        None,
        "",
    );
    let input = fixture(
        &format!("{good}{bad}"),
        "",
        r#"<node id="actor"><translate sid="motion">0 0 0</translate></node>"#,
    );
    let report = load(&input, ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.scene.animations.len(), 1);
    assert_eq!(report.scene.animations[0].duration, 2.0);
}

fn repeated_clips(count: usize) -> String {
    let clip = r##"<animation_clip><instance_animation url="#shared"/></animation_clip>"##;
    format!(
        "<library_animation_clips>{}</library_animation_clips>",
        clip.repeat(count)
    )
}

#[test]
fn a_single_key_validates_authored_interpolation() {
    let motion = animation(
        "curve",
        "actor/motion.X",
        (1, "0"),
        (1, "7"),
        Some("BEZIER"),
        "",
    );
    let input = fixture(
        &motion,
        "",
        r#"<node id="actor"><translate sid="motion">0 2 3</translate></node>"#,
    );
    let scene = strict(&input);
    let channel = &scene.animations[0].channels[0];
    assert_eq!(channel.timestamps, [0.0]);
    assert_eq!(channel.values, AnimationValues::Vec3(vec![[7.0, 2.0, 3.0]]));

    let unsupported = input.replace(">BEZIER</Name_array>", ">HERMITE</Name_array>");
    assert!(
        load(&unsupported, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("unsupported HERMITE interpolation")
    );
    let report = load(&unsupported, ImportMode::Lenient).unwrap();
    assert!(report.scene.animations.is_empty());
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "collada.animation_curve");

    let missing = input
        .replace(r#"count="1">BEZIER"#, r#"count="0">"#)
        .replace(
            r##"source="#curve-mode-array" count="1""##,
            r##"source="#curve-mode-array" count="0""##,
        );
    assert!(
        load(&missing, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("INTERPOLATION does not match INPUT rows")
    );
}

#[test]
fn compatible_bezier_and_async_linear_components_emit_seconds_derivatives() {
    let tangent_in = source(
        "curve-in",
        "float_array",
        "",
        2,
        2,
        "0 0  0.6666666666666667 1",
    );
    let tangent_out = source(
        "curve-out",
        "float_array",
        "",
        2,
        2,
        "0.3333333333333333 0  1 1",
    );
    let x = animation(
        "curve",
        "actor/motion.X",
        (2, "0 1"),
        (1, "0 1"),
        Some("BEZIER BEZIER"),
        &format!("{tangent_in}{tangent_out}"),
    );
    let y = animation(
        "linear",
        "actor/motion.Y",
        (3, "0 0.5 1"),
        (1, "0 2 3"),
        None,
        "",
    );
    let clips = r##"<library_animation_clips><animation_clip start="0.25" end="0.75">
      <instance_animation url="#curve"/><instance_animation url="#linear"/>
      </animation_clip></library_animation_clips>"##;
    let input = fixture(
        &format!("{x}{y}"),
        clips,
        r#"<node id="actor"><translate sid="motion">0 0 9</translate></node>"#,
    );
    let scene = strict(&input);
    let channel = &scene.animations[0].channels[0];
    assert_eq!(channel.interpolation, AnimationInterpolation::CubicSpline);
    assert_eq!(channel.timestamps, [0.0, 0.25, 0.5]);
    assert_eq!(
        channel.values,
        AnimationValues::Vec3(vec![
            [0.0, 0.0, 0.0],
            [0.15625, 1.0, 9.0],
            [1.125, 4.0, 0.0],
            [1.5, 4.0, 0.0],
            [0.5, 2.0, 9.0],
            [1.5, 2.0, 0.0],
            [1.125, 2.0, 0.0],
            [0.84375, 2.5, 9.0],
            [0.0, 0.0, 0.0],
        ])
    );

    let incompatible = input.replace("0.3333333333333333 0", "0.1 0");
    assert!(
        load(&incompatible, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("thirds")
    );
    let report = load(&incompatible, ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics[0].code, "collada.animation_curve");
    assert_eq!(
        report.scene.animations[0].channels[0].values,
        AnimationValues::Vec3(vec![[0.0, 1.0, 9.0], [0.0, 2.0, 9.0], [0.0, 2.5, 9.0]])
    );
}

#[test]
fn multicomponent_bezier_preserves_positional_xy_tangent_pairs() {
    let pair = r#"<param name="X" type="float"/><param name="Y" type="float"/>"#;
    let params = pair.repeat(3);
    let tangent_in = source(
        "curve-in",
        "float_array",
        &params,
        2,
        6,
        "0 1  0 2  0 3   2 3  2 4  2 9",
    );
    let tangent_out = source(
        "curve-out",
        "float_array",
        &params,
        2,
        6,
        "1 0  1 3  1 6   3 4  3 8  3 12",
    );
    let motion = animation(
        "curve",
        "actor/motion",
        (2, "0 3"),
        (3, "1 2 3  4 8 12"),
        Some("BEZIER BEZIER"),
        &format!("{tangent_in}{tangent_out}"),
    );
    let scene = strict(&fixture(
        &motion,
        "",
        r#"<node id="actor"><translate sid="motion">0 0 0</translate></node>"#,
    ));
    let channel = &scene.animations[0].channels[0];
    assert_eq!(channel.interpolation, AnimationInterpolation::CubicSpline);
    assert_eq!(channel.timestamps, [0.0, 3.0]);
    assert_eq!(
        channel.values,
        AnimationValues::Vec3(vec![
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 3.0],
            [-1.0, 1.0, 3.0],
            [1.0, 4.0, 3.0],
            [4.0, 8.0, 12.0],
            [0.0, 0.0, 0.0],
        ])
    );
}

#[test]
fn matrix_elements_use_column_then_row_and_full_matrices_trim_in_trs() {
    let pose = animation(
        "pose",
        "a/basis",
        (2, "0 2"),
        (
            16,
            "1 0 0 0  0 1 0 0  0 0 1 0  0 0 0 1   0 -1 0 4  1 0 0 2  0 0 1 0  0 0 0 1",
        ),
        None,
        "",
    );
    let cell = animation("cell", "b/basis(3)(1)", (2, "0 2"), (1, "4 6"), None, "");
    let clips = r##"<library_animation_clips><animation_clip start="0.5" end="1.5">
      <instance_animation url="#pose"/><instance_animation url="#cell"/>
      </animation_clip></library_animation_clips>"##;
    let scene = strict(&fixture(
        &format!("{pose}{cell}"),
        clips,
        r#"<node id="a"><matrix sid="basis">1 0 0 0  0 1 0 0  0 0 1 0  0 0 0 1</matrix></node>
           <node id="b"><matrix sid="basis">1 0 0 8  0 1 0 4  0 0 1 9  0 0 0 1</matrix></node>"#,
    ));
    let channels = &scene.animations[0].channels;
    assert_eq!(channels.len(), 4);
    assert_eq!(
        channels[0].values,
        AnimationValues::Vec3(vec![[1.0, 0.5, 0.0], [3.0, 1.5, 0.0]])
    );
    let AnimationValues::Quat(rotations) = &channels[1].values else {
        panic!("expected matrix rotation samples")
    };
    let quarter = Mat4::from_trs(Vec3::ZERO, Quat::from(rotations[0]), Vec3::ONE)
        .transform_point3(Vec3::new(1.0, 0.0, 0.0));
    assert!((quarter.y - (std::f32::consts::PI / 8.0).sin()).abs() < 1e-6);
    assert_eq!(
        channels[3].values,
        AnimationValues::Vec3(vec![[8.0, 4.5, 9.0], [8.0, 5.5, 9.0]])
    );
}

#[test]
fn node_asset_units_scale_rest_and_animated_translations_consistently() {
    let vector = animation(
        "vector",
        "actor/motion.X",
        (2, "0 1"),
        (1, "100 200"),
        None,
        "",
    );
    let cell = animation(
        "cell",
        "prop/basis(3)(1)",
        (2, "0 1"),
        (1, "500 700"),
        None,
        "",
    );
    let scene = strict(&fixture(
        &format!("{vector}{cell}"),
        "",
        r#"<node id="actor"><asset><unit meter="0.01"/></asset><translate sid="motion">50 300 0</translate></node>
           <node id="prop"><asset><unit meter="0.01"/></asset>
             <matrix sid="basis">1 0 0 400  0 1 0 500  0 0 1 600  0 0 0 1</matrix>
           </node>"#,
    ));
    let worlds = scene.compute_world_transforms();
    for (id, node) in scene.nodes_iter() {
        let (rest, keys) = match node.name.as_deref().unwrap() {
            "actor" => ([0.5, 3.0, 0.0], [[1.0, 3.0, 0.0], [2.0, 3.0, 0.0]]),
            "prop" => ([4.0, 5.0, 6.0], [[4.0, 5.0, 6.0], [4.0, 7.0, 6.0]]),
            name => panic!("unexpected node {name}"),
        };
        assert_eq!(worlds[id].transform_point3(Vec3::ZERO), Vec3::from(rest));
        let channel = scene.animations[0]
            .channels
            .iter()
            .find(|channel| channel.target == AnimationTarget::NodeTranslation(id))
            .unwrap();
        assert_eq!(channel.values, AnimationValues::Vec3(keys.to_vec()));
    }
}

#[test]
fn two_revolutions_keep_the_authored_angle_between_quaternion_keys() {
    let spin = animation(
        "spin",
        "actor/rotate.ANGLE",
        (2, "0 1"),
        (1, "0 720"),
        Some("LINEAR LINEAR"),
        "",
    );
    let scene = strict(&fixture(
        &spin,
        "",
        r#"<node id="actor"><rotate sid="rotate">0 0 1 0</rotate></node>"#,
    ));
    let channel = &scene.animations[0].channels[0];
    assert_eq!(channel.interpolation, AnimationInterpolation::Slerp);
    let AnimationValues::Quat(samples) = &channel.values else {
        panic!("expected rotation samples")
    };
    let first = channel
        .timestamps
        .iter()
        .position(|&time| time == 0.125)
        .unwrap();
    let repeated = channel
        .timestamps
        .iter()
        .position(|&time| time == 0.625)
        .unwrap();
    for sample in [samples[first], samples[repeated]] {
        let turned = Mat4::from_trs(Vec3::ZERO, Quat::from(sample), Vec3::ONE)
            .transform_point3(Vec3::new(1.0, 0.0, 0.0));
        assert!((turned - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6);
    }
}

#[test]
fn component_weight_tracks_emit_one_dense_channel_per_controller_instance() {
    fn geometry(id: &str, x: u32) -> String {
        format!(
            r##"<geometry id="{id}"><mesh><source id="{id}-p">
          <float_array id="{id}-array" count="9">0 0 0  {x} 0 0  0 1 0</float_array>
          <technique_common><accessor source="#{id}-array" count="3" stride="3"><param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/></accessor></technique_common>
          </source><vertices id="{id}-v"><input semantic="POSITION" source="#{id}-p"/></vertices>
          <triangles count="1"><input semantic="VERTEX" offset="0" source="#{id}-v"/><p>0 1 2</p></triangles>
          </mesh></geometry>"##
        )
    }
    let (base, a, b) = (geometry("base", 1), geometry("a", 2), geometry("b", 3));
    let libraries = format!(
        r##"<library_geometries>{base}{a}{b}</library_geometries>
      <library_controllers><controller id="morph"><morph source="#base" method="NORMALIZED">
        <source id="ids"><IDREF_array id="targets" count="2">a b</IDREF_array>
          <technique_common><accessor source="#targets" count="2"><param name="ID" type="IDREF"/></accessor></technique_common></source>
        <source id="factors"><float_array id="factors-array" count="2">0.125 0.25</float_array>
          <technique_common><accessor source="#factors-array" count="2"><param name="WEIGHT" type="float"/></accessor></technique_common></source>
        <targets><input semantic="MORPH_TARGET" source="#ids"/><input semantic="MORPH_WEIGHT" source="#factors"/></targets>
      </morph></controller></library_controllers>"##
    );
    let weights = animation(
        "weight",
        "morph/weights(1)",
        (2, "0 2"),
        (1, "0 1"),
        None,
        "",
    );
    let scene = strict(&fixture(
        &weights,
        &libraries,
        r##"<node id="left"><instance_controller url="#morph"/></node>
                                                       <node id="right"><instance_controller url="#morph"/></node>"##,
    ));
    assert_eq!(scene.mesh_instances.len(), 2);
    let channels = &scene.animations[0].channels;
    assert_eq!(channels.len(), 2);
    for ((instance, _), channel) in scene.mesh_instances_iter().zip(channels) {
        assert_eq!(
            channel.target,
            AnimationTarget::MeshInstanceMorphWeights(instance)
        );
        assert_eq!(
            channel.values,
            AnimationValues::MorphWeights {
                target_count: 2,
                values: vec![0.125, 0.0, 0.125, 1.0]
            }
        );
    }

    let direct = weights.replace("morph/weights(1)", "factors-array(1)");
    let direct = strict(&fixture(
        &direct,
        &libraries,
        r##"<node id="left"><instance_controller url="#morph"/></node>"##,
    ));
    assert_eq!(direct.animations[0].channels[0].values, channels[0].values);
}
