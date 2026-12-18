//! Unsplit finite volumes in the ship frame. Use HLL wave bounds and the
//! hydrostatic reconstruction of Audusse et al. at every interior face.

use super::{DeckCell, DeckWater, Frame, G, LIFT_ENERGY, Loads};
use glam::{Vec2, Vec3, Vec3Swizzles};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Change {
    pub depth: f32,
    pub momentum: Vec2,
    pub foam: f32,
    // Impulses delivered to the hull per unit area and unit density.
    pub reaction: Vec2,
    pub down: f32,
    // Local gravity used in lateral pressure fluxes. Compression is
    // -dt div(u) and the bore pressure is retained for the next substep.
    pub support: f32,
    pub compression: f32,
    pub bore_gravity: f32,
    // Relative launch speed carried with an unloading sheet.
    pub rise: f32,
    pub rise_flux: f32,
}

impl DeckWater {
    pub(super) fn evolve(&mut self, dt: f32, frame: Frame) -> Loads {
        let support = |point: Vec3, cell: DeckCell| {
            (-frame.apparent(point, cell.depth, cell.velocity).y).max(0.)
        };
        for edge in &mut self.edges {
            edge.land(frame);
        }
        let mut impulse = Loads::default();
        let mut exchanged = Vec2::ZERO;
        let mut speed = Vec2::ZERO;
        if self.volume > 0. {
            for &(i, point) in &self.sites {
                if self.cells[i].depth == 0. {
                    continue;
                }
                let g = support(point, self.cells[i]).max(self.changes[i].bore_gravity);
                self.changes[i].support = g;
                speed = speed.max(wave_speed(self.cells[i], g));
            }
        }
        let mut time = dt;
        while time > 0. {
            // Bound outgoing flux on all four sides together. The 2c
            // part of the wave speed includes rarefactions onto dry deck.
            let rate = (speed / self.spacing).element_sum();
            let step = time.min(0.44 / rate.max(1.));
            self.interior::<true>(step);
            self.interior::<false>(step);
            for edge in &mut self.edges {
                let i = edge.index;
                let g = self.changes[i].support;
                exchanged += edge.apply(self.cells[i], &mut self.changes[i], g, step);
            }
            speed = Vec2::ZERO;
            let mut volume = 0_f64;
            for &(i, point) in &self.sites {
                let cell = &mut self.cells[i];
                let d = std::mem::take(&mut self.changes[i]);
                if cell.depth == 0. && d.depth == 0. {
                    continue;
                }
                let mut h = (cell.depth + d.depth).max(0.);
                let accel = frame.apparent(point, h, cell.velocity);
                let p = cell.depth * cell.velocity + d.momentum + (step * h) * accel.xz();
                // Implicit quadratic roughness on the planks and viscous
                // resistance in the last millimetres of a spreading film.
                let friction = step * (0.011 * p.length() + 3e-6);
                let inv = (h * h + friction).recip();
                let u = p * (h * inv);
                let shear = p * (friction * inv);
                let lateral = d.reaction + shear;
                let down = d.down + step * h * (-accel.y).max(0.);
                impulse.apply(point, Vec3::new(lateral.x, -down, lateral.y));
                let foam = (cell.depth * cell.foam + d.foam) / h.max(1e-7);
                // Track normal separation as a material velocity. Ignore
                // short unloads carrying too little kinetic energy to lift
                // water by a centimetre. Once clear, the detached fraction
                // falls away in spray and can no longer load the planks.
                let release = if frame.up < 0. {
                    accel.y.max(-G * frame.up)
                } else {
                    accel.y
                };
                let rise =
                    ((cell.depth * d.rise + d.rise_flux) / h.max(1e-7) + step * release).max(0.);
                let shed = step * (rise - (2. * LIFT_ENERGY).sqrt()).max(0.);
                // The last unresolved film drains through the planking.
                let film = if h < 0.0004 { 0.00012 * step } else { 0. };
                let loss = (shed + film).min(h);
                h -= loss;
                exchanged.y += loss;
                if h <= 1e-6 {
                    exchanged.y += h;
                    *cell = DeckCell::default();
                    continue;
                }
                *cell = DeckCell {
                    depth: h,
                    velocity: u,
                    foam: foam.clamp(0., 1.) / (1. + 0.65 * step),
                };
                volume += h as f64;
                // Two streams can collide even in free fall, when their
                // hydrostatic pressure vanishes. A depth-uniform horizontal
                // velocity implies w(y) = -y div(u). Use the integral of
                // w² as a lower bound on lateral pressure in a rising bore,
                // expressed as an equivalent 1/2 g h² for the flux solver.
                // This does not add a fictitious normal load to the deck.
                let bore = (2. / 3.) * h * (d.compression.max(0.) / step).powi(2);
                self.changes[i].bore_gravity = bore;
                let g = support(point, *cell).max(bore);
                self.changes[i].support = g;
                self.changes[i].rise = rise;
                speed = speed.max(wave_speed(*cell, g));
            }
            self.volume = volume as f32 * self.spacing.x * self.spacing.y;
            time -= step;
        }
        let conversion = self.spacing.x * self.spacing.y / dt;
        self.inflow = exchanged.x * conversion;
        self.outflow = exchanged.y * conversion;
        impulse
    }

    fn interior<const TRANSVERSE: bool>(&mut self, dt: f32) {
        let (faces, stride, axis, k) = if TRANSVERSE {
            (&self.x_faces, 1, Vec2::X, dt / self.spacing.x)
        } else {
            (&self.z_faces, self.size[0], Vec2::Y, dt / self.spacing.y)
        };
        for &i in faces {
            let j = i + stride;
            let l = self.cells[i];
            let r = self.cells[j];
            if l.depth == 0. && r.depth == 0. {
                continue;
            }
            // Cut both columns at the higher bed. Dry regions and the
            // vertical faces of deck fittings need no artificial film.
            let dz = self.bed[j] - self.bed[i];
            let gl = self.changes[i].support;
            let gr = self.changes[j].support;
            let hl = (l.depth - dz.max(0.)).max(0.);
            let hr = (r.depth + dz.min(0.)).max(0.);
            let ul = l.velocity.dot(axis);
            let ur = r.velocity.dot(axis);
            if hl < l.depth {
                blocked(&mut self.changes[i], axis, k, gl, l.depth, hl, ul.max(0.));
            }
            if hr < r.depth {
                blocked(
                    &mut self.changes[j],
                    -axis,
                    k,
                    gr,
                    r.depth,
                    hr,
                    (-ur).max(0.),
                );
            }
            if hl == 0. && hr == 0. {
                continue;
            }
            let cl = (gl * hl).sqrt();
            let cr = (gr * hr).sqrt();
            let sl = if hl == 0. {
                ur - 2. * cr
            } else {
                (ul - cl).min(ur - cr)
            }
            .min(0.);
            let sr = if hr == 0. {
                ul + 2. * cl
            } else {
                (ur + cr).max(ul + cl)
            }
            .max(0.);
            let inv = k / (sr - sl).max(1e-7);
            let left = sr * inv;
            let right = -sl * inv;
            let a = left * hl * (ul - sl);
            let b = right * hr * (ur - sr);
            let mass = a + b;
            let advect = l.velocity * a + r.velocity * b;
            let foam = l.foam * a + r.foam * b;
            let loft = self.changes[i].rise * a + self.changes[j].rise * b;
            // Subtract each cell's own hydrostatic pressure on every face.
            // The four constants sum to zero. What remains is exactly zero
            // at rest, even across a partially inundated step.
            let pressure = axis * (0.5 * (gr * hr * hr - gl * hl * hl));
            let froth = 0.35 * k * hl.min(hr) * (ul - ur - cl.max(cr)).max(0.);
            // Only adjacent wet columns can squeeze each other. At a
            // beaching front, the dry cell offers no resistance.
            let compression = if hr > 0. && hl > 0. {
                0.5 * k * (ul - ur)
            } else {
                0.
            };
            let dl = &mut self.changes[i];
            dl.compression += compression;
            dl.depth -= mass;
            dl.rise_flux -= loft;
            dl.momentum -= advect + right * pressure;
            dl.foam += (1. - l.foam) * froth - foam;
            let dr = &mut self.changes[j];
            dr.compression += compression;
            dr.depth += mass;
            dr.rise_flux += loft;
            dr.momentum += advect - left * pressure;
            dr.foam += (1. - r.foam) * froth + foam;
        }
    }
}

#[inline]
fn wave_speed(c: DeckCell, g: f32) -> Vec2 {
    c.velocity.abs() + 2. * (g * c.depth).sqrt()
}

#[inline]
fn blocked(change: &mut Change, axis: Vec2, k: f32, g: f32, h: f32, free: f32, speed: f32) {
    let push = axis * (k * (h - free) * speed * (speed + (g * h).sqrt()));
    change.compression += k * speed * (h - free) / h;
    change.momentum -= push;
    change.reaction += push + axis * (k * 0.5 * g * (h * h - free * free));
}
