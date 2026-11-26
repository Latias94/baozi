fn main() -> Result<(), baozi::ImportError> {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let report = baozi::load_bytes("triangle.obj", bytes)?;
    println!("{} meshes", report.scene.meshes.len());
    Ok(())
}
