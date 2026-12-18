use super::gpu::{Gpu, texture};
use anyhow::Result;
use std::io::BufWriter;
use std::path::Path;
use wgpu::*;

pub const OUTPUT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// Offscreen output using exactly the same passes as the window.
pub struct Capture {
    pub view: TextureView,
    pub size: [u32; 2],
    texture: Texture,
    staging: Buffer,
    pitch: u32,
}

impl Capture {
    pub fn new(device: &Device, size: [u32; 2]) -> Self {
        let texture = texture(
            device,
            "Offscreen",
            size,
            OUTPUT,
            1,
            TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT,
        );
        let view = texture.create_view(&Default::default());
        let pitch = (size[0] * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = device.create_buffer(&BufferDescriptor {
            label: Some("Frame export"),
            size: u64::from(pitch) * u64::from(size[1]),
            mapped_at_creation: false,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        });
        Self {
            view,
            size,
            texture,
            staging,
            pitch,
        }
    }

    pub fn rgba(&self, gpu: &Gpu, data: &mut Vec<u8>) -> Result<()> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &self.staging,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.pitch),
                    rows_per_image: Some(self.size[1]),
                },
            },
            self.texture.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        self.staging
            .slice(..)
            .map_async(MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        gpu.wait()?;
        rx.recv()??;
        data.clear();
        {
            let map = self.staging.slice(..).get_mapped_range()?;
            for row in map.chunks_exact(self.pitch as usize) {
                data.extend_from_slice(&row[..self.size[0] as usize * 4]);
            }
        }
        self.staging.unmap();
        Ok(())
    }

    pub fn save(&self, gpu: &Gpu, path: &Path) -> Result<()> {
        let mut data = Vec::new();
        self.rgba(gpu, &mut data)?;
        let file = BufWriter::new(std::fs::File::create(path)?);
        let mut encoder = png::Encoder::new(file, self.size[0], self.size[1]);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&data)?;
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn read_buffer<T: bytemuck::Pod>(
    gpu: &Gpu,
    src: &Buffer,
    offset: u64,
    bytes: u64,
) -> anyhow::Result<Vec<T>> {
    let staging = gpu.device.create_buffer(&BufferDescriptor {
        label: Some("Inspect GPU buffer"),
        size: bytes,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(src, offset, &staging, 0, bytes);
    gpu.queue.submit([enc.finish()]);
    let slice = staging.slice(..);
    slice.map_async(MapMode::Read, |r| r.unwrap());
    gpu.wait()?;
    let x = slice.get_mapped_range()?;
    Ok(x.chunks_exact(size_of::<T>())
        .map(bytemuck::pod_read_unaligned)
        .collect())
}
