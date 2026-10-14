# Node core: one node

Phase 2 of [ARCHITECTURE.md §14](../ARCHITECTURE.md#14-from-todays-app-to-this). The Rust process that holds the
picture, running as a single node, with the browser as its client and the simulator as a workload beside it.

**Goal:** the app looks and behaves exactly as it does today, but the picture lives in the node core: the browser
draws what the node streams to it, operator actions go to the node, and the simulator is just another process
publishing assets and tracks and carrying out tasks.

Builds on the schema from [phase 1](./SCHEMA_PLAN.md).

---

## Decisions

| Topic | Choice | Why |
| --- | --- | --- |
| Where | `node/`, a Cargo workspace with one binary crate, `c2-node` | ARCHITECTURE.md §3: one binary; roles come later as config |
| Schema | `build.rs` compiles `proto/` with `prost-build` and `protox` | No `protoc` binary, and the Rust types always match the `.proto` files |
| Runtime | `tokio`, with `axum` for HTTP and the WebSocket | The standard async stack; axum's WebSocket support is mature |
| Browser link | WebSocket carrying Protobuf frames: `ClientMessage` up, `ServerMessage` down (new `api.proto`) | ARCHITECTURE.md §9. One socket, typed, no poll lag |
| Storage | SQLite through `rusqlite` (bundled, with R*Tree) | ARCHITECTURE.md §8. Bundled means the same SQLite everywhere |
| Simulator | Stays TypeScript. It runs under Node.js as a workload that talks to the core over the same WebSocket API as the browser | ARCHITECTURE.md §2.3: workloads are any language. Porting 1,500 lines of tested simulation to Rust would buy nothing yet |
| Who owns what | Sim owns assets and tracks (it publishes them) and acts as the agent for every asset's tasks. Operators own zones, overrides and alert acknowledgements. The core owns task routing and the store | ARCHITECTURE.md §4.3: one writer per entity |
| Alerts | Evaluated by the sim workload as a data service, published to the core, acknowledged by operators through the core | Keeps the tested alert engine; moves to the core when there is more than one sim |
| Clocks | The core stamps every accepted update with a hybrid logical clock | Phase 3 needs it across nodes; one node is the place to get it right |

## The API (`proto/c2/v1alpha/api.proto`)

| Up (`ClientMessage`) | From | Down (`ServerMessage`) |
| --- | --- | --- |
| `Hello` (role: operator or workload) | both | `Welcome` (node id, server time) |
| `Subscribe` (filter, components, rate limit) | both | `EntityEvent` (preexisting, created, update, deleted) |
| `PublishEntity` (sim: assets, tracks; operator: zones) | both | `TaskEvent` (preexisting, created, update) |
| `CreateTask`, `CancelTask` | operator | `AlertEvent` |
| `UpdateTask` | sim, as agent | `Heartbeat` (every 5 s; two missed mean a dead link) |
| `OverrideEntity` (classify), `DeleteEntity` | operator | `Accepted` / `Rejected` (request id) |
| `PublishAlert` | sim | |
| `AcknowledgeAlert` | operator | |

---

## Steps

### Step 1 — Crate, schema and the API envelope ✅

- `node/` workspace, `c2-node` binary, `build.rs` compiling `proto/` with prost and protox.
- `api.proto` with the messages above; lint and breaking check pass; TypeScript regenerated.
- A `--node-id` and `--port` on the command line.

*Done when:* `cargo test` decodes an `Entity` encoded by the frontend's generated code, and `cargo run` starts and
logs its node id.

*As built:* `node/` is a Cargo workspace with one crate, `c2-node` (Rust 1.99, edition 2024). `build.rs` compiles `proto/` with prost 0.14 and protox 0.10. `api.proto` adds `ClientMessage` and `ServerMessage` with the requests and events in the table above; lint and the breaking check pass. `tests/schema.rs` decodes ALPHA-1 as encoded by the frontend's converter (`tests/fixtures/alpha-1.entity.bin`) and re-encodes it to identical bytes. Building on Windows needs the Visual Studio C++ Build Tools for the linker.

### Step 2 — Entity store ✅

- In memory: publish (only the owner may update; an older `source_update_time` is dropped), delete, expiry sweep,
  the override layer (survives the owner's next publish), and a broadcast of entity events.
- HLC: every accepted write is stamped by the node's clock.

*Done when:* unit tests cover ownership, ordering, expiry and overrides surviving a republish.

*As built:* `src/hlc.rs`: a hybrid logical clock (stamps always increase, observing a remote stamp moves past it, node id breaks ties). `src/store.rs`: the entity store as plain data, no I/O. The publishing client is the owner; only it may update or delete. An update whose `source_update_time` isn't newer is dropped, the same update arriving twice included. Unstamped publishes are stamped by the node. Overrides live in a separate table, so a classification survives the owner's next publish and the entity expiring and returning; only listed fields (`mil_view.disposition`, `aliases.name`) can be overridden. Expiry skips `no_expiry` entities. 12 unit tests.

### Step 3 — Task manager ✅

- Create, cancel and complete; the lifecycle with monotonic `status_version` (stale updates refused, terminal states
  immutable); a new order for an asset replaces its live one; agent updates; task events.

*Done when:* unit tests walk every transition the simulator uses today, plus the refusals.

*As built:* `src/tasks.rs`: create (numbered TASK-001 on, replacing the asset's live order), cancel (an unsent order ends at once; a sent one is flagged for the agent, which may refuse), and agent updates (`status_version` must rise, ended orders never change, the assignee can't change). An agent may register an order it was already carrying out, and numbering continues past its id. 7 unit tests.

### Step 4 — The WebSocket API

- `axum` server on `/api`: hello, subscribe with snapshot then live events, heartbeats, and the operator and
  workload requests above. Filters: by template and component trimming for now; the full filter tree waits for
  a client that needs it.
- Per-entity rate limit on the stream.

*Done when:* a test client publishes an entity, a second client sees it as preexisting then live, and a dropped
client stops receiving without affecting the other.

### Step 5 — Persistence

- SQLite with R*Tree: zones, overrides, tasks and alerts are saved as they change and restored on start. Assets and
  tracks are not restored: their publishers republish them, which is Lattice's rule too.
- A spatial query (`entities within this box`) backed by the R*Tree, for the filter tree later.

*Done when:* stopping and starting the node keeps zones, classifications, task history and alerts.

### Step 6 — The simulator as a workload

- `frontend/sim/` (or a script) runs the existing simulation under Node.js, connects as a workload, publishes assets,
  tracks and alerts each tick, and carries out the tasks the core routes to it. It reads zones, classifications and
  acknowledgements back from the core.

*Done when:* with the sim running, a test client sees the same picture the browser shows today, and an order created
by the test client is carried out through the full handshake.

### Step 7 — The browser on the stream

- The frontend connects to the node instead of running the simulation: it draws streamed entities, sends orders,
  classifications, zone edits and acknowledgements as requests, and shows the link to the node in the top bar.
- `npm run dev` starts the node and the sim alongside Vite, so one command still gives a working app.

*Done when:* the app looks and behaves as it did before phase 2, the round trip check still passes, and closing
the browser and reopening it shows the same picture, because it lives in the node.

---

## Out of scope

More than one node, peer sessions and replication (phases 3–4), certificates and signed commands (phase 5), the
gateway profile and bridges (phase 6), and the MCU and real workloads (phase 7).
