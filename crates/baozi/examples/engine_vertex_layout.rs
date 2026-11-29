use std::error::Error;

use baozi::eval::pack::{PackedMesh, pack_primitive};
use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{AttributeDomain, Primitive, TangentAttribute, TypedAttribute};
use baozi::{Importer, Pipeline, Scene, SceneSpace};

mod engine {
    pub use baozi::eval::{VertexLayout, pack};
}

#[repr(C)]
#[derive(engine::VertexLayout)]
#[baozi(crate = crate::engine)]
struct GpuVertex {
    #[baozi(position)]
    position: [f32; 3],
    #[baozi(normal)]
    normal: [f32; 3],
    #[baozi(tangent)]
    tangent: [f32; 4],
    #[baozi(uv(0))]
    uv: [f32; 2],
}

const TRIANGLE: &[u8] = b"o Triangle\n\
    v 0 0 0\nv 1 0 0\nv 0 1 0\n\
    vt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n";

fn sampled_mesh(scene: &Scene) -> Result<PackedMesh, Box<dyn Error>> {
    let (id, instance) = scene.mesh_instances_iter().next().ok_or("missing draw")?;
    let source = &scene[instance.mesh].primitives[0];
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    if let Some((id, _)) = scene.animations_iter().next() {
        evaluator.evaluate_clip(scene, id, 0.5, &mut pose)?;
    } else {
        evaluator.evaluate_rest(scene, &mut pose)?;
    }
    let mut draw = EvaluatedPrimitive::default();
    evaluator.deform_primitive_at(scene, &pose, id, 0, 0, &mut draw)?;

    let mut baked = Primitive::new(source.topology, draw.positions.into());
    baked.indices.clone_from(&source.indices);
    baked.texcoords.clone_from(&source.texcoords);
    let normals = draw.normals.ok_or("geometry has no vertex normals")?;
    baked.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, normals));
    let tangents = draw
        .tangents
        .ok_or("geometry has no signed vertex tangents")?;
    let basis = source
        .tangents
        .as_ref()
        .ok_or("missing tangent basis")?
        .basis;
    baked.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        tangents,
        basis,
    ));
    // SceneSpace::WGPU uses CCW fronts. This example draws an indexed triangle list.
    if draw.reflected_placement
        && let Some(indices) = &mut baked.indices
    {
        for triangle in indices.as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
    }
    Ok(pack_primitive(&baked, &GpuVertex::vertex_layout())?)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut scene = Importer::default()
        .read_bytes("triangle.obj", TRIANGLE)?
        .scene;
    Pipeline::realtime_quality()
        .with_target_space(SceneSpace::WGPU)
        .run(&mut scene)?;
    let packed = sampled_mesh(&scene)?;
    assert_eq!(packed.stride, GpuVertex::VERTEX_STRIDE);
    assert_eq!(GpuVertex::VERTEX_OFFSETS, [0, 12, 24, 40]);
    assert_eq!(packed.vertex_count, 3);
    let indices = packed.indices.to_le_bytes()?;
    println!(
        "{} vertex bytes and {} index bytes",
        packed.vertices.len(),
        indices.len()
    );
    Ok(())
}
