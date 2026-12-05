# Future

Things we've decided to do one day but not yet. Not the roadmap: when one is picked up it becomes a roadmap item
with its own plan, and its entry here is deleted. Newest at the bottom. Problems found along the way are in
[ISSUES.md](./ISSUES.md).

## Paid terrain data

*Added 2026-11-12.* For flight close to the ground, a buy only when that becomes real, not for the demo.

Today's terrain is Copernicus GLO-30 (rank 5 in the survey, roadmap item 17, done 2026-11-13). This entry is the
paid data after it, from
[TERRAIN_DATA_SURVEY.md](./items/17-terrain/TERRAIN_DATA_SURVEY.md):

- **Lido Surface Data NEXTView** (Lufthansa Systems + Intermap) if we need certified data: 6 m surface model,
  aviation-certified, with obstacles.
- Otherwise **Airbus WorldDEM Neo** (5 m) as the base map, with **Vantor Vivid Terrain** (0.5–4 m) for detail on
  specific routes.

These are the 2026 picks. By the time this is picked up, something better may exist (CO3D, a newer WorldDEM, a
certified competitor): redo the survey first and buy whatever is best then.

Before buying, ask the seller:

1. Can every node hold the data offline, on the device? Airbus's 2022 terms were online use only.
2. Is the licence perpetual or yearly?
3. May we share it between nodes and units?
4. Are there end-use conditions under Germany's satellite data law (SatDSiG)?

Whatever we buy, we still need obstacle and wire data and onboard terrain sensing. Check that the height reference
matches ours (geoid or ellipsoid).

## Terrain stored in the mesh

*Added 2026-11-13.* Now roadmap item 18: [MESH_DATA_PLAN.md](./items/18-mesh-data/MESH_DATA_PLAN.md) answers most of the
questions below (regions held per node by configuration, nearest holder by link, readiness before an operation, two
copies); the licence question stays open. Its first small form is in (TERRAIN_PLAN.md, item 17): one store node
holds GLO-30 for a region and makes the squares and the map's terrain for every other node, so the planner and the
map need no internet over the held region.

Hold the terrain data inside the mesh instead of fetching it from an outside service each time. Some nodes keep
large stores of it (not every node: the whole world is 589 GB for GLO-30 alone). Other nodes copy the parts they
need from those nodes over the mesh, not through outside API calls. Then the mesh still has terrain when it is cut
off from the internet, and a paid licence is downloaded once.

Open questions:

- Which nodes keep the large stores, and how much does each hold: the whole world, a theatre, a region?
- How does a node find the nearest node holding the area it needs?
- What does a vehicle keep on board for its own reach, and when does it fetch more?
- How are updates spread (a newer dataset, a paid layer over the free one)?
- Does a paid licence allow copying between nodes? See the seller questions above.

## Paid imagery

*Added 2026-11-14.* Drones hold imagery for their area, because they decide alone where links are jammed
([DATA_STRATEGY.md](./items/18-mesh-data/DATA_STRATEGY.md)). Today's choice is the best that is free: Sentinel-2 at
10 m everywhere, open national orthophotos where they exist. At 10 m a car is one pixel and a building a few, so an
onboard model reading the ground (a landing site, a target, a road blocked) wants sub-metre imagery. Maybe later:

- Commercial high-resolution imagery (30–50 cm), bought per theatre, e.g. Maxar/Vantor, Airbus Pléiades Neo, Planet
  (daily ~3 m, sharper on tasking).
- What to ask a seller first: may it be held offline, copied between our nodes and carried on aircraft that may be
  lost; how fresh; the price per km² for a theatre and for a corridor.

## Learning in the route planner

*Added 2026-11-15.* Not RL in place of the search: the model is known and the cost adds up along the path, so the
multi-label A\* + MINCO already finds the proven optimum and keeps keep-outs as hard limits, which a learned policy
can't. Where learning could help, in this order:

1. **Performance model from flight logs** (supervised): the route is only as good as the tables it optimises.
2. **Forecast uncertainty**: plan against a weather ensemble and keep replanning, not RL.
3. **A learned heuristic** to order the search, keeping today's bound for the cut-off; only if planning time
   becomes the bottleneck.
