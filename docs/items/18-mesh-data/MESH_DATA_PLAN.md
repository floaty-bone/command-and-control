# Data held in the mesh: node roles, storage and compute

*Outlined 2026-11-13. Roadmap item 18, after item 17 (terrain).* This records the design agreed with the user; it is
planned in full (every step designed, choices for the user) before work starts, like every item.

## The rule

The internet can be cut from **every** node. Nodes use it while it's there (weather and other outside data that
matters), but critical data, terrain first, must stay available without it. The mesh mixes very different machines:
drones, operator laptops and tablets, and big machines (servers, even supercomputers). Some are storage and compute
nodes: they hold data for everyone and do heavy work for others. What one holds is a matter of configuration: this
dev PC holds Morocco (about 7 GB of GLO-30) because of its disk and connection, and the same code holds a theatre or
the world on a machine that can.

## 1. Data, by what happens when the internet is cut

| Kind | Examples | With the internet cut |
| ---- | -------- | --------------------- |
| Critical, slow to change | terrain, coastline and basemap, airfields, obstacles, zones, vehicle models | Must already be inside the mesh: it can't be fetched after the cut. A pre-positioning problem, not a storage one. |
| Perishable, from outside | weather, NOTAMs, lightning, AIS | The last copy kept and its age shown; a forecast stays useful for hours, less and less; the drones' own measurements (wind) become the source; the planner's margins widen with age. |
| Made by the mesh | tracks, orders, routes, alerts | Never needed the internet. |

## 2. Same language, different software per role

Every node speaks the same language; each kind of node is its own build.

**Shared, in one core crate (`c2-core`)**, because it must be identical for nodes to understand and trust each other:
the wire protocol and data model (the proto files), identity and trust (keys, certificates, revocation), how nodes
sync and fetch from each other, and how data is named and checked (object ids). Two copies of this would drift and
break the mesh in subtle ways.

**Not shared: the jobs.**

| | Drone (edge) | Operator laptop / tablet | Store / compute |
| - | ------------ | ------------------------ | --------------- |
| Priority | Never fail, predictable, small | Responsive, shows everything | Throughput, capacity |
| Memory and disk | Fixed, bounded | Moderate | Terabytes, grows |
| Holds | What its reach needs, at full precision | The operation's area and its overviews | Whole regions in full |
| Contains | Own state, reach data, planner, guard, link | The operator's picture, the browser's API, planning on request | Bulk data, history, heavy jobs, outside fetchers |
| Must not contain | Storage server, history, TAK / Lattice gateways, outside fetchers | Region storage (by default) | Flight logic |
| Certification, attack surface | Matters most: every line on board must be justified and defended | Medium | Behind the mesh |

A role build takes only the modules it needs, chosen at compile time (Cargo features), not runtime flags: the drone
build physically doesn't contain the store or the gateways. Store and compute speak the protocol at their edge and
inside may be whatever suits the job (a real database, an object store, several machines behind one node identity).

The drone already has the right layering: the flight controller's firmware on the microcontroller (safety-critical,
separate code), the node on the companion computer, the agent beside it (optional).

*Today:* `c2-node` is one program made different by flags (`--terrain-store`, `--history`, `--cot-tcp`, the
gateway lease, the agent). Fine for building fast; this item ends it.

## 3. Nodes announce what they can do and hold

Each node publishes its capabilities: storage (how much, which regions and datasets it holds), compute (cores, GPU,
model), links (to which peers, how good; whether it has internet now), power (mains or battery). Roles follow from
that; nothing is hard-wired to a node's name. The terrain store's `TerrainStore` (regions held / wanted) is the first
piece of this.

## 4. Data moves down the tiers, like a cache

Drone ← operator laptop ← store ← internet. A node needing something asks the nearest holder, by link quality not
distance; the internet only fills the stores.

- **At least two copies of critical data**, on different nodes: losing the store node doesn't take the terrain.
- **Big transfers never starve commands**: in pieces, resumable, at low priority, timed by the link (the 5 s object
  fetch in ISSUES.md).

## 5. Readiness before an operation

Before an operation the system works out what each node will need (the operation's area and margins, each drone's
reach, its diverts), loads it ahead (like an airline's navigation database loaded before flight), and shows the
operator a check per node: `BRAVO-2  terrain ✓ · airfields ✓ · weather 2 h old`. "Will this still work if the
internet is cut?" is seen before launch, not found out after.

## 6. Compute nodes, bounded

Heavy jobs go to a capable node (250 km reach fields, route sweeps, overviews, decoding forecasts); results come back
as objects, kept and reused. Every node keeps a simpler answer of its own: a drone's planner and guard never depend on
a compute node, any more than on the internet. The big machine makes things better; it is never required.

## Sizes (why "regions held", never "everything")

GLO-30's heights alone are 589 GB for the world; with the error map and masks kept (88 MB a tile measured, 26,450
tiles) about 2.3 TB. Even a 500 GB laptop holds regions. The design is always "which regions does this node hold".

## Testable on one PC

- A **no-internet switch** on every node, refusing outside fetches, so the cut is tested at will.
- **Test meshes with different caps** (a laptop of 2 GB, a store with everything) show the tiers on one machine.
- **Morocco stands in for everything**: the full set later is configuration, not new code.

## Steps (outline; designed in full when planned)

1. **Core and role builds**: `c2-core` (protocol, sync, identity, objects) split out; edge, operator, store and compute
   builds by Cargo features; the drone build's size and memory measured to prove the line holds; the demo's nodes on
   their role builds.
2. **Capabilities and holdings announced**; the no-internet switch.
3. **Finding the nearest holder; transfers in pieces**, resumable, low priority, timed by the link.
4. **Two copies of critical data**; a store lost and the mesh still holding everything.
5. **Readiness**: what each node needs for an operation, loaded ahead, the check per node.
6. **Perishable data aged**: weather kept and its age carried into the planner's margins; drones' measurements.
7. **Compute offload**: heavy jobs to a capable node, a simpler local answer always kept.

## Related

[TERRAIN_PLAN.md](../17-terrain/TERRAIN_PLAN.md) (the store node, step 5: the map's terrain with no internet),
[FUTURE.md](../../FUTURE.md) (*Terrain stored in the mesh*), [ISSUES.md](../../ISSUES.md) (object fetch timeout; the rest of
the map from the internet).
