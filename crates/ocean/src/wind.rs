//! A compact description of the same advected gusts as the CPU queries.
//! Split cell numbers from fractions before conversion to 32 bits.
use crate::Ocean;
use bytemuck::{Pod, Zeroable};

/// Include this before shaders which use `wind_at(wind: GpuWind, xz: vec2f)`.
/// The result contains wind in m/s, relative speed fluctuation and local rain.
pub const WIND_WGSL: &str = include_str!("wind.wgsl");

#[derive(Copy, Clone, Pod, Zeroable)]
#[repr(C)]
struct Layer {
    cell: [i32; 2],
    phase: [f32; 2],
    seed: u32,
    rate: f32,
    padding: [u32; 2],
}

/// Copy into a uniform buffer at a 16-byte offset for [WIND_WGSL].
#[derive(Copy, Clone, Pod, Zeroable)]
#[repr(C, align(16))]
pub struct GpuWind {
    mean: [f32; 4],
    layers: [Layer; 4],
}

impl GpuWind {
    /// Sample at the current simulation time plus a display offset in seconds.
    /// Positions passed to WGSL are relative to [Ocean::origin].
    pub fn new(ocean: &Ocean, seconds: f32) -> Self {
        let conditions = ocean
            .atmosphere
            .conditions(ocean.time() + f64::from(seconds));
        let (_, advected) = ocean.drifts_after(seconds);
        let seed = (ocean.seed ^ (ocean.seed >> 32)) as u32;
        let layer = |scale: f64, ratio: f64, salt: u32| {
            let p = (ocean.origin() * ratio - advected) * scale;
            let base = p.floor();
            Layer {
                cell: base.as_i64vec2().as_ivec2().to_array(),
                phase: (p - base).as_vec2().to_array(),
                seed: seed ^ salt,
                rate: (scale * ratio) as f32,
                padding: [0; 2],
            }
        };
        Self {
            mean: [
                conditions.wind.x,
                conditions.wind.y,
                conditions.gustiness,
                conditions.rain,
            ],
            layers: [
                layer(0.0042, 1., 0),
                layer(0.016, 1., 0xe8a1),
                layer(0.058, 0.88, 0xe985),
                layer(0.009, 1., 0x2385),
            ],
        }
    }
}
