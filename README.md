# Command and Control

A local-first, peer-to-peer **command-and-control and situational-awareness system** for fleets of uncrewed
vehicles and sensors. Every vehicle, operator laptop and gateway runs the same node; they share one picture over an
encrypted mesh with **no central server**, keep working when links drop or the internet is cut, and merge cleanly
when they reconnect.

It is a full stack: a Rust node with a route planner and weather engine, flight-controller firmware for an STM32, a
dense desktop-style web console on a 3D globe, an optional AI agent that takes orders in plain language, and a
simulator that drives the whole thing as a live demo set in Morocco's High Atlas.

![Operator console on the dark terrain map around Toubkal: assets, tracks, keep-out and watch zones, and the selected helicopter's inspector](docs/screenshots/tactical-terrain.jpg)

> All vehicles, tracks and events in the screenshots are simulated. Weather, aviation and terrain data are real,
> fetched from public sources.

---

## Contents

- [Highlights](#highlights)
- [Screenshots](#screenshots)
- [How it works](#how-it-works)
- [Repository layout](#repository-layout)
- [Getting started](#getting-started)
- [Simulations and checks](#simulations-and-checks)
- [Interoperability](#interoperability)
- [Working without the internet](#working-without-the-internet)
- [Design philosophy](#design-philosophy)
- [Status](#status)
- [Documentation](#documentation)

---

## Highlights

**The picture**
- Assets, tracks, signals, points of interest and zones on a Cesium 3D globe with real terrain (Copernicus GLO-30),
  terrain or satellite basemaps, NATO symbology (`milsymbol`), altitude stems and sensor footprints.
- Tracks with disposition, IFF and transponder identity, alternate IDs, emergency/starred/exercise flags, threat
  decisions, and merge/split by the operator.
- Signals located with bearings and uncertainty; range rings; points of interest.
- Keep-out and watch zones with breach alerts, drawn directly on the map.
- Live video from each camera asset over WebRTC (MediaMTX).

**Orders and missions**
- A real tasking vocabulary: Move to, Orbit, Search, Investigate, Hold, Return to base, with cancel and failure
  states.
- Orders that wait for the link: an order to an asset that can't be heard is held as *Pending* and delivered when it
  is heard again, or ends *Not delivered* when it expires.
- Teams, scheduled orders, rules (for example "send an asset to investigate anything air-borne entering this zone"),
  and a shared audit trail every operator agrees on.

**Route planning and weather**
- 4D trajectory optimisation through terrain and weather on the asset's own node, from each vehicle's performance
  model, with reach and divert tables, and the route rechecked as data changes.
- GFS and ECMWF grids, METAR/TAF, SIGMETs, G-AIRMETs, PIREPs, storm cells and lightning; a Windy-like field view and
  a sounding anywhere.
- The planner runs in its own supervised process, so a search that runs out of memory never takes the node down.

**The mesh**
- One binary, several roles (asset, operator, gateway, store), with a smaller "edge" build for vehicles.
- Zenoh transport on mutual-TLS links, a private CA, signed commands and node revocation.
- Links have a class (cable, radio, satcom, cellular) with bandwidth budgets; bulk data only moves over cable, and
  commands are never queued behind data.
- Critical data (terrain, weather) is signed as editions, verified wherever it is held, carried in at least two
  copies across the mesh, and can be exported to a file and imported with no internet at all.

**The agent**
- An optional AI agent beside any node: ask "What needs my attention?" or give an outcome in plain words, approve its
  plan, and it carries it through.
- Runs on Claude when `ANTHROPIC_API_KEY` is set, otherwise on a local model (Qwen 3.5 4B on Ollama) with no network.

**The vehicle**
- C++20 flight-controller firmware for STM32 (no exceptions, no RTTI, no heap) with MPC controllers sized per vehicle
  (quadcopter, helicopter, VTOL delta wing).
- It flies validated setpoints inside the vehicle's envelope and runs its contingency (loiter, return, …) on its own
  when the node goes quiet. In the demo it runs on the PC as software-in-the-loop and flies BRAVO-2.

---

## Screenshots

### Tactical picture
The selected helicopter (GOLF-7) with its sensor footprint, friendly assets in blue with altitude stems, unknown
tracks as yellow diamonds, keep-out zones in red (R-201 to R-204, NO-GO), watch zones in yellow along a road and a
ridge, and a loiter area (HOLD-1) on the summit.

![Tactical picture on terrain](docs/screenshots/tactical-terrain.jpg)

### Terrain or satellite
The dark terrain map is the default working surface; one click switches the same picture onto satellite imagery.

![The same picture on satellite imagery](docs/screenshots/overview-satellite.jpg)

### The agent
Asked "What needs my attention right now?", the agent reads the live picture and answers with a prioritised briefing:
a critical battery, an unacknowledged zone breach, and the state of each order. This one runs on a local 4B model.

![Agent briefing](docs/screenshots/agent-briefing.jpg)

### Tracks, signals and points
One dense table per kind: platform, disposition, IFF and when each was last seen.

![Tracks, signals and points](docs/screenshots/tracks-signals-points.jpg)

### Alerts
Active alerts to acknowledge (battery critical, a track in a watch zone, out-of-date weather sources) and the
cleared history.

![Alerts](docs/screenshots/alerts.jpg)

### Tasks
Every order with its asset, who gave it (an operator node, an asset's node, or the agent), its status and the
distance left.

![Tasks](docs/screenshots/tasks.jpg)

### Mesh links and zones
The link popover lists every node, how it is reached (directly or relayed) and over what class of link. Each link can
be cut, or impaired with the Good / Lossy / Radio / Cut presets, to test how the system behaves.

![Mesh links and zones](docs/screenshots/mesh-links-zones.jpg)

### Layers
Outside data plugged in by configuration: airports, flight weather (TAF, METAR, G-AIRMETs, PIREPs, SIGMETs, storm
cells), weather fields (lightning, radar, winds, tops, temperature, clouds, icing, turbulence, freezing level) from
GFS or ECMWF, and terrain.

![Layers menu](docs/screenshots/layers-menu.jpg)

### Regional view with weather
The GFS temperature field 2 m above ground over the High Atlas and Marrakesh, the altitude scale on the right, and
the weather time strip along the bottom.

![Regional view with weather](docs/screenshots/regional-weather.jpg)

---

## How it works

### Principles

1. **Local-first, peer to peer, no centre.** Every node holds the picture it needs and keeps working alone. Links
   make it better but are never required. There is no broker and no master.
2. **One binary, several roles.** Asset, operator, gateway and store run the same node core with different profiles.
3. **The vehicle never depends on the node.** The flight controller accepts only validated setpoints plus a
   heartbeat, and falls back to its contingency on its own.
4. **Isolation by process.** A crash in planning or perception never takes down the situational picture.
5. **Data has a class, and the class decides how it moves.** Ephemeral, durable, collaborative or command.
6. **One writer per thing.** Whoever produces an entity owns it; others correct it through overrides.
7. **Commands are not state.** Orders are signed, acknowledged, and they expire. They are never merged.
8. **The UI is just another client** of the node's public API.

The full design is in [docs/architecture/ARCHITECTURE.md](docs/architecture/ARCHITECTURE.md), and the diagrams below
come from [docs/architecture/diagrams/views.html](docs/architecture/diagrams/views.html).

### Mesh and boundaries

![Mesh and boundaries: operator, gateway and asset nodes each run c2-node with their own clients, joined by a zenoh mesh over TLS](docs/screenshots/architecture-mesh.png)

### Inside a node

![Inside a node: the client API and the mesh feed one locked state with an event bus, loops run beside it, and route planning and weather sit in their own libraries](docs/screenshots/architecture-node.png)

### The demo mesh

`npm run dev` starts six nodes on one machine: **ops-1** (operator, with an agent, the node the browser uses),
**ops-2** (a second operator linked only to ops-1, which relays for it), **gw-1** (the gateway: history and TAK),
**asset-1** (where the simulator publishes the small vehicles and the flight controller SITL flies BRAVO-2), and
**asset-2** and **asset-3** (GOLF-7 the helicopter and ALPHA-1 the delta VTOL, each with its own agent).

All links are mutual TLS, with keys and certificates from a CA made on first run (`node/pki/`, git-ignored). Each
node keeps its own SQLite database (`node/<node-id>.db`); the gateway also keeps long history as Parquet. MediaMTX
on `:8889` serves the cameras' video.

### Components

| Part | Language | What it is |
| --- | --- | --- |
| [`node/c2-node`](node/c2-node) | Rust | The node: entity store, task manager, fusion, replication, auth, link adapters, the API the UI uses, data sources, the gateway's history and bridges |
| [`node/c2-route`](node/c2-route) | Rust | Route planning: 4D trajectory optimisation, reach and diverts, terrain and geoid |
| [`node/c2-wx`](node/c2-wx) | Rust | Weather tiles: the compact 4D grid a node holds for its reach (cut by the gateway from GFS/ECMWF GRIB2 runs) and how to sample it |
| [`node/c2-agent`](node/c2-agent) | Rust | The agent process a node runs beside it (Claude or a local model) |
| [`frontend`](frontend) | TypeScript, React 19, Cesium | The operator console, and the simulator (`frontend/sim`) |
| [`firmware`](firmware) | C++20 | The flight controller for STM32, with software-in-the-loop builds for the PC |
| [`proto`](proto) | Protobuf (buf) | The wire schemas shared by the node and the frontend |
| [`media`](media) | — | MediaMTX configuration for live video |
| [`geodesy`](geodesy) | — | The EGM96 geoid, so the node, the browser and the simulator agree on sea level |

---

## Repository layout

```
.
├── node/                 Rust workspace: c2-node, c2-route, c2-wx, c2-agent
│   ├── sources/          Outside data sources, one config each
│   ├── vehicles/         Vehicle performance models
│   └── vendor/           A patched zenoh-link-tls (a data-race fix)
├── frontend/             React + Cesium console (src/) and the simulator and checks (sim/)
│   └── scripts/          The launchers npm run dev uses (nodes, firmware, media)
├── firmware/             STM32 flight controller: core/, controllers/, vehicles/, boards/, sim/, tests/
├── proto/c2/v1alpha/     Protobuf schemas
├── media/                MediaMTX config (binary downloaded on first run)
├── geodesy/              EGM96 geoid (EGM2008 fetched separately, see its README)
└── docs/                 Progress, architecture, plans and logs for every roadmap item
```

---

## Getting started

### Prerequisites

| Needed | For |
| --- | --- |
| **Rust** (stable, edition 2024) with `cargo` on the PATH | The nodes |
| **Node.js** 22 or newer | The console, the simulator and the launchers |
| Visual Studio Build Tools (Windows) or CMake and a C++ compiler | *Optional:* the flight controller. Without it everything else runs and BRAVO-2's autopilot shows "No contact" |
| `ffmpeg` on the PATH | *Optional:* the placeholder video feeds |
| [Ollama](https://ollama.com) or an `ANTHROPIC_API_KEY` | *Optional:* the agent |

### Run the whole demo

```sh
cd frontend
npm install
npm run dev
```

This builds the node, then starts six nodes, the flight controller, the media server, the simulator and the web app
together. The first build takes a while; later starts are quick. Open **http://localhost:5173**.

- Open `http://localhost:5173/?node=7072` in a second window to be the second operator (ops-2).
- Press **Ctrl+K** to talk to the agent.
- Click **Live / 6 nodes** in the top bar to see the mesh and cut or degrade links.

### Ports

| Port | What |
| --- | --- |
| 5173 | The web app (Vite) |
| 7070 | ops-1, the operator node the browser uses |
| 7071 | asset-1, where the simulator publishes the small vehicles |
| 7072 | ops-2, a second operator linked only to ops-1 |
| 7073 | gw-1, the gateway |
| 7074, 7075 | asset-2 (GOLF-7) and asset-3 (ALPHA-1), one node per vehicle that carries a model |
| 7447–7452 | Zenoh between the nodes |
| 5760 | The flight controller running on the PC |
| 8889 | MediaMTX, WebRTC video |
| 8087 | Cursor-on-Target for TAK clients (gateway) |

### The agent

`npm run dev` starts ops-1, asset-2 and asset-3 each with an agent beside them.

| Setting | Effect |
| --- | --- |
| `ANTHROPIC_API_KEY` set | The agent runs on Claude (`C2_AGENT_EFFORT` sets its effort, default `medium`) |
| No key | It runs on the local model, Qwen 3.5 4B on Ollama, starting Ollama's server if needed |
| `C2_AGENT_MODEL` | Pick any model: `claude:<model>`, `local:<model>`, or `script:<file>` for a scripted one |

From the terminal: `npm run sim:ask -- "What needs my attention?"`. Its transcripts and jobs go to `node/agent/<node>/`.

### Running parts separately

Each part can be started on its own, in any order; each reconnects. For example, from `node/`:

```sh
# keys and certificates, once
cargo run -j 2 -- pki --dir pki --node asset-1:asset --node ops-1:operator --node gw-1:gateway:data

# an asset node and an operator node linked to it
cargo run -j 2 -- --node-id asset-1 --pki pki --port 7071 --db asset-1.db --listen tls/127.0.0.1:7447
cargo run -j 2 -- --node-id ops-1  --pki pki --port 7070 --db ops-1.db  --listen tls/127.0.0.1:7448 --connect tls/127.0.0.1:7447
```

then `npm run sim` and `npm run dev:web` in `frontend/`. Every option, the role builds (`--features edge`,
`operator`, `store`, `gateway`) and the firmware tools are in [docs/RUNNING.md](docs/RUNNING.md).

---

## Simulations and checks

The `sim:*` scripts in `frontend/` test the system from the outside, most on a mesh of their own:

| Script | What it checks |
| --- | --- |
| `sim:smoke` | A running node and simulator, end to end (`-- --long` for a 4-minute offline check) |
| `sim:contingency` | Kills asset-1 mid-mission and checks BRAVO-2 flew home by itself |
| `sim:partition` | Cuts the mesh, edits on both sides, gives an order that is held as pending, heals, and checks everything agrees (`-- --three` with ops-2) |
| `sim:audit` | An order from ops-2 stopped from ops-1; both operators hold the same history |
| `sim:delivery` | Orders to a silent asset: one expires *Not delivered*, one waits *Pending* and is delivered when heard |
| `sim:rule` | A watch zone with an air-only rule sends an asset to investigate, once |
| `sim:team` | A two-vehicle team searches an area in strips and orbits spaced apart |
| `sim:agent` | The agent against a scripted model, no key needed |
| `sim:offline` | Critical data exported to a file and imported with the internet cut |
| `sim:planner` | The same route planned in-process and in the planner process, and a planner killed or out of memory |
| `sim:ready`, `sim:holders`, `sim:copies`, `sim:cut` | Data held in the mesh: readiness, nearest holder, two copies, a cut group |

`cargo run --example rogue` (in `node/`) sends forged and oversized messages to show the signature checks rejecting
them; `npm run revoke -- ops-2` revokes a node for good.

---

## Interoperability

- **TAK.** The gateway serves the picture as Cursor-on-Target on TCP `8087`: point ATAK, WinTAK or iTAK at it. TAK
  clients report back on the same connection. `cargo run --example tak_listen` prints what a client would get, and
  `cargo run --example tak_client` plays one.
- **Lattice.** `--lattice-url <url>` with `LATTICE_TOKEN` mirrors the picture to and from a Lattice environment;
  `cargo run --example lattice_mock` serves a stand-in.
- **History.** The gateway keeps history as Parquet in `node/history/gw-1`, which DuckDB queries in place:
  ```sql
  select entity_id, count(*) from 'history/gw-1/positions-*.parquet' group by 1
  ```

---

## Working without the internet

The system is built to keep operating when cut off:

- `--no-internet` on any node refuses every outside fetch.
- Terrain and weather are signed editions, checked by every node they reach and wherever they are held; a bad copy is
  fetched again.
- Data can be carried on a file:
  ```sh
  cargo run -j 2 -- data export --db asset-1.db --area 30.9,-8.2,31.3,-7.6 --out atlas.c2data
  cargo run -j 2 -- data import atlas.c2data --db <node>.db --pki pki
  ```
  Import checks every signature and hash, and keeps it all or refuses the whole file.
- With no store node heard, operator laptops stand by and fetch the perishable sources themselves, and a group that
  was split merges its data on reconnect.

---

## Design philosophy

The console is a professional tool for an operator who uses it for hours every day, not a first-time visitor. Its
references are **Ableton Live** (a dense, flat, quiet surface where every pixel is intentional and colour is spent
only on what is live) and **Cubase** (fixed zones around one main view, an inspector for whatever is selected, every
feature one click away). Concretely: 11px interface type, mono figures for data, one line per item in aligned
columns, flat panels separated by a shade and a hairline, and one restrained accent colour. See
[CLAUDE.md](CLAUDE.md) for the full guidelines the code follows.

---

## Status

Built roadmap items, each with its plan and log in [docs/items/](docs/items):

| Done | In progress / planned |
| --- | --- |
| Adversary picture, zones and breach alerts, tasking, asset health, track decisions, media, missions, the agent, agents on any node, the sensor picture, identity, weather, route planning, terrain, data held in the mesh, critical data, the planner in its own process, the UI language | Workspace (3/6), data sources (1/7), fleet coordination (planned) |

The node core runs on the PC; the final hardware phase waits for the board. The live status is in
[docs/PROGRESS.md](docs/PROGRESS.md).

---

## Documentation

| | |
| --- | --- |
| [docs/PROGRESS.md](docs/PROGRESS.md) | What's built and what's next |
| [docs/RUNNING.md](docs/RUNNING.md) | Every way to run it, every option and drill |
| [docs/architecture/](docs/architecture/README.md) | Diagrams, the target design, data sources |
| [docs/items/](docs/items) | A plan and a log for every roadmap item |
| [firmware/README.md](firmware/README.md) | The flight controller, its vehicles and boards |
| [media/README.md](media/README.md) | Live video and plugging in a real camera |
| [geodesy/README.md](geodesy/README.md) | The geoid data and where it comes from |

---

## License

No license has been chosen yet, so all rights are reserved by the author. Third-party data and vendored code keep
their own licenses (see each folder's README).
