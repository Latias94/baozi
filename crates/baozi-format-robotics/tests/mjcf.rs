#![cfg(feature = "mjcf")]
#![forbid(unsafe_code)]
//! MJCF imports through the public registry and asset I/O.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_3, FRAC_PI_4};

use baozi_core::{
    AlphaMode, CameraProjection, CollisionRole, KinematicJointKind, LightKind, LogicalMesh,
    MetadataValue, NodeId, Primitive, RigidBodyKind, Scene, SceneSpace, TextureRole, TopologyKind,
    Vec3,
};
use baozi_format_robotics::{MjcfGeometryMode, MjcfImporter, MjcfOptions};
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, CancellationToken, FormatImporter, FormatInfo, ImportContext,
    ImportError, ImportErrorKind, ImportLimits, ImportMode, Importer, IoError, MatchConfidence,
    MemoryAssetIo, ProbeInput,
};

fn importer() -> Importer {
    Importer::default().with_format(MjcfImporter)
}

fn path(value: &str) -> AssetPath {
    AssetPath::new(value).unwrap()
}

fn put(io: &mut MemoryAssetIo, name: &str, text: &str) {
    io.insert(path(name), text.as_bytes());
}

fn model(contents: &str) -> String {
    format!(r#"<mujoco model="fixture">{contents}</mujoco>"#)
}

fn node(scene: &Scene, name: &str) -> NodeId {
    scene
        .nodes_iter()
        .find_map(|(id, node)| (node.name.as_deref() == Some(name)).then_some(id))
        .unwrap_or_else(|| panic!("missing node {name}"))
}

fn primitive<'a>(scene: &'a Scene, name: &str) -> &'a Primitive {
    let instance = scene[node(scene, name)].mesh_instances[0];
    &scene[scene[instance].mesh].primitives[0]
}

fn assert_vector(actual: Vec3, expected: [f32; 3]) {
    assert!(
        (actual - Vec3::from(expected)).length() < 1e-5,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn only_the_mujoco_root_matches_generic_xml() {
    let plugin = MjcfImporter;
    let probe = |header, hint| plugin.can_read(&ProbeInput::new(header, hint, None));
    assert_eq!(
        probe(
            b"\xef\xbb\xbf<?xml version='1.0'?><!-- <robot/> -->\n<mujoco/>",
            Some("xml")
        ),
        MatchConfidence::High
    );
    for source in [
        b"<COLLADA/>".as_slice(),
        b"<robot/>",
        b"<model><mujoco/></model>",
        b"<mujocoinclude/>",
        b"<mujocoish/>",
        b"",
    ] {
        assert_eq!(probe(source, Some("xml")), MatchConfidence::None);
    }
    assert_eq!(probe(b"", Some("MJCF")), MatchConfidence::ExtensionOnly);
    assert_eq!(
        importer()
            .read_bytes("model.txt", b"<mujoco/>")
            .unwrap()
            .format
            .id,
        "mjcf"
    );
    assert!(matches!(
        importer()
            .read_bytes("model.xml", b"<model/>")
            .unwrap_err()
            .kind(),
        ImportErrorKind::UnknownFormat(_)
    ));
    assert!(matches!(
        importer()
            .read_bytes("model.mjcf", b"<model/>")
            .unwrap_err()
            .kind(),
        ImportErrorKind::InvalidData { .. }
    ));
}

struct TriangleImporter;

impl FormatImporter for TriangleImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("test_triangle", "Test triangle", &["obj"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        assert_eq!(
            ctx.source_path().as_str(),
            "bundle/parts/models/mesh/tri.obj"
        );
        assert_eq!(&*ctx.read_primary()?, b"triangle data");
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let positions = vec![[1.0f32, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 0.0]];
        scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Triangles,
            positions.into(),
        )]));
        Ok(scene)
    }
}

#[test]
fn includes_keep_asset_origins_and_apply_mesh_and_material_overrides() {
    let mut io = MemoryAssetIo::new();
    put(
        &mut io,
        "bundle/model.xml",
        r#"
        <mujoco model="included">
          <compiler meshdir="mesh" texturedir="img/" strippath="true"/>
          <default><default class="finish">
            <material metallic="0.25" roughness="0.75" shininess="0.25" specular="0.125" reflectance="0.5"/>
          </default></default>
          <include file="parts/layout.xml"/>
        </mujoco>"#,
    );
    put(
        &mut io,
        "bundle/parts/layout.xml",
        r#"
        <mujocoinclude>
          <asset><include file="models/assets.xml"/></asset>
          <worldbody><body name="rig" pos="10 0 0">
            <geom name="mounted" type="mesh" mesh="tri" material="paint" rgba="0.25 0.5 0.75 0.5" pos="1 2 3"/>
            <geom name="other" type="box" size="1 1 1" material="paint"/>
          </body></worldbody>
        </mujocoinclude>"#,
    );
    put(
        &mut io,
        "bundle/parts/models/assets.xml",
        r#"
        <mujocoinclude>
          <mesh file="C:\previous\tri.obj" scale="2 3 4" refpos="1 0 0" refquat="1 0 0 1"/>
          <texture type="2d" file="old/place/grid.png"/>
          <material name="paint" class="finish" texture="grid" rgba="1 0 0 1"/>
        </mujocoinclude>"#,
    );
    put(&mut io, "bundle/parts/models/mesh/tri.obj", "triangle data");
    io.insert(
        path("bundle/parts/models/img/grid.png"),
        b"\x89PNG\r\n\x1a\n".as_slice(),
    );

    let report = importer()
        .with_format(TriangleImporter)
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &path("bundle/model.xml"))
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(
        report
            .loaded_assets()
            .map(AssetPath::as_str)
            .collect::<Vec<_>>(),
        [
            "bundle/model.xml",
            "bundle/parts/layout.xml",
            "bundle/parts/models/assets.xml",
            "bundle/parts/models/img/grid.png",
            "bundle/parts/models/mesh/tri.obj",
        ]
    );
    let scene = report.scene;
    assert_eq!(scene.name.as_deref(), Some("included"));
    assert_eq!(scene.space, SceneSpace::BLENDER);
    assert_eq!(scene.roots, [node(&scene, "rig")]);
    assert_eq!(
        scene[node(&scene, "mounted")].parent,
        Some(node(&scene, "rig"))
    );
    let mesh = primitive(&scene, "mounted");
    let worlds = scene.compute_world_transforms();
    let instance = scene[node(&scene, "mounted")].mesh_instances[0];
    let placement = scene.instance_placements(instance, &worlds).next().unwrap();
    for (index, expected) in [[11.0, 2.0, 3.0], [13.0, 2.0, 3.0], [11.0, 5.0, 3.0]]
        .into_iter()
        .enumerate()
    {
        assert_vector(
            placement
                .transform
                .transform_point3(mesh.positions.get_f32(index).into()),
            expected,
        );
    }
    let material = &scene[mesh.material.unwrap()];
    let pbr = material.pbr_metallic_roughness.unwrap();
    assert_eq!(pbr.base_color, [0.25, 0.5, 0.75, 0.5]);
    assert_eq!((pbr.metallic, pbr.roughness), (0.25, 0.75));
    assert_eq!(material.legacy.unwrap().shininess, 32.0);
    assert_eq!(material.specular.unwrap().factor, 0.125);
    assert_eq!(
        material.metadata["mjcf.material.reflectance"],
        MetadataValue::Float(0.5)
    );
    assert_eq!(
        material.metadata["mjcf.texture.type"],
        MetadataValue::String("2d".into())
    );
    assert!(matches!(material.alpha_mode, AlphaMode::Blend(_)));
    let other = &scene[primitive(&scene, "other").material.unwrap()];
    assert_eq!(
        other.pbr_metallic_roughness.unwrap().base_color,
        [1.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        material.binding(TextureRole::BaseColor),
        other.binding(TextureRole::BaseColor)
    );
    assert_eq!(scene.textures.len(), 1);
    assert_eq!(scene.images.len(), 1);
}

#[test]
fn defaults_and_alternative_orientations_follow_the_nearest_layer() {
    let xml = model(
        r#"
        <compiler angle="radian" eulerseq="XYZ"/>
        <default>
          <geom type="box" size="1 2 3" rgba="1 0 0 1" quat="1 0 0 1"/>
          <default class="alternate"><geom euler="1.5707963268 0 1.5707963268"/></default>
          <default class="segment"><geom fromto="0 0 0 4 0 0" size="0.5"/></default>
        </default>
        <worldbody><body name="arm" childclass="alternate" pos="9 0 0" quat="1 0 0 1">
          <body name="tip" pos="1 0 0">
            <geom name="inherited"/>
            <geom name="explicit" axisangle="0 1 0 1.5707963268"/>
            <geom name="basis" class="main" xyaxes="0 2 0 1 1 0"/>
            <geom name="zdir" zaxis="0 0 -2"/>
            <geom name="segment" class="segment"/>
            <geom name="local" class="segment" pos="0 3 0" quat="1 0 0 0" size="1 1 1"/>
          </body>
        </body></worldbody>"#,
    );
    let scene = importer()
        .read_bytes("model.xml", xml.as_bytes())
        .unwrap()
        .scene;
    let basis = |name, axis| {
        scene[node(&scene, name)]
            .transform
            .to_matrix()
            .transform_vector3(axis)
    };
    let x = Vec3::new(1.0, 0.0, 0.0);
    let z = Vec3::new(0.0, 0.0, 1.0);
    assert_vector(basis("inherited", z), [1.0, 0.0, 0.0]);
    assert_vector(basis("explicit", x), [0.0, 0.0, -1.0]);
    assert_vector(basis("basis", z), [0.0, 0.0, -1.0]);
    assert_vector(basis("zdir", z), [0.0, 0.0, -1.0]);
    assert_vector(basis("segment", z), [1.0, 0.0, 0.0]);
    assert_vector(
        scene[node(&scene, "segment")]
            .transform
            .to_matrix()
            .transform_point3(Vec3::ZERO),
        [2.0, 0.0, 0.0],
    );
    for vertex in primitive(&scene, "segment").positions.as_f32().unwrap() {
        assert_eq!(vertex.map(f32::abs), [0.5, 0.5, 2.0]);
    }
    assert_vector(basis("local", z), z.to_array());
    assert_vector(
        scene[node(&scene, "local")]
            .transform
            .to_matrix()
            .transform_point3(Vec3::ZERO),
        [0.0, 3.0, 0.0],
    );
    let worlds = scene.compute_world_transforms();
    assert_vector(
        worlds[node(&scene, "tip")].transform_point3(Vec3::ZERO),
        [9.0, 1.0, 0.0],
    );
    let material = &scene[primitive(&scene, "inherited").material.unwrap()];
    assert_eq!(
        material.pbr_metallic_roughness.unwrap().base_color,
        [1.0, 0.0, 0.0, 1.0]
    );
}

#[test]
fn worldbody_frame_places_a_sphere_without_resizing_it() {
    let xml =
        model(r#"<worldbody><frame pos="1 0 0"><geom name="ball" size=".1"/></frame></worldbody>"#);
    let scene = importer()
        .read_bytes("frame.xml", xml.as_bytes())
        .unwrap()
        .scene;
    let bounds = scene.compute_bounds().unwrap();
    assert_vector(bounds.min, [0.9, -0.1, -0.1]);
    assert_vector(bounds.max, [1.1, 0.1, 0.1]);
    assert_eq!(scene.roots, [node(&scene, "ball")]);
}

#[test]
fn nested_frames_compose_poses_and_scope_defaults_for_all_visual_children() {
    let xml = model(
        r#"
        <compiler angle="radian"/>
        <default>
          <default class="details"><geom size=".1"/><site pos="0 0 1"/></default>
        </default>
        <worldbody><body name="base" pos="10 0 0">
          <frame name="offset" pos="1 0 0" euler="0 0 1.5707963268" childclass="details">
            <frame pos="2 0 0" quat="1 1 0 0">
              <geom name="detail" pos="0 1 0"/>
              <site name="marker"/>
              <light name="lamp" directional="true" dir="1 0 0"/>
              <camera name="view" pos="0 1 0"/>
              <body name="tool" pos="0 1 0"><geom name="tip" pos="1 0 0"/></body>
            </frame>
            <geom name="segment" type="capsule" size=".25" fromto="0 0 0 2 0 0"/>
          </frame>
          <geom name="unframed" pos="0 1 0" size=".2"/>
        </body></worldbody>"#,
    );
    let scene = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("frames.xml", xml.as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let worlds = scene.compute_world_transforms();
    let base = node(&scene, "base");
    for (name, expected) in [
        ("detail", [11.0, 2.0, 1.0]),
        ("marker", [12.0, 2.0, 0.0]),
        ("lamp", [11.0, 2.0, 0.0]),
        ("view", [11.0, 2.0, 1.0]),
        ("tool", [11.0, 2.0, 1.0]),
        ("segment", [11.0, 1.0, 0.0]),
        ("unframed", [10.0, 1.0, 0.0]),
    ] {
        let id = node(&scene, name);
        assert_vector(worlds[id].transform_point3(Vec3::ZERO), expected);
        assert_eq!(scene[id].parent, Some(base));
    }
    let tip = node(&scene, "tip");
    assert_eq!(scene[tip].parent, Some(node(&scene, "tool")));
    assert_vector(worlds[tip].transform_point3(Vec3::ZERO), [11.0, 3.0, 1.0]);
    let forward = Vec3::new(0.0, 0.0, -1.0);
    for (name, expected) in [
        ("lamp", [0.0, 1.0, 0.0]),
        ("view", [-1.0, 0.0, 0.0]),
        ("segment", [0.0, -1.0, 0.0]),
    ] {
        assert_vector(
            worlds[node(&scene, name)].transform_vector3(forward),
            expected,
        );
    }
    assert_eq!(scene[node(&scene, "lamp")].lights.len(), 1);
    assert_eq!(scene[node(&scene, "view")].cameras.len(), 1);
}

#[test]
fn framed_joints_keep_body_local_poses_and_source_order() {
    let xml = model(
        r#"
        <default>
          <default class="framed"><joint pos="0 1 0" axis="0 0 2" damping=".5"/></default>
        </default>
        <worldbody><body name="base" pos="10 0 0">
          <joint name="before"/>
          <frame pos="1 0 0" euler="0 0 90" childclass="framed">
            <frame pos="2 0 0" quat="1 1 0 0">
              <joint name="frame_joint"/>
              <body name="tool"><joint name="tool_joint"/></body>
            </frame>
          </frame>
          <joint name="after"/>
        </body></worldbody>"#,
    );
    let scene = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("framed-joints.xml", xml.as_bytes())
        .unwrap()
        .scene;
    let joints = |body: &str| {
        let MetadataValue::Array(joints) = &scene[node(&scene, body)].metadata["mjcf.joint.items"]
        else {
            panic!("expected joint array for {body}");
        };
        joints.as_slice()
    };
    let [
        MetadataValue::Map(before),
        MetadataValue::Map(framed),
        MetadataValue::Map(after),
    ] = joints("base")
    else {
        panic!("expected three base joints");
    };
    assert_eq!(before["name"], MetadataValue::String("before".into()));
    assert_eq!(framed["name"], MetadataValue::String("frame_joint".into()));
    assert_eq!(after["name"], MetadataValue::String("after".into()));
    let (MetadataValue::Vec3(position), MetadataValue::Vec3(axis)) =
        (&framed["pos"], &framed["axis"])
    else {
        panic!("expected framed joint position and axis");
    };
    assert_vector(Vec3::from(*position), [1.0, 2.0, 1.0]);
    assert_vector(Vec3::from(*axis), [2.0, 0.0, 0.0]);
    assert_eq!(framed["damping"], MetadataValue::Float(0.5));
    assert_eq!(after["damping"], MetadataValue::Float(0.0));
    let [MetadataValue::Map(tool)] = joints("tool") else {
        panic!("expected one tool joint");
    };
    assert_eq!(tool["name"], MetadataValue::String("tool_joint".into()));
    assert_eq!(tool["pos"], MetadataValue::Vec3([0.0, 1.0, 0.0]));
}

#[test]
fn projects_visuals_and_joint_metadata_with_authored_units() {
    let xml = model(
        r#"
        <default><joint damping="0.25" axis="0 2 0"/><camera fovy="60"/><light diffuse="0.25 0.5 0.75"/></default>
        <worldbody>
          <light name="sun" directional="true" dir="1 0 0"/>
          <light name="off" active="false"/>
          <camera name="ortho" projection="orthographic" fovy="4" resolution="4 2"/>
          <body name="arm" pos="0 0 2">
            <joint name="hinge" range="-90 90" pos="1 2 3"/>
            <joint name="slide" type="slide" range="0 5" limited="false"/>
            <joint name="ball" type="ball" range="0 45"/>
            <light name="spot" pos="0 1 0" cutoff="45" attenuation="1 0.5 0.25" intensity="2"/>
            <camera name="perspective" pos="0 0 1" zaxis="0 1 0"/>
          </body>
          <body name="slider"><frame><freejoint name="floating"/></frame></body>
        </worldbody>"#,
    );
    let scene = importer()
        .read_bytes("scene.xml", xml.as_bytes())
        .unwrap()
        .scene;
    let arm = node(&scene, "arm");
    let MetadataValue::Array(joints) = &scene[arm].metadata["mjcf.joint.items"] else {
        panic!("joint array")
    };
    assert_eq!(joints.len(), 3);
    for (entry, kind, position, range, limited) in [
        (
            &joints[0],
            "hinge",
            [1.0, 2.0, 3.0],
            [-FRAC_PI_2, FRAC_PI_2],
            true,
        ),
        (&joints[1], "slide", [0.0; 3], [0.0, 5.0], false),
        (&joints[2], "ball", [0.0; 3], [0.0, FRAC_PI_4], true),
    ] {
        let MetadataValue::Map(fields) = entry else {
            panic!("joint fields")
        };
        assert_eq!(fields["type"], MetadataValue::String(kind.into()));
        assert_eq!(fields["pos"], MetadataValue::Vec3(position));
        assert_eq!(fields["axis"], MetadataValue::Vec3([0.0, 2.0, 0.0]));
        assert_eq!(fields["range"], MetadataValue::Vec2(range));
        assert_eq!(fields["limited"], MetadataValue::Bool(limited));
        assert_eq!(fields["damping"], MetadataValue::Float(0.25));
    }
    let MetadataValue::Array(free) = &scene[node(&scene, "slider")].metadata["mjcf.joint.items"]
    else {
        panic!("free joint array")
    };
    let MetadataValue::Map(fields) = &free[0] else {
        panic!("free joint fields")
    };
    assert_eq!(fields["name"], MetadataValue::String("floating".into()));
    assert_eq!(fields["type"], MetadataValue::String("free".into()));
    assert_eq!(fields["damping"], MetadataValue::Float(0.0));

    assert_eq!(scene.lights.len(), 2);
    let sun = &scene[node(&scene, "sun")];
    assert_eq!(scene[sun.lights[0]].kind, LightKind::Directional);
    assert_vector(
        sun.transform
            .to_matrix()
            .transform_vector3(Vec3::new(0.0, 0.0, -1.0)),
        [1.0, 0.0, 0.0],
    );
    let spot = &scene[node(&scene, "spot")];
    assert_eq!(spot.parent, Some(arm));
    let light = &scene[spot.lights[0]];
    assert_eq!(light.color, [0.25, 0.5, 0.75]);
    assert_eq!(light.intensity, 2.0);
    assert_eq!(light.attenuation.unwrap().linear, 0.5);
    assert_eq!(
        light.kind,
        LightKind::Spot {
            range: None,
            inner_cone_angle: 0.0,
            outer_cone_angle: FRAC_PI_4
        }
    );

    let ortho = &scene[node(&scene, "ortho")];
    assert!(matches!(
        scene[ortho.cameras[0]].projection,
        CameraProjection::Orthographic {
            xmag: 4.0,
            ymag: 2.0,
            ..
        }
    ));
    let perspective = &scene[node(&scene, "perspective")];
    assert_eq!(perspective.parent, Some(arm));
    let CameraProjection::Perspective { yfov, .. } = scene[perspective.cameras[0]].projection
    else {
        panic!("perspective projection")
    };
    assert!((yfov - FRAC_PI_3).abs() < 1e-5);
    assert_vector(
        perspective
            .transform
            .to_matrix()
            .transform_vector3(Vec3::new(0.0, 0.0, -1.0)),
        [0.0, -1.0, 0.0],
    );
}

#[test]
fn geometry_modes_and_tessellation_follow_options() {
    let xml = model(
        r#"
        <worldbody>
          <geom name="ground" type="plane" size="0 2 1" contype="0" conaffinity="0"/>
          <geom name="sphere" size="0.5" group="2" contype="4" conaffinity="0"/>
          <geom name="capsule" type="capsule" size="0.5" fromto="0 0 0 0 0 2" group="3"/>
          <geom name="cylinder" type="cylinder" size="0.5 1" group="4"/>
          <geom name="ellipsoid" type="ellipsoid" size="0.5 0.25 0.125" group="5" contype="0" conaffinity="0"/>
        </worldbody>"#,
    );
    let read = |options| {
        importer()
            .with_option(options)
            .read_bytes("model.xml", xml.as_bytes())
            .unwrap()
            .scene
    };
    let default = read(MjcfOptions::default());
    assert_eq!(default.meshes.len(), 2);
    assert_eq!(
        default[node(&default, "sphere")].metadata["mjcf.geom.contype"],
        MetadataValue::Int(4)
    );
    assert_eq!(
        default[node(&default, "sphere")].metadata["mjcf.geom.conaffinity"],
        MetadataValue::Int(0)
    );
    let all = read(
        MjcfOptions::default()
            .with_geometry_mode(MjcfGeometryMode::AllGeoms)
            .with_primitive_segments(8)
            .with_plane_extent(7.0),
    );
    assert_eq!(all.meshes.len(), 5);
    for (name, role) in [
        ("ground", CollisionRole::Visual),
        ("sphere", CollisionRole::VisualAndCollision),
        ("capsule", CollisionRole::Collision),
        ("ellipsoid", CollisionRole::Visual),
    ] {
        let instance = all[node(&all, name)].mesh_instances[0];
        assert_eq!(all[instance].collision_role, role);
    }
    assert!(
        primitive(&all, "sphere").positions.len() < primitive(&default, "sphere").positions.len()
    );
    for position in primitive(&all, "ground").positions.as_f32().unwrap() {
        assert_eq!(position.map(f32::abs), [7.0, 2.0, 0.0]);
    }
    let filtered = read(
        MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::GroupFilter(vec![5, 2, 5])),
    );
    let names = filtered
        .nodes
        .iter()
        .filter_map(|node| node.name.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(names, ["sphere", "ellipsoid"]);
    for scene in [default, all, filtered] {
        assert_eq!(scene.validate(), Ok(()));
    }
}

#[test]
fn projects_framed_joints_and_rotated_inertial_tensors() {
    let xml = model(
        r#"
        <compiler angle="degree"/>
        <worldbody><body name="base">
          <joint name="root_joint"/>
          <body name="arm">
            <inertial pos="0.123456789012 2 3" euler="0 0 90" mass="2.0000000001" diaginertia="1 2 3"/>
            <frame euler="0 0 90">
              <joint name="hinge" range="-90 45" axis="2 0 0" damping="0.25" frictionloss="0.5" stiffness="3"/>
            </frame>
          </body>
          <body name="tool">
            <joint name="carriage" type="slide" range="-0.25 2" axis="0 3 0"/>
            <inertial pos="0 0.5 0" quat="1 0 0 1" mass="3" fullinertia="1 2 3 0.125 -0.25 0.5"/>
          </body>
          <body name="spin"><joint name="spin" limited="false" range="-1 1"/></body>
          <body name="compound"><joint name="hx"/><joint name="hy"/></body>
          <body name="duplicate_a"><joint name="duplicate"/></body>
          <body name="duplicate_b"><joint name="duplicate"/></body>
          <body name="legacy"><joint type="slide"/><inertial pos="0 0 0" mass="0" diaginertia="0 0 0"/></body>
        </body></worldbody>
    "#,
    );
    let scene = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("arm.xml", xml.as_bytes())
        .unwrap()
        .scene;
    let arm = &scene[node(&scene, "arm")];
    let hinge = arm.joint.as_ref().unwrap();
    assert_eq!(hinge.name, "hinge");
    assert_eq!(hinge.kind, KinematicJointKind::Revolute);
    assert!((hinge.axis[0]).abs() < 1e-7);
    assert!((hinge.axis[1] - 1.0).abs() < 1e-7);
    assert_eq!(hinge.axis[2], 0.0);
    let limits = hinge.limits.unwrap();
    assert_eq!(limits.lower, -std::f64::consts::FRAC_PI_2);
    assert_eq!(limits.upper, std::f64::consts::FRAC_PI_4);
    assert_eq!(hinge.damping, Some(0.25));
    assert_eq!(hinge.friction, Some(0.5));
    assert_eq!(hinge.stiffness, Some(3.0));

    let body = arm.rigid_body.unwrap();
    assert_eq!(body.kind, RigidBodyKind::Dynamic);
    assert_eq!(body.mass_kg, 2.0000000001);
    assert_eq!(body.center_of_mass, [0.123456789012, 2.0, 3.0]);
    let tool = &scene[node(&scene, "tool")];
    let slide = tool.joint.as_ref().unwrap();
    assert_eq!(slide.kind, KinematicJointKind::Prismatic);
    assert_eq!(slide.axis, [0.0, 1.0, 0.0]);
    let limits = slide.limits.unwrap();
    assert_eq!((limits.lower, limits.upper), (-0.25, 2.0));
    let tool_body = tool.rigid_body.unwrap();
    assert_eq!(tool_body.mass_kg, 3.0);
    assert_eq!(tool_body.center_of_mass, [0.0, 0.5, 0.0]);
    for (tensor, expected) in [
        (body.inertia_tensor, [2.0, 1.0, 3.0, 0.0, 0.0, 0.0]),
        (
            tool_body.inertia_tensor,
            [2.0, 1.0, 3.0, -0.125, -0.5, -0.25],
        ),
    ] {
        for (actual, expected) in tensor.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-7, "{actual} != {expected}");
        }
    }

    let spin = scene[node(&scene, "spin")].joint.as_ref().unwrap();
    assert_eq!(spin.kind, KinematicJointKind::Continuous);
    assert!(spin.limits.is_none());
    for name in ["base", "compound", "duplicate_a", "duplicate_b", "legacy"] {
        let node = &scene[node(&scene, name)];
        assert!(node.joint.is_none(), "{name}");
        assert!(node.metadata.contains_key("mjcf.joint.items"), "{name}");
    }
    assert!(scene[node(&scene, "legacy")].rigid_body.is_none());
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn preserves_mjcf_joint_ranges_authored_in_radians() {
    let xml = model(
        r#"
        <compiler angle="radian"/>
        <worldbody><body name="base"><body name="child">
          <joint name="hinge" range="-1.25 2.5"/>
        </body></body></worldbody>
    "#,
    );
    let scene = importer()
        .read_bytes("arm.xml", xml.as_bytes())
        .unwrap()
        .scene;
    let joint = scene[node(&scene, "child")].joint.as_ref().unwrap();
    let limits = joint.limits.unwrap();
    assert_eq!(joint.kind, KinematicJointKind::Revolute);
    assert_eq!((limits.lower, limits.upper), (-1.25, 2.5));
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn include_cycles_and_invalid_wrappers_fail_before_building_the_scene() {
    let mut io = MemoryAssetIo::new();
    put(
        &mut io,
        "model.xml",
        r#"<mujoco><include file="sub/part.xml"/></mujoco>"#,
    );
    put(
        &mut io,
        "sub/part.xml",
        r#"<mujocoinclude><include file="../sub/./part.xml"/></mujocoinclude>"#,
    );
    let error = importer().read_asset(&io, &path("model.xml")).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert!(error.to_string().contains("include cycle"));
    assert_eq!(
        error.location().unwrap().path.as_ref().unwrap().as_str(),
        "sub/part.xml"
    );

    for source in ["<mujoco><worldbody/></mujoco>", "<mujocoinclude/>"] {
        put(&mut io, "sub/part.xml", source);
        let error = importer().read_asset(&io, &path("model.xml")).unwrap_err();
        assert!(error.to_string().contains("nonempty <mujocoinclude>"));
    }
}

#[test]
fn include_depth_files_and_source_bytes_are_bounded() {
    let mut io = MemoryAssetIo::new();
    put(
        &mut io,
        "model.xml",
        r#"<mujoco><include file="1.xml"/></mujoco>"#,
    );
    for next in 2..=33 {
        put(
            &mut io,
            &format!("{}.xml", next - 1),
            &format!(r#"<mujocoinclude><include file="{next}.xml"/></mujocoinclude>"#),
        );
    }
    put(
        &mut io,
        "33.xml",
        "<mujocoinclude><worldbody/></mujocoinclude>",
    );
    for (limits, expected, maximum) in [
        (ImportLimits::default(), "MJCF include depth", 32),
        (
            ImportLimits::default().with_max_depth(3),
            "MJCF include depth",
            3,
        ),
        (ImportLimits::default().with_max_files(1), "files", 1),
    ] {
        let error = importer()
            .with_limits(limits)
            .read_asset(&io, &path("model.xml"))
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource, maximum: limit, .. } if *resource == expected && *limit == maximum),
            "{error}"
        );
    }
    put(
        &mut io,
        "32.xml",
        "<mujocoinclude><worldbody/></mujocoinclude>",
    );
    importer().read_asset(&io, &path("model.xml")).unwrap();

    let large = format!(
        "<mujocoinclude><!--{}--><worldbody/></mujocoinclude>",
        " ".repeat(32_768)
    );
    put(&mut io, "1.xml", &large);
    let error = importer()
        .with_limits(ImportLimits::default().with_max_total_bytes(16_384))
        .read_asset(&io, &path("model.xml"))
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "total bytes",
                ..
            }
        ),
        "{error}"
    );
}

struct CancelOnInclude<'a>(&'a MemoryAssetIo, CancellationToken);

impl AssetIo for CancelOnInclude<'_> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        if path.as_str() == "part.xml" {
            self.1.cancel();
        }
        self.0.open(path)
    }
}

#[test]
fn cancellation_propagates_from_an_include_read() {
    let mut io = MemoryAssetIo::new();
    put(
        &mut io,
        "model.xml",
        r#"<mujoco><include file="part.xml"/></mujoco>"#,
    );
    put(
        &mut io,
        "part.xml",
        "<mujocoinclude><worldbody/></mujocoinclude>",
    );
    let token = CancellationToken::new();
    let wrapper = CancelOnInclude(&io, token.clone());
    let error = importer()
        .with_cancellation(token)
        .read_asset(&wrapper, &path("model.xml"))
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}

#[test]
fn malformed_defaults_and_transforms_fail_in_both_modes() {
    for contents in [
        r#"<default><default class="repeated"><default class="repeated"/></default></default>"#,
        r#"<worldbody><body childclass="missing"/></worldbody>"#,
        r#"<compiler eulerseq="xwy"/>"#,
        r#"<worldbody><body quat="1 0 0 0" euler="0 0 0"/></worldbody>"#,
        r#"<worldbody><body quat="0 0 0 0"/></worldbody>"#,
        r#"<worldbody><body xyaxes="1 0 0 2 0 0"/></worldbody>"#,
        r#"<worldbody><body zaxis="0 0 0"/></worldbody>"#,
        r#"<worldbody><geom type="capsule" size="1" fromto="0 0 0 0 0 0"/></worldbody>"#,
        r#"<worldbody><frame quat="0 0 0 0"/></worldbody>"#,
        r#"<worldbody><frame pos="3e38 0 0"><geom pos="3e38 0 0" size="1"/></frame></worldbody>"#,
    ] {
        let xml = model(contents);
        for mode in [ImportMode::Lenient, ImportMode::Strict] {
            let error = importer()
                .with_mode(mode)
                .read_bytes("model.xml", xml.as_bytes())
                .unwrap_err();
            assert!(
                matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
                "{error}"
            );
        }
    }
}

#[test]
fn missing_mesh_references_and_proprietary_meshes_report_distinct_diagnostics() {
    let xml = r#"
        <mujoco><asset><mesh name="binary" file="model.MSH"/></asset><worldbody>
          <geom name="proprietary" type="mesh" mesh="binary"/>
          <geom name="missing" type="mesh" mesh="undefined"/>
        </worldbody></mujoco>"#;
    let mut io = MemoryAssetIo::new();
    put(&mut io, "model.xml", xml);
    let report = importer().read_asset(&io, &path("model.xml")).unwrap();
    assert!(report.scene.meshes.is_empty());
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|item| item.code)
            .collect::<Vec<_>>(),
        ["mjcf.mesh_format", "mjcf.mesh_reference"]
    );
    assert!(report.diagnostics[0].message.contains("binary .msh"));
    let error = importer()
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &path("model.xml"))
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert!(error.to_string().contains("binary .msh"));
}

#[test]
fn diamond_include_bomb_hits_expansion_limit_without_exponential_blowup() {
    let mut io = MemoryAssetIo::new();
    put(
        &mut io,
        "root.xml",
        r#"<mujoco><include file="l1.xml"/><include file="l1.xml"/></mujoco>"#,
    );
    for level in 1..20 {
        let next = level + 1;
        put(
            &mut io,
            &format!("l{level}.xml"),
            &format!(
                r#"<mujocoinclude><include file="l{next}.xml"/><include file="l{next}.xml"/></mujocoinclude>"#
            ),
        );
    }
    put(
        &mut io,
        "l20.xml",
        "<mujocoinclude><worldbody/></mujocoinclude>",
    );
    let error = importer()
        .with_limits(ImportLimits::default().with_max_files(64))
        .read_asset(&io, &path("root.xml"))
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }),
        "{error}"
    );
}

#[test]
fn multiple_unnamed_defaults_compiler_assetdir_light_cutoff_doctype_and_dependencies() {
    let doctype = b"<!DOCTYPE mujoco><mujoco><worldbody/></mujoco>";
    let doctype_err = importer().read_bytes("doctype.xml", doctype).unwrap_err();
    assert!(
        matches!(doctype_err.kind(), ImportErrorKind::InvalidData { message, .. } if message.contains("document types")),
        "DOCTYPE header should sniff as MJCF rather than UnknownFormat: {doctype_err}"
    );

    let xml = r#"<mujoco model="compat">
  <compiler assetdir="assets"/>
  <default>
    <geom type="box" size="1 1 1"/>
    <geom rgba="0.2 0.4 0.6 1"/>
  </default>
  <default>
    <geom size="2 2 2"/>
  </default>
  <asset>
    <mesh name="part" file="part.stl"/>
    <texture name="tex" type="2d" file="albedo.png"/>
    <material name="mat" texture="tex"/>
  </asset>
  <worldbody>
    <light name="omni" cutoff="180"/>
    <light name="wide" cutoff="100"/>
    <geom name="cube" material="mat"/>
  </worldbody>
</mujoco>"#;
    let mut io = MemoryAssetIo::new();
    put(&mut io, "model.xml", xml);

    // Dependency discovery works with DOCTYPE and compiler assetdir.
    let deps = importer()
        .list_dependencies_asset(&io, &path("model.xml"))
        .unwrap();
    assert!(
        deps.iter().any(|d| d.reference == "assets/part.stl"),
        "{deps:?}"
    );
    assert!(
        deps.iter().any(|d| d.reference == "assets/albedo.png"),
        "{deps:?}"
    );

    // Lenient clamps cutoff=100 with mjcf.light_cutoff and maps cutoff=180 to Point.
    let report = importer()
        .with_mode(ImportMode::Lenient)
        .with_image_load_policy(baozi_import::ImageLoadPolicy::Skip)
        .read_asset(&io, &path("model.xml"))
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "mjcf.light_cutoff"),
        "{:?}",
        report.diagnostics
    );
    assert!(matches!(
        report.scene.lights[0].kind,
        baozi_core::LightKind::Point { .. }
    ));
    assert!(matches!(
        report.scene.lights[1].kind,
        baozi_core::LightKind::Spot { outer_cone_angle, .. }
            if (outer_cone_angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6
    ));
    // Merged unnamed defaults keep type="box" + rgba from first block and size="2 2 2" from second.
    let bounds = report.scene.compute_bounds().unwrap();
    assert!((bounds.max - baozi_core::Vec3::new(2.0, 2.0, 2.0)).length() < 1e-5);
}
