//! Original, procedural hulls and working rigs. No external assets are needed.
//!
//! Everything is built in the ship's local frame (metres, Y up, -Z towards the
//! bow, origin amidships on the waterline). Draw double-sided indexed triangles.
//! Cache [`hull`] once per blueprint and LOD, then refresh a separate mesh for
//! the moving parts each time a visible vessel changes pose.
//!
//! ```
//! use glam::{Vec2, Vec3};
//! use shipwright::{Lod, Mesh, hull, rig};
//! use vessel::{HullClass, Ship, ShipSpec};
//!
//! let mut spec = ShipSpec::new(HullClass::Brig);
//! spec.sails.retain(|s| s.tier < 2);
//! let fixed = hull(&spec, Lod::Mid);
//! let mut ship = Ship::new(spec.into(), Vec3::ZERO, 0.);
//! ship.prepare(Vec2::new(9., -4.));
//! let mut moving = Mesh::default();
//! rig(&mut moving, &ship, Lod::Mid, 0.);
//! assert!(!fixed.indices.is_empty() && !moving.indices.is_empty());
//! ```

mod deck;
mod draw;
mod flags;
mod head;
mod hull;
mod paint;
mod pick;
mod rig;
mod sails;
mod standing;
mod transom;
mod watch;

pub use hull::Shell;
pub use paint::FleetPaint;
pub use transom::stern_lamps;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use vessel::ShipSpec;

/// Ordered from the weather deck out to the horizon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lod {
    /// Hero ship. Includes detail at arm's length on deck.
    Close,
    /// Nearby consorts. Retain galleries, guns, ratlines, braces and sheets.
    Mid,
    /// Distant ships. Keep the paint scheme, cut of the sails and main stays.
    Far,
    /// A few pixels across, where small rigging only causes aliasing.
    Horizon,
}

impl Lod {
    fn pick<T>(self, close: T, mid: T, far: T, horizon: T) -> T {
        match self {
            Lod::Close => close,
            Lod::Mid => mid,
            Lod::Far => far,
            Lod::Horizon => horizon,
        }
    }
}

/// GPU-ready vertex. Albedo is in linear RGB. The material tags are paint (0),
/// thin linen (1), cordage (2), metal (3), amber glass (4), bunting (5) and
/// exposed timber (6), plus the stern windows (7). The renderer reserves 8
/// for the shore. The optional [`FleetPaint`] slots are upperworks (9),
/// battery stripe (10), trim (11), ensign field (12), bundled cloth (13)
/// and ensign chevron (14). The two ensign slots use the bunting shader.
/// Canvas UV runs from the head to the foot, port to
/// starboard on a square sail and luff to leech on a fore-and-aft sail.
/// Timber UV is in metres, along and across the grain.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    pub material: f32,
    pub uv: [f32; 2],
}

/// Triangle list with 32-bit indices into a contiguous vertex stream.
#[derive(Debug, Default, Clone)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    // Only the close rig retains per-sail boundaries for picking. The
    // vertex payload and index streams stay identical across views.
    sail_ranges: Vec<std::ops::Range<usize>>,
    canvas: Vec<Option<(usize, [usize; 2])>>,
}

impl Mesh {
    /// Retain the backing storage when re-posing a rig.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.sail_ranges.clear();
        self.canvas.clear();
    }

    /// Unbundled cloth of a close rig, as a row-major UV grid. This
    /// permits surface effects to move with the same vertices as the rig.
    /// The returned dimensions count vertices, including both edges.
    pub fn canvas_mut(&mut self, index: usize) -> Option<(&mut [Vertex], [usize; 2])> {
        let (start, [nx, ny]) = (*self.canvas.get(index)?)?;
        Some((&mut self.vertices[start..start + nx * ny], [nx, ny]))
    }
}

/// Fixed parts of a ship, including spars which don't move and standing rigging.
pub fn hull(spec: &ShipSpec, lod: Lod) -> Mesh {
    let mut mesh = Mesh::default();
    let lines = hull::Lines::new(spec);
    lines.build(&mut mesh, lod);
    standing::build(&mut mesh, &lines, lod);
    transom::build(&mut mesh, &lines, lod);
    head::build(&mut mesh, &lines, lod);
    deck::build(&mut mesh, &lines, lod);
    if lod == Lod::Mid {
        watch::silhouettes(&mut mesh, &lines);
    }
    mesh
}

/// A good eye position for a camera looking forward, on the starboard side of
/// the helm. Negate X to take the other side.
pub fn quarterdeck(spec: &ShipSpec) -> Vec3 {
    hull::Lines::new(spec).eye()
}

/// A port-side lookout, forward of the shrouds and behind the arc swept
/// by the staysail's clew. The cutter has a particularly long staysail.
pub fn forecastle(spec: &ShipSpec) -> Vec3 {
    let (x, y, z) = match spec.class {
        vessel::HullClass::Cutter => (0.284, 1.80, 0.148),
        vessel::HullClass::Brig => (0.305, 2.32, 0.288),
        vessel::HullClass::Frigate => (0.315, 2.34, 0.309),
    };
    Vec3::new(-spec.beam * x, spec.freeboard + y, -spec.length * z)
}

/// Write the rig at its physical pose. Elapsed simulation time in seconds
/// drives small-scale flutter and crew motion. Heading, trim, reefing and
/// sail pressure come from the ship. Use the static hull's world transform.
pub fn rig(out: &mut Mesh, ship: &vessel::Ship, lod: Lod, time: f64) {
    out.clear();
    rig::build(out, ship, lod, time);
    flags::build(out, ship, lod, time);
    if lod == Lod::Close {
        watch::build(out, ship, time);
    }
}
