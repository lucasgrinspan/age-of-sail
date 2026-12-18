# Shipwright

Procedural Age of Sail geometry for the `vessel` simulation. Rust builds every
surface, fitting, piece of cloth and crew member. The crate has no renderer,
asset loader or file I/O. See the [runnable example](src/lib.rs) for a brig
refitted without its highest sails.

## Rendering a ship

1. Choose a `vessel::ShipSpec`. Edit its sail inventory before constructing a
   ship. Keep the mast indices valid and order masts from bow to stern.
2. Cache `hull(&spec, lod)` by shared blueprint and level of detail. This mesh
   includes the standing rigging and can be instanced across a fleet.
3. Call `rig(&mut scratch, &ship, lod, simulation_seconds)` for each visible
   pose. It clears and reuses the output buffers. The number of vertices
   changes as the crew makes or reduces sail.
4. Draw both meshes with the same rigid transform. Local units are metres,
   the origin lies amidships at the design waterline, Y points up, X to
   starboard and negative Z forward. The camera anchors `quarterdeck` and
   `forecastle` use this frame too.

Use `Shell::new(&spec)` to query the starboard side of the close hull at an
arbitrary station and ordinate. Negate X for port. This follows the triangular
skin from keel to rail and bridges open gunports. It is also the basis for
the renderer's moving contact line.

Use double-sided triangle lists, 32-bit indices and a 48-byte [vertex](src/lib.rs).
Position, normal and linear RGB each occupy three floats. The next float tags
the material. The last two floats encode UV. On sails U spans port to starboard
or luff to leech and V runs from head to foot. Both are normalized. Timber uses
metres, with the first coordinate along the grain.

| Material | Surface |
| --- | --- |
| 0 | Paint and opaque surfaces |
| 1 | Single-layer canvas |
| 2 | Hemp and tarred cordage |
| 3 | Iron, copper or brass |
| 4 | Lantern glass |
| 5 | Bunting |
| 6 | Timber |
| 7 | Stern and quarter gallery windows |
| 8 | Reserved for the renderer's shoreline |
| 9 | Painted upperworks |
| 10 | Battery stripe |
| 11 | Gilded trim |
| 12 | Ensign and pennant field |
| 13 | Bundled canvas |
| 14 | Contrasting stripe on bunting |

Use `FleetPaint::for_ship(id)` as a per-instance attribute on both draws.
Pass a stable simulation ID before visibility culling or draw sorting.
ID zero keeps the flagship's stock colours. Other ships combine one of
eight paint schemes with one of four linen tones. The palette occupies
16 bytes per instance and works with the same mesh at each detail level.
The [vertex shader](../../src/render/shaders/ship.wgsl) applies it in
both the main and reflected views. Without palette support, use each
vertex's own colour and treat 12 and 14 as bunting, 9–11 and 13 as paint.

## Where the shapes come from

The [hull](src/hull.rs) and deck-water solver share the
[lines and fitting positions](../vessel/src/lines.rs) in `ShipSpec`.
Stations run from the bow at 0 to the transom at 1. `deck_point(station, x)`
includes the sheer and transverse camber. `deck_obstacle_height` measures
local obstructions above that surface. Close and mid-distance hulls insert
stations at the edges of each gunport. The cutter and brig carry open
batteries with low sills. The frigate's battery sits below the deck.

The [fixed rig](src/standing.rs) fits mast caps to the sail plan.
[Moving spars](src/rig.rs) and the [cloth](src/sails.rs) use the same
`SailSpec::posed_corners` as the force solver. Signed pressure sets the
belly. The cloth curves around the shrouds and fore stay, then ripples as
the sail loses pressure. Corners stay on their physical attachment points.
Reefed fabric gathers at the yard, stay or boom. [Flags](src/flags.rs)
follow the local apparent wind. The [watch](src/watch.rs) braces against
heel, turns the helm and hauls when the order changes at its own mast.

The cloth and figure animation are visual approximations. They do not feed
forces back into the solver. Clearance rules cover the common sail plans
without a general cloth or rope collision solver. Extreme independent trim
and custom rigs can still produce intersections. Recheck camera clearance
after changing a mast, boom or hull dimension.

## Fleet detail

Approximate triangles per stock ship at full sail, including the moving rig.
A partly reefed rig may include both exposed cloth and bound bundles.

| Level | Cutter | Brig | Frigate | Retained detail |
| --- | ---: | ---: | ---: | --- |
| Close | 17,800 | 31,900 | 35,800 | Crew, fittings, galleries, guns, reef points, rigging |
| Mid | 3,500 | 5,200 | 6,300 | Static crew, cut ports, galleries, shrouds, sheets, sail camber |
| Far | 410 | 566 | 686 | Ports, stern windows, stays, yards, coarse sail camber |
| Horizon | 102 | 118 | 132 | Hull colours, masts and one or two triangles per exposed sail |

Run `cargo test -p shipwright` from the workspace. The tests check the GPU
layout, triangle budgets, camera clearance, finite indexed geometry, storage
reuse, changes of pressure and independent sail refits.

## Design references

The models and paint schemes are original stylizations. The
[Sherborne cutter plan](https://www.rmg.co.uk/collections/objects/rmgc-object-387187),
[Cruizer-class brig framing profile](https://prints.rmg.co.uk/products/plan-showing-the-framing-profile-disposition-for-72-of-the-cruizer-class-1797-all-launched-betwe-j4148)
and [Mermaid frigate model](https://prints.rmg.co.uk/products/model-of-the-mermaid-1784-warship-frigate-32-guns-l2414-004)
from Royal Museums Greenwich informed their proportions. David Steel's
[The Elements and Practice of Rigging and Seamanship (1794)](https://whalesite.org/anthology/1794_Steel_Elements_and_Practice.htm)
provided context for spars, braces and the leads of the running rigging.
