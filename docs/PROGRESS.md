# Progress

What's been built against the [Lattice benchmark](./reference/LATTICE_BENCHMARK.md). Updated with every
step. This page is the one-glance status; each roadmap item's folder in [items/](./items/) holds its plan and its log
(what was built, how it was checked, the fixes along the way). How to run it all: [RUNNING.md](./RUNNING.md).

**How it is built:** [architecture/](./architecture/README.md) holds the diagrams (the five architecture views and
the system map, as of commit e71ba3c), [ARCHITECTURE.md](./architecture/ARCHITECTURE.md) (the target
design; node core phases 1–6 have built it on the PC, phase 7 waits for the board) and
[DATA_SOURCES.md](./architecture/DATA_SOURCES.md).

## Now

| | |
| --- | --- |
| **Done** | 19 of 22 roadmap items, and the node core (phases 1–6) on PCs |
| **In progress** | 7. Workspace (3/6) · 13. Data sources (1/7) · 16. Fleet coordination (planned, six steps) |
| **Next** | Item 16 step 1: bids, with weather and fuel limits switched back on |
| **Waiting** | Node core phase 7 (hardware) waits for the board |
| **Off for development** | `weather_constraints` and `fuel_limits` in `node/c2-route/src/settings.rs` (and the simulator's `FUEL_LIMITS`): to be switched back on, see [#8](https://github.com/floaty-bone/command-and-control/issues/8) and [#9](https://github.com/floaty-bone/command-and-control/issues/9) |

Known problems are [GitHub issues](https://github.com/floaty-bone/command-and-control/issues?q=is%3Aissue+is%3Aopen+label%3Aknown-issue).
The step-by-step history of each item is in its `LOG.md`; the running status notes this section used to hold are kept
in the [general log](./items/general/LOG.md#status-notes-to-2026-11-16).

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
| 18 | Data held in the mesh: critical data with the internet cut from every node; same language, a build per role (drone, operator, store, compute); holdings announced, nearest holder, two copies, readiness, no centre (a cut group keeps going) | [MESH_DATA_PLAN.md](./items/18-mesh-data/MESH_DATA_PLAN.md) | [LOG](./items/18-mesh-data/LOG.md) | ✅ Done (7/7) |
| 19 | Critical data: sources in tiers (static, cycled, updated, event, perishable), signed editions verified where held, next editions loaded ahead, perishable data aged, readiness per tier, data carried on a file | [CRITICAL_DATA_PLAN.md](./items/19-critical-data/CRITICAL_DATA_PLAN.md) | [LOG](./items/19-critical-data/LOG.md) | ✅ Done (5/5) |
| 20 | The route planner in its own process: a search that runs out of memory or crashes never takes the node down | [PLANNER_PROCESS_PLAN.md](./items/20-planner-process/PLANNER_PROCESS_PLAN.md) | [LOG](./items/20-planner-process/LOG.md) | ✅ Done (1/1) |
| 21 | One design language: Geist type, typewriter labels and mono figures, square geometry, one icon grammar, solid frames, the star emblem; layout and the Ableton philosophy kept | [UI_LANGUAGE_PLAN.md](./items/21-ui-language/UI_LANGUAGE_PLAN.md) | [LOG](./items/21-ui-language/LOG.md) | ✅ Done (5/5) |
| 22 | The brutalist thread: the language's principles, not the store's parts (data in the mono, a constructed inspector, altitude and time scales as instruments, gauges, controls that step, the asset and track marks on the map redrawn) | [BRUTALIST_THREAD_PLAN.md](./items/22-brutalist-thread/BRUTALIST_THREAD_PLAN.md) | [LOG](./items/22-brutalist-thread/LOG.md) | ✅ Done (5/7; the map marks, 6–7, reverted to neon) |

Benchmark scorecard: **✅ 40 · 🟡 19 · ❌ 5** of 64 (after item 12: identity).

Outside the numbered items: [node core](./items/node-core/LOG.md) (phases 1–7, the node itself), [firmware per vehicle](./items/firmware/LOG.md), and [general](./items/general/LOG.md) (the map, the demo, and things to
know when working on the code).
