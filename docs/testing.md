# Testing

The system is tested at four levels. The first two run in CI on every push; the drills need running nodes and are
run by hand for the change they cover.

| Level | What it proves | Command | CI |
| --- | --- | --- | --- |
| Unit and integration tests (Rust) | The node's logic: replication, signing, the planner, weather, storage | `cargo test --workspace` in `node/` | ✅ |
| Unit checks (TypeScript) | The console's pure logic: zones, geometry, time, identity, the route grid | `npm run check:<name>` in `frontend/` | ✅ |
| Firmware tests | The flight controller's controllers, envelope and contingencies on the host | `firmware/build.cmd` (CMake + `ctest`) | ✅ |
| Drills (`sim:*`) | Behaviour across real nodes over a real mesh: partitions, lost links, contingencies, signatures, data without the internet | `npm run sim:<name>` in `frontend/` | Run by hand |

## Drills

Each drill is a TypeScript program that drives real `c2-node` processes from the outside, through the same client API
the console uses, and checks what an operator would see. Most start **a mesh of their own** on dedicated ports, so
they run beside `npm run dev` without touching it; a few check the running demo instead.

Common switches: `C2_NODE_BIN=<path>` tests another build, `KEEP=1` leaves the mesh up afterwards for inspection,
`C2_MESH_LOGS=1` prints every node's log, `C2_MESH_LOG_DIR=<dir>` writes them to files.

### Against the running demo (`npm run dev`)

| Drill | Checks |
| --- | --- |
| `sim:smoke` | End to end as an operator: orders, classification, acknowledgements, the gateway's history. `-- --long` adds a four-minute offline check |
| `sim:partition` | Cuts the mesh, edits on both sides, an order to the far side held as pending; heals and checks both sides settle on one picture. `-- --three` includes ops-2 |
| `sim:audit` | An order given by ops-2 and stopped by ops-1: both operators hold the same history |
| `sim:delivery` | Orders to an asset in scripted radio silence: one expires *Not delivered*, one waits *Pending* and is delivered when the asset is heard |
| `sim:rule` | A watch zone with an air-only rule sends the named asset to investigate a track that enters, once, with the rule as author |
| `sim:team` | A two-vehicle team searches an area in strips and orbits half a lap apart |
| `sim:ask` | Asks the live agent questions and prints its steps and timings (`-- "What needs my attention?"`) |

### On a mesh of their own

| Area | Drill | Checks |
| --- | --- | --- |
| Vehicle | `sim:contingency` | Kills BRAVO-2's node mid-mission: the flight controller (firmware SITL) flies its armed contingency, keeps out of a keep-out, and resumes orders when the node returns |
| Agent | `sim:agent` | The agent with a scripted model: steps and answers reach only the asker, with real data from its tools |
| Agent | `sim:cutoff` | A job carried through a lost link: the agent keeps acting within its job and reports when heard again |
| Agent | `sim:lead` | A team job and its lead agent across three asset nodes |
| Agent | `sim:qualify` | Qualifies a model against eighteen scenarios and writes its card (`-- --model <spec>`) |
| Picture | `sim:identity` | Ten minutes of the demo world headless; IFF and identity judged by a node, held against the simulator's truth |
| Picture | `sim:zones` | Zones in 3D and time edited by two operators at once: both edits stand on both nodes; invalid limits refused |
| Data | `sim:sources` | A gateway fetches five sources from a local stub (live, snapshot, missing key, failing server, bad file); each arrives in the right state |
| Data | `sim:weather` | GFS and ECMWF from a stub serving real GRIB2: the right run chosen, tiles cut for an asset's reach |
| Data | `sim:offline` | Terrain exported to a file and imported into a node with `--no-internet` and no peers: it reads the same ground |
| Data | `sim:ready` | An order beyond the asset's held terrain asks the operator to confirm; *Data short* until loaded |
| Data | `sim:holders` | The nearest holder is asked first; bulk waits for cable on a radio link |
| Data | `sim:copies` | Two copies of critical data counted across the mesh; fewer raises a Caution |
| Data | `sim:cut` | A store cut off and a new weather run out: the standby operator laptop takes the lease and fetches it, and the asset's node holds it with no store heard |
| Planning | `sim:planner` | The same route planned in-process and in the planner process; a planner killed or held to 48 MB never takes the node down |
| Planning | `sim:route` | Settings, presets and routes across two operators and an asset node; typos refused |
| Planning | `sim:check` | An order across an active keep-out is planned round it; one inside it is refused, naming the zone |
| Planning | `sim:mask` | Terrain masking against a line-of-sight radar on real GLO-30 terrain |
| Planning | `sim:reach` | Reach and divert tables with real airfields |
| Planning | `sim:sweep` | A plan swept over the cost index gives a time-fuel frontier |
| Planning | `sim:fit` | The vehicle model refitted from flights |
| Planning | `sim:geodesy` | Heights above sea level and geodesic legs end to end, Morocco to Québec |
| Planning | `sim:fleet` | Fleet coordination: bids priced by each asset's own node (FLEET_PLAN, in progress) |

Drills that need terrain read `node/terrain-store` and `geodesy/egm2008-1.pgm` (see
[geodesy/README.md](../geodesy/README.md)). Known failures and why are kept in [ISSUES.md](ISSUES.md).

## Security checks

- `cargo run --example rogue` (in `node/`) sends forged and oversized messages at a node and shows each one rejected.
- `npm run revoke -- <node-id>` revokes a node: it is dropped from every link and its publications refused.

## Unit checks (console)

| Check | Covers |
| --- | --- |
| `check:identity` | Transponder and IFF judgements |
| `check:when` | Times in force and time formatting |
| `check:zones` | Zone geometry, containment and limits |
| `check:geo` | Geodesy: distances, legs, sea level |
| `check:route` | The route grid's settings and presets, and the simulator flying a route |
| `check:schema` | Every message round-trips through the Protobuf converters |
| `check:picture` | The simulated sensor picture holds the truth within its stated uncertainty |
| `check:geoid` | The browser's geoid matches the node's |
| `check:terrain` | The node and the map read one terrain |
