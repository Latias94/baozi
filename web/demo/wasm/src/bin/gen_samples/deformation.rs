use std::f32::consts::{PI, TAU};
use std::fs;
use std::path::Path;

use baozi::export::formats::{GltfCompression, UsdEncoding, UsdExportOptions};
use baozi::export::{ExportMode, ExportOptions, Exporter};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform, Image, ImageData, InfluenceRows, LogicalMesh, Mat4,
    Material, MetadataValue, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node,
    PbrMetallicRoughness, Primitive, Quat, Scene, SceneSpace, SharedBytes, Skin, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind, TypedAttribute, Vec3,
};

use super::{AXIS_X, AXIS_Y, AXIS_Z, compute_vertex_normals, encode_png_rgba, quat_axis_angle};

fn make_baozi_texture() -> Vec<u8> {
    let size = 256u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / size as f32;
            let v = y as f32 / size as f32;
            let pleat = ((u * 18.0 * TAU).sin() * 0.5 + 0.5) * (1.0 - v).powf(1.4);
            let grain = ((x.wrapping_mul(37) ^ y.wrapping_mul(17)) % 19) as f32 / 19.0;
            let warm = 0.94 - pleat * 0.08 + (grain - 0.5) * 0.025;
            let r = (warm * 252.0).clamp(0.0, 255.0) as u8;
            let g = ((warm - 0.03) * 244.0).clamp(0.0, 255.0) as u8;
            let b = ((warm - 0.09) * 224.0).clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    encode_png_rgba(size, size, &rgba)
}

fn make_bamboo_texture() -> Vec<u8> {
    let size = 256u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / size as f32;
            let v = y as f32 / size as f32;
            let band_x = ((u * 16.0).floor() as i32) & 1;
            let band_y = ((v * 16.0).floor() as i32) & 1;
            let weave = if (band_x ^ band_y) == 0 {
                (u * 16.0 * PI).sin().abs() * 0.16 + 0.84
            } else {
                (v * 16.0 * PI).sin().abs() * 0.16 + 0.72
            };
            let fiber = ((u * 96.0 + v * 7.0).sin() * 0.04) + 1.0;
            let l = (weave * fiber).clamp(0.55, 1.0);
            let r = (l * 210.0) as u8;
            let g = (l * 164.0) as u8;
            let b = (l * 102.0) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    encode_png_rgba(size, size, &rgba)
}

fn build_baozi_bun(material: baozi::scene::MaterialId) -> LogicalMesh {
    let seg_u = 72usize;
    let seg_v = 36usize;
    let mut positions = Vec::new();
    let mut morph_deltas = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    for iv in 0..=seg_v {
        let v = iv as f32 / seg_v as f32;
        let phi = v * PI;
        let sin_p = phi.sin();
        let cos_p = phi.cos();
        for iu in 0..=seg_u {
            let u = iu as f32 / seg_u as f32;
            let theta = u * TAU;
            let y_base = if cos_p < -0.55 {
                0.04 + (cos_p + 1.0) * 0.14
            } else {
                0.42 + cos_p * 0.44
            };
            let crown_weight = ((v - 0.10).max(0.0) * 2.4).min(1.0) * (1.0 - v).powf(0.85);
            let twist = theta + (1.0 - v) * 1.1;
            let pleat = (twist * 18.0).sin() * 0.042 * crown_weight;
            let pinch = if v < 0.18 {
                0.16 * (1.0 - v / 0.18)
            } else {
                0.0
            };
            let radius = (0.76 * sin_p.powf(0.82) + pleat).max(0.008);
            let x = radius * theta.cos();
            let z = radius * theta.sin();
            let y = y_base + pinch + pleat * 0.35;

            positions.push([x, y, z]);
            let puff = (1.0 - (v - 0.45).abs() * 1.6).clamp(0.0, 1.0);
            morph_deltas.push([x * 0.09 * puff, 0.10 * puff, z * 0.09 * puff]);
            uvs.push([u, v]);
        }
    }

    let stride = (seg_u + 1) as u32;
    for iv in 0..seg_v as u32 {
        for iu in 0..seg_u as u32 {
            let a = iv * stride + iu;
            let b = a + 1;
            let c = (iv + 1) * stride + iu;
            let d = c + 1;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }

    let normals = compute_vertex_normals(&positions, &indices);
    let mut prim = Primitive::new(TopologyKind::Triangles, positions.into());
    prim.indices = Some(indices);
    prim.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, normals));
    prim.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uvs),
    ));
    prim.material = Some(material);
    let mut deltas = MorphTargetDeltas::default();
    deltas.positions = Some(MorphDelta::Dense(morph_deltas));
    prim.morph_deltas.push(deltas);

    let mut mesh = LogicalMesh::new(vec![prim]);
    mesh.name = Some("SteamedBaozi".into());
    let mut info = MorphTargetInfo::default();
    info.name = Some("SteamPuff".into());
    mesh.morph_targets.push(info);
    mesh.default_morph_weights.push(0.0);
    mesh
}

fn build_hollow_cylinder(
    r_inner: f32,
    r_outer: f32,
    y0: f32,
    y1: f32,
    segs: usize,
    material: baozi::scene::MaterialId,
) -> Primitive {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    let mut add_ring_strip = |r_a: f32, y_a: f32, r_b: f32, y_b: f32, flip: bool| {
        let base = positions.len() as u32;
        for i in 0..=segs {
            let u = i as f32 / segs as f32;
            let th = u * TAU;
            let (c, s) = (th.cos(), th.sin());
            positions.push([r_a * c, y_a, r_a * s]);
            uvs.push([u * 2.0, 0.0]);
            positions.push([r_b * c, y_b, r_b * s]);
            uvs.push([u * 2.0, 1.0]);
        }
        for i in 0..segs as u32 {
            let p0 = base + i * 2;
            let p1 = p0 + 1;
            let p2 = p0 + 2;
            let p3 = p0 + 3;
            if flip {
                indices.extend_from_slice(&[p0, p2, p1, p1, p2, p3]);
            } else {
                indices.extend_from_slice(&[p0, p1, p2, p1, p3, p2]);
            }
        }
    };

    add_ring_strip(r_outer, y0, r_outer, y1, false);
    add_ring_strip(r_inner, y0, r_inner, y1, true);
    add_ring_strip(r_outer, y1, r_inner, y1, false);
    add_ring_strip(r_inner, y0, r_outer, y0, false);

    let normals = compute_vertex_normals(&positions, &indices);
    let mut prim = Primitive::new(TopologyKind::Triangles, positions.into());
    prim.indices = Some(indices);
    prim.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, normals));
    prim.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uvs),
    ));
    prim.material = Some(material);
    prim
}

fn build_disk(radius: f32, y: f32, segs: usize, material: baozi::scene::MaterialId) -> Primitive {
    let mut positions = vec![[0.0, y, 0.0]];
    let mut uvs = vec![[0.5, 0.5]];
    let mut indices = Vec::new();
    for i in 0..=segs {
        let th = (i as f32 / segs as f32) * TAU;
        positions.push([radius * th.cos(), y, radius * th.sin()]);
        uvs.push([0.5 + 0.5 * th.cos(), 0.5 + 0.5 * th.sin()]);
    }
    for i in 1..=segs as u32 {
        indices.extend_from_slice(&[0, i + 1, i]);
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut prim = Primitive::new(TopologyKind::Triangles, positions.into());
    prim.indices = Some(indices);
    prim.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, normals));
    prim.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uvs),
    ));
    prim.material = Some(material);
    prim
}

fn build_torus_ring(
    major_r: f32,
    minor_r: f32,
    seg_u: usize,
    seg_v: usize,
    material: baozi::scene::MaterialId,
) -> Primitive {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for iu in 0..=seg_u {
        let u = iu as f32 / seg_u as f32;
        let th = u * TAU;
        let (ct, st) = (th.cos(), th.sin());
        for iv in 0..=seg_v {
            let v = iv as f32 / seg_v as f32;
            let ph = v * TAU;
            let (cp, sp) = (ph.cos(), ph.sin());
            let r = major_r + minor_r * cp;
            positions.push([r * ct, minor_r * sp, r * st]);
            uvs.push([u, v]);
        }
    }
    let stride = (seg_v + 1) as u32;
    for iu in 0..seg_u as u32 {
        for iv in 0..seg_v as u32 {
            let a = iu * stride + iv;
            let b = (iu + 1) * stride + iv;
            let c = a + 1;
            let d = b + 1;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    let normals = compute_vertex_normals(&positions, &indices);
    let mut prim = Primitive::new(TopologyKind::Triangles, positions.into());
    prim.indices = Some(indices);
    prim.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, normals));
    prim.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uvs),
    ));
    prim.material = Some(material);
    prim
}

pub(super) fn write_baozi_steamer_glb(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = Scene::new();
    scene.name = Some("Baozi Steamer Showcase".into());
    scene.space = SceneSpace::GLTF;
    scene.metadata.insert(
        "baozi:showcase".into(),
        MetadataValue::String("Hero GLB".into()),
    );
    scene
        .metadata
        .insert("baozi:pleat_count".into(), MetadataValue::Uint(18));

    let bun_img = scene.add_image(Image::new(ImageData::Encoded {
        bytes: SharedBytes::from(make_baozi_texture()),
        media_type: Some("image/png".into()),
        uri: Some("baozi_dough.png".into()),
    }));
    let bun_tex = scene.add_texture(Texture::new(bun_img));

    let bamboo_img = scene.add_image(Image::new(ImageData::Encoded {
        bytes: SharedBytes::from(make_bamboo_texture()),
        media_type: Some("image/png".into()),
        uri: Some("bamboo_weave.png".into()),
    }));
    let bamboo_tex = scene.add_texture(Texture::new(bamboo_img));

    let mut bun_mat = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [1.0, 0.98, 0.94, 1.0],
        metallic: 0.0,
        roughness: 0.62,
    });
    bun_mat.name = Some("SteamedDough".into());
    bun_mat
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, bun_tex));
    let bun_mat_id = scene.add_material(bun_mat);

    let mut bamboo_mat = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.96, 0.86, 0.72, 1.0],
        metallic: 0.0,
        roughness: 0.78,
    });
    bamboo_mat.name = Some("WovenBamboo".into());
    bamboo_mat
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, bamboo_tex));
    let bamboo_mat_id = scene.add_material(bamboo_mat);

    let mut brass_mat = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.92, 0.72, 0.34, 1.0],
        metallic: 0.92,
        roughness: 0.22,
    });
    brass_mat.name = Some("AnodizedBrassRing".into());
    brass_mat.emissive = [0.06, 0.04, 0.01];
    let brass_mat_id = scene.add_material(brass_mat);

    let bun_mesh = scene.add_mesh(build_baozi_bun(bun_mat_id));
    let mut steamer_mesh = LogicalMesh::new(vec![
        build_hollow_cylinder(0.86, 0.96, -0.22, 0.22, 48, bamboo_mat_id),
        build_disk(0.87, -0.02, 48, bamboo_mat_id),
    ]);
    steamer_mesh.name = Some("BambooSteamer".into());
    let steamer_mesh_id = scene.add_mesh(steamer_mesh);

    let mut halo_mesh = LogicalMesh::new(vec![build_torus_ring(1.16, 0.032, 64, 16, brass_mat_id)]);
    halo_mesh.name = Some("BrassHalo".into());
    let halo_mesh_id = scene.add_mesh(halo_mesh);

    let mut root_node = Node::new();
    root_node.name = Some("BaoziAssembly".into());
    root_node.metadata.insert(
        "baozi:category".into(),
        MetadataValue::String("HeroAsset".into()),
    );
    let root = scene.add_root_node(root_node);

    let mut steamer_node = Node::new();
    steamer_node.name = Some("BambooSteamer".into());
    let steamer_id = scene.add_child_node(root, steamer_node)?;
    scene.add_mesh_instance(steamer_id, steamer_mesh_id)?;

    let mut bun_node = Node::new();
    bun_node.name = Some("SteamedBaozi".into());
    bun_node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let bun_node_id = scene.add_child_node(root, bun_node)?;
    let bun_inst = scene.add_mesh_instance(bun_node_id, bun_mesh)?;

    let mut halo_node = Node::new();
    halo_node.name = Some("OrbitingHalo".into());
    halo_node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 0.42, 0.0),
        rotation: quat_axis_angle(AXIS_X, 0.28),
        scale: Vec3::ONE,
    };
    let halo_node_id = scene.add_child_node(root, halo_node)?;
    scene.add_mesh_instance(halo_node_id, halo_mesh_id)?;

    let times = vec![0.0, 1.0, 2.0, 3.0, 4.0];
    let tilt = quat_axis_angle(AXIS_X, 0.28);
    let halo_rots = vec![
        (tilt * quat_axis_angle(AXIS_Y, 0.0)).to_array(),
        (tilt * quat_axis_angle(AXIS_Y, PI * 0.5)).to_array(),
        (tilt * quat_axis_angle(AXIS_Y, PI)).to_array(),
        (tilt * quat_axis_angle(AXIS_Y, PI * 1.5)).to_array(),
        (tilt * quat_axis_angle(AXIS_Y, TAU)).to_array(),
    ];
    let morph_weights = vec![0.0, 0.55, 1.0, 0.55, 0.0];

    let mut clip = AnimationClip::new(
        4.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeRotation(halo_node_id),
                AnimationInterpolation::Linear,
                times.clone(),
                AnimationValues::Quat(halo_rots),
            ),
            AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(bun_inst),
                AnimationInterpolation::Linear,
                times,
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: morph_weights,
                },
            ),
        ],
    );
    clip.name = Some("SteamerOrbitAndBreath".into());
    scene.animations.push(clip);

    scene.validate()?;
    let options = ExportOptions::default()
        .with_mode(ExportMode::Strict)
        .with_option(GltfCompression::None);
    let (bytes, _) =
        Exporter::default().export_to_bytes_with("baozi-steamer.glb", &scene, &options)?;
    fs::write(out_dir.join("baozi-steamer.glb"), bytes)?;
    Ok(())
}

pub(super) fn write_articulated_arm_usdz(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = Scene::new();
    scene.name = Some("Articulated Arm USDZ".into());
    scene.space = SceneSpace::GLTF;

    let mut alloy = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.34, 0.42, 0.52, 1.0],
        metallic: 0.82,
        roughness: 0.28,
    });
    alloy.name = Some("TitaniumAlloy".into());
    let alloy_id = scene.add_material(alloy);

    let mut beacon = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [1.0, 0.65, 0.16, 1.0],
        metallic: 0.2,
        roughness: 0.3,
    });
    beacon.name = Some("AmberBeacon".into());
    beacon.emissive = [0.95, 0.48, 0.08];
    let beacon_id = scene.add_material(beacon);

    let seg_r = 28usize;
    let seg_h = 36usize;
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut offsets = vec![0u32];
    let mut joints = Vec::new();
    let mut weights = Vec::new();

    for ih in 0..=seg_h {
        let t = ih as f32 / seg_h as f32;
        let y = t * 2.1;
        let collar = (1.0 - ((t - 0.38).abs() * 14.0).min(1.0)) * 0.045
            + (1.0 - ((t - 0.72).abs() * 14.0).min(1.0)) * 0.04;
        let r = (0.24 * (1.0 - t * 0.42) + collar).max(0.08);

        let (j0, w0, j1, w1) = if t < 0.38 {
            let k = (t / 0.38).clamp(0.0, 1.0);
            (0u32, 1.0 - k * 0.35, 1u32, k * 0.35)
        } else if t < 0.72 {
            let k = ((t - 0.38) / 0.34).clamp(0.0, 1.0);
            (1u32, 1.0 - k, 2u32, k)
        } else {
            (2u32, 1.0, 2u32, 0.0)
        };

        for ir in 0..=seg_r {
            let th = (ir as f32 / seg_r as f32) * TAU;
            positions.push([r * th.cos(), y, r * th.sin()]);
            if w1 > 0.0 {
                joints.push(j0);
                weights.push(w0);
                joints.push(j1);
                weights.push(w1);
            } else {
                joints.push(j0);
                weights.push(1.0);
            }
            offsets.push(joints.len() as u32);
        }
    }

    let stride = (seg_r + 1) as u32;
    for ih in 0..seg_h as u32 {
        for ir in 0..seg_r as u32 {
            let a = ih * stride + ir;
            let b = a + 1;
            let c = (ih + 1) * stride + ir;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    let bot_center = positions.len() as u32;
    positions.push([0.0, 0.0, 0.0]);
    joints.push(0);
    weights.push(1.0);
    offsets.push(joints.len() as u32);
    for ir in 0..seg_r as u32 {
        indices.extend_from_slice(&[bot_center, ir, ir + 1]);
    }
    let top_center = positions.len() as u32;
    positions.push([0.0, 2.1, 0.0]);
    joints.push(2);
    weights.push(1.0);
    offsets.push(joints.len() as u32);
    let top_row = (seg_h as u32) * stride;
    for ir in 0..seg_r as u32 {
        indices.extend_from_slice(&[top_center, top_row + ir + 1, top_row + ir]);
    }

    let normals = compute_vertex_normals(&positions, &indices);
    let mut prim = Primitive::new(TopologyKind::Triangles, positions.into());
    prim.indices = Some(indices);
    prim.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, normals));
    prim.influences = Some(InfluenceRows::new(offsets, joints, weights));
    prim.material = Some(alloy_id);

    let mut arm_mesh = LogicalMesh::new(vec![prim]);
    arm_mesh.name = Some("SkinnedArm".into());
    let arm_mesh_id = scene.add_mesh(arm_mesh);

    let mut beacon_mesh = LogicalMesh::new(vec![build_torus_ring(0.28, 0.045, 36, 12, beacon_id)]);
    beacon_mesh.name = Some("SensorRing".into());
    let beacon_mesh_id = scene.add_mesh(beacon_mesh);

    let mut root_n = Node::new();
    root_n.name = Some("ArmRoot".into());
    let root = scene.add_root_node(root_n);

    let mut j0_n = Node::new();
    j0_n.name = Some("BaseJoint".into());
    let j0 = scene.add_child_node(root, j0_n)?;

    let mut j1_n = Node::new();
    j1_n.name = Some("ShoulderJoint".into());
    j1_n.transform = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 0.80, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let j1 = scene.add_child_node(j0, j1_n)?;

    let mut j2_n = Node::new();
    j2_n.name = Some("WristJoint".into());
    j2_n.transform = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 0.72, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let j2 = scene.add_child_node(j1, j2_n)?;

    let mut beacon_node = Node::new();
    beacon_node.name = Some("TipBeacon".into());
    beacon_node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 0.56, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let beacon_nid = scene.add_child_node(j2, beacon_node)?;
    scene.add_mesh_instance(beacon_nid, beacon_mesh_id)?;

    let ibms = vec![
        Mat4::IDENTITY,
        Mat4::from_trs(Vec3::new(0.0, -0.80, 0.0), Quat::IDENTITY, Vec3::ONE),
        Mat4::from_trs(Vec3::new(0.0, -1.52, 0.0), Quat::IDENTITY, Vec3::ONE),
    ];
    let mut skin = Skin::new(vec![j0, j1, j2], ibms);
    skin.name = Some("ArmSkeleton".into());
    skin.skeleton = Some(j0);
    let skin_id = scene.add_skin(skin);

    let mut mesh_node = Node::new();
    mesh_node.name = Some("ArmMesh".into());
    let mesh_nid = scene.add_child_node(root, mesh_node)?;
    let inst = scene.add_mesh_instance(mesh_nid, arm_mesh_id)?;
    scene[inst].skin = Some(skin_id);

    let t = vec![0.0, 1.0, 2.0, 3.0, 4.0];
    let q1 = vec![
        quat_axis_angle(AXIS_Z, 0.0).to_array(),
        quat_axis_angle(AXIS_Z, 0.42).to_array(),
        quat_axis_angle(AXIS_Z, 0.0).to_array(),
        quat_axis_angle(AXIS_Z, -0.42).to_array(),
        quat_axis_angle(AXIS_Z, 0.0).to_array(),
    ];
    let q2 = vec![
        quat_axis_angle(AXIS_X, 0.0).to_array(),
        quat_axis_angle(AXIS_X, 0.35).to_array(),
        quat_axis_angle(AXIS_X, -0.35).to_array(),
        quat_axis_angle(AXIS_X, 0.28).to_array(),
        quat_axis_angle(AXIS_X, 0.0).to_array(),
    ];
    let mut clip = AnimationClip::new(
        4.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeRotation(j1),
                AnimationInterpolation::Linear,
                t.clone(),
                AnimationValues::Quat(q1),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeRotation(j2),
                AnimationInterpolation::Linear,
                t,
                AnimationValues::Quat(q2),
            ),
        ],
    );
    clip.name = Some("InspectSweep".into());
    scene.animations.push(clip);

    scene.validate()?;
    let options = ExportOptions::default()
        .with_mode(ExportMode::Lenient)
        .with_option(UsdExportOptions::new(UsdEncoding::Usdz));
    let (bytes, _) =
        Exporter::default().export_to_bytes_with("articulated-arm.usdz", &scene, &options)?;
    fs::write(out_dir.join("articulated-arm.usdz"), bytes)?;
    Ok(())
}
