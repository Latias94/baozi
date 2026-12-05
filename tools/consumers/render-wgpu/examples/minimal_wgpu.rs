#![forbid(unsafe_code)]
#![deny(missing_docs)]

//! Renders a small Baozi mesh to a PNG without a window or display surface.

use std::{error::Error, path::PathBuf, sync::mpsc, time::Duration};

use baozi::eval::pack::{PackedIndices, pack_primitive};
use baozi::postprocess::NormalizeScene;
use baozi::{Importer, Pipeline, SceneSpace};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(baozi::eval::VertexLayout)]
#[baozi(crate = baozi::eval)]
struct Vertex {
    #[baozi(position)]
    position: [f32; 3],
}

const TRIANGLE: &[u8] = b"v 0 0 0\nv 2 0 0\nv 1 2 0\nf 1 2 3\n";
const SIZE: u32 = 256;
const ROW_BYTES: u32 = SIZE * 4;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const SHADER: &str = r"
    @vertex fn vs(@location(0) position: vec3f) -> @builtin(position) vec4f {
        return vec4f(1.6 * position.xy, 0.0, 1.0);
    }
    @fragment fn fs() -> @location(0) vec4f {
        return vec4f(0.06, 0.55, 0.85, 1.0);
    }
";

fn main() -> Result<(), Box<dyn Error>> {
    let output = if let Some(path) = std::env::var_os("BAOZI_WGPU_OUTPUT") {
        PathBuf::from(path)
    } else {
        let target_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../target");
        std::fs::create_dir_all(&target_dir)?;
        target_dir.join("minimal_wgpu.png")
    };
    let mut scene = Importer::default()
        .read_bytes("triangle.obj", TRIANGLE)?
        .scene;
    Pipeline::for_gpu(SceneSpace::WGPU)
        .with_normalization(NormalizeScene::unit_box())
        .run(&mut scene)?;
    let worlds = scene.compute_world_transforms();
    let placement = scene
        .placements(&worlds)
        .next()
        .ok_or("triangle has no placement")?;
    let mut primitive = scene[placement.mesh].primitives[0].clone();
    primitive.positions = (0..primitive.positions.len())
        .map(|i| {
            placement
                .transform
                .transform_point3(primitive.positions.get_f32(i).into())
                .to_array()
        })
        .collect::<Vec<_>>()
        .into();
    let mesh = pack_primitive(&primitive, &Vertex::vertex_layout())?;
    let index_format = match mesh.indices {
        PackedIndices::U16(_) => wgpu::IndexFormat::Uint16,
        PackedIndices::U32(_) => wgpu::IndexFormat::Uint32,
        _ => return Err("unsupported packed index format".into()),
    };

    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        force_fallback_adapter: std::env::var("BAOZI_GPU_FALLBACK").as_deref() == Ok("1"),
        ..Default::default()
    }))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let upload = |contents, usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let vertices = upload(&mesh.vertices, wgpu::BufferUsages::VERTEX);
    let index_bytes = mesh.indices.to_le_bytes()?;
    let indices = upload(&index_bytes, wgpu::BufferUsages::INDEX);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: Vertex::VERTEX_STRIDE as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    offset: Vertex::VERTEX_OFFSETS[0] as u64,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                }],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(FORMAT.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let size = wgpu::Extent3d {
        width: SIZE,
        height: SIZE,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = target.create_view(&Default::default());
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(ROW_BYTES) * u64::from(SIZE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut commands = device.create_command_encoder(&Default::default());
    {
        let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), index_format);
        pass.draw_indexed(0..u32::try_from(mesh.indices.len())?, 0, 0..1);
    }
    commands.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROW_BYTES),
                rows_per_image: Some(SIZE),
            },
        },
        size,
    );
    let submission = queue.submit([commands.finish()]);
    let (ready, done) = mpsc::sync_channel(1);
    let bytes = readback.slice(..);
    bytes.map_async(wgpu::MapMode::Read, move |result| {
        let _ = ready.send(result);
    });
    device.poll(wgpu::PollType::Wait {
        submission_index: submission,
        timeout: Some(Duration::from_secs(10)),
    })?;
    done.recv_timeout(Duration::from_secs(10))??;
    let pixels = bytes.get_mapped_range()?;
    let center = ((SIZE / 2) * ROW_BYTES + (SIZE / 2) * 4) as usize;
    let above = (16 * ROW_BYTES + (SIZE / 2) * 4) as usize;
    if pixels[center + 2] < 200 || pixels[above..above + 4] != [0, 0, 0, 255] {
        return Err("readback did not contain the expected triangle and background".into());
    }
    image::save_buffer_with_format(
        &output,
        &pixels,
        SIZE,
        SIZE,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )?;
    drop(pixels);
    readback.unmap();
    println!(
        "Rendered {} with {}",
        output.display(),
        adapter.get_info().name
    );
    Ok(())
}
