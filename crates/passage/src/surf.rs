//! Small-scale run-up, backwash and reflected bores on the pilotage chart.
//! The offshore solution feeds a strip around the moving waterline. Grid
//! cells keep fixed chart coordinates when the camera or the origin moves.
mod boundary;
mod solver;

use self::solver::{Cell, Change, face};
use crate::{Flow, Ocean, STEP, WaterSample, bay};
use glam::{IVec2, Vec2, Vec3, Vec3Swizzles};

/// Square backing grid, indexed by chart coordinates modulo this size.
pub const SIZE: usize = 256;
/// Resolution in metres. Matches a texel of the chart used for refraction.
pub const STEP_M: f32 = bay::WIDTH / 2048.;
/// Metres covered by the whole translating patch.
pub const WIDTH: f32 = STEP_M * SIZE as f32;
const COUNT: usize = SIZE * SIZE;
const HALF: i32 = SIZE as i32 / 2;
const DEEP: f32 = 4.6;

#[inline]
fn index(p: IVec2) -> usize {
    ((p.x as usize) & (SIZE - 1)) + SIZE * ((p.y as usize) & (SIZE - 1))
}
fn pos(p: IVec2) -> Vec2 {
    (p.as_vec2() + 0.5) * STEP_M
}
fn smooth(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// One cell of the visible wet fringe, including drying ground. The
/// surface can fall below a dry bed. Height and stain are relative to
/// chart datum in metres. Only the blending weight depends on distance
/// to the edge of the moving window.
#[derive(Default, Debug, Clone, Copy)]
pub struct Wash {
    pub height: f32,
    pub foam: f32,
    /// Horizontal gradient of the surface, averaged over a cell on each side.
    pub slope: Vec2,
    /// Depth-averaged flow in XZ, in metres per second.
    pub velocity: Vec2,
    /// Eulerian change of the local surface in m/s.
    pub rise: f32,
    /// Recent wet mark on the bank. Decays after the surge recedes.
    pub stain: f32,
    /// Blend of this solution into the spectrally derived one.
    pub weight: f32,
}

/// A rush of water against an uphill face. This diagnoses the part of
/// the incoming column blocked by the sill. It is a source for sound
/// and spray, not a mass sink in the shallow-water equations.
#[derive(Clone, Copy, Debug)]
pub struct Impact {
    /// Position in chart coordinates, including surface elevation in Y.
    pub position: Vec3,
    /// Horizontal unit vector from water into the obstruction.
    pub toward: Vec2,
    /// Normal speed in metres per second.
    pub speed: f32,
    /// Incident volume rate in cubic metres per second.
    pub flux: f32,
    /// Upward speed of the waterline, in metres per second.
    pub rise: f32,
}

impl Impact {
    /// Incoming kinetic power in kW, using 1025 kg/m³ for sea water.
    pub fn power(self) -> f32 {
        0.5125 * self.flux * self.speed * self.speed
    }
}

#[derive(Default, Clone, Copy)]
struct History {
    tag: Option<IVec2>,
    wash: Wash,
    before: f32,
    edge: f32,
    source: Vec3,
    sponge: f32,
}

/// Surface and current of shallow water close to the flagship. See
/// [crate::Simulation::surf] and [crate::Simulation::sample_water].
pub struct Surf {
    center: Option<IVec2>,
    tide: f32,
    bed: Vec<f32>,
    sites: Vec<usize>,
    cells: Vec<Cell>,
    changes: Vec<Change>,
    history: Vec<History>,
    boundary: boundary::Boundary,
    edges: [Vec<[usize; 2]>; 2],
    impacts: Vec<Impact>,
}

impl Surf {
    pub(crate) fn new() -> Self {
        Self {
            center: None,
            tide: 0.,
            bed: vec![0.; COUNT],
            sites: Vec::new(),
            cells: vec![Cell::default(); COUNT],
            changes: vec![Change::default(); COUNT],
            history: vec![History::default(); COUNT],
            boundary: boundary::Boundary::default(),
            edges: [Vec::new(), Vec::new()],
            impacts: Vec::new(),
        }
    }

    /// Chart XZ of the patch centre. Add the chart offset for local space.
    pub fn center(&self) -> Vec2 {
        self.center.unwrap_or_default().as_vec2() * STEP_M
    }

    /// Sparse output for a repeating SIZE × SIZE texture, with the texel at
    /// (0,0) centred at (0.5,0.5) × STEP_M in chart space. Clear unused
    /// texels each tick. Clip to WIDTH about [Self::center] before sampling.
    pub fn cells(&self) -> impl ExactSizeIterator<Item = (usize, Wash)> + '_ {
        self.sites.iter().map(|&i| (i, self.history[i].wash))
    }

    /// Water striking the bed in the last simulation step.
    pub fn impacts(&self) -> &[Impact] {
        &self.impacts
    }

    /// Move by whole cells, retaining depth and momentum in the overlap.
    /// A halo of forced water isolates the four wrap seams of the buffer.
    fn window(&mut self, p: Vec2, tide: f32, ground: impl Fn(Vec2) -> f32) {
        let q = (p / (STEP_M * 4.)).round().as_ivec2() * 4;
        if self.center == Some(q) && (tide - self.tide).abs() < 0.16 {
            return;
        }
        let old = self.center.replace(q);
        self.tide = tide;
        let start = q - IVec2::splat(HALF);
        let end = q + IVec2::splat(HALF);
        if old != Some(q) {
            let lo = old.unwrap_or(q) - IVec2::splat(HALF);
            let hi = old.unwrap_or(q) + IVec2::splat(HALF);
            for z in start.y..end.y {
                let row = |x0: i32, x1: i32, bed: &mut [f32]| {
                    for x in x0..x1 {
                        let p = IVec2::new(x, z);
                        bed[index(p)] = ground(pos(p));
                    }
                };
                if old.is_none() || z < lo.y || z >= hi.y {
                    row(start.x, end.x, &mut self.bed);
                } else {
                    row(start.x, lo.x.min(end.x), &mut self.bed);
                    row(hi.x.max(start.x), end.x, &mut self.bed);
                }
            }
        }
        self.boundary.begin();
        self.sites.clear();
        for z in start.y..end.y {
            for x in start.x..end.x {
                let p = IVec2::new(x, z);
                let i = index(p);
                let bed = self.bed[i];
                let deep = tide - bed;
                if !(-4.6..=DEEP + 0.8).contains(&deep) {
                    // A later tide may uncover this same address.
                    if self.history[i].tag.is_some() {
                        self.history[i].tag = None;
                    }
                    continue;
                }
                let r = pos(p) - self.center();
                // Allow for the 1.25 m half-step of the moving window.
                let rim = r.abs().max_element() > 54.7;
                let h = &mut self.history[i];
                if h.tag != Some(p) {
                    let level = tide.max(bed);
                    self.cells[i] = Cell {
                        bed,
                        level,
                        ..Default::default()
                    };
                    *h = History {
                        tag: Some(p),
                        before: level,
                        ..Default::default()
                    };
                    h.wash.stain = tide;
                }
                if (deep > 1.65 || rim) && deep > -0.9 {
                    self.boundary.require(p);
                }
                self.sites.push(i);
            }
        }
        self.edges.iter_mut().for_each(Vec::clear);
        for &i in &self.sites {
            let p = self.history[i].tag.unwrap();
            for (d, axis) in [IVec2::X, IVec2::Y].into_iter().enumerate() {
                let next = p + axis;
                if (next - q).max_element() >= HALF {
                    continue;
                }
                let j = index(next);
                let near = &self.history[j];
                if near.tag == Some(next) {
                    self.edges[d].push([i, j]);
                }
            }
        }
    }

    pub(super) fn step(&mut self, position: Vec2, ocean: &Ocean, flow: Flow, tick: u64) {
        self.impacts.clear();
        let center = position - flow.offset;
        if (center - bay::CENTER).abs().max_element() > bay::WIDTH * 0.5 + WIDTH * 0.5 {
            if self.center.take().is_some() {
                self.sites.clear();
                self.history.fill(History::default());
            }
            return;
        }
        self.window(center, flow.tide, |p| {
            let top = bay::ground(p);
            if top > -8.5 && top < -5. {
                -bay::sounding(p)
            } else {
                top
            }
        });
        if self.sites.is_empty() {
            return;
        }
        self.boundary.refresh(tick, ocean, flow);
        self.advance(flow.tide, center);
    }

    fn advance(&mut self, tide: f32, center: Vec2) {
        let mut speed = 0_f32;
        for &i in &self.sites {
            let h = &mut self.history[i];
            let c = &mut self.cells[i];
            let depth = tide - c.bed;
            h.before = c.level;
            // Match the moving ship continuously while the lattice above
            // advances in groups of four fixed chart cells.
            let r = pos(h.tag.unwrap()) - center;
            h.edge = smooth((r.abs().max_element() - 56.) / 19.);
            h.sponge = smooth((depth - 2.15) / (DEEP - 2.15)).max(h.edge);
            // Sponge is an open boundary to the incident and returning wave.
            // It also makes a newly uncovered part of the patch continuous.
            if h.sponge > 0. && depth > -0.7 {
                h.source = self.boundary.at(h.tag.unwrap(), tide);
            } else {
                h.source = Vec3::Y * tide;
            }
            if h.sponge >= 1. {
                drive(c, h.source, 1.);
            }
            speed = speed.max(c.speed());
        }
        let mut remaining = STEP;
        while remaining > 0. {
            let dt = remaining.min(0.44 * STEP_M / speed.max(1.));
            self.exchange::<false>(dt / STEP_M);
            self.exchange::<true>(dt / STEP_M);
            remaining -= dt;
            speed = 0.;
            for &i in &self.sites {
                let h = &mut self.history[i];
                let c = &mut self.cells[i];
                let d = std::mem::take(&mut self.changes[i]);
                c.apply(d, 0.028 * dt);
                if h.sponge > 0. {
                    let a = h.sponge;
                    let gain = (dt * 10.5 * a / (1. - a + 0.0001)).min(1.);
                    drive(c, h.source, gain);
                }
                let depth = c.depth();
                if depth > 0. {
                    let rush = c.flow.length_squared();
                    let air = smooth((d.compression * STEP_M / dt - 0.08) / 1.35);
                    let shallow = smooth((1.45 - depth) / 1.35);
                    let ebullition = shallow * smooth((rush - 0.061) / 1.12);
                    let rate = (5. * air + 3.8 * ebullition) * (1. - h.sponge);
                    c.foam = (c.foam + dt * rate) / (1. + dt * (rate + 0.86));
                    speed = speed.max(c.speed());
                }
            }
        }
        self.present(tide);
    }

    fn exchange<const Z: bool>(&mut self, k: f32) {
        let changes = &mut self.changes;
        for &[i, j] in &self.edges[Z as usize] {
            let a = self.cells[i];
            let b = self.cells[j];
            if a.level <= a.bed && b.level <= b.bed {
                continue;
            }
            let mut d = changes[i];
            face::<Z>(a, b, &mut d, &mut changes[j], k);
            changes[i] = d;
        }
    }

    fn present(&mut self, tide: f32) {
        for &i in &self.sites {
            let c = self.cells[i];
            let depth = c.depth();
            // Keep terrain dry beyond the toe of the advancing bore.
            let mut level = c.level;
            if depth < 0.015 {
                let p = self.history[i].tag.unwrap();
                let mut edge = tide.min(c.bed);
                for n in [IVec2::X, IVec2::Y, -IVec2::X, -IVec2::Y] {
                    let j = index(p + n);
                    if self.history[j].tag != Some(p + n) {
                        continue;
                    }
                    let other = self.cells[j];
                    if (other.bed - c.bed).abs() < 3. && other.depth() > 0.015 {
                        edge = edge.max(other.level.min(c.bed));
                    }
                }
                level = edge + (c.level - edge) * smooth(depth / 0.015);
            }
            let h = &mut self.history[i];
            let gain = smooth((DEEP - tide + c.bed) / 2.1) * (1. - h.edge);
            let y = (c.level - h.before) / STEP;
            let rise = h.wash.rise + 0.38 * (y - h.wash.rise);
            let wet = (h.wash.stain - STEP * 0.091).max(tide);
            let stain = if depth > 0.012 {
                wet.max(level + 0.19 * c.foam)
            } else {
                wet
            };
            h.wash = Wash {
                height: level,
                foam: c.foam,
                stain,
                weight: gain,
                slope: Vec2::ZERO,
                velocity: c.flow,
                rise,
            };
        }
        for &i in &self.sites {
            if self.history[i].wash.weight <= 0. {
                continue;
            }
            let p = self.history[i].tag.unwrap();
            let other = |q| {
                let n = &self.history[index(q)];
                if n.tag == Some(q) {
                    n.wash.height
                } else {
                    self.history[i].wash.height
                }
            };
            let gradient = |d| (other(p + d) - other(p - d)) / (2. * STEP_M);
            self.history[i].wash.slope = Vec2::new(gradient(IVec2::X), gradient(IVec2::Y));

            let c = self.cells[i];
            if c.flow.length_squared() < 0.64 || c.depth() < 0.035 {
                continue;
            }
            // The two outgoing faces expose a fraction of the moving
            // column to the bank. Ignore slopes shallower than 1:12.
            let blocked = |axis: IVec2, speed: f32| {
                let j = p + if speed < 0. { -axis } else { axis };
                let step = self.bed[index(j)] - c.bed;
                // A deeply submerged shelf makes almost no airborne spray.
                let emerges = smooth((step / c.depth() - 0.18) / 0.72);
                ((step - STEP_M / 12.).clamp(0., c.depth()) * emerges).copysign(speed)
            };
            let face = Vec2::new(blocked(IVec2::X, c.flow.x), blocked(IVec2::Y, c.flow.y));
            let flux = STEP_M * self.history[i].wash.weight * face.dot(c.flow);
            if flux <= 0.009 {
                continue;
            }
            let toward = face.normalize();
            let speed = toward.dot(c.flow);
            if speed > 0.8 {
                let q = pos(p) + toward * (0.34 * STEP_M);
                self.impacts.push(Impact {
                    position: Vec3::new(q.x, c.level, q.y),
                    toward,
                    speed,
                    flux,
                    rise: self.history[i].wash.rise.max(0.),
                });
            }
        }
    }

    fn sample(&self, q: Vec2) -> Wash {
        let f = q / STEP_M - 0.5;
        let p = f.floor().as_ivec2();
        let v = f - p.as_vec2();
        let mut sum = Wash::default();
        for (k, x) in [1. - v.x, v.x].into_iter().enumerate() {
            for (j, z) in [1. - v.y, v.y].into_iter().enumerate() {
                let s = p + IVec2::new(k as i32, j as i32);
                let i = index(s);
                let h = self.history[i];
                if h.tag != Some(s) {
                    continue;
                }
                let w = x * z * h.wash.weight;
                sum.weight += w;
                sum.height += w * h.wash.height;
                sum.slope += w * h.wash.slope;
                sum.velocity += w * h.wash.velocity;
                sum.rise += w * h.wash.rise;
            }
        }
        sum
    }

    pub(super) fn apply(&self, p: Vec2, mut sea: WaterSample) -> WaterSample {
        if (p - self.center()).abs().max_element() >= WIDTH * 0.49 {
            return sea;
        }
        let a = self.sample(p);
        let w = a.weight;
        if w <= 0. {
            return sea;
        }
        // Kinematic free-surface condition gives vertical material motion.
        let vertical = a.rise + a.velocity.dot(a.slope) / w;
        let v = Vec3::new(a.velocity.x, vertical, a.velocity.y);
        let n = Vec3::new(-a.slope.x, w, -a.slope.y).normalize_or(Vec3::Y);
        sea.height = sea.height * (1. - w) + a.height;
        sea.velocity = sea.velocity * (1. - w) + v;
        sea.normal = sea.normal.lerp(n, w).normalize_or(Vec3::Y);
        sea
    }
}

fn drive(c: &mut Cell, source: Vec3, gain: f32) {
    let goal = (source.y - c.bed).max(0.);
    let depth = c.depth();
    let h = depth + (goal - depth) * gain;
    let q = (c.flow * depth).lerp(source.xz() * goal, gain);
    c.flow = if h > 0.0001 { q / h } else { Vec2::ZERO };
    c.level = c.bed + h;
    c.foam *= 1. - gain;
}
