use std::{sync::mpsc, time::Duration};

use baozi::eval::preview::VisualOrthoFrustum;
use half::f16;

use super::comparison::ComparisonReadback;
use super::{
    COLOR_FORMAT, COMPARISON_FORMAT, DEPTH_FORMAT, DRAW_FORMAT, GpuDraw, RenderedFrame, Renderer,
};
use crate::images::extent;
use crate::spatial::CameraFrame;
use crate::{Error, Result};

const GPU_TIMEOUT: Duration = Duration::from_secs(30);

impl Renderer {
    pub(super) fn draw(
        &self,
        [width, height]: [u32; 2],
        frame: &wgpu::BindGroup,
        gpu_draws: Vec<GpuDraw>,
        camera: CameraFrame,
        albedo: bool,
        frustum: Option<VisualOrthoFrustum>,
    ) -> Result<RenderedFrame> {
        let device = &self.device;
        let size = extent(width, height);
        let color = Attachment::new(device, size, COLOR_FORMAT, wgpu::TextureUsages::COPY_SRC);
        let id = Attachment::new(device, size, DRAW_FORMAT, wgpu::TextureUsages::COPY_SRC);
        let depth = Attachment::new(device, size, DEPTH_FORMAT, wgpu::TextureUsages::empty());
        let comparison = albedo.then(|| {
            Attachment::new(
                device,
                size,
                COMPARISON_FORMAT,
                wgpu::TextureUsages::COPY_SRC,
            )
        });
        let comparison_readback = frustum
            .zip(comparison.as_ref())
            .map(|(frustum, attachment)| {
                (
                    frustum,
                    Readback::new(device, &attachment.texture),
                    &attachment.texture,
                )
            });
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
                color_attachments: &[
                    Some(color.clear()),
                    Some(id.clear()),
                    comparison.as_ref().map(Attachment::clear),
                ],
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
        if let Some((_, readback, texture)) = &comparison_readback {
            readback.copy(&mut encoder, texture);
        }
        let submission = self.queue.submit([encoder.finish()]);
        let color_ready = color_readback.map();
        let id_ready = id_readback.map();
        let comparison_ready = comparison_readback
            .as_ref()
            .map(|(_, readback, _)| readback.map());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: submission,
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
        let decode_u32 =
            |pixel: &[u8]| u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
        let draw_ids = id_readback.pixels(id_ready, decode_u32)?;
        let comparison = comparison_readback
            .zip(comparison_ready)
            .map(|((frustum, readback, _), ready)| -> Result<_> {
                let depth_and_facing = readback.pixels(ready, decode_u32)?;
                Ok(ComparisonReadback {
                    frustum,
                    depth_and_facing,
                })
            })
            .transpose()?;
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
            camera,
            adapter: self.info.clone(),
            comparison,
        })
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
            texture_binding_view_dimension: None,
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
