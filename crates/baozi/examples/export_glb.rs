use baozi::{export_bytes, load_bytes};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let scene = load_bytes("triangle.obj", source)?.scene;
    let (bytes, report) = export_bytes("triangle.glb", &scene)?;
    println!("Exported {} bytes as {}", bytes.len(), report.format.name);
    for diagnostic in report.diagnostics {
        eprintln!("{diagnostic}");
    }
    Ok(())
}
