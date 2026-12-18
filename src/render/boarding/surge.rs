//! Resolve the short free-flight part of the flow. The deck grid gives
//! the flux at each lip. A connected sheet represents the dense stream,
//! then beads and spindrift separate from it on world-space trajectories.
use super::*;
use glam::{DVec2, Vec3, Vec3Swizzles};
use vessel::DeckEdge;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Jet {
    lip: Vec4,    // local xyz, effective width
    axis: Vec4,   // outward normal xz and flow velocity xz
    stream: Vec4, // exterior drop, interior drop, signed flux per metre, seed
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Burst {
    origin: Vec4,   // xyz and age in seconds
    velocity: Vec4, // xyz and intensity
    tangent: Vec4,  // along rail with segment width, seed
    up: Vec4,       // deck normal with splash speed, duration of emission
}

struct Event {
    birth: f64,
    chart: DVec2,
    burst: Burst,
}

// A display can present one tick several times or skip intermediate
// ticks. Seed each rail segment once per physics tick. Interpolate the
// flux, direction and moving launch point when ticks have been skipped.
#[derive(Clone, Copy)]
struct Nozzle {
    key: usize,
    burst: Burst,
}

#[derive(Default)]
struct Spray {
    last: Option<(u64, DVec2)>,
    previous: Vec<Nozzle>,
    current: Vec<Nozzle>,
    history: Vec<Event>,
}

impl Spray {
    fn reset(&mut self) {
        self.last = None;
        self.previous.clear();
        self.current.clear();
        self.history.clear();
    }

    fn emit(&mut self, tick: u64, now: f64, chart: DVec2) {
        let (last, origin) = self.last.unwrap_or((tick.wrapping_sub(1), chart));
        let mut elapsed = tick.wrapping_sub(last);
        if elapsed == 0 {
            self.current.clear();
            return;
        }
        if elapsed >= 15 {
            self.previous.clear();
            self.history.clear();
            elapsed = 1;
        }
        let delta = (origin - chart).as_vec2();
        let shift = Vec4::new(delta.x, 0., delta.y, 0.);
        self.last = Some((tick, chart));
        self.history.retain(|e| now - e.birth < 1.30);
        for ago in (0..elapsed).rev() {
            let weight = ago as f32 / elapsed as f32;
            let birth = now - f64::from(passage::STEP) * ago as f64;
            let seed = tick.wrapping_sub(ago).wrapping_mul(71) % 4237;
            let mut before = self.previous.iter().peekable();
            let mut after = self.current.iter().peekable();
            // Both lists follow the solver's ordered perimeter.
            while before.peek().is_some() || after.peek().is_some() {
                let old = before.peek().map_or(usize::MAX, |v| v.key);
                let new = after.peek().map_or(usize::MAX, |v| v.key);
                let mut burst = if old < new {
                    let mut a = before.next().unwrap().burst;
                    if ago == 0 {
                        continue;
                    }
                    let dt = passage::STEP * (elapsed - ago) as f32;
                    a.origin += shift + a.velocity.with_w(0.) * dt;
                    a.velocity.w *= weight;
                    a
                } else if old > new {
                    let mut b = after.next().unwrap().burst;
                    b.origin -= b.velocity.with_w(0.) * (passage::STEP * ago as f32);
                    b.velocity.w *= 1. - weight;
                    b
                } else {
                    let a = before.next().unwrap().burst;
                    let b = after.next().unwrap().burst;
                    Burst {
                        origin: b.origin.lerp(a.origin + shift, weight),
                        velocity: b.velocity.lerp(a.velocity, weight),
                        tangent: b.tangent.lerp(a.tangent, weight),
                        up: b.up.lerp(a.up, weight),
                    }
                };
                burst.tangent.w += seed as f32;
                self.history.push(Event {
                    birth,
                    chart,
                    burst,
                });
            }
        }
        std::mem::swap(&mut self.previous, &mut self.current);
        self.current.clear();
    }
}

pub(super) struct Surge {
    jets: Vec<Jet>,
    emission: Spray,
    drops: Vec<Burst>,
    columns: Stream,
    showers: Stream,
    flow: RenderPipeline,
    spray: RenderPipeline,
}

impl Surge {
    pub fn new(device: &Device, layouts: &[&BindGroupLayout], shader: &ShaderModule) -> Self {
        let blend = BlendState {
            color: BlendState::ALPHA_BLENDING.color,
            // Retain signed distance for temporal rejection and soft spray.
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        };
        let make = |name, vs, fs, stride, attrs: &[VertexAttribute]| {
            Draw {
                name,
                groups: layouts,
                shader,
                vs,
                fs: Some(fs),
                buffers: &[Some(VertexBufferLayout {
                    array_stride: stride,
                    step_mode: VertexStepMode::Instance,
                    attributes: attrs,
                })],
                format: HDR,
                samples: SAMPLES,
                depth: Some(false),
                blend: Some(blend),
            }
            .build(device)
        };
        let flow = make(
            "Water crossing the bulwarks",
            "curtain",
            "overfall",
            size_of::<Jet>() as u64,
            &vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4],
        );
        let spray = make(
            "Spray at the rail",
            "launch_drop",
            "spray_drop",
            size_of::<Burst>() as u64,
            &vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4],
        );
        Self {
            jets: Vec::new(),
            emission: Spray::default(),
            drops: Vec::new(),
            flow,
            spray,
            columns: Stream::new(device, "Boarding flux", BufferUsages::VERTEX),
            showers: Stream::new(device, "Surface spray", BufferUsages::VERTEX),
        }
    }

    pub fn reset(&mut self) {
        self.emission.reset();
        self.jets.clear();
        self.drops.clear();
    }

    fn release(&mut self, frame: Frame, slot: DeckEdge, emit: bool) {
        let ship = frame.sim.player();
        let spec = &ship.spec;
        let normal = slot.outward;
        let out = Vec3::new(normal.x, 0., normal.y);
        let pose = frame.pose(ship);
        let up = pose.orientation * Vec3::Y;
        let p = slot.lip;
        let point = pose.position + pose.orientation * (p + out * 0.86);
        let sea = frame.sim.sample_water(0, point.xz()).height;
        let drop = ((point.y - sea) / up.y.max(0.36)).clamp(0., spec.freeboard * 1.5);
        let station = p.z / spec.length + 0.5;
        let sill = (p.y - spec.deck_point(station, p.x).y).max(0.);
        let width = slot.width.max(0.014);
        let seed = (slot.id * 439 % 1009) as f32 / 1009.;
        let over = slot.outflow - slot.scupper;
        for (kind, (flow, level)) in [(slot.inflow, 0.), (-over, 0.), (-slot.scupper, sill)]
            .into_iter()
            .enumerate()
        {
            let flux = flow / width;
            if flux.abs() < 0.0009 {
                continue;
            }
            let lip = p - Vec3::Y * level;
            self.jets.push(Jet {
                lip: lip.extend(width),
                axis: Vec4::new(normal.x, normal.y, slot.velocity.x, slot.velocity.y),
                stream: Vec4::new((drop - level).max(0.), sill - level, flux, seed),
            });
            if !emit || flux.abs() < 0.015 {
                continue;
            }
            let strength = (flux.abs() / 1.7).sqrt().min(1.7);
            let speed = slot.velocity.length().min(14.);
            let spray = if flux > 0. {
                0.67 + 0.45 * speed + strength
            } else {
                0.36 + strength * 1.6
            };
            let arm = ship.orientation * lip;
            let launch = ship.position + arm;
            let jet = Vec3::new(slot.velocity.x, 0., slot.velocity.y);
            let speed = ship.velocity
                + ship.angular_velocity.cross(arm)
                + ship.orientation
                    * (if flux > 0. {
                        jet * 0.43
                    } else {
                        out * (1. + strength) + jet * 0.19
                    });
            let axis = ship.orientation * Vec3::new(normal.y, 0., -normal.x);
            let burst = Burst {
                origin: launch.extend(0.),
                velocity: speed.extend(strength.min(1.45)),
                tangent: (axis * width).extend(seed),
                up: (ship.orientation * Vec3::Y * spray).extend(passage::STEP),
            };
            self.emission.current.push(Nozzle {
                key: slot.id * 3 + kind,
                burst,
            });
        }
    }

    pub fn advance(&mut self, gpu: &Gpu, frame: Frame, water: &DeckWater) {
        let emit = self
            .emission
            .last
            .is_none_or(|(tick, _)| tick != frame.sim.tick);
        self.jets.clear();
        for slot in water.edges() {
            self.release(frame, slot, emit);
        }
        self.columns.upload(gpu, &self.jets);
        self.drops.clear();
        let origin = frame.sim.ocean.origin();
        self.emission
            .emit(frame.sim.tick, frame.sim.ocean.time(), origin);
        self.drops.extend(self.emission.history.iter().map(|e| {
            let shift = (e.chart - origin).as_vec2();
            let mut drop = e.burst;
            drop.origin += Vec4::new(shift.x, 0., shift.y, (frame.time - e.birth) as f32);
            drop
        }));
        self.showers.upload(gpu, &self.drops);
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>) {
        if !self.jets.is_empty() {
            pass.set_pipeline(&self.flow);
            pass.set_vertex_buffer(0, self.columns.buffer.slice(..));
            pass.draw(0..6 * 7 * 22, 0..self.jets.len() as u32);
        }
        if !self.drops.is_empty() {
            pass.set_pipeline(&self.spray);
            pass.set_vertex_buffer(0, self.showers.buffer.slice(..));
            pass.draw(0..6 * 14, 0..self.drops.len() as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A jet carried across the chart boundary at 15 m/s. All four
    // presentation rates see the same set of grains at tick 60.
    fn jets(rate: u64) -> Vec<(f64, f32, f32)> {
        let mut spray = Spray::default();
        for frame in 0..=rate {
            let tick = frame * passage::HZ / rate;
            let chart = if tick < 29 {
                DVec2::ZERO
            } else {
                DVec2::new(1024., -1024.)
            };
            let pos = 0.25 * tick as f32 - chart.x as f32;
            spray.current.push(Nozzle {
                key: 3,
                burst: Burst {
                    origin: Vec4::new(pos, 0., 0., 0.),
                    velocity: Vec4::new(15., 0., 0., 1.),
                    tangent: Vec4::new(0., 0., 1., 0.5),
                    up: Vec4::new(0., 1., 0., passage::STEP),
                },
            });
            spray.emit(tick, tick as f64 * f64::from(passage::STEP), chart);
        }
        spray
            .history
            .iter()
            .map(|e| {
                (
                    e.birth,
                    e.burst.origin.x + e.chart.x as f32,
                    e.burst.tangent.w,
                )
            })
            .collect()
    }

    #[test]
    fn bead_births_follow_ticks_even_at_a_chart_shift() {
        let reference = jets(60);
        assert_eq!(reference.len(), 61);
        for rate in [20, 30, 50, 75, 120, 144] {
            let actual = jets(rate);
            assert_eq!(actual.len(), reference.len());
            for ((t, x, seed), (u, y, k)) in reference.iter().zip(actual) {
                assert!(
                    (t - u).abs() < 1e-7 && (x - y).abs() < 0.0001 && *seed == k,
                    "rate {rate}: {t} {x} {seed} vs {u} {y} {k}"
                );
            }
        }
    }
}
