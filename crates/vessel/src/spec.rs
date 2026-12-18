//! Hull and rig blueprints shared by physics and procedural geometry.
//!
//! A hull's origin is amidships on the design waterline. The bow points down
//! -Z, +X goes to starboard, +Y is up. All distances are in metres.

use super::PointLoad;
use glam::{Vec2, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HullClass {
    Cutter,
    Brig,
    Frigate,
}

impl HullClass {
    pub const ALL: [Self; 3] = [Self::Cutter, Self::Brig, Self::Frigate];

    pub fn name(self) -> &'static str {
        match self {
            Self::Cutter => "Cutter",
            Self::Brig => "Brig",
            Self::Frigate => "Frigate",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MastSpec {
    /// Mast centre at the design waterline.
    pub z: f32,
    /// Masthead above water.
    pub height: f32,
    /// Aft displacement per metre of rise.
    pub rake: f32,
}

impl MastSpec {
    fn new(z: f32, height: f32, rake: f32) -> Self {
        Self { z, height, rake }
    }

    pub fn at(&self, y: f32) -> Vec3 {
        Vec3::new(0.0, y, self.z + self.rake * y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SailKind {
    Square,
    Gaff,
    Jib,
}

#[derive(Debug, Clone)]
pub struct SailSpec {
    pub name: &'static str,
    pub kind: SailKind,
    /// Index into [ShipSpec::masts].
    pub mast: usize,
    /// Neutral corners [top port, top starboard, bottom starboard, bottom port].
    /// For fore-and-aft rigs read "port" as "luff" and "starboard" as "leech".
    /// A triangle repeats the peak in both top slots.
    pub corners: [Vec3; 4],
    pub area: f32,
    /// Maximum absolute brace or sheet rotation in radians.
    pub limit: f32,
    /// Order in which sail is made as the captain asks for more canvas.
    pub tier: u8,
}

impl SailSpec {
    pub fn new(
        name: &'static str,
        kind: SailKind,
        mast: usize,
        corners: [Vec3; 4],
        limit: f32,
        tier: u8,
    ) -> Self {
        let [a, b, c, d] = corners;
        let area = 0.5 * (a - c).cross(b - d).length();
        Self {
            name,
            kind,
            mast,
            corners,
            area,
            limit,
            tier,
        }
    }

    /// A yard pivots about its middle, a boom about its gooseneck and a
    /// headsail about its stay. Positive rotation corresponds to +Y.
    pub fn corners_at(&self, angle: f32) -> [Vec3; 4] {
        self.posed_corners(angle, 1.)
    }

    /// Corner locations at the requested trim and exposed fraction. Square
    /// sail gathers to its yard, gaff canvas to the boom, jib to its stay.
    pub fn posed_corners(&self, angle: f32, set: f32) -> [Vec3; 4] {
        self.pose(angle, set).0
    }

    pub(super) fn pose(&self, angle: f32, set: f32) -> ([Vec3; 4], Vec2) {
        let [a, b, c, d] = self.corners;
        let (s, c0) = angle.sin_cos();
        let set = set.clamp(0., 1.);
        let turn = |p: Vec3, pivot: Vec3| {
            let r = p - pivot;
            pivot + Vec3::new(c0 * r.x + s * r.z, r.y, c0 * r.z - s * r.x)
        };
        match self.kind {
            SailKind::Square => {
                let head = 0.5 * (a + b);
                let foot = 0.5 * (c + d);
                let a = turn(a, head);
                let b = turn(b, head);
                (
                    [a, b, b.lerp(turn(c, foot), set), a.lerp(turn(d, foot), set)],
                    Vec2::new(-s, -c0),
                )
            }
            SailKind::Gaff => {
                let b = turn(b, a);
                let c = turn(c, d);
                ([d.lerp(a, set), c.lerp(b, set), c, d], Vec2::new(c0, -s))
            }
            SailKind::Jib => (
                [a, turn(b, a), d.lerp(turn(c, d), set), d],
                Vec2::new(c0, -s),
            ),
        }
    }
}

/// Tunable game handling. Values here change physical coefficients, never
/// prescribe a course, speed, or manoeuvre outcome.
#[derive(Debug, Clone, Copy)]
pub struct Handling {
    /// Low-speed longitudinal response. 1 uses physical acceleration.
    pub acceleration: f32,
    /// Wave-making drag knee in m/s.
    pub hull_speed: f32,
    /// Equivalent rudder area in square metres.
    pub rudder_area: f32,
    /// Maximum wheel travel in radians.
    pub helm_limit: f32,
    /// Time to make all plain sail from bare poles.
    pub hoist_time: f32,
    /// Angular speed of the yards in rad/s.
    pub brace_rate: f32,
}

/// A blueprint is shared between identical vessels. Customize it before
/// construction to refit the rig, alter rudder authority or change displacement.
#[derive(Debug, Clone)]
pub struct ShipSpec {
    pub class: HullClass,
    pub length: f32,
    pub beam: f32,
    pub draft: f32,
    pub freeboard: f32,
    /// Design displacement in kg.
    pub mass: f32,
    /// Additional cargo, ballast or topweight beyond the design displacement.
    pub loads: Vec<PointLoad>,
    pub bowsprit: Vec3,
    pub masts: Vec<MastSpec>,
    pub sails: Vec<SailSpec>,
    pub handling: Handling,
}

impl ShipSpec {
    pub fn new(class: HullClass) -> Self {
        match class {
            HullClass::Cutter => Self::cutter(),
            HullClass::Brig => Self::brig(),
            HullClass::Frigate => Self::frigate(),
        }
    }

    pub fn sail_area(&self) -> f32 {
        self.sails.iter().map(|s| s.area).sum()
    }

    fn square(
        &mut self,
        mast: usize,
        name: &'static str,
        tier: u8,
        foot: (f32, f32),
        head: (f32, f32),
    ) {
        let offset = Vec3::Z * (0.06 * self.beam);
        let yard = |(y, w): (f32, f32)| {
            let mid = self.masts[mast].at(y) - offset;
            let half = Vec3::X * (0.5 * w);
            (mid - half, mid + half)
        };
        let (a, b) = yard(head);
        let (d, c) = yard(foot);
        self.sails.push(SailSpec::new(
            name,
            SailKind::Square,
            mast,
            [a, b, c, d],
            56.0_f32.to_radians(),
            tier,
        ));
    }

    fn gaff(
        &mut self,
        mast: usize,
        name: &'static str,
        throat: f32,
        peak: f32,
        tack: f32,
        foot: f32,
    ) {
        let post = |y| self.masts[mast].at(y) + Vec3::Z * (0.038 * self.beam);
        let a = post(throat);
        let b = a + Vec3::new(0., peak - throat, 0.78 * foot);
        let d = post(tack);
        let c = d + Vec3::new(0., 0.035 * foot, foot);
        self.sails.push(SailSpec::new(
            name,
            SailKind::Gaff,
            mast,
            [a, b, c, d],
            68.0_f32.to_radians(),
            0,
        ));
    }

    fn jib(&mut self, name: &'static str, tier: u8, top: f32, tack: Vec3, clew: (f32, f32)) {
        let head = self.masts[0].at(top) - Vec3::Z * (0.115 * self.beam);
        let clew = Vec3::new(0., clew.0, clew.1);
        self.sails.push(SailSpec::new(
            name,
            SailKind::Jib,
            0,
            [head, head, clew, tack],
            72.0_f32.to_radians(),
            tier,
        ));
    }

    fn cutter() -> Self {
        let mut hull = Self {
            class: HullClass::Cutter,
            length: 15.6,
            beam: 4.5,
            draft: 2.0,
            freeboard: 1.55,
            mass: 57_000.,
            loads: Vec::new(),
            bowsprit: Vec3::new(0., 3.2, -13.),
            masts: vec![MastSpec::new(-2.3, 20., 0.05)],
            sails: Vec::with_capacity(4),
            handling: Handling {
                acceleration: 7.5,
                hull_speed: 8.7,
                rudder_area: 3.5,
                helm_limit: 33.0_f32.to_radians(),
                hoist_time: 1.65,
                brace_rate: 1.6,
            },
        };
        hull.gaff(0, "Mainsail", 12., 14.15, 3.96, 9.);
        hull.jib("Staysail", 0, 12.6, Vec3::new(0., 2.35, -7.9), (3.1, -2.7));
        hull.jib("Jib", 1, 19.63, hull.bowsprit, (3.65, -7.7));
        hull.square(0, "Topsail", 2, (14.35, 9.), (18.75, 6.));
        hull
    }

    fn brig() -> Self {
        let mut hull = Self {
            class: HullClass::Brig,
            length: 29.,
            beam: 8.2,
            draft: 3.65,
            freeboard: 2.55,
            mass: 410_000.,
            loads: Vec::new(),
            bowsprit: Vec3::new(0., 6.5, -24.),
            masts: vec![MastSpec::new(-8., 30., 0.02), MastSpec::new(4.8, 33., 0.04)],
            sails: Vec::with_capacity(9),
            handling: Handling {
                acceleration: 10.,
                hull_speed: 10.4,
                rudder_area: 16.0,
                helm_limit: 34.0_f32.to_radians(),
                hoist_time: 3.05,
                brace_rate: 1.12,
            },
        };
        hull.jib("Jib", 1, 22.8, hull.bowsprit, (7.1, -14.45));
        hull.jib(
            "Fore staysail",
            0,
            14.8,
            Vec3::new(0., 4.3, -15.25),
            (5.05, -8.9),
        );
        hull.square(0, "Fore course", 1, (4.85, 14.4), (13.6, 13.5));
        hull.square(0, "Fore topsail", 0, (14.4, 12.6), (22.2, 9.45));
        hull.square(0, "Fore topgallant", 2, (22.9, 8.55), (27., 6.3));
        hull.square(1, "Main course", 1, (5., 16.), (15., 15.));
        hull.square(1, "Main topsail", 0, (15.8, 14.), (24.5, 10.5));
        hull.square(1, "Main topgallant", 2, (25.2, 9.5), (29.7, 7.));
        hull.gaff(1, "Spanker", 12., 14., 5., 10.);
        hull
    }

    fn frigate() -> Self {
        let mut hull = Self {
            class: HullClass::Frigate,
            length: 44.,
            beam: 11.8,
            draft: 5.,
            freeboard: 4.1,
            mass: 1_280_000.,
            loads: Vec::new(),
            bowsprit: Vec3::new(0., 10., -37.),
            masts: vec![
                MastSpec::new(-12.5, 44., 0.01),
                MastSpec::new(2.8, 47., 0.03),
                MastSpec::new(14.6, 36., 0.04),
            ],
            sails: Vec::with_capacity(13),
            handling: Handling {
                acceleration: 11.,
                hull_speed: 12.1,
                rudder_area: 36.,
                helm_limit: 34.0_f32.to_radians(),
                hoist_time: 3.85,
                brace_rate: 0.92,
            },
        };
        hull.jib("Jib", 1, 33., hull.bowsprit, (10.8, -22.15));
        hull.jib(
            "Fore staysail",
            0,
            22.4,
            Vec3::new(0., 6.6, -22.85),
            (7.6, -13.9),
        );
        hull.square(0, "Fore course", 1, (6.9, 22.3), (20.5, 20.5));
        hull.square(0, "Fore topsail", 0, (21.4, 19.5), (32.6, 14.));
        hull.square(0, "Fore topgallant", 2, (33.5, 13.), (40., 10.2));
        hull.square(0, "Fore royal", 3, (40.55, 9.3), (42.8, 7.4));
        hull.square(1, "Main course", 1, (7., 24.), (22., 22.));
        hull.square(1, "Main topsail", 0, (23., 21.), (35., 15.));
        hull.square(1, "Main topgallant", 2, (36., 14.), (43., 11.));
        hull.square(1, "Main royal", 3, (43.55, 10.), (46., 8.));
        hull.square(2, "Mizzen topsail", 1, (17.8, 14.), (26.95, 11.));
        hull.square(2, "Mizzen topgallant", 2, (27.7, 10.), (33.85, 7.));
        hull.gaff(2, "Spanker", 15., 17., 7., 10.);
        hull
    }
}
