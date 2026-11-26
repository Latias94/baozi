#[cfg(not(target_family = "wasm"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use baozi::{Importer, Pipeline, postprocess::ConvertSpace};

    let path = std::env::args_os().nth(1).ok_or("usage: load_file PATH")?;
    let report = Importer::default()
        .with_postprocess(Pipeline::realtime_quality().with(ConvertSpace::wgpu()))
        .read_file(path)?;
    println!("{} meshes", report.scene.meshes.len());
    Ok(())
}

#[cfg(target_family = "wasm")]
fn main() {}
