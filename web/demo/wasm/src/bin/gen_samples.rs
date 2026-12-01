#![forbid(unsafe_code)]
//! Deterministic MIT/Apache-2.0 showcase sample generator for the Baozi web demo.

use std::f32::consts::{PI, TAU};
use std::fs;
use std::path::Path;

use baozi::export::formats::{GltfCompression, PlyEncoding, UsdEncoding, UsdOptions};
use baozi::export::{ExportMode, ExportOptions, Exporter};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform, ColorChannel, ColorInterpretation, Image, ImageData,
    InfluenceRows, LogicalMesh, Mat4, Material, MetadataValue, MorphDelta, MorphTargetDeltas,
    MorphTargetInfo, Node, PbrMetallicRoughness, Primitive, Quat, Scene, SceneSpace, SharedBytes,
    Skin, TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
    TypedAttribute, Vec3,
};
use baozi_web_demo::engine::zip_writer::write_stored_zip;

const AXIS_X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const AXIS_Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const AXIS_Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

fn quat_axis_angle(axis: Vec3, radians: f32) -> Quat {
    let half = radians * 0.5;
    let s = half.sin();
    let c = half.cos();
    let a = axis.normalize_or_zero();
    Quat::from_xyzw(a.x * s, a.y * s, a.z * s, c)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out_dir = manifest_dir.join("../app/public/samples");
    fs::create_dir_all(&out_dir)?;

    write_baozi_steamer_glb(&out_dir)?;
    write_articulated_arm_usdz(&out_dir)?;
    write_precision_gear_3mf(&out_dir)?;
    write_textured_crystal_zip(&out_dir)?;
    write_torus_spectrum_ply(&out_dir)?;
    write_animated_prism_dae(&out_dir)?;
    write_diagnostic_stress_obj(&out_dir)?;

    println!(
        "Generated 7 curated Baozi showcase samples in {}",
        out_dir.display()
    );
    Ok(())
}

fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("valid png header");
    writer.write_image_data(rgba).expect("valid png pixels");
    drop(writer);
    out
}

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

fn make_crystal_texture() -> Vec<u8> {
    let size = 256u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / size as f32;
            let v = y as f32 / size as f32;
            let stripe = ((u * 10.0 + v * 4.0).sin() * 0.5 + 0.5) * 0.18;
            let grad = 0.35 + v * 0.55;
            let r = ((0.12 + stripe * 0.4) * grad * 255.0).clamp(0.0, 255.0) as u8;
            let g = ((0.76 + stripe * 0.3) * grad * 255.0).clamp(0.0, 255.0) as u8;
            let b = ((0.84 + stripe * 0.2) * grad * 255.0).clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    encode_png_rgba(size, size, &rgba)
}

fn make_slate_texture() -> Vec<u8> {
    let size = 128u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let brush = (((x * 13 + y * 3) % 23) as f32 / 23.0) * 0.10;
            let base = 0.22 + brush;
            let r = (base * 220.0) as u8;
            let g = (base * 230.0) as u8;
            let b = (base * 248.0) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    encode_png_rgba(size, size, &rgba)
}

fn compute_vertex_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut acc = vec![[0.0f32; 3]; positions.len()];
    for tri in indices.chunks_exact(3) {
        let p0 = positions[tri[0] as usize];
        let p1 = positions[tri[1] as usize];
        let p2 = positions[tri[2] as usize];
        let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        for &idx in tri {
            let a = &mut acc[idx as usize];
            a[0] += n[0];
            a[1] += n[1];
            a[2] += n[2];
        }
    }
    for n in &mut acc {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-8 {
            n[0] /= len;
            n[1] /= len;
            n[2] /= len;
        } else {
            *n = [0.0, 1.0, 0.0];
        }
    }
    acc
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

fn write_baozi_steamer_glb(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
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

fn write_articulated_arm_usdz(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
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
        .with_option(UsdOptions::new(UsdEncoding::Usdz));
    let (bytes, _) =
        Exporter::default().export_to_bytes_with("articulated-arm.usdz", &scene, &options)?;
    fs::write(out_dir.join("articulated-arm.usdz"), bytes)?;
    Ok(())
}

fn write_precision_gear_3mf(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let teeth = 16usize;
    let steps_per_tooth = 8usize;
    let n = teeth * steps_per_tooth;
    let r_bore = 0.28f32;
    let r_root = 0.72f32;
    let r_tip = 0.94f32;
    let half_h = 0.16f32;

    let mut outer_pts = Vec::with_capacity(n);
    let mut inner_pts = Vec::with_capacity(n);
    for i in 0..n {
        let th = (i as f32 / n as f32) * TAU;
        let phase = (i % steps_per_tooth) as f32 / steps_per_tooth as f32;
        let r = if phase < 0.25 {
            r_root
        } else if phase < 0.375 {
            r_root + (r_tip - r_root) * ((phase - 0.25) / 0.125)
        } else if phase < 0.625 {
            r_tip
        } else if phase < 0.75 {
            r_tip - (r_tip - r_root) * ((phase - 0.625) / 0.125)
        } else {
            r_root
        };
        outer_pts.push([r * th.cos(), r * th.sin()]);
        inner_pts.push([r_bore * th.cos(), r_bore * th.sin()]);
    }

    let mut positions = Vec::with_capacity(n * 4);
    for &[x, z] in &outer_pts {
        positions.push([x, -half_h, z]);
    }
    for &[x, z] in &outer_pts {
        positions.push([x, half_h, z]);
    }
    for &[x, z] in &inner_pts {
        positions.push([x, -half_h, z]);
    }
    for &[x, z] in &inner_pts {
        positions.push([x, half_h, z]);
    }

    let n_u = n as u32;
    let mut indices = Vec::with_capacity(n * 8 * 3);
    for i in 0..n_u {
        let j = (i + 1) % n_u;
        let ob0 = i;
        let ob1 = j;
        let ot0 = n_u + i;
        let ot1 = n_u + j;
        let ib0 = 2 * n_u + i;
        let ib1 = 2 * n_u + j;
        let it0 = 3 * n_u + i;
        let it1 = 3 * n_u + j;

        indices.extend_from_slice(&[ob0, ot0, ob1, ob1, ot0, ot1]);
        indices.extend_from_slice(&[ib0, ib1, it0, ib1, it1, it0]);
        indices.extend_from_slice(&[ot0, it0, ot1, ot1, it0, it1]);
        indices.extend_from_slice(&[ob0, ob1, ib0, ob1, ib1, ib0]);
    }

    let mut scene = Scene::new();
    scene.name = Some("Precision 16T Spur Gear".into());
    scene.space = SceneSpace::GLTF;
    let mut steel = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.74, 0.78, 0.84, 1.0],
        metallic: 0.85,
        roughness: 0.30,
    });
    steel.name = Some("MachinedSteel".into());
    let mat_id = scene.add_material(steel);

    let mut prim = Primitive::new(TopologyKind::Triangles, positions.into());
    prim.indices = Some(indices);
    prim.material = Some(mat_id);
    let mut mesh = LogicalMesh::new(vec![prim]);
    mesh.name = Some("SpurGear16T".into());
    let mesh_id = scene.add_mesh(mesh);

    let mut root_n = Node::new();
    root_n.name = Some("GearAssembly".into());
    let root = scene.add_root_node(root_n);
    scene.add_mesh_instance(root, mesh_id)?;
    scene.validate()?;

    let q = baozi::eval::quality::analyze_scene_quality(&scene)?;
    assert!(
        q.is_watertight,
        "precision gear must be strictly watertight"
    );
    assert!(
        q.signed_volume > 0.0,
        "precision gear volume must be positive"
    );

    let (bytes, _) = Exporter::default().export_to_bytes("precision-gear.3mf", &scene)?;
    fs::write(out_dir.join("precision-gear.3mf"), bytes)?;
    Ok(())
}

fn write_textured_crystal_zip(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let crystal_png = make_crystal_texture();
    let slate_png = make_slate_texture();

    let mtl = "\
newmtl EmeraldQuartz
Kd 0.35 0.92 0.88
Ks 0.90 0.96 0.98
Ns 96.0
map_Kd textures/crystal_albedo.png

newmtl BrushedSlate
Kd 0.32 0.35 0.40
Ks 0.40 0.44 0.50
Ns 48.0
map_Kd textures/slate_grain.png
";

    let mut obj = String::from("# Baozi Multi-File ZIP Sample\nmtllib crystal.mtl\n");
    let mut v_count = 0usize;
    let mut vt_count = 0usize;

    let spires = [
        (0.0f32, 0.0f32, 0.34f32, 1.38f32, 0.0f32, 0.0f32),
        (0.36, 0.14, 0.22, 0.94, 0.24, -0.18),
        (-0.30, 0.18, 0.20, 0.86, -0.22, -0.16),
    ];
    obj.push_str("o QuartzCluster\nusemtl EmeraldQuartz\n");
    for (cx, cz, rad, h, tilt_x, tilt_z) in spires {
        let base_v = v_count + 1;
        let base_vt = vt_count + 1;
        let sides = 6usize;
        let shoulder = h * 0.72;
        let rot = Mat4::from_trs(
            Vec3::new(cx, 0.14, cz),
            quat_axis_angle(AXIS_X, tilt_x) * quat_axis_angle(AXIS_Z, tilt_z),
            Vec3::ONE,
        );
        let push_v = |obj: &mut String, p: [f32; 3]| {
            let wp = rot.transform_point3(Vec3::new(p[0], p[1], p[2]));
            obj.push_str(&format!("v {:.5} {:.5} {:.5}\n", wp.x, wp.y, wp.z));
        };
        for i in 0..sides {
            let th = (i as f32 / sides as f32) * TAU;
            push_v(&mut obj, [rad * th.cos(), 0.0, rad * th.sin()]);
            obj.push_str(&format!("vt {:.4} 0.0000\n", i as f32 / sides as f32));
        }
        for i in 0..sides {
            let th = (i as f32 / sides as f32) * TAU;
            push_v(
                &mut obj,
                [rad * 0.88 * th.cos(), shoulder, rad * 0.88 * th.sin()],
            );
            obj.push_str(&format!("vt {:.4} 0.7200\n", i as f32 / sides as f32));
        }
        push_v(&mut obj, [0.0, h, 0.0]);
        obj.push_str("vt 0.5000 1.0000\n");
        let tip_v = base_v + 2 * sides;
        let tip_vt = base_vt + 2 * sides;
        for i in 0..sides {
            let j = (i + 1) % sides;
            let b0 = base_v + i;
            let b1 = base_v + j;
            let s0 = base_v + sides + i;
            let s1 = base_v + sides + j;
            let tb0 = base_vt + i;
            let tb1 = base_vt + j;
            let ts0 = base_vt + sides + i;
            let ts1 = base_vt + sides + j;
            obj.push_str(&format!("f {b0}/{tb0} {b1}/{tb1} {s1}/{ts1} {s0}/{ts0}\n"));
            obj.push_str(&format!("f {s0}/{ts0} {s1}/{ts1} {tip_v}/{tip_vt}\n"));
        }
        v_count += 2 * sides + 1;
        vt_count += 2 * sides + 1;
    }

    obj.push_str("o SlatePlinth\nusemtl BrushedSlate\n");
    let base_v = v_count + 1;
    let base_vt = vt_count + 1;
    let sides = 8usize;
    for &y in &[0.0f32, 0.18f32] {
        for i in 0..sides {
            let th = (i as f32 / sides as f32) * TAU + PI / 8.0;
            obj.push_str(&format!(
                "v {:.5} {:.5} {:.5}\n",
                0.78 * th.cos(),
                y,
                0.78 * th.sin()
            ));
            obj.push_str(&format!(
                "vt {:.4} {:.4}\n",
                0.5 + 0.45 * th.cos(),
                0.5 + 0.45 * th.sin()
            ));
        }
    }
    for i in 0..sides {
        let j = (i + 1) % sides;
        let b0 = base_v + i;
        let b1 = base_v + j;
        let t0 = base_v + sides + i;
        let t1 = base_v + sides + j;
        let tb0 = base_vt + i;
        let tb1 = base_vt + j;
        let tt0 = base_vt + sides + i;
        let tt1 = base_vt + sides + j;
        obj.push_str(&format!("f {b0}/{tb0} {b1}/{tb1} {t1}/{tt1} {t0}/{tt0}\n"));
    }
    obj.push_str("f");
    for i in (0..sides).rev() {
        obj.push_str(&format!(" {}/{}", base_v + sides + i, base_vt + sides + i));
    }
    obj.push('\n');

    let zip = write_stored_zip(&[
        ("crystal.obj", obj.as_bytes()),
        ("crystal.mtl", mtl.as_bytes()),
        ("textures/crystal_albedo.png", &crystal_png),
        ("textures/slate_grain.png", &slate_png),
    ]);
    fs::write(out_dir.join("textured-crystal.zip"), zip)?;
    Ok(())
}

fn write_torus_spectrum_ply(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let seg_u = 128usize;
    let seg_v = 16usize;
    let tube_r = 0.20f32;

    let knot_pos = |t: f32| -> Vec3 {
        let x = (t.sin() + 2.0 * (2.0 * t).sin()) * 0.34;
        let y = (t.cos() - 2.0 * (2.0 * t).cos()) * 0.34;
        let z = -(3.0 * t).sin() * 0.34;
        Vec3::new(x, y, z)
    };

    let mut positions = Vec::with_capacity(seg_u * seg_v);
    let mut colors = Vec::with_capacity(seg_u * seg_v);
    let mut indices = Vec::with_capacity(seg_u * seg_v * 6);

    for iu in 0..seg_u {
        let u = iu as f32 / seg_u as f32;
        let t = u * TAU;
        let p = knot_pos(t);
        let tangent = (knot_pos(t + 1e-3) - knot_pos(t - 1e-3)).normalize_or_zero();
        let ref_up = if tangent.y.abs() < 0.9 {
            AXIS_Y
        } else {
            AXIS_X
        };
        let normal = tangent.cross(ref_up).normalize_or_zero();
        let binormal = tangent.cross(normal).normalize_or_zero();

        let c = hsv(u, 0.72, 0.94);

        for iv in 0..seg_v {
            let ph = (iv as f32 / seg_v as f32) * TAU;
            let offset = normal * (tube_r * ph.cos()) + binormal * (tube_r * ph.sin());
            let pt = p + offset;
            positions.push([pt.x, pt.y, pt.z]);
            colors.push([c[0], c[1], c[2], 1.0]);
        }
    }

    for iu in 0..seg_u {
        let next_u = (iu + 1) % seg_u;
        for iv in 0..seg_v {
            let next_v = (iv + 1) % seg_v;
            let a = (iu * seg_v + iv) as u32;
            let b = (next_u * seg_v + iv) as u32;
            let c = (iu * seg_v + next_v) as u32;
            let d = (next_u * seg_v + next_v) as u32;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }

    let normals = compute_vertex_normals(&positions, &indices);
    let mut prim = Primitive::new(TopologyKind::Triangles, positions.into());
    prim.indices = Some(indices);
    prim.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, normals));
    prim.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        colors,
    ));

    let mut scene = Scene::new();
    scene.name = Some("Trefoil Spectrum PLY".into());
    scene.space = SceneSpace::GLTF;
    let mesh_id = scene.add_mesh(LogicalMesh::new(vec![prim]));
    let root = scene.add_root_node(Node::new());
    scene.add_mesh_instance(root, mesh_id)?;
    scene.validate()?;

    let options = ExportOptions::default().with_option(PlyEncoding::BinaryLittleEndian);
    let (bytes, _) =
        Exporter::default().export_to_bytes_with("torus-spectrum.ply", &scene, &options)?;
    fs::write(out_dir.join("torus-spectrum.ply"), bytes)?;
    Ok(())
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let i = (h * 6.0).floor() as i32;
    let f = h * 6.0 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn write_animated_prism_dae(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let dae = r##"<?xml version="1.0" encoding="utf-8"?>
<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
  <asset>
    <contributor><author>Baozi Web Demo</author></contributor>
    <unit name="meter" meter="1.0"/>
    <up_axis>Y_UP</up_axis>
  </asset>
  <library_effects>
    <effect id="prism-fx">
      <profile_COMMON>
        <technique sid="common">
          <phong>
            <diffuse><color>0.22 0.62 0.96 1.0</color></diffuse>
            <specular><color>0.85 0.92 1.0 1.0</color></specular>
            <shininess><float>72.0</float></shininess>
          </phong>
        </technique>
      </profile_COMMON>
    </effect>
    <effect id="base-fx">
      <profile_COMMON>
        <technique sid="common">
          <lambert>
            <diffuse><color>0.24 0.26 0.30 1.0</color></diffuse>
          </lambert>
        </technique>
      </profile_COMMON>
    </effect>
  </library_effects>
  <library_materials>
    <material id="prism-mat" name="CobaltPrism"><instance_effect url="#prism-fx"/></material>
    <material id="base-mat" name="PedestalMat"><instance_effect url="#base-fx"/></material>
  </library_materials>
  <library_geometries>
    <geometry id="prism-geo" name="DiamondPrism">
      <mesh>
        <source id="prism-pos">
          <float_array id="prism-pos-arr" count="18">
            0 0.85 0
            0.55 0 0
            0 0 0.55
            -0.55 0 0
            0 0 -0.55
            0 -0.85 0
          </float_array>
          <technique_common>
            <accessor source="#prism-pos-arr" count="6" stride="3">
              <param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/>
            </accessor>
          </technique_common>
        </source>
        <vertices id="prism-verts"><input semantic="POSITION" source="#prism-pos"/></vertices>
        <triangles material="prism-sym" count="8">
          <input semantic="VERTEX" source="#prism-verts" offset="0"/>
          <p>0 2 1  0 3 2  0 4 3  0 1 4  5 1 2  5 2 3  5 3 4  5 4 1</p>
        </triangles>
      </mesh>
    </geometry>
    <geometry id="base-geo" name="Pedestal">
      <mesh>
        <source id="base-pos">
          <float_array id="base-pos-arr" count="24">
            -0.75 -1.15 -0.75  0.75 -1.15 -0.75  0.75 -1.15 0.75  -0.75 -1.15 0.75
            -0.65 -0.95 -0.65  0.65 -0.95 -0.65  0.65 -0.95 0.65  -0.65 -0.95 0.65
          </float_array>
          <technique_common>
            <accessor source="#base-pos-arr" count="8" stride="3">
              <param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/>
            </accessor>
          </technique_common>
        </source>
        <vertices id="base-verts"><input semantic="POSITION" source="#base-pos"/></vertices>
        <triangles material="base-sym" count="12">
          <input semantic="VERTEX" source="#base-verts" offset="0"/>
          <p>4 7 6 4 6 5  0 1 2 0 2 3  0 4 5 0 5 1  1 5 6 1 6 2  2 6 7 2 7 3  3 7 4 3 4 0</p>
        </triangles>
      </mesh>
    </geometry>
  </library_geometries>
  <library_animations>
    <animation id="prism-spin">
      <source id="spin-time">
        <float_array id="spin-time-arr" count="5">0 1 2 3 4</float_array>
        <technique_common><accessor source="#spin-time-arr" count="5" stride="1"><param name="TIME" type="float"/></accessor></technique_common>
      </source>
      <source id="spin-angle">
        <float_array id="spin-angle-arr" count="5">0 90 180 270 360</float_array>
        <technique_common><accessor source="#spin-angle-arr" count="5" stride="1"><param name="ANGLE" type="float"/></accessor></technique_common>
      </source>
      <source id="spin-interp">
        <Name_array id="spin-interp-arr" count="5">LINEAR LINEAR LINEAR LINEAR LINEAR</Name_array>
        <technique_common><accessor source="#spin-interp-arr" count="5" stride="1"><param name="INTERPOLATION" type="Name"/></accessor></technique_common>
      </source>
      <sampler id="spin-sampler">
        <input semantic="INPUT" source="#spin-time"/>
        <input semantic="OUTPUT" source="#spin-angle"/>
        <input semantic="INTERPOLATION" source="#spin-interp"/>
      </sampler>
      <channel source="#spin-sampler" target="PrismNode/rotY.ANGLE"/>
    </animation>
  </library_animations>
  <library_visual_scenes>
    <visual_scene id="Scene" name="AnimatedPrism">
      <node id="PedestalNode" name="Pedestal">
        <instance_geometry url="#base-geo">
          <bind_material><technique_common><instance_material symbol="base-sym" target="#base-mat"/></technique_common></bind_material>
        </instance_geometry>
      </node>
      <node id="PrismNode" name="FloatingPrism">
        <rotate sid="rotY">0 1 0 0</rotate>
        <instance_geometry url="#prism-geo">
          <bind_material><technique_common><instance_material symbol="prism-sym" target="#prism-mat"/></technique_common></bind_material>
        </instance_geometry>
      </node>
    </visual_scene>
  </library_visual_scenes>
  <scene><instance_visual_scene url="#Scene"/></scene>
</COLLADA>
"##;
    fs::write(out_dir.join("animated-prism.dae"), dae.as_bytes())?;
    Ok(())
}

fn write_diagnostic_stress_obj(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut obj = String::from(
        "# Baozi Strict-vs-Lenient Diagnostic Specimen\n\
         mtllib missing_showcase.mtl\n\
         o OpenCanopyShell\n\
         usemtl MissingAlloy\n",
    );
    let nx = 10usize;
    let nz = 10usize;
    for iz in 0..=nz {
        for ix in 0..=nx {
            let x = (ix as f32 / nx as f32) * 2.0 - 1.0;
            let z = (iz as f32 / nz as f32) * 2.0 - 1.0;
            let y = 0.35 * (x * x - z * z) + 0.55;
            obj.push_str(&format!("v {x:.5} {y:.5} {z:.5}\n"));
        }
    }
    let stride = nx + 1;
    for iz in 0..nz {
        for ix in 0..nx {
            let a = iz * stride + ix + 1;
            let b = a + 1;
            let c = (iz + 1) * stride + ix + 1;
            let d = c + 1;
            obj.push_str(&format!("f {a} {c} {b}\n"));
            obj.push_str(&format!("f {b} {c} {d}\n"));
        }
    }
    obj.push_str("f 1 12 2\n");
    obj.push_str("f 1 1 2\n");

    fs::write(out_dir.join("diagnostic-stress.obj"), obj.as_bytes())?;
    Ok(())
}
