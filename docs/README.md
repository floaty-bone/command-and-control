# Documentation

Start with the page for what you want to do. Everything here lives in the repository and changes in the same commit
as the code it describes. The same pages are published as a website, with search:
**[floaty-bone.github.io/command-and-control](https://floaty-bone.github.io/command-and-control/)**.

## Operate it

| | |
| --- | --- |
| [Operator guide](operator-guide/README.md) | Using the console: the window, the picture, orders, zones and rules, alerts and tasks, the agent, the mesh |
| [Keyboard shortcuts](operator-guide/shortcuts.md) | Every key |

## Run it

| | |
| --- | --- |
| [Getting started](getting-started.md) | Prerequisites, the demo in four commands, a tour of the console, troubleshooting |
| [Running](RUNNING.md) | Every way to run it: the dev stack, each node on its own, the flight controller, link classes |
| [Operating without the internet](offline.md) | Partitions, lost links, `--no-internet`, data carried on a file, degraded links |
| [Interoperability](interoperability.md) | TAK (Cursor-on-Target), Lattice, history in Parquet and DuckDB, video, your own workloads |
| [CLI reference](reference/cli.md) | Every option of `c2-node` and `c2-agent`, and the environment variables |
| [Glossary](glossary.md) | The terms used across the system |

## Understand it

| | |
| --- | --- |
| [Architecture overview](architecture/README.md) | Start here: the diagrams, then the design |
| [Architecture diagrams](architecture/diagrams/views.html) | Five views: the mesh, inside a node, the shared picture, the life of an order, when links fail (open in a browser) |
| [System map](architecture/diagrams/system-map.html) | Every process and module, the mesh key space, the API and the data model |
| [ARCHITECTURE.md](architecture/ARCHITECTURE.md) | The target design and the reasons behind it |
| [Decision records](adr/README.md) | The decisions that shape the system, one page each |
| [Data sources](architecture/DATA_SOURCES.md) | Outside data: tiers, signed editions, ageing, no internet |
| [Security model](security.md) | Identity, links, signed messages and data, the vehicle, known limits |

## Build on it

| | |
| --- | --- |
| [Contributing](../CONTRIBUTING.md) | Environment, how work is organised, conventions, commits |
| [Testing](testing.md) | Unit tests, console checks, firmware tests and every multi-node drill |
| [Schemas](../proto/README.md) | The Protobuf data model and its tooling |
| [Node workspace](../node/README.md) | The Rust crates: node, planner, weather, agent |
| [Console](../frontend/README.md) | The React and Cesium console, and the simulator |
| [Firmware](../firmware/README.md) | The STM32 flight controller, its vehicles and boards |
| [UI guidelines](ui-guidelines.md) | The console's design philosophy and visual rules |

## Project status

| | |
| --- | --- |
| [PROGRESS.md](PROGRESS.md) | What is built and what is next: the roadmap and the benchmark scorecard |
| [CHANGELOG.md](../CHANGELOG.md) | Notable changes by milestone |
| [Known issues](https://github.com/floaty-bone/command-and-control/issues?q=is%3Aissue+is%3Aopen+label%3Aknown-issue) | Known problems left for later, as GitHub issues ([index](ISSUES.md)) |
| [FUTURE.md](FUTURE.md) | Ideas for one day |

## Reference

| | |
| --- | --- |
| [MCU_CONTRACT.md](reference/MCU_CONTRACT.md) | The contract between a node and its flight controller |
| [WEATHER_ONBOARD.md](reference/WEATHER_ONBOARD.md) | What a node holds of weather and terrain for its planner, and how to read it |
| [LATTICE_BENCHMARK.md](reference/LATTICE_BENCHMARK.md) | Feature-by-feature scorecard against Lattice's public developer docs |

## Roadmap items

Each roadmap item has a folder in [items/](items/) holding everything about it: its plan (`*_PLAN.md`, the
step-by-step design), later plans that grew out of it, the research it was planned from, and `LOG.md` (what was built,
how it was checked, the fixes along the way). Plan files keep their names, so `ROUTE_PLANNING_PLAN step 4.2` in a code
comment still finds its file. [general/](items/general/LOG.md) holds work outside the items.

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
| 20. The planner in its own process | [20-planner-process](./items/20-planner-process/) | PLANNER_PROCESS_PLAN |
| 21. One design language | [21-ui-language](./items/21-ui-language/) | UI_LANGUAGE_PLAN |
| 22. The brutalist thread | [22-brutalist-thread](./items/22-brutalist-thread/) | BRUTALIST_THREAD_PLAN |
| Node core, phases 1–7 | [node-core](./items/node-core/) | SCHEMA_PLAN, NODE_CORE_PLAN, TWO_NODES_PLAN, REPLICATION_PLAN, SECURITY_PLAN, GATEWAY_PLAN, HARDWARE_PLAN |
| Firmware per vehicle | [firmware](./items/firmware/) | FIRMWARE_VEHICLES_PLAN |

### Changing earlier work

A plan records intent at the time it was written; the code is the truth and
[ARCHITECTURE.md](architecture/ARCHITECTURE.md) the current picture. When an item changes what an earlier item built:

1. The new plan has a **Changes earlier work** section, filled by searching the code and older plans: what item N
   built, what changes, why. Where the old behaviour was the user's choice, it is put to them, never overridden silently.
2. When the step ships, the old plan gets one line at the affected spot: *Superseded by item M step K (date): what
   changed, see NEW_PLAN.* The old text and its LOG stay as history.
3. Code comments citing the old plan for that behaviour cite the new one, in the same commit; ARCHITECTURE.md is
   updated if the architecture moved.
