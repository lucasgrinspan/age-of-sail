//! Fixed marks disturb the moving water. The pressure patch rides with
//! the current at the flagship. A second advection at every texel adds
//! the departure of the local set from the one carrying that patch.
use super::*;
use glam::Vec2;
use half::f16;
use passage::{bay, current::LEVELS};

const GRID: u32 = bay::CURRENT_GRID as u32;
pub(super) struct StreamAtlas {
    pub view: TextureView,
    ready: bool,
}

impl StreamAtlas {
    pub fn new(device: &Device) -> Self {
        let view = device
            .create_texture(&TextureDescriptor {
                label: Some("Tidal response and soundings"),
                size: Extent3d {
                    width: GRID,
                    height: GRID,
                    depth_or_array_layers: LEVELS as u32 + 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: HDR,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            })
            .create_view(&Default::default());
        Self { view, ready: false }
    }

    pub fn upload(&mut self, queue: &Queue) {
        if self.ready {
            return;
        }
        let texture = self.view.texture();
        let pixels = GRID as usize * GRID as usize;
        let mut data = Vec::with_capacity(pixels * (LEVELS + 1));
        for level in bay::CURRENTS.layers() {
            data.extend(level.iter().map(|v| v.to_array().map(f16::from_f32)));
        }
        // A final layer marks the foreshore. Don't carry foam over dry
        // land or concentrate bubbles far below a fast current.
        for i in 0..pixels as u32 {
            let p = Vec2::new((i % GRID) as f32, (i / GRID) as f32);
            let q = bay::CENTER + ((p + 0.5) / GRID as f32 - 0.5) * bay::WIDTH;
            data.push([bay::sounding(q), 0., 0., 0.].map(f16::from_f32));
        }
        queue.write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(&data),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(GRID * 8),
                rows_per_image: Some(GRID),
            },
            texture.size(),
        );
        self.ready = true;
    }
}

// The buoy's pressure centre is fixed in the channel. Water passing
// its 1.68 m float produces a head and sheds alternating eddies.
pub(super) fn marks(frame: Frame, center: Vec2, stamps: &mut Vec<[Vec4; 3]>) {
    for mark in bay::CHANNEL.iter().flat_map(|g| g.marks()) {
        let p = mark + frame.sim.chart_offset();
        if (p - center).abs().max_element() > SIZE * 0.5 + 4. {
            continue;
        }
        let flow = frame.sim.sample_water(0, p).velocity.xz();
        let speed = flow.length();
        let axis = -flow.normalize_or(Vec2::Y);
        // A negative fourth component distinguishes a round, moored
        // mark from a hull with a nonnegative impact speed.
        stamps.push([
            vec4(p.x, p.y, axis.x, axis.y),
            vec4(1.68, 1.68, speed, -1.),
            Vec4::ONE,
        ]);
    }
}
