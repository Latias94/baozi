#[path = "support/scale_fixture.rs"]
mod scale_fixture;

use baozi::Importer;
use scale_fixture::{BASE_FACES, SCALES, repeated_triangles};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scale = std::env::args()
        .nth(1)
        .ok_or("usage: import_scale_probe <idle|1|10|100|1000>")?;
    let importer = Importer::default();
    if scale == "idle" {
        std::hint::black_box(&importer);
        println!(
            "schema=baozi-scale-probe/v2\ncase_id=idle_default_registry\nscale=0\nscale_label=idle"
        );
        return Ok(());
    }
    let scale = scale.parse::<usize>()?;
    if !SCALES.contains(&scale) {
        return Err("unsupported scale".into());
    }
    let faces = BASE_FACES * scale;
    let bytes = repeated_triangles(faces)?;
    let report = importer.read_bytes("scale.obj", &bytes)?;
    let [mesh] = report.scene.meshes.as_slice() else {
        return Err("unexpected mesh count".into());
    };
    let [primitive] = mesh.primitives.as_slice() else {
        return Err("unexpected primitive count".into());
    };
    if primitive.positions.len() != 3 || primitive.corner_count() != faces * 3 {
        return Err("unexpected output geometry".into());
    }
    println!(
        "schema=baozi-scale-probe/v2\ncase_id=obj_repeated_triangle_faces\nscale={scale}\nscale_label={scale}x"
    );
    println!(
        "logical_units={faces}\ninput_bytes={}\nscene_meshes=1\nscene_indices={}",
        bytes.len(),
        primitive.corner_count()
    );
    Ok(())
}
