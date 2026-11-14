# Docs

Start with [PROGRESS.md](./PROGRESS.md): what's built and what's next.

| | |
| --- | --- |
| [PROGRESS.md](./PROGRESS.md) | The one-glance status: now, the roadmap, the scorecard. Updated with every step. |
| [RUNNING.md](./RUNNING.md) | How to run it: the dev stack, each part on its own, the drills and checks. |
| [architecture/](./architecture/README.md) | How the system is built, for a new engineer: the diagrams, [ARCHITECTURE.md](./architecture/ARCHITECTURE.md) (the target design), [DATA_SOURCES.md](./architecture/DATA_SOURCES.md) (tiers, editions, data without the internet). |
| [FUTURE.md](./FUTURE.md) | Things to do one day, so they aren't forgotten. |
| [ISSUES.md](./ISSUES.md) | Known problems left for later; deleted when fixed. |

## Items

Each roadmap item has a folder in [items/](./items/) holding everything about it: its plan (`*_PLAN.md`, step-by-step
design), any later plans that grew out of it, the research it was planned from, and `LOG.md` (what was built, how it
was checked, the fixes along the way). Plan files keep their names, so `ROUTE_PLANNING_PLAN step 4.2` in a code
comment still finds its file. [general/](./items/general/LOG.md) holds work outside the items (the map, the demo) and
things to know when working on the code.

**Changing earlier work.** A plan records intent at the time it was written; the code is the truth and
[ARCHITECTURE.md](./architecture/ARCHITECTURE.md) the current picture. When an item changes what an earlier item built:

1. The new plan has a **Changes earlier work** section, filled by searching the code and older plans: what item N
   built, what changes, why. Where the old behaviour was the user's choice, it is put to them, never overridden silently.
2. When the step ships, the old plan gets one line at the affected spot: *Superseded by item M step K (date): what
   changed, see NEW_PLAN.* The old text and its LOG stay as history.
3. Code comments citing the old plan for that behaviour cite the new one, in the same commit; ARCHITECTURE.md is
   updated if the architecture moved.

| Item | Folder | Holds |
| --- | --- | --- |
| 1. Adversary picture | [01-adversary-picture](./items/01-adversary-picture/) | ADVERSARY_PICTURE_PLAN |
| 2. Zones and breach alerts | [02-zones](./items/02-zones/) | ZONES_PLAN, ZONE_DRAFT_PLAN (the drawing tool) |
| 3. Tasking vocabulary | [03-tasking](./items/03-tasking/) | TASKING_PLAN |
| 4. Asset health | [04-asset-health](./items/04-asset-health/) | HEALTH_PLAN |
| 5. Operator decisions on tracks | [05-track-decisions](./items/05-track-decisions/) | TRACK_DECISIONS_PLAN |
| 6. Media | [06-media](./items/06-media/) | MEDIA_PLAN |
| 7. Workspace | [07-workspace](./items/07-workspace/) | WORKSPACE_PLAN, TELEMETRY_PLAN, VEHICLES_PLAN |
| 8. Missions | [08-missions](./items/08-missions/) | MISSIONS_PLAN, REWORK_PLAN (orders for later, and the rework of items 7–9) |
| 9. The agent | [09-agent](./items/09-agent/) | AGENT_PLAN |
| 10. An agent with any node | [10-node-agent](./items/10-node-agent/) | NODE_AGENT_PLAN |
| 11. The sensor picture | [11-sensor-picture](./items/11-sensor-picture/) | SENSOR_PICTURE_PLAN |
| 12. Identity | [12-identity](./items/12-identity/) | IDENTITY_PLAN |
| 13. Data sources | [13-data-sources](./items/13-data-sources/) | DATA_SOURCES_PLAN |
| 14. Weather | [14-weather](./items/14-weather/) | WEATHER_PLAN |
| 15. Route planning | [15-route-planning](./items/15-route-planning/) | ROUTE_PLANNING_PLAN, ROUTE_PLANNING_NEXT, MINCO_PLAN, GEODESY_PLAN, TRACK_PLAN (the track pass), ROUTE_PLANNING_SURVEY, [survey/](./items/15-route-planning/survey/README.md) (notes and the paper) |
| 16. Fleet coordination | [16-fleet](./items/16-fleet/) | FLEET_PLAN, FLEET_SURVEY |
| 17. Terrain | [17-terrain](./items/17-terrain/) | TERRAIN_PLAN, TERRAIN_DATA_SURVEY |
| 18. Data held in the mesh | [18-mesh-data](./items/18-mesh-data/) | MESH_DATA_PLAN |
| 19. Critical data | [19-critical-data](./items/19-critical-data/) | CRITICAL_DATA_PLAN |
| Node core, phases 1–7 | [node-core](./items/node-core/) | SCHEMA_PLAN, NODE_CORE_PLAN, TWO_NODES_PLAN, REPLICATION_PLAN, SECURITY_PLAN, GATEWAY_PLAN, HARDWARE_PLAN |
| Firmware per vehicle | [firmware](./items/firmware/) | FIRMWARE_VEHICLES_PLAN |

## Reference

What serves the whole project rather than one item.

| | |
| --- | --- |
| [LATTICE_BENCHMARK.md](./reference/LATTICE_BENCHMARK.md) | Feature-by-feature scorecard from Lattice's public developer docs, and the roadmap. |
| [LATTICE_ARCHITECTURE.md](./reference/LATTICE_ARCHITECTURE.md) | Lattice's tech stack and data flows. |
| [LATTICE_TECH_STACK.md](./reference/LATTICE_TECH_STACK.md) | Lattice's technology stack compared with its peers. |
| [WEATHER_ONBOARD.md](./reference/WEATHER_ONBOARD.md) | What a node holds of weather and terrain for a planner: sources, file format, how to read it. |
| [MCU_CONTRACT.md](./reference/MCU_CONTRACT.md) | The contract with the vehicle microcontroller. |
