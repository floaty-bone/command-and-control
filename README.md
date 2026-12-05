<div align="center">

# Command and Control

**A local-first, peer-to-peer command-and-control and situational-awareness system for fleets of uncrewed vehicles.**

Every vehicle, operator laptop and gateway runs the same node. They share one picture over an encrypted mesh with no
central server, keep working when links drop or the internet is cut, and merge cleanly when they reconnect.

[![CI](https://github.com/floaty-bone/command-and-control/actions/workflows/ci.yml/badge.svg)](https://github.com/floaty-bone/command-and-control/actions/workflows/ci.yml)
[![Docs](https://github.com/floaty-bone/command-and-control/actions/workflows/docs.yml/badge.svg)](https://floaty-bone.github.io/command-and-control/)
![Rust](https://img.shields.io/badge/node-Rust%202024-b7410e)
![TypeScript](https://img.shields.io/badge/console-TypeScript%20%C2%B7%20React%2019%20%C2%B7%20Cesium-3178c6)
![C++20](https://img.shields.io/badge/firmware-C%2B%2B20%20%C2%B7%20STM32-00599c)
![License](https://img.shields.io/badge/license-proprietary-lightgrey)

[Documentation site](https://floaty-bone.github.io/command-and-control/) · [Getting started](docs/getting-started.md) ·
[Operator guide](docs/operator-guide/README.md) · [Architecture](docs/architecture/README.md) ·
[Decisions](docs/adr/README.md) · [Contributing](CONTRIBUTING.md)

</div>

![The operator console on the dark terrain map around Toubkal: assets, tracks, keep-out and watch zones, and the selected helicopter's inspector](docs/screenshots/tactical-terrain.jpg)

<sub>All vehicles, tracks and events shown are simulated. Weather, aviation and terrain data are real, from public
sources.</sub>

## Overview

Command and Control is a full stack, from the flight controller to the operator's screen:

- **`c2-node`**, a Rust node that holds the picture, plans routes through terrain and weather, replicates over a
  Zenoh mesh with mutual TLS, and serves its clients. One binary; the role comes from the node's certificate.
- **A console** on a 3D globe for operators who use it for hours a day: dense, flat, and fast.
- **An optional agent** beside any node that answers questions about the picture and carries out outcomes given in
  plain words, on Claude or a local model.
- **Flight-controller firmware** in freestanding C++20 for STM32, which flies validated setpoints and its own
  contingency when its node goes quiet.
- **A simulator and about 30 drills** that run the whole system as a live demo in Morocco's High Atlas, and break it on
  purpose: cut links, killed nodes, forged messages, no internet.

## Capabilities

| | |
| --- | --- |
| **Picture** | Assets, tracks, signals, points and zones on a 3D globe with real terrain (Copernicus GLO-30). NATO symbology, IFF and transponder identity, uncertainty ellipses, sensor footprints, live video over WebRTC |
| **Orders** | Move to, Orbit, Search, Investigate, Hold, Return to base. Signed, acknowledged and expiring; held as *Pending* while an asset can't be heard. Teams, scheduled orders, rules, and one audit trail every operator agrees on |
| **Planning** | 4D trajectory optimisation through terrain, weather and zones on the asset's own node, from each vehicle's performance model; reach and divert tables; routes rechecked as data changes; the planner isolated in its own process |
| **Weather** | GFS and ECMWF grids, METAR/TAF, SIGMETs, G-AIRMETs, PIREPs, storm cells and lightning; field views and soundings |
| **Mesh** | Peer to peer with no broker; link classes (cable, radio, satcom, cellular) with bandwidth budgets; commands never queued behind data; partitions heal to one picture |
| **Disconnected ops** | Critical data as signed editions held in at least two copies across the mesh; carried on a file; `--no-internet` at will |
| **Security** | A private CA per group, roles in certificates, every message signed (ed25519), revocation that spreads peer to peer, untrusted input parsed by Rust with size limits |
| **Interop** | Cursor-on-Target for ATAK/WinTAK/iTAK, a Lattice adapter, Parquet history queried by DuckDB |

## Architecture

![Mesh and boundaries: operator, gateway and asset nodes each run c2-node with their own clients, joined by a zenoh mesh over TLS](docs/screenshots/architecture-mesh.png)

![Inside a node: the client API and the mesh feed one locked state with an event bus; loops run beside it; route planning and weather in their own libraries](docs/screenshots/architecture-node.png)

The principles, each with its decision record:

1. **Local-first, peer to peer, no centre.** Every node keeps working alone ([ADR 0001](docs/adr/0001-local-first-peer-to-peer.md)).
2. **One binary, roles from certificates** ([ADR 0004](docs/adr/0004-one-binary-roles-by-certificate.md)).
3. **Data has a class, and the class decides how it moves**; one writer per entity; hybrid logical clocks ([ADR 0005](docs/adr/0005-data-classes-and-hlc.md)).
4. **Commands are not state.** Signed, expiring, never merged ([ADR 0006](docs/adr/0006-commands-are-not-state.md)).
5. **The vehicle never depends on the node** ([ADR 0007](docs/adr/0007-vehicle-independent-of-node.md)).
6. **Isolation by process.** A planner crash never takes the picture down ([ADR 0010](docs/adr/0010-planner-in-own-process.md)).
7. **The UI is just another client** of the node's public API.

More in the [architecture overview](docs/architecture/README.md), the interactive
[diagrams](docs/architecture/diagrams/views.html) and [ARCHITECTURE.md](docs/architecture/ARCHITECTURE.md).

| Component | Language | |
| --- | --- | --- |
| [`node/c2-node`](node/README.md) | Rust | The node: store, tasks, replication, security, client API, data sources, bridges |
| [`node/c2-route`](node/README.md) | Rust | Route planning: performance models, 4D constraints, search, reach and diverts |
| [`node/c2-wx`](node/README.md) | Rust | Weather tiles and sampling |
| [`node/c2-agent`](node/README.md) | Rust | The agent process |
| [`frontend`](frontend/README.md) | TypeScript | The console, the simulator and the drills |
| [`firmware`](firmware/README.md) | C++20 | The STM32 flight controller, with software-in-the-loop builds |
| [`proto`](proto/README.md) | Protobuf | The data model shared by every component |

## Quickstart

Requires Rust (stable) and Node.js 22+. See [getting started](docs/getting-started.md) for the optional parts
(flight controller, video, agent).

```sh
git clone https://github.com/floaty-bone/command-and-control.git
cd command-and-control/frontend
npm install
npm run dev
```

This builds the node and starts six nodes, the flight controller, the media server, the simulator and the console.
Open **http://localhost:5173**, then:

- press **Ctrl+K** and ask the agent *"What needs my attention right now?"*;
- click **Live / 6 nodes** to see the mesh, and cut a link;
- open `?node=7072` in a second window to be the second operator.

## Screenshots

| | |
| --- | --- |
| ![Agent briefing](docs/screenshots/agent-briefing.jpg) **The agent** answers from the live picture, here on a local 4B model | ![Mesh links](docs/screenshots/mesh-links-zones.jpg) **The mesh**: every node, how it is reached, and controls to cut or degrade each link |
| ![Tasks](docs/screenshots/tasks.jpg) **Tasks**: every order, who gave it (operator, asset node or agent), its status | ![Tracks, signals and points](docs/screenshots/tracks-signals-points.jpg) **Tracks, signals and points**: platform, disposition, IFF, last seen |
| ![Alerts](docs/screenshots/alerts.jpg) **Alerts**: a critical battery, zone breaches, stale weather sources | ![Layers](docs/screenshots/layers-menu.jpg) **Layers**: airports, flight weather and weather fields, by configuration |
| ![Satellite](docs/screenshots/overview-satellite.jpg) **Satellite**: the same picture on imagery, one click away | ![Regional weather](docs/screenshots/regional-weather.jpg) **Weather**: GFS temperature over the High Atlas, with the time strip |

## Testing

| | Command | CI |
| --- | --- | --- |
| Rust unit and integration tests | `cargo test --workspace` in `node/` | ✅ |
| Console checks, lint, typecheck, build | `npm run check:*`, `lint`, `build` in `frontend/` | ✅ |
| Schema lint and generated-code drift | `npm run lint`, `generate` in `proto/` | ✅ |
| Firmware host tests | CMake + `ctest` in `firmware/` | ✅ |
| Multi-node drills: partitions, contingencies, signatures, no internet | `npm run sim:*` in `frontend/` | by hand |

What each drill proves is in [docs/testing.md](docs/testing.md).

## Repository layout

```
.
├── node/           Rust workspace: c2-node, c2-route, c2-wx, c2-agent; data sources and vehicle models
├── frontend/       The console (src/), the simulator and drills (sim/), the dev-stack launchers (scripts/)
├── firmware/       STM32 flight controller: core, controllers, vehicles, boards, SITL, tests
├── proto/          Protobuf schemas (c2.v1alpha) and Buf tooling
├── media/          MediaMTX configuration for live video
├── geodesy/        The EGM96 geoid shared by the node, the browser and the simulator
├── docs/           Guides, architecture, decision records, roadmap plans and logs
└── .github/        CI, templates, code owners, Dependabot
```

## Documentation

| | |
| --- | --- |
| [Getting started](docs/getting-started.md) | Run the demo and tour the console |
| [Operator guide](docs/operator-guide/README.md) · [Shortcuts](docs/operator-guide/shortcuts.md) | Using the console: the picture, orders, zones, alerts, the agent, the mesh |
| [Running](docs/RUNNING.md) · [CLI reference](docs/reference/cli.md) | Every way to run it, every option |
| [Offline operations](docs/offline.md) · [Interoperability](docs/interoperability.md) | Denied environments; TAK, Lattice, history |
| [Architecture](docs/architecture/README.md) · [Decisions](docs/adr/README.md) · [Security](docs/security.md) | How and why it is built |
| [Testing](docs/testing.md) · [Contributing](CONTRIBUTING.md) | Working on the code |
| [Progress](docs/PROGRESS.md) · [Changelog](CHANGELOG.md) · [Known issues](https://github.com/floaty-bone/command-and-control/issues?q=is%3Aissue+is%3Aopen+label%3Aknown-issue) | Where it stands |

All of it is published, with search, at **[floaty-bone.github.io/command-and-control](https://floaty-bone.github.io/command-and-control/)**; the index in the
repository is [docs/README.md](docs/README.md).

## Status

Pre-release. Nineteen of twenty-two roadmap items are done; workspace (3/6), data sources (1/7) and fleet coordination
(planned) are in progress. The node runs on PCs; the hardware phase waits for the board. See
[docs/PROGRESS.md](docs/PROGRESS.md).

## Security

Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md). The security model and its known limits
are in [docs/security.md](docs/security.md).

## License

Proprietary. All rights reserved; see [LICENSE](LICENSE). Third-party data and vendored code keep their own licenses.
