//! Shared hull lines for the weather deck, from stem (station 0) to transom
//! (station 1). Distances are local metres. Positive X is starboard and
//! positive Z points aft. Deck heights are above the design waterline.

use crate::{HullClass, MastSpec, ShipSpec};
use glam::{Vec3, vec3};

/// Deck-level centre and dimensions of a hatch, excluding its coaming.
#[derive(Debug, Clone, Copy)]
pub struct Grating {
    pub center: Vec3,
    pub length: f32,
    pub width: f32,
}

/// Local positions and sizes of the larger fixed objects that divert water.
/// Anchors lie on the planking, even where the object itself has a level top.
#[derive(Debug, Clone, Copy)]
pub struct DeckLayout {
    pub grating: Grating,
    pub fore_grating: Option<Grating>,
    pub capstan: Vec3,
    pub capstan_scale: f32,
    pub companionway: Vec3,
    pub companionway_size: f32,
    pub binnacle: Option<Vec3>,
    pub launch: Option<Vec3>,
}

impl MastSpec {
    /// Radius of the lower mast, before fitting its wider foot collar.
    #[inline]
    pub fn heel_radius(&self, beam: f32) -> f32 {
        (self.height * 0.0092).min(beam * 0.038)
    }
}

/// The two symmetrical batteries. A frigate's ports are below the weather
/// deck, while a cutter and brig carry their guns on the weather deck.
#[derive(Debug, Clone, Copy)]
pub struct Gunports {
    count: usize,
    start: f32,
    spacing: f32,
    /// Half the longitudinal aperture as a fraction of hull length.
    pub half_width: f32,
    /// Bottom ordinate. 1 is deck level, 2 is one freeboard above the deck.
    pub low: f32,
    /// Top ordinate, in the same units as [Self::low].
    pub high: f32,
}

impl Gunports {
    /// Station of each gunport from bow to stern.
    pub fn centers(self) -> impl Iterator<Item = f32> {
        (0..self.count).map(move |i| self.start + self.spacing * i as f32)
    }

    /// Whether a station lines up with an aperture on either side.
    pub fn inside(self, s: f32) -> bool {
        let i = ((s - self.start) / self.spacing)
            .round()
            .clamp(0., self.count as f32 - 1.);
        (s - self.start - self.spacing * i).abs() < self.half_width
    }
}

// Long, fine run below, full shoulders forward and a generous, high transom.
// Interpolate the offsets with a cubic so decorative trim can use the same
// continuous mould as the skin, even at a different tessellation rate.
const WATER: [f32; 17] = [
    0.026, 0.437, 0.660, 0.802, 0.899, 0.958, 0.987, 1.0, 0.999, 0.992, 0.974, 0.926, 0.844, 0.713,
    0.539, 0.310, 0.036,
];
const DECK_EDGE: [f32; 17] = [
    0.029, 0.498, 0.675, 0.797, 0.875, 0.921, 0.948, 0.959, 0.958, 0.950, 0.935, 0.907, 0.868,
    0.820, 0.759, 0.691, 0.616,
];

fn offset(table: &[f32; 17], s: f32) -> f32 {
    let x = s.clamp(0., 1.) * 16.;
    let i = (x as usize).min(15);
    let t = x - i as f32;
    let [a, b, c, d] = [
        table[i.saturating_sub(1)],
        table[i],
        table[i + 1],
        table[(i + 2).min(16)],
    ];
    b + 0.5 * t * ((c - a) + t * ((2. * a - 5. * b + 4. * c - d) + t * (3. * (b - c) + d - a)))
}

impl ShipSpec {
    /// Starboard moulded surface. The sternpost sits well forward of the
    /// counter, the forefoot rounds into a raked stem and the topsides
    /// tumble home above the broadest part of the hull.
    pub fn starboard(&self, s: f32, h: f32) -> Vec3 {
        let beam = self.beam;
        let fore = (1. - s).powi(6);
        let aft = s.powi(7);
        let (wl, deck) = self.hull_offsets(s);
        let (width, y, delta) = if h < 0. {
            let depth = -h;
            let root = depth * depth;
            let turn = (1. - root * (0.68 + 0.32 * root)).max(0.).sqrt();
            let fine = 1. - depth * (fore + aft) * 0.55;
            let w = 0.024 + (wl - 0.024) * turn * fine;
            (
                w,
                -depth * self.draft,
                fore * (0.035 + 0.098 * root) - aft * (0.062 + 0.025 * depth),
            )
        } else {
            let t = h.min(1.);
            let blend = (t * (1. + aft * 1.6)).min(1.);
            let swell = self.class != HullClass::Cutter;
            let tumble = if swell { 0.024 } else { 0.010 };
            let w = (wl + (deck - wl) * blend) * (1. + tumble * 4. * t * (1. - t));
            let y = t * self.deck_sheer(s) + (h - t) * self.freeboard;
            (
                w,
                y,
                fore * 0.035 * (1. - t).powi(2) - aft * 0.062 * (1. - 2.2 * t).max(0.).powi(2),
            )
        };
        vec3(0.5 * beam * width, y, self.length * (s - 0.5 + delta))
    }

    /// Half-breadths at the waterline and deck, each in units of half-beam.
    /// The hull interpolates these offsets before scaling to metres.
    #[inline]
    pub fn hull_offsets(&self, station: f32) -> (f32, f32) {
        (offset(&WATER, station), offset(&DECK_EDGE, station))
    }

    /// Distance from the centreline to the deck edge.
    #[inline]
    pub fn deck_half_width(&self, station: f32) -> f32 {
        self.beam * 0.5 * offset(&DECK_EDGE, station)
    }

    /// Height of the deck at either side, before applying transverse camber.
    #[inline]
    pub fn deck_sheer(&self, station: f32) -> f32 {
        let r = 2. * (station - 0.46);
        self.freeboard * (1. + r * r * (0.178 + 0.037 * r))
    }

    /// Local position of the planking including its transverse crown.
    /// For points outside the sides the height stays at the deck edge.
    #[inline]
    pub fn deck_point(&self, station: f32, x: f32) -> Vec3 {
        let w = self.deck_half_width(station);
        let crown = 0.034 * w * (1. - (x / w).powi(2)).max(0.);
        vec3(
            x,
            self.deck_sheer(station) + crown,
            (station - 0.5) * self.length,
        )
    }

    /// Height above the deck of the main timber rail. This excludes the
    /// open handrails on the forecastle and quarterdeck.
    #[inline]
    pub fn rail_height(&self) -> f32 {
        (self.beam * 0.128).clamp(0.66, 1.2)
    }

    /// Lay out the battery along the hull.
    pub fn gunports(&self) -> Gunports {
        let (count, start, end, half_width, low, high) = match self.class {
            HullClass::Cutter => (3, 0.190, 0.793, 0.31, 1.040, 1.343),
            HullClass::Brig => (8, 0.115, 0.885, 0.47, 1.047, 1.334),
            HullClass::Frigate => (13, 0.125, 0.861, 0.59, 0.435, 0.703),
        };
        Gunports {
            count,
            start,
            spacing: (end - start) / (count - 1) as f32,
            half_width: half_width / self.length,
            low,
            high,
        }
    }

    /// Height above the planks that water must cross at either side.
    /// At a weather-deck gunport this is the sill, excluding the thin trim.
    pub fn bulwark_height(&self, station: f32) -> f32 {
        let ports = self.gunports();
        if ports.low >= 1. && ports.inside(station) {
            (ports.low - 1.) * self.freeboard
        } else {
            self.rail_height()
        }
    }

    /// Station of the tiller pivot or wheel.
    #[inline]
    pub fn helm_station(&self) -> f32 {
        match self.class {
            HullClass::Cutter => 0.947,
            HullClass::Brig => 0.839,
            HullClass::Frigate => 0.896,
        }
    }

    /// Locate deck fittings on the same surface used by the hull mesh.
    pub fn deck_layout(&self) -> DeckLayout {
        let at = |s| self.deck_point(s, 0.);
        let (grating, capstan, launch) = match self.class {
            HullClass::Cutter => (0.557, 0.17, None),
            HullClass::Brig => (0.580, 0.145, Some(0.419)),
            HullClass::Frigate => (0.716, 0.647, Some(0.392)),
        };
        let small = self.class == HullClass::Cutter;
        DeckLayout {
            grating: Grating {
                center: at(grating),
                length: self.beam * 0.247,
                width: self.beam * 0.226,
            },
            fore_grating: (self.class == HullClass::Frigate).then(|| Grating {
                center: at(0.138),
                length: 2.4,
                width: 2.3,
            }),
            capstan: at(capstan),
            capstan_scale: (self.beam / 9.).clamp(0.7, 1.13),
            companionway: at(if small { 0.676 } else { 0.956 }),
            companionway_size: if small { 1.16 } else { self.beam * 0.156 },
            binnacle: (!small).then(|| {
                let wheel_z = (self.helm_station() - 0.5) * self.length;
                at((wheel_z - 1.031) / self.length + 0.5)
            }),
            launch: launch.map(at),
        }
    }

    /// Height above the local planking for a shallow-water grid. Sample once
    /// when building the grid. Resolve solid footprints, leaving flow paths
    /// under the launch and the guns. Ignore small fittings and movable gear.
    pub fn deck_obstacle_height(&self, station: f32, x: f32) -> f32 {
        let p = self.deck_point(station, x);
        for mast in &self.masts {
            let dz = p.z - mast.at(p.y).z;
            // Mean radius of the foot collar. The 2 m barrier keeps water
            // out of the mast without a discontinuity of masthead height.
            let r = 1.24 * mast.heel_radius(self.beam);
            if x * x + dz * dz <= r * r {
                return 2.;
            }
        }
        let layout = self.deck_layout();
        let above = |base: Vec3, height: f32| (base.y + height - p.y).max(0.);
        let x = x.abs();
        for hatch in [Some(layout.grating), layout.fore_grating]
            .into_iter()
            .flatten()
        {
            let dx = x - hatch.width * 0.5;
            let dz = (p.z - hatch.center.z).abs() - hatch.length * 0.5;
            // The lattice and the heavier, taller coaming around it.
            if dx <= 0.078 && dz <= 0.081 {
                let rim = dx >= -0.078 || dz >= -0.081;
                return above(hatch.center, if rim { 0.264 } else { 0.2225 });
            }
        }
        let size = layout.companionway_size;
        if x <= size * 0.5 && (p.z - layout.companionway.z).abs() <= size * 0.405 {
            return above(layout.companionway, size * 0.501);
        }
        let scale = layout.capstan_scale;
        if x * x + (p.z - layout.capstan.z).powi(2) <= (0.45 * scale).powi(2) {
            return above(layout.capstan, 1.135 * scale);
        }
        if let Some(foot) = layout.binnacle
            && x <= 0.54
            && (p.z - foot.z).abs() <= 0.235
        {
            return above(foot, 1.215);
        }
        if let Some(c) = layout.launch {
            let length = self.length * 0.219;
            let breadth = length * 0.158;
            let dz = (p.z - c.z).abs() - length * 0.249;
            if x <= breadth * 0.72 && dz.abs() <= breadth * 0.062 {
                return above(c, breadth * 0.295);
            }
        }
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camber_meets_the_sheer_on_both_sides() {
        for class in HullClass::ALL {
            let spec = ShipSpec::new(class);
            for j in 0..=128 {
                let station = j as f32 / 128.;
                let w = spec.deck_half_width(station);
                let sheer = spec.deck_sheer(station);
                assert!(w > 0. && w < 0.5 * spec.beam);
                assert_eq!(spec.deck_point(station, -w).y, sheer);
                assert_eq!(spec.deck_point(station, w).y, sheer);
                let center = spec.deck_point(station, 0.);
                assert_eq!(center.y, sheer + 0.034 * w);
                assert_eq!(center.z, (station - 0.5) * spec.length);
            }
        }
    }

    #[test]
    fn only_weather_deck_guns_cut_the_bulwarks() {
        for class in HullClass::ALL {
            let spec = ShipSpec::new(class);
            let ports = spec.gunports();
            let sill = match class {
                HullClass::Cutter => 0.062,
                HullClass::Brig => 0.11985,
                HullClass::Frigate => spec.rail_height(),
            };
            for center in ports.centers() {
                for side in [-1., 1.] {
                    let half = ports.half_width * side;
                    assert!((spec.bulwark_height(center + half * 0.99) - sill).abs() < 1e-6);
                    assert_eq!(
                        spec.bulwark_height(center + half * 1.01),
                        spec.rail_height()
                    );
                }
            }
        }
    }

    #[test]
    fn water_clears_the_masts_and_runs_around_level_hatches() {
        for class in HullClass::ALL {
            let spec = ShipSpec::new(class);
            for mast in &spec.masts {
                let s = 0.5 + mast.at(spec.freeboard).z / spec.length;
                assert_eq!(spec.deck_obstacle_height(s, 0.), 2.);
            }
            let grate = spec.deck_layout().grating;
            let s = 0.5 + grate.center.z / spec.length;
            let top = |x| spec.deck_point(s, x).y + spec.deck_obstacle_height(s, x);
            assert!((top(0.) - grate.center.y - 0.2225).abs() < 1e-6);
            assert!((top(grate.width * 0.25) - top(0.)).abs() < 1e-6);
            assert!(top(grate.width * 0.5) > top(0.));
            assert_eq!(spec.deck_obstacle_height(s, grate.width * 0.5 + 0.1), 0.);
        }
    }
}
