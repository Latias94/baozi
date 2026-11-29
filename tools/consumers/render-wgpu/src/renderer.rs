use std::{path::Path, str::FromStr, sync::mpsc, time::Duration};

use baozi::Scene;
use baozi::eval::pack::PackedIndices;
use baozi::scene::{ColorInterpretation, FrontFaceWinding, Material, MeshInstanceId, TopologyKind};
use baozi_asset_consumer::{EvaluatedScene, evaluate, load_for_render};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use glam::Vec3;
use half::f16;
use serde_json::{Value, json};
use wgpu::util::DeviceExt;

use crate::images::{Images, extent};
use crate::material::{NORMAL, SLOTS, Surface, UvChannel, color_channel, vertex_color};
use crate::spatial::{CameraFrame, CameraInput, FrameUniform};
use crate::{Error, Result};

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DRAW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const GPU_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Metal,
    Vulkan,
    Dx12,
}

impl Backend {
    pub fn native() -> &'static [Self] {
        if cfg!(target_os = "macos") {
            &[Self::Metal]
        } else if cfg!(target_os = "windows") {
            &[Self::Dx12, Self::Vulkan]
        } else {
            &[Self::Vulkan]
        }
    }

    fn mask(self) -> wgpu::Backends {
        match self {
            Self::Metal => wgpu::Backends::METAL,
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Dx12 => wgpu::Backends::DX12,
        }
    }

    fn instance(self) -> wgpu::Instance {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = self.mask();
        wgpu::Instance::new(descriptor)
    }
}

impl FromStr for Backend {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "metal" => Ok(Self::Metal),
            "vulkan" => Ok(Self::Vulkan),
            "dx12" => Ok(Self::Dx12),
            _ => Err(Error::Scene(format!(
                "unknown backend {value}; expected metal, vulkan or dx12"
            ))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AdapterSelector {
    pub name: String,
    pub vendor: u32,
    pub device: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderSettings {
    pub width: u32,
    pub height: u32,
    pub camera: CameraInput,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            width: 256,
            height: 256,
            camera: CameraInput::Fit,
        }
    }
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    info: wgpu::AdapterInfo,
    frame_layout: wgpu::BindGroupLayout,
    surface_layout: wgpu::BindGroupLayout,
    pipelines: Vec<wgpu::RenderPipeline>,
}

#[derive(Debug)]
pub struct IndexedDraw {
    pub instance: MeshInstanceId,
    pub primitive: usize,
    pub index_count: u32,
    pub visible_pixels: usize,
}

#[derive(Debug)]
pub struct RenderedFrame {
    pub width: u32,
    pub height: u32,
    /// Top-to-bottom linear RGBA, before preview transfer.
    pub linear_rgba: Vec<[f32; 4]>,
    /// Top-to-bottom draw IDs from the GPU. Zero is background, other IDs are one-based.
    pub draw_ids: Vec<u32>,
    pub draws: Vec<IndexedDraw>,
    pub adapter: wgpu::AdapterInfo,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 4],
    uv: [[f32; 2]; SLOTS],
    tangent: [f32; 4],
}

struct GpuDraw {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_format: wgpu::IndexFormat,
    surface: wgpu::BindGroup,
    pipeline: usize,
    blend_depth: Option<f32>,
    evidence: IndexedDraw,
}

pub fn adapters(backend: Backend) -> Vec<wgpu::AdapterInfo> {
    pollster::block_on(backend.instance().enumerate_adapters(backend.mask()))
        .iter()
        .map(wgpu::Adapter::get_info)
        .collect()
}

pub fn adapter_report(info: &wgpu::AdapterInfo) -> Value {
    json!({
        "name": info.name, "vendor": info.vendor, "device": info.device,
        "backend": format!("{:?}", info.backend), "device_type": format!("{:?}", info.device_type),
        "driver": info.driver, "driver_info": info.driver_info,
    })
}

impl Renderer {
    pub fn new(
        backend: Backend,
        selector: Option<&AdapterSelector>,
        force_fallback: bool,
    ) -> Result<Self> {
        let instance = backend.instance();
        let adapter_error = |reason| Error::Adapter { backend, reason };
        let adapter = if let Some(selector) = selector {
            let mut matching = pollster::block_on(instance.enumerate_adapters(backend.mask()))
                .into_iter()
                .filter(|adapter| {
                    let info = adapter.get_info();
                    info.name == selector.name
                        && info.vendor == selector.vendor
                        && info.device == selector.device
                        && (!force_fallback || info.device_type == wgpu::DeviceType::Cpu)
                });
            let first = matching
                .next()
                .ok_or_else(|| adapter_error(format!("no matching adapter for {selector:?}")))?;
            if matching.next().is_some() {
                return Err(adapter_error(format!(
                    "ambiguous adapter selection {selector:?}"
                )));
            }
            first
        } else {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                force_fallback_adapter: force_fallback,
                ..Default::default()
            }))
            .map_err(|error| adapter_error(error.to_string()))?
        };
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Baozi headless renderer"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|error| adapter_error(error.to_string()))?;
        let (frame_layout, surface_layout, pipelines) = capture(&device, || {
            let (frame_layout, surface_layout) = layouts(&device);
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Baozi shader layout"),
                bind_group_layouts: &[Some(&frame_layout), Some(&surface_layout)],
                ..Default::default()
            });
            let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/material.wgsl"));
            let pipelines = (0..8)
                .map(|variant| pipeline(&device, &layout, &shader, variant))
                .collect();
            Ok((frame_layout, surface_layout, pipelines))
        })?;
        Ok(Self {
            device,
            queue,
            info,
            frame_layout,
            surface_layout,
            pipelines,
        })
    }

    pub fn render_file(
        &self,
        path: impl AsRef<Path>,
        clip: Option<usize>,
        time: f64,
        settings: RenderSettings,
    ) -> Result<RenderedFrame> {
        let scene = load_for_render(path).map_err(|error| Error::Scene(error.to_string()))?;
        self.render(&scene, clip, time, settings)
    }

    /// Renders a scene prepared by the assets consumer, using its Vertex-domain indices.
    pub fn render(
        &self,
        scene: &Scene,
        clip: Option<usize>,
        time: f64,
        settings: RenderSettings,
    ) -> Result<RenderedFrame> {
        let RenderSettings {
            width,
            height,
            camera,
        } = settings;
        let max = self.device.limits().max_texture_dimension_2d.min(4096);
        if width == 0 || height == 0 || width > max || height > max {
            return Err(Error::Scene(format!(
                "render size must be between 1 and {max} pixels per axis"
            )));
        }
        let evaluated =
            evaluate(scene, clip, time).map_err(|error| Error::Scene(error.to_string()))?;
        let camera = CameraFrame::new(scene, &evaluated, camera, width as f32 / height as f32)?;
        let uniforms = FrameUniform::new(scene, &evaluated, &camera)?;
        capture(&self.device, || {
            let view = self.buffer(
                "Baozi frame uniforms",
                bytes_of(&uniforms),
                wgpu::BufferUsages::UNIFORM,
            );
            let frame_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Baozi frame"),
                layout: &self.frame_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: view.as_entire_binding(),
                }],
            });
            let gpu_draws = self.upload(scene, &evaluated, &camera)?;
            self.draw(width, height, &frame_group, gpu_draws)
        })
    }

    fn upload(
        &self,
        scene: &Scene,
        evaluated: &EvaluatedScene,
        camera: &CameraFrame,
    ) -> Result<Vec<GpuDraw>> {
        let mut images = Images::new(&self.device, &self.queue);
        let default = Material::default();
        let mut gpu_draws = Vec::new();
        for draw in &evaluated.draws {
            let instance = &scene[draw.instance];
            let primitive = &scene[instance.mesh].primitives[draw.primitive];
            if primitive.corner_count() == 0 {
                continue;
            }
            if primitive.topology != TopologyKind::Triangles {
                return Err(Error::Scene(format!(
                    "unsupported topology {:?}; prepare triangles",
                    primitive.topology
                )));
            }
            if primitive.indices.is_none() {
                return Err(Error::Scene(
                    "scene needs UnifyAndJoinVertices before rendering".into(),
                ));
            }
            let packed_indices = PackedIndices::from_primitive(primitive)
                .map_err(|error| Error::Scene(error.to_string()))?;
            let index_count = u32::try_from(packed_indices.len())
                .map_err(|_| Error::Scene("index count does not fit u32".into()))?;
            let (indices, index_format) = match &packed_indices {
                PackedIndices::U16(values) => (cast_slice(values), wgpu::IndexFormat::Uint16),
                PackedIndices::U32(values) => (cast_slice(values), wgpu::IndexFormat::Uint32),
                _ => return Err(Error::Scene("unsupported packed index format".into())),
            };
            let draw_id = u32::try_from(gpu_draws.len() + 1)
                .map_err(|_| Error::Scene("too many indexed draws".into()))?;
            let material = primitive.material.map_or(&default, |id| &scene[id]);
            let mut surface = Surface::new(material, draw_id)?;
            let mut uv_channels = [const { None }; SLOTS];
            for (channel, binding) in uv_channels.iter_mut().zip(surface.bindings) {
                if let Some(binding) = binding {
                    *channel = Some(UvChannel::new(primitive, binding, scene.space.uv_origin)?);
                }
            }
            if let (Some(_), Some(uv)) = (&draw.tangents, &uv_channels[NORMAL]) {
                surface.set_normal_tangent_frame(uv.tangent_frame(primitive));
            }
            let color = color_channel(primitive)?;
            let vertices: Vec<_> = draw
                .positions
                .iter()
                .enumerate()
                .map(|(index, &position)| Vertex {
                    position,
                    normal: draw
                        .normals
                        .as_ref()
                        .map_or([0.0; 3], |normal| normal[index]),
                    color: color.map_or([1.0; 4], |channel| vertex_color(channel, index)),
                    uv: std::array::from_fn(|slot| {
                        uv_channels[slot]
                            .as_ref()
                            .map_or([0.0; 2], |uv| uv.get(index))
                    }),
                    tangent: draw
                        .tangents
                        .as_ref()
                        .map_or([0.0; 4], |tangent| tangent[index]),
                })
                .collect();
            let bind_group = self.surface_group(scene, &mut images, &surface)?;
            let clockwise = (scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise))
                ^ draw.reflected_placement
                ^ camera.reflected;
            let pipeline = usize::from(surface.blend)
                | (usize::from(surface.double_sided) << 1)
                | (usize::from(clockwise) << 2);
            let blend_depth = surface.blend.then(|| {
                let mut near = f32::INFINITY;
                let mut far = f32::NEG_INFINITY;
                for &position in &draw.positions {
                    let depth = Vec3::from_array(position).dot(camera.forward);
                    near = near.min(depth);
                    far = far.max(depth);
                }
                near * 0.5 + far * 0.5
            });
            gpu_draws.push(GpuDraw {
                vertices: self.buffer(
                    "Baozi evaluated vertices",
                    cast_slice(&vertices),
                    wgpu::BufferUsages::VERTEX,
                ),
                indices: self.buffer(
                    "Baozi primitive indices",
                    indices,
                    wgpu::BufferUsages::INDEX,
                ),
                index_format,
                surface: bind_group,
                pipeline,
                blend_depth,
                evidence: IndexedDraw {
                    instance: draw.instance,
                    primitive: draw.primitive,
                    index_count,
                    visible_pixels: 0,
                },
            });
        }
        if gpu_draws.is_empty() {
            return Err(Error::Scene(
                "scene has no nonempty indexed triangles".into(),
            ));
        }
        Ok(gpu_draws)
    }

    fn surface_group(
        &self,
        scene: &Scene,
        images: &mut Images<'_>,
        surface: &Surface<'_>,
    ) -> Result<wgpu::BindGroup> {
        let uniform = self.buffer(
            "Baozi surface uniforms",
            bytes_of(&surface.uniform),
            wgpu::BufferUsages::UNIFORM,
        );
        let textures = surface
            .bindings
            .iter()
            .map(|binding| images.get(scene, *binding))
            .collect::<Result<Vec<_>>>()?;
        let mut entries = Vec::with_capacity(1 + 2 * textures.len());
        entries.push(wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        });
        for (slot, (texture, sampler)) in textures.iter().enumerate() {
            let binding = 1 + 2 * slot as u32;
            entries.push(wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(texture),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: binding + 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            });
        }
        Ok(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Baozi surface"),
            layout: &self.surface_layout,
            entries: &entries,
        }))
    }

    fn draw(
        &self,
        width: u32,
        height: u32,
        frame: &wgpu::BindGroup,
        gpu_draws: Vec<GpuDraw>,
    ) -> Result<RenderedFrame> {
        let device = &self.device;
        let size = extent(width, height);
        let color = Attachment::new(device, size, COLOR_FORMAT, wgpu::TextureUsages::COPY_SRC);
        let id = Attachment::new(device, size, DRAW_FORMAT, wgpu::TextureUsages::COPY_SRC);
        let depth = Attachment::new(device, size, DEPTH_FORMAT, wgpu::TextureUsages::empty());
        let color_readback = Readback::new(device, &color.texture);
        let id_readback = Readback::new(device, &id.texture);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Baozi render and readback"),
        });
        let mut order: Vec<_> = gpu_draws.iter().collect();
        order.sort_by(|a, b| match (a.blend_depth, b.blend_depth) {
            (Some(a), Some(b)) => b.total_cmp(&a),
            (None, None) => std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (Some(_), None) => std::cmp::Ordering::Greater,
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Baozi indexed triangles"),
                color_attachments: &[Some(color.clear()), Some(id.clear())],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, frame, &[]);
            for draw in order {
                pass.set_pipeline(&self.pipelines[draw.pipeline]);
                pass.set_bind_group(1, &draw.surface, &[]);
                pass.set_vertex_buffer(0, draw.vertices.slice(..));
                pass.set_index_buffer(draw.indices.slice(..), draw.index_format);
                pass.draw_indexed(0..draw.evidence.index_count, 0, 0..1);
            }
        }
        color_readback.copy(&mut encoder, &color.texture);
        id_readback.copy(&mut encoder, &id.texture);
        let submission = self.queue.submit([encoder.finish()]);
        let color_ready = color_readback.map();
        let id_ready = id_readback.map();
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(GPU_TIMEOUT),
            })
            .map_err(|error| Error::Gpu(error.to_string()))?;
        let linear_rgba = color_readback.pixels(color_ready, |pixel| {
            std::array::from_fn(|lane| {
                f16::from_le_bytes([pixel[2 * lane], pixel[2 * lane + 1]]).to_f32()
            })
        })?;
        if linear_rgba
            .iter()
            .flatten()
            .any(|channel| !channel.is_finite())
        {
            return Err(Error::Gpu("non-finite linear color in GPU readback".into()));
        }
        let draw_ids = id_readback.pixels(id_ready, |pixel| {
            u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]])
        })?;
        let mut draws: Vec<_> = gpu_draws.into_iter().map(|draw| draw.evidence).collect();
        for &id in &draw_ids {
            if id != 0 {
                let draw = draws
                    .get_mut((id - 1) as usize)
                    .ok_or_else(|| Error::Gpu(format!("invalid draw ID {id} in GPU readback")))?;
                draw.visible_pixels += 1;
            }
        }
        Ok(RenderedFrame {
            width,
            height,
            linear_rgba,
            draw_ids,
            draws,
            adapter: self.info.clone(),
        })
    }

    fn buffer(
        &self,
        label: &'static str,
        contents: &[u8],
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
    }
}

fn layouts(device: &wgpu::Device) -> (wgpu::BindGroupLayout, wgpu::BindGroupLayout) {
    let uniform = wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let frame = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Baozi frame layout"),
        entries: &[uniform],
    });
    let mut slots = vec![wgpu::BindGroupLayoutEntry {
        visibility: wgpu::ShaderStages::FRAGMENT,
        ..uniform
    }];
    for slot in 0..SLOTS as u32 {
        let binding = 1 + slot * 2;
        slots.push(wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        });
        slots.push(wgpu::BindGroupLayoutEntry {
            binding: binding + 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
    }
    let surface = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Baozi surface layout"),
        entries: &slots,
    });
    (frame, surface)
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    variant: usize,
) -> wgpu::RenderPipeline {
    const ATTRIBUTES: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x4,
        3 => Float32x2, 4 => Float32x2, 5 => Float32x2, 6 => Float32x2, 7 => Float32x2,
        8 => Float32x4,
    ];
    let blend = variant & 1 != 0;
    let double_sided = variant & 2 != 0;
    let clockwise = variant & 4 != 0;
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Baozi material pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &ATTRIBUTES,
            })],
        },
        primitive: wgpu::PrimitiveState {
            front_face: if clockwise {
                wgpu::FrontFace::Cw
            } else {
                wgpu::FrontFace::Ccw
            },
            cull_mode: (!double_sided).then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(!blend),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[
                Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                }),
                Some(wgpu::ColorTargetState {
                    format: DRAW_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
            ],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn capture<T>(device: &wgpu::Device, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = operation();
    let failures = [
        pollster::block_on(validation.pop()),
        pollster::block_on(internal.pop()),
        pollster::block_on(oom.pop()),
    ];
    match failures.into_iter().flatten().next() {
        Some(error) => Err(Error::Gpu(error.to_string())),
        None => result,
    }
}

struct Attachment {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Attachment {
    fn new(
        device: &wgpu::Device,
        size: wgpu::Extent3d,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Baozi render attachment"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: usage | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self { texture, view }
    }

    fn clear(&self) -> wgpu::RenderPassColorAttachment<'_> {
        wgpu::RenderPassColorAttachment {
            view: &self.view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        }
    }
}

type MapResult = std::result::Result<(), wgpu::BufferAsyncError>;

struct Readback {
    buffer: wgpu::Buffer,
    size: wgpu::Extent3d,
    pixel_bytes: u32,
    padded_row: u32,
}

impl Readback {
    fn new(device: &wgpu::Device, texture: &wgpu::Texture) -> Self {
        let size = texture.size();
        let pixel_bytes = texture
            .format()
            .block_copy_size(None)
            .expect("render targets use a single color aspect");
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_row = (size.width * pixel_bytes).div_ceil(alignment) * alignment;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Baozi texture readback"),
            size: u64::from(padded_row) * u64::from(size.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            size,
            pixel_bytes,
            padded_row,
        }
    }

    fn copy(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.size.height),
                },
            },
            self.size,
        );
    }

    fn map(&self) -> mpsc::Receiver<MapResult> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        receiver
    }

    fn pixels<T>(
        &self,
        ready: mpsc::Receiver<MapResult>,
        decode: impl Fn(&[u8]) -> T,
    ) -> Result<Vec<T>> {
        ready
            .try_recv()
            .map_err(|error| Error::Gpu(format!("readback callback: {error}")))?
            .map_err(|error| Error::Gpu(error.to_string()))?;
        let mapped = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| Error::Gpu(error.to_string()))?;
        let row_bytes = (self.size.width * self.pixel_bytes) as usize;
        let pixels = mapped
            .chunks_exact(self.padded_row as usize)
            .flat_map(|row| {
                row[..row_bytes]
                    .chunks_exact(self.pixel_bytes as usize)
                    .map(&decode)
            })
            .collect();
        drop(mapped);
        self.buffer.unmap();
        Ok(pixels)
    }
}

impl RenderedFrame {
    pub fn pixel(&self, x: u32, y: u32) -> Option<[f32; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.linear_rgba.get((y * self.width + x) as usize).copied()
    }

    pub fn report(&self) -> Value {
        let draws: Vec<_> = self
            .draws
            .iter()
            .map(|draw| {
                json!({
                    "instance": draw.instance.index(), "primitive": draw.primitive,
                    "indices": draw.index_count, "visible_pixels": draw.visible_pixels,
                })
            })
            .collect();
        json!({
            "width": self.width, "height": self.height,
            "adapter": adapter_report(&self.adapter),
            "indexed_draws": draws,
            "covered_pixels": self.draws.iter().map(|draw| draw.visible_pixels).sum::<usize>(),
        })
    }

    pub fn save(
        &self,
        prefix: &Path,
        report: &Value,
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut preview = Vec::with_capacity(self.linear_rgba.len() * 4);
        let mut linear = Vec::with_capacity(self.linear_rgba.len() * 16);
        for &[red, green, blue, alpha] in &self.linear_rgba {
            for value in [red, green, blue, alpha] {
                linear.extend_from_slice(&value.to_le_bytes());
            }
            let alpha = alpha.clamp(0.0, 1.0);
            // The render target stores composited RGB. PNG expects straight alpha.
            let straight = |value: f32| if alpha > 0.0 { value / alpha } else { 0.0 };
            let encoded = [red, green, blue].map(|value| {
                let value = straight(value).max(0.0);
                let value = value / (1.0 + value);
                let srgb = ColorInterpretation::linear_to_srgb_channel(value);
                (255.0 * srgb).round() as u8
            });
            preview.extend_from_slice(&[
                encoded[0],
                encoded[1],
                encoded[2],
                (255.0 * alpha).round() as u8,
            ]);
        }
        image::save_buffer_with_format(
            prefix.with_extension("png"),
            &preview,
            self.width,
            self.height,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )?;
        std::fs::write(prefix.with_extension("rgba32f"), linear)?;
        std::fs::write(
            prefix.with_extension("draw-ids.u32"),
            self.draw_ids
                .iter()
                .flat_map(|id| id.to_le_bytes())
                .collect::<Vec<_>>(),
        )?;
        std::fs::write(
            prefix.with_extension("json"),
            serde_json::to_vec_pretty(report)?,
        )?;
        Ok(())
    }
}
