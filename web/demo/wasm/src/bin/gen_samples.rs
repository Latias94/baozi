#![forbid(unsafe_code)]
//! Deterministic MIT/Apache-2.0 showcase sample generator for the Baozi web demo.

use std::f32::consts::{PI, TAU};
use std::fs;
use std::path::Path;

use baozi::export::formats::PlyEncoding;
use baozi::export::{ExportOptions, Exporter};
use baozi::scene::{
    AttributeDomain, ColorChannel, ColorInterpretation, LogicalMesh, Mat4, Material, Node,
    PbrMetallicRoughness, Primitive, Quat, Scene, SceneSpace, TopologyKind, TypedAttribute, Vec3,
};
use baozi_web_demo::engine::zip_writer::write_stored_zip;

use self::deformation::{write_articulated_arm_usdz, write_baozi_steamer_glb};

#[path = "gen_samples/deformation.rs"]
mod deformation;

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
