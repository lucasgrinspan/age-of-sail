//! A small palette of period pigments and materials shared by all LODs.

use glam::Vec3;
use vessel::HullClass;

#[derive(Clone, Copy, Debug)]
pub(super) struct Paint {
    pub rgb: Vec3,
    pub material: f32,
}

impl Paint {
    /// Decode an sRGB swatch at compile time with a cubic approximation.
    pub(super) const fn new(srgb: u32, material: f32) -> Self {
        const fn channel(bits: u32) -> f32 {
            let x = (bits & 255) as f32 / 255.;
            if x < 0.1 {
                x / 12.92 + 0.002 * x * x * 100.
            } else {
                x * (x * (0.305306 * x + 0.682171) + 0.012523)
            }
        }
        Self {
            rgb: Vec3::new(channel(srgb >> 16), channel(srgb >> 8), channel(srgb)),
            material,
        }
    }

    pub const fn solid(srgb: u32) -> Self {
        Self::new(srgb, 0.)
    }

    pub const fn flag(srgb: u32) -> Self {
        Self::new(srgb, 5.)
    }

    pub fn shade(self, intensity: f32) -> Self {
        Self {
            rgb: self.rgb * intensity,
            ..self
        }
    }
}

pub(super) const INK: Paint = Paint::solid(0x13191f);
pub(super) const TAR: Paint = Paint::solid(0x292628);
pub(super) const WALE: Paint = Paint::solid(0x292b32);
pub(super) const COPPER: Paint = Paint::new(0xa65537, 3.);
pub(super) const WET_COPPER: Paint = Paint::new(0x774634, 3.);
pub(super) const BRASS: Paint = Paint::new(0xe3a44d, 3.);
pub(super) const IRON: Paint = Paint::new(0x363942, 3.);
pub(super) const HOOP: Paint = Paint::new(0x585653, 3.);
pub(super) const LAMP: Paint = Paint::new(0xffb453, 4.);
// The renderer can replace these named paints per instance. Retain the
// stock albedo on every vertex for the player and uncustomised meshes.
pub(super) const GILT: Paint = Paint::new(0xf3c16b, 11.);
pub(super) const WHITE: Paint = Paint::solid(0xf0e1b9);
pub(super) const OXIDE: Paint = Paint::solid(0x94412e);
pub(super) const OAK: Paint = Paint::new(0x915330, 6.);
pub(super) const WALNUT: Paint = Paint::new(0x633527, 6.);
pub(super) const DECK: Paint = Paint::new(0xc8925f, 6.);
pub(super) const PINE: Paint = Paint::new(0xd49b57, 6.);
pub(super) const HEMP: Paint = Paint::new(0x9f7a53, 2.);
pub(super) const STAY: Paint = Paint::new(0x624f3e, 2.);
pub(super) const SCARLET: Paint = Paint::new(0xc73122, 12.);
pub(super) const IVORY: Paint = Paint::flag(0xffedc3);
pub(super) const BUNDLE: Paint = Paint::new(0xe6d0a5, 13.);
pub(super) const CHEVRON: Paint = Paint::new(0xffedc3, 14.);

/// A class is recognizable even if its topgallants are furled.
#[derive(Clone, Copy)]
pub(super) struct Livery {
    pub hull: Paint,
    pub stripe: Paint,
    pub cloth: Paint,
}

impl Livery {
    pub fn for_class(class: HullClass) -> Self {
        let (hull, stripe, cloth) = match class {
            HullClass::Cutter => (0x742f2c, 0xefd3a0, 0xefd5ae),
            HullClass::Brig => (0x193f52, 0xe6a047, 0xf5e3c1),
            HullClass::Frigate => (0x1b2b47, 0xe8b667, 0xefe0c0),
        };
        Self {
            hull: Paint::new(hull, 9.),
            stripe: Paint::new(stripe, 10.),
            cloth: Paint::new(cloth, 1.),
        }
    }
}

/// One palette per ship, in four linear RGBA8 vertex attributes. The fourth
/// components carry the three linen multipliers (204 = 1) and an enable bit.
/// This lets the fleet share identical meshes, right down to the gunports.
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FleetPaint {
    upperworks: [u8; 4],
    battery: [u8; 4],
    trim: [u8; 4],
    bunting: [u8; 4],
}

impl FleetPaint {
    const fn scheme(upperworks: u32, battery: u32, trim: u32, bunting: u32) -> Self {
        const fn color(srgb: u32) -> [u8; 4] {
            let c = Paint::solid(srgb).rgb;
            [
                (255. * c.x + 0.5) as u8,
                (255. * c.y + 0.5) as u8,
                (255. * c.z + 0.5) as u8,
                255,
            ]
        }
        Self {
            upperworks: color(upperworks),
            battery: color(battery),
            trim: color(trim),
            bunting: color(bunting),
        }
    }

    /// Pick stable pigments from a simulation ID. ID zero keeps the stock
    /// colours and the fleet's only bright scarlet ensign.
    pub fn for_ship(id: usize) -> Self {
        if id == 0 {
            return Self::default();
        }
        // Pair the field of each ensign with the paint scheme. Let the age
        // of the canvas vary independently from bleached to ochre-stained.
        const SCHEMES: [FleetPaint; 8] = [
            FleetPaint::scheme(0x25303b, 0xead6ad, 0xe4c087, 0x264d86),
            FleetPaint::scheme(0x802e29, 0xdc9146, 0xdea145, 0x343f6e),
            FleetPaint::scheme(0x214847, 0xf0dfbf, 0xdfb763, 0xf1d6ab),
            FleetPaint::scheme(0x2b3e54, 0xda973c, 0xebc174, 0xeedcb9),
            FleetPaint::scheme(0x172735, 0xb45237, 0xedd49a, 0x254f92),
            FleetPaint::scheme(0x853d2b, 0xecd09b, 0xeec881, 0x803847),
            FleetPaint::scheme(0x412825, 0xe1ac52, 0xe7ae68, 0x1f647c),
            FleetPaint::scheme(0x2b413f, 0x94654c, 0xdbbf8e, 0xd49d47),
        ];
        const LINEN: [[u8; 3]; 4] = [
            [205, 216, 235],
            [186, 190, 195],
            [188, 166, 145],
            [163, 134, 109],
        ];
        let h = (id as u32).wrapping_mul(0x9e37_79b9);
        let h = (h ^ (h >> 16)).wrapping_mul(0x85eb_ca6b);
        let mut scheme = SCHEMES[(h >> 29) as usize];
        let [r, g, b] = LINEN[((h >> 18) & 3) as usize];
        scheme.upperworks[3] = r;
        scheme.battery[3] = g;
        scheme.trim[3] = b;
        scheme
    }
}
