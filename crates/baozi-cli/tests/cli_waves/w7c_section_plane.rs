use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use baozi::{
    CancellationToken,
    image_codec::decode_image_rgba8,
    scene::{Image, ImageData},
};
use serde_json::Value;

const HOUSING: &str = r#"bzi 1
stock = box(120mm, 80mm, 100mm)
bore = cylinder(24mm, 65mm, 48) | translate(0, 35mm, 0)
housing = stock | difference(bore)
root { source: housing, name: "Blind bore housing" }
"#;

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[track_caller]
fn json(dir: &Path, args: &[&str]) -> Value {
    let output = run(dir, args);
    assert!(
        output.status.success(),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn build_and_render_show_a_hatched_blind_bore_with_ortho_quad_and_vlm_hud() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("housing.bzi"), HOUSING).unwrap();
    for (command, output_flag, output, key) in [
        ("build", "--render", "build.png", "renders"),
        ("render", "--out", "render.png", "outputs"),
    ] {
        let report = json(
            dir,
            &[
                command,
                "housing.bzi",
                output_flag,
                output,
                "--section-plane",
                "x=0",
                "--layout",
                "ortho-quad",
                "--vlm-hud",
                "--size",
                "360",
                "--json",
            ],
        );
        let render = &report[key][0];
        assert_eq!(render["layout"], "ortho-quad");
        assert_eq!(render["panels"].as_array().unwrap().len(), 4);
        assert!(
            render["coverage"]["section_cap_pixels"].as_u64().unwrap() > 1000,
            "{render}"
        );

        let image = Image::new(ImageData::Encoded {
            bytes: fs::read(dir.join(output)).unwrap().into(),
            media_type: Some("image/png".into()),
            uri: None,
        });
        let image =
            decode_image_rgba8(&image, Default::default(), &CancellationToken::new()).unwrap();
        let pixels = image.bytes.as_chunks::<4>().0.iter();
        assert!(
            pixels
                .clone()
                .filter(|&&pixel| pixel == [243, 213, 158, 255])
                .count()
                > 500
        );
        assert!(
            pixels
                .filter(|&&pixel| pixel == [117, 102, 76, 255])
                .count()
                > 100
        );
    }
}

#[test]
fn section_plane_accepts_signed_axes_units_and_rejects_invalid_specs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("housing.bzi"), HOUSING).unwrap();
    for spec in [
        "x=0", "y=20mm", "z=0.05", "-x=10mm", "+z=-5mm", "y=2cm", "y=0.02m",
    ] {
        json(
            dir,
            &[
                "render",
                "housing.bzi",
                "out.png",
                "--section-plane",
                spec,
                "--size",
                "64",
                "--json",
            ],
        );
    }
    for spec in ["q=0", "x=NaN", "y=2in", "--x=0", "x="] {
        let output = run(
            dir,
            &["render", "housing.bzi", "out.png", "--section-plane", spec],
        );
        assert!(!output.status.success(), "accepted {spec}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("finite offset"));
    }
    for args in [
        &[
            "build",
            "housing.bzi",
            "--out",
            "model.glb",
            "--section-plane",
            "x=0",
        ][..],
        &[
            "render",
            "housing.bzi",
            "out.png",
            "--section-plane",
            "x=0",
            "--clip-plane",
            "x=0",
        ][..],
    ] {
        assert!(!run(dir, args).status.success(), "{args:?}");
    }
}
