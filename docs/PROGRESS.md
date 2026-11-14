# Progress

What's been built against the [Lattice benchmark](./reference/LATTICE_BENCHMARK.md). Updated with every
step. This page is the one-glance status; each roadmap item's folder in [items/](./items/) holds its plan and its log
(what was built, how it was checked, the fixes along the way). How to run it all: [RUNNING.md](./RUNNING.md).

**How it is built:** [architecture/](./architecture/README.md) holds the diagrams (the five architecture views and
the system map, as of commit 2f7f953), [ARCHITECTURE.md](./architecture/ARCHITECTURE.md) (the target
design; node core phases 1–6 have built it on the PC, phase 7 waits for the board) and
[DATA_SOURCES.md](./architecture/DATA_SOURCES.md).

**Now:** Roadmap item 15, route planning, is done (2026-11-11): all 17 steps of [ROUTE_PLANNING_PLAN.md](./items/15-route-planning/ROUTE_PLANNING_PLAN.md), through the agent choosing compromises (Qwen3.5 4B: Look in both roles) and the flight controller's monitors. Still off for path-planning development: `weather_constraints` and `fuel_limits` (and the simulator's `FUEL_LIMITS`), to be switched back on. **Item 16, fleet coordination, planned (2026-11-11):** [FLEET_PLAN.md](./items/16-fleet/FLEET_PLAN.md), six steps designed, the user's choices taken; survey in [FLEET_SURVEY.md](./items/16-fleet/FLEET_SURVEY.md). Next: step 1 (bids; weather and fuel limits back on). **MINCO refinement added to the planner (2026-11-12):** [MINCO_PLAN.md](./items/15-route-planning/MINCO_PLAN.md). **Item 17, terrain (GLO-30), done (2026-11-13):** the planner and the map read Copernicus GLO-30 from a store node, every zoom of the map from the page's node, so with the internet cut the held region (Morocco) plans and draws as before; `npm run check:terrain` checks they read one terrain. Committed with the uncommitted item 16 and long-route work its files were mixed with. **Item 19, critical data, done (2026-11-14):** every source in a tier with its limit; terrain signed as an edition by a node with the data right, checked by every node it reaches and wherever it is held, a bad copy fetched again; the next edition loaded ahead and switched in when whole; events kept to their end, old data said; each asset's data by tier at a glance; data carried on a file and loaded with no internet (`--no-internet`, `c2-node data export/import`). Weather stays off in the planner meanwhile. **Data strategy and item 18 planned (2026-11-14):** [DATA_STRATEGY.md](./items/18-mesh-data/DATA_STRATEGY.md) (every layer, static to perishable, its whole life); two safety fixes first (a missing GLO-30 tile was read as sea; sources other than terrain were taken unsigned); [MESH_DATA_PLAN.md](./items/18-mesh-data/MESH_DATA_PLAN.md) seven steps, the order gate first (warns, the operator confirms), bulk never over a radio, then no centre (a group cut off from every store keeps operating: stores fetch first, standby laptops fetch weather when no store is heard, editions named by their upstream run so split halves merge), role builds last. **Step 1 done:** an order whose asset doesn't hold its terrain along the route asks the operator to confirm (Give anyway), says "Data short" until loaded; a Data column on the Assets table; storage caps removed (the user). **Step 2 done:** objects travel in 64 KiB pieces at the lowest priority, resumable, each timed by the link; the On board line says how fast and how long; over a slow link a new terrain edition no longer lets go every square held. Next: step 3 (links by class).

---

## Roadmap

| # | Item | Plan | Log | Status |
| - | ---- | ---- | --- | ------ |
| 1 | Adversary picture: tracks + disposition | [ADVERSARY_PICTURE_PLAN.md](./items/01-adversary-picture/ADVERSARY_PICTURE_PLAN.md) | [LOG](./items/01-adversary-picture/LOG.md) | ✅ Done (6/6) |
| 2 | Zones and breach alerts | [ZONES_PLAN.md](./items/02-zones/ZONES_PLAN.md) | [LOG](./items/02-zones/LOG.md) | ✅ Done (6/6) |
| 3 | Real tasking vocabulary (catalog, orbit/search/investigate, cancel, failure) | [TASKING_PLAN.md](./items/03-tasking/TASKING_PLAN.md) | [LOG](./items/03-tasking/LOG.md) | ✅ Done (6/6) |
| 4 | Asset health done properly (online/offline, component health, alerts, FOV) | [HEALTH_PLAN.md](./items/04-asset-health/HEALTH_PLAN.md) | [LOG](./items/04-asset-health/LOG.md) | ✅ Done (6/6) |
| 5 | Operator decisions on tracks (threat, merge/split, search/filter) | [TRACK_DECISIONS_PLAN.md](./items/05-track-decisions/TRACK_DECISIONS_PLAN.md) | [LOG](./items/05-track-decisions/LOG.md) | ✅ Done (6/6) |
| 6 | Media (thumbnails, live video) | [MEDIA_PLAN.md](./items/06-media/MEDIA_PLAN.md) | [LOG](./items/06-media/LOG.md) | ✅ Done (6/6) |
| 7 | Workspace: a professional tool (tables, panel tabs, status bar, keyboard) | [WORKSPACE_PLAN.md](./items/07-workspace/WORKSPACE_PLAN.md) | [LOG](./items/07-workspace/LOG.md) | 🟡 3/6 (step 3 dropped) |
| 8 | Missions: orders that wait for the link, audit trail, teams, scheduled orders, rules | [MISSIONS_PLAN.md](./items/08-missions/MISSIONS_PLAN.md) | [LOG](./items/08-missions/LOG.md) | ✅ Done (6/6) |
| 9 | The agent: orders in plain words, plans approved, outcomes carried through | [AGENT_PLAN.md](./items/09-agent/AGENT_PLAN.md) | [LOG](./items/09-agent/LOG.md) | ✅ Done (6/6) |
| 10 | An agent with any node: optional, shipped and run by the node | [NODE_AGENT_PLAN.md](./items/10-node-agent/NODE_AGENT_PLAN.md) | [LOG](./items/10-node-agent/LOG.md) | ✅ Done (6/6) |
| 11 | The sensor picture: uncertainty, supplies, range rings, signals and bearings, points of interest | [SENSOR_PICTURE_PLAN.md](./items/11-sensor-picture/SENSOR_PICTURE_PLAN.md) | [LOG](./items/11-sensor-picture/LOG.md) | ✅ Done (6/6) |
| 12 | Identity: transponders and IFF, alternate IDs, emergency / starred / exercise flags, NATO symbols | [IDENTITY_PLAN.md](./items/12-identity/IDENTITY_PLAN.md) | [LOG](./items/12-identity/LOG.md) | ✅ Done (6/6) |
| 13 | Data sources: outside data plugged in by configuration; energy, telecoms, air, sea, space, hazards, cameras; a Layers menu | [DATA_SOURCES_PLAN.md](./items/13-data-sources/DATA_SOURCES_PLAN.md) | [LOG](./items/13-data-sources/LOG.md) | 🟡 1/7 (paused for item 14) |
| 14 | Weather: GFS and ECMWF grids, the ICAO briefing and storm cells, held by each asset's node for its reach and terrain; a Windy-like view, a sounding anywhere | [WEATHER_PLAN.md](./items/14-weather/WEATHER_PLAN.md) | [LOG](./items/14-weather/LOG.md) | ✅ (steps 1–4, 6; step 5 became item 15) |
| 15 | Route planning: aviation-grade 4D trajectory optimisation through weather and terrain on the asset's node, from each vehicle's performance model; the route checked as data changes | [ROUTE_PLANNING_PLAN.md](./items/15-route-planning/ROUTE_PLANNING_PLAN.md) | [LOG](./items/15-route-planning/LOG.md) | ✅ Done (17/17) |
| 16 | Fleet coordination: who goes (priced by each asset's own planner), many jobs across a team, our own aircraft kept apart in 4D and in flight, work handed on | [FLEET_PLAN.md](./items/16-fleet/FLEET_PLAN.md) | [LOG](./items/16-fleet/LOG.md) | 📝 Planned (0/6) |
| 17 | Terrain: Copernicus GLO-30 for the planner and the map, held by a store node (Morocco in full) | [TERRAIN_PLAN.md](./items/17-terrain/TERRAIN_PLAN.md) | [LOG](./items/17-terrain/LOG.md) | ✅ Done (5/5) |
| 18 | Data held in the mesh: critical data with the internet cut from every node; same language, a build per role (drone, operator, store, compute); holdings announced, nearest holder, two copies, readiness, no centre (a cut group keeps going) | [MESH_DATA_PLAN.md](./items/18-mesh-data/MESH_DATA_PLAN.md) | [LOG](./items/18-mesh-data/LOG.md) | 🟡 2/7 |
| 19 | Critical data: sources in tiers (static, cycled, updated, event, perishable), signed editions verified where held, next editions loaded ahead, perishable data aged, readiness per tier, data carried on a file | [CRITICAL_DATA_PLAN.md](./items/19-critical-data/CRITICAL_DATA_PLAN.md) | [LOG](./items/19-critical-data/LOG.md) | ✅ Done (5/5) |

Benchmark scorecard: **✅ 40 · 🟡 19 · ❌ 5** of 64 (after item 12: identity).

Outside the numbered items: [node core](./items/node-core/LOG.md) (phases 1–7, the node itself), [firmware per vehicle](./items/firmware/LOG.md), and [general](./items/general/LOG.md) (the map, the demo, and things to
know when working on the code).
