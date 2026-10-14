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

## For whoever implements steps 4–7

Steps 1–3 are built and committed. Read `node/c2-node/src/{store,tasks,hlc}.rs` before starting: the remaining
steps wire those into a server and don't change their rules.

**Environment (Windows).**
- Rust 1.99 (rustup, minimal profile plus clippy and rustfmt) and the Visual Studio 2022 C++ Build Tools, which
  provide the linker. In Git Bash, `cargo` needs `export PATH="$HOME/.cargo/bin:$PATH"` first.
- **Build with `-j 2`.** The machine has 16 GB of RAM and often runs near full; a parallel build of axum and
  SQLite can get killed.
- Disk was down to 0.5 GB once. Check free space before big builds; `node/target/` grows to a few GB.

**Commands.**
| Where | Command | What |
| --- | --- | --- |
| `node/` | `cargo test -j 2`, `cargo clippy -j 2 --all-targets`, `cargo fmt` | Node core |
| `proto/` | `npm run lint`, `npm run breaking`, `npm run generate` | Schema; regenerate after any `.proto` change |
| `frontend/` | `npx tsc -b`, `npx oxlint src`, `npm run check:schema` | Frontend; `tsc` has six known `disableDepthTestDistance` errors |

**Gotchas already hit.**
- Generated TypeScript is `.js` + `.d.ts`, not `.ts`: the frontend's `erasableSyntaxOnly` rejects TypeScript
  `enum`s in `.ts` files. Keep `target=js+dts` in `proto/buf.gen.yaml`.
- `fixed64` fields (`Hlc.physical_ms`) are `bigint` in TypeScript and `u64` in Rust.
- Schema changes must be additive (`npm run breaking` enforces it). New fields get new numbers.
- The headless TypeScript runs bundle with `rolldown` from `frontend/` (see `check:schema` in `package.json`).

**Workflow** (the user's, see the memory notes): one commit per step; in the same commit, mark the step ✅ here
with an *As built* note, and update the phase 2 table and the **Now** line in `docs/PROGRESS.md`. End commit
messages with the `Co-Authored-By` line.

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

### Step 4 — The WebSocket API ✅

**Crates.** `cargo add axum --features ws`, `cargo add futures-util`, `cargo add --dev tokio-tungstenite`
(in `node/c2-node`).

**New files.**

`src/alerts.rs`: the alert table, plain data like `store.rs`.
- `Alerts { by_id: HashMap<String, Alert>, order: Vec<String> }`.
- `publish(alert) -> (Alert, created: bool)`: upsert by `alert_id`. **`acknowledged` is sticky:** the stored value
  is `held.acknowledged || incoming.acknowledged`, because acknowledging is the operator's write and the sim
  republishes the alert every tick with whatever it last knew.
- `acknowledge(id) -> Result<Alert, String>`: sets the flag. Unknown id is an error.
- `all() -> Vec<Alert>` in insertion order.
- Unit tests: create, update, ack survives a republish with `acknowledged = false`, unknown id refused.

`src/node.rs`: the shared state and its event bus.
- `pub enum Event { Entity(store::Change), Task(tasks::TaskChange), Alert { alert: Alert, created: bool } }`.
- `pub struct State { pub clock: Clock, pub store: Store, pub tasks: Tasks, pub alerts: Alerts }`.
- `pub struct Node { pub node_id: String, pub state: tokio::sync::Mutex<State>, pub events: broadcast::Sender<Arc<Event>> }`
  (channel capacity 4096). Constructor `Node::new(node_id) -> Arc<Node>`.
- **Rule:** every mutation takes the lock, changes `State`, and sends its events **while still holding the lock**.
  A subscriber takes the lock, reads the snapshot and calls `events.subscribe()` before releasing it. Together
  these guarantee no gap and no duplicate between snapshot and live events.
- `spawn_expiry(node: Arc<Node>)`: a task that every 1 s calls `store.expire(now_ms)` under the lock and sends a
  `Deleted` event per removed entity.

`src/server.rs`: the axum app.
- `pub fn router(node: Arc<Node>) -> Router` with one route, `GET /api`, upgrading to a WebSocket.
- `pub async fn serve(listener: TcpListener, node: Arc<Node>)` so tests can bind port 0.
- Allow any origin (the Vite dev server is on another port). No auth yet (phase 5).

**Per connection** (`async fn connection(socket, node)`):
1. The first frame must be a `ClientMessage` with `Hello`; otherwise close. Its `name` is the client's identity
   and **the owner key for everything it publishes** (`"sim"`, `"browser"`). Reply `Welcome { node_id, time }`.
2. Split the socket. One task writes: it owns a `tokio::sync::mpsc` of `ServerMessage`s and sends each as a
   binary frame (`prost::Message::encode_to_vec`). The read loop handles requests.
3. `Subscribe` replaces the connection's subscription. Under the lock: send `PREEXISTING` for every matching
   entity, every task (if `tasks`), every alert (if `alerts`), then hold the `broadcast::Receiver`. Forward live
   events that match.
   - *Matching:* `templates` empty or containing `entity.ontology.template`. A `Deleted` event for an entity this
     connection was sent is always forwarded (keep a `HashSet` of sent ids).
   - *Component trimming:* if `components` isn't empty, clear every component field not named. One `match` from
     field name (`"ontology"`, `"aliases"`, `"mil_view"`, `"location"`, `"health"`, `"power_state"`, `"sensors"`,
     `"tracked"`, `"overrides"`, `"geo_shape"`, `"geo_details"`, `"task_catalog"`) to clearing the field. The
     header fields (id, liveness, expiry, provenance) are never trimmed.
   - *Rate limit:* if `rate_limit_ms > 0`, keep a `HashMap<entity_id, (last_sent: Instant, pending: Option<Entity>)>`.
     An update inside the window replaces `pending` instead of being sent. A 100 ms interval timer flushes pending
     entries whose window has passed. **The latest state always arrives**: an asset that stops must not be left
     drawn where the dropped update had it. `Created` and `Deleted` are never delayed.
   - *Lag:* `RecvError::Lagged` means the client fell more than 4096 events behind: close the socket. The client
     reconnects and gets a fresh snapshot.
4. A `Heartbeat { time }` every 5 s, from the writer task.
5. Requests, each answered `Accepted { request_id, id }` or `Rejected { request_id, reason }` (reason from the
   `Display` impls already in `store.rs` and `tasks.rs`):

   | Request | Allowed for | Does |
   | --- | --- | --- |
   | `PublishEntity` | workload: any; operator: only `TEMPLATE_GEO` (zones) | `store.publish(owner, entity, clock.now())` |
   | `DeleteEntity` | both (owner check in the store) | `store.delete` |
   | `OverrideEntity` | operator | `store.override_field`, provenance = `{ source_node_id: node_id, integration_name: owner, source_update_time: clock.now() }` |
   | `CreateTask` | operator | `tasks.create`; `id` in the reply is the new task id |
   | `CancelTask` | operator | `tasks.cancel` |
   | `UpdateTask` | workload | `tasks.update` |
   | `PublishAlert` | workload | `alerts.publish` |
   | `AcknowledgeAlert` | operator | `alerts.acknowledge` |

   A request not allowed for the role is `Rejected` with "not allowed for this role". Every accepted write
   calls `clock.observe` on any stamp it carried, then broadcasts its events.

**`main.rs`.** Build the node, `spawn_expiry`, bind `0.0.0.0:{port}`, `serve`, and stop cleanly on Ctrl-C
(`tokio::signal::ctrl_c` with axum's `with_graceful_shutdown`). Log each connection's hello name and role, and
disconnects.

**Tests** (`tests/api.rs`, tokio-tungstenite clients against `serve` on port 0):
- A workload publishes an asset; an operator that subscribes afterwards receives it as `PREEXISTING`; a second
  publish arrives as `UPDATE`.
- Two subscribers; one disconnects mid-stream; the other keeps receiving.
- An operator's `CreateTask` reaches a workload subscribed to tasks as `CREATED`; the workload's `UpdateTask` with
  a stale version gets `Rejected`.
- An operator `PublishEntity` of an asset is `Rejected`; of a zone is `Accepted`.
- With `rate_limit_ms: 500`, ten updates in 100 ms deliver at most two, and the last one is the tenth.
- Component trimming: subscribing with `["location"]` delivers no `health`.

*Done when:* the tests above pass, `cargo clippy --all-targets` is clean, and `cargo run` serves `/api`.

*As built:* `src/alerts.rs` (sticky acknowledgement), `src/node.rs` (`State`, `Node`, the `Event` bus, `Node::apply` for every request and its role check, `spawn_expiry`) and `src/server.rs` (`/api`, `serve`, `serve_until` for graceful shutdown). One `select!` loop per connection handles requests, live events, the 5 s heartbeat and the 100 ms rate-limit flush, instead of a separate writer task. A new `Subscribe` replaces the old one and sends `DELETED` for entities the old one had sent that the new one doesn't match; each `Subscribe` is answered `Accepted`. 8 API tests in `tests/api.rs`, 3 alert unit tests.

*Reviewed:* 31 tests pass (22 unit, 8 API, 1 schema), clippy and fmt clean, matches the plan. One `select!` loop per
connection rather than a separate writer task, which is fine: a slow client only holds up its own loop. The
review found three problems in how the sim's data will meet the node. They are fixes in `convert.ts` and one node
feature, listed at the top of step 6.

### Step 5 — Persistence ✅

The node keeps what people made (zones, classifications, orders, alerts and their acknowledgements) across a
restart. What sensors and assets publish is not kept: the publishers republish within seconds, which is Lattice's
rule too.

**Crates** (in `node/c2-node`): `cargo add rusqlite --features bundled` and `cargo add --dev tempfile`. The bundled
SQLite is C compiled by the Build Tools' `cl.exe` and includes the R*Tree module. The first build takes a few
minutes; keep `-j 2`.

**What is stored.**

| Kept | Where it comes from in the code | Restored as |
| --- | --- | --- |
| Entities with `no_expiry` (zones) | `Store::published` | `Store` entries, with their owner |
| Corrections (overrides) | `Store::corrections` | the corrections table, even for entities that aren't there yet |
| Tasks, in creation order | `Tasks::by_id` + `order`, and `issued` | `Tasks`, so TASK numbers continue |
| Alerts, in order | `Alerts::by_id` + `order` | `Alerts`, with `acknowledged` intact |
| The clock's last stamp | `Clock` | `Clock`, so stamps never go backwards after a restart |
| A bounding box per entity with a position or shape | any entity change | the R*Tree, rebuilt as entities are republished |

**`src/db.rs`** — the only file that touches SQLite.
- `pub struct Db(rusqlite::Connection)`. `Db::open(path: &str) -> rusqlite::Result<Db>` accepts a file path or
  `":memory:"`. On open: `PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;` and create the tables if missing:
  ```sql
  CREATE TABLE IF NOT EXISTS entities   (id TEXT PRIMARY KEY, owner TEXT NOT NULL, bytes BLOB NOT NULL);
  CREATE TABLE IF NOT EXISTS corrections(entity_id TEXT, field_path TEXT, value BLOB NOT NULL,
                                         provenance BLOB NOT NULL, PRIMARY KEY (entity_id, field_path));
  CREATE TABLE IF NOT EXISTS tasks      (id TEXT PRIMARY KEY, seq INTEGER NOT NULL, bytes BLOB NOT NULL);
  CREATE TABLE IF NOT EXISTS alerts     (id TEXT PRIMARY KEY, seq INTEGER NOT NULL, bytes BLOB NOT NULL);
  CREATE TABLE IF NOT EXISTS meta       (key TEXT PRIMARY KEY, value BLOB NOT NULL);
  CREATE VIRTUAL TABLE IF NOT EXISTS entity_area USING rtree(rowid, min_lat, max_lat, min_lon, max_lon);
  CREATE TABLE IF NOT EXISTS entity_area_id (id TEXT PRIMARY KEY, rowid INTEGER NOT NULL);
  ```
  Messages are stored as prost bytes (`encode_to_vec`), so the `.proto` files stay the only record format.
  `meta` holds `issued` (u64, little-endian bytes) and `clock` (an encoded `Hlc`).
- Load: `load_entities() -> Vec<(String, Entity)>`, `load_corrections() -> Vec<(String, String, Entity, Provenance)>`,
  `load_tasks() -> Vec<Task>` and `load_alerts() -> Vec<Alert>` (both `ORDER BY seq`), `load_issued() -> u64`,
  `load_clock() -> Option<Hlc>`.
- Write, all on a `rusqlite::Transaction`: `put_entity`, `delete_entity`, `put_correction`, `put_task`,
  `put_alert`, `put_meta`, `put_area(id, bbox)`, `delete_area(id)`. `seq` for a new task or alert is
  `COALESCE(MAX(seq), 0) + 1`; an update keeps its `seq` (`INSERT ... ON CONFLICT(id) DO UPDATE SET bytes = ...`).
- `within(min_lat, min_lon, max_lat, max_lon) -> Vec<String>`: ids whose box overlaps, by joining `entity_area` to
  `entity_area_id`. Nothing calls it from the API yet; the filter tree's `WITHIN` will.
- `fn bbox(e: &Entity) -> Option<[f64; 4]>`: a point box from `location.position`; the min and max of a polygon's
  points; a circle's centre ± radius, converted with 111 320 m per degree of latitude and
  `111 320 · cos(lat)` per degree of longitude (the same flat-earth factor as `frontend/src/data/geo.ts`).

**Changes to the existing pieces** (they stay free of I/O; `db.rs` and `node.rs` do the writing):
- `store.rs`: `pub fn published(&self, id) -> Option<(&str, &Entity)>` (owner and the entity as published, without
  corrections, which is what gets stored); `pub fn corrections_of(&self, id) -> Vec<(String, Entity, Provenance)>`;
  `pub fn restore(entities, corrections) -> Store`, which inserts without the ownership and age checks.
- `tasks.rs`: `pub fn issued(&self) -> u64`; `pub fn restore(tasks: Vec<Task>, issued: u64) -> Tasks`.
- `alerts.rs`: `pub fn restore(alerts: Vec<Alert>) -> Alerts`. Also bound the history: keep every active alert
  and at most the 500 most recently cleared, dropping older cleared ones (from memory and, via `node.rs`, from
  the table), so a long run doesn't grow without end. Add a unit test.
- `hlc.rs`: `pub fn restore(&mut self, last: &Hlc)`, which is `observe` without the +1. A unit test that a
  restored clock stamps after the stored stamp, even with the wall clock behind it.

**`node.rs`.**
- `State` gains `db: Db`. `Node::new(node_id)` becomes `Node::open(node_id, db_path) -> rusqlite::Result<Arc<Node>>`,
  which loads everything above and builds `Store::restore`, `Tasks::restore`, `Alerts::restore` and a restored
  `Clock`. Keep `Node::new(node_id)` as `open(node_id, ":memory:")` so the step 4 tests don't change.
- **Write-through in `apply`:** after a mutation succeeds and before its events are sent, write what it changed in
  one transaction:
  - Entity created or updated: if the entity is `no_expiry`, `put_entity` with the published entity and owner.
    For every entity, `put_area` if `bbox` returns one.
  - Entity deleted: `delete_entity` and `delete_area`.
  - Override: `put_correction`.
  - Task change(s): `put_task` for each, and `put_meta("issued")`.
  - Alert published or acknowledged: `put_alert`, and delete any rows the history bound dropped.
  - Every transaction also writes `put_meta("clock")` with the clock's latest stamp.
- The expiry sweep in `spawn_expiry` deletes the areas of what it removed, in one transaction per sweep.
- **If a write fails**, log it with `tracing::error!` and carry on: memory stays the source of truth while the
  node runs, and a failed write only costs what a restart would have kept. Don't reject the client's request.
- Don't write on heartbeats. A heartbeat stamp that isn't stored is harmless, because a restored clock also
  takes the wall clock into account.

**`main.rs`.** Add `--db <path>` (default `c2-node.db` in the working directory). Log the path and how many
zones, corrections, tasks and alerts were restored. Add `*.db`, `*.db-wal` and `*.db-shm` to `node/.gitignore`.

**Tests.**
- `db.rs` unit tests: tables are created on a fresh `:memory:` database and opening twice is harmless; `bbox` for
  a point, a polygon and a circle; `within` finds a zone for a box around it and nothing for a box elsewhere.
- `tests/persistence.rs`, driving `Node::apply` directly (no socket), on a `tempfile::tempdir()` path:
  1. As an operator: publish a zone, classify a track (after a workload published it), create a task. As a
     workload: advance the task to EXECUTING, publish an alert. As an operator: acknowledge it.
  2. Drop the node, `Node::open` the same path.
  3. The zone is there with its owner; the track is **not**; the task is EXECUTING with the same version; the
     alert is acknowledged; the next task created is `TASK-002`; a fresh stamp orders after every stored stamp.
  4. The workload republishes the track as unknown: it comes back **hostile**, because the correction was kept.
  5. The operator (owner `browser`) can still rename and delete the restored zone; a workload can't.

*Done when:* the tests pass, clippy and fmt are clean, and by hand: run `cargo run -- --db test.db`, connect,
publish a zone, stop the node with Ctrl-C, start it again, and the zone is in the first snapshot.

*As built:* `src/db.rs` (schema as above, `Db::open`, `load`, `batch` giving a `Writer` for one transaction, `within`, `bounds`). `Node::open` restores the store, tasks, alerts and clock and logs the counts; `Node::new` is `open(":memory:")`. `Store::restore`, `published` and `corrections_of`, `Tasks::restore` and `issued`, `Alerts::restore`, and `Clock::restore` as specified. `apply` now runs `State::handle`, then `State::persist` (one transaction), then sends the events. The alert history keeps every active alert and the 500 most recently cleared, and the dropped rows are deleted from the table. `load` clears the R*Tree and rebuilds it for the restored zones only, so it never holds a box for a track the node lacks. 27 unit tests, 8 API tests, 3 in `tests/persistence.rs`. Checked by hand that the binary starts, creates the database and logs the restore counts; the zone-survives-a-restart case is the `tests/persistence.rs` one, which drives `Node::apply` directly rather than a socket.

### Step 6 — The simulator as a workload

**Fixes found reviewing step 4. Do these first in step 6, or the picture won't survive contact with the node:**

1. **Every sim entity would be deleted within a second.** `convert.ts` turns simulation seconds into wall time from
   `SIM_EPOCH_MS = 2026-01-01`, so an asset's `expiry_time` (last heard + 5 min) is in January, and the node's
   expiry sweep, which runs on the real clock, removes it at once. Make the epoch a setting: replace the
   constant with `let epochMs = Date.UTC(2026, 0, 1)` plus `export function setEpoch(ms: number)`. The sim calls
   `setEpoch(Date.now())` before its first tick, so its times are real wall times. The round-trip check keeps the
   default. (The browser side is in step 7.)
2. **Updates to a track nobody can see would be refused as stale.** `trackToEntity` stamps
   `provenance.source_update_time` with `lastSeen`, which stops moving once no sensor holds the track. Its
   quality draining and `trackedBy` emptying then arrive with the same stamp, and the store drops them. Stamp the
   provenance with the publish time instead: `trackToEntity(t, now)` with `now = world.time`. `lastSeen` already
   travels in `tracked.last_measurement_time`, and `entityToTrack` reads it from there, so the round trip doesn't
   change.
3. **Offline would never show.** A silent asset republished with the same `lastHeard` stamp is refused as stale,
   so `link: 'offline'` never reaches the browser. It's also the wrong model: the schema says
   `ConnectionStatus` is "set by the receiving node, not the asset". So:
   - The sim **doesn't publish an asset while `isSilent(asset.id, world.time)`**. It is sending nothing.
   - The node gains `spawn_link_watch` in `node.rs`, beside `spawn_expiry`: every second, any `TEMPLATE_ASSET`
     entity whose `provenance.source_update_time.physical_ms` is more than 60 s behind the wall clock gets
     `health.connection_status = OFFLINE` and `health.status = OFFLINE`, as an `Updated` event. Add
     `Store::set_connection(id, ConnectionStatus) -> Option<Change>`: a node-side write that skips the
     ownership check and **leaves the provenance stamp alone**, so the owner's next publish (link back) isn't
     refused as stale and flips it back to online itself. The browser needs nothing more: `entityToAsset` reads
     `connection_status`, and the app derives offline health and the sensor from `link`.
   - Unit test in `store.rs` for `set_connection`, and an API test that an asset unpublished for 60 s (use a
     small timeout constant in the test) goes offline and comes back on its next publish.

**Where.** `frontend/sim/` with `main.ts` and `client.ts`, reusing `frontend/src/data/*` and
`frontend/src/proto/convert.ts` unchanged where possible. Node.js 24 runs it after bundling with rolldown, the same
way `npm run check:schema` does: add `"sim": "rolldown sim/main.ts --format esm --platform node --file node_modules/.cache/sim.mjs --log-level warn && node node_modules/.cache/sim.mjs"`.
Node 24 has a global `WebSocket`, so no extra package. Configure the node's URL with `C2_NODE_URL` (default
`ws://localhost:7070/api`).

**`client.ts`.** A small typed client shared by the sim and, in step 7, the browser:
- `connect(url, hello)`: opens the socket (`binaryType = 'arraybuffer'`), sends `Hello`, resolves on `Welcome`.
- `request(body) -> Promise<Accepted>`: sets a fresh `request_id`, rejects on `Rejected`.
- `subscribe(sub)`, and `onEntity`, `onTask`, `onAlert` callbacks.
- Reconnect with backoff (1 s doubling to 10 s) when the socket closes or two heartbeats (10 s) are missed; on
  reconnect, send hello and the last subscription again.
- Lives in `frontend/src/lib/nodeClient.ts` so both builds import it.

**The loop** (`sim/main.ts`), once a second:
1. `world = stepWorld(world, 1)`, exactly as `App.tsx` does today.
2. Publish every asset (`assetToEntity`) and every track (`trackToEntity`). A track that disappeared from
   `world.tracks` is published with `is_live = false` (or `DeleteEntity`).
3. Publish every alert that changed since the last tick (`alertToProto`).
4. Publish every task that changed (`taskToProto` + `UpdateTask`) with a `status_version` one higher than the last
   one sent for that task. Keep `Map<taskId, version>` in the sim. `Task` in `data/tasks.ts` doesn't carry a
   version and doesn't need to.

**Inputs from the node.** The sim subscribes to `TEMPLATE_GEO` entities, tracks' overrides, tasks and alerts:
- **Zones:** each geo entity → `entityToZone`; on any change, `world = withZones(world, zones)`. The sim never
  publishes zones. The operator owns them.
- **Classifications:** an override on a track's `mil_view.disposition` → `classify(world.tracks, id, disposition,
  world.time)`. Keep publishing the sensed disposition (`unknown`): the node's override layer is what makes the
  classification stand, as Lattice does it.
- **Orders:** a task event with status `CREATED` and an assignee the sim simulates → adopt it into the world.
  This needs one new function in `data/tasks.ts`, `adoptTask(world, task)`: like `assignTask`, but it takes the id
  and name the node gave the task instead of numbering its own. Refusals (low battery, link down, wrong catalog)
  still come out of `refusal` as `rejected` and are reported through `UpdateTask` like any other step.
  `assignTask` stays for the opening orders and becomes a thin wrapper.
- **Stop:** a task event with `cancel_requested = true` → `stopTask(world, assetId)`. The accept or refuse that
  follows flows back through the normal task publishing.
- **Acknowledgements:** an alert event with `acknowledged = true` → `acknowledge(world.alerts, id)`, so the sim's
  next publish agrees with the node.

**Opening orders.** `initialWorld` still issues them. The sim registers them through `UpdateTask` (the task
manager accepts an unknown id from a workload as a new task, already tested in step 3), so the node's numbering
continues after TASK-006.

**Ids.** Task ids are the node's from now on (`task-7`, named `TASK-007`). Track and alert ids stay the sim's
(`trk-3`, `alert-12`). The sim owns those entities.

**Test.** A script (`sim/smoke.ts`, run like `check:schema`) starts nothing itself; with `c2-node` and the sim
running, it connects as an operator, waits for six assets and at least one track, issues a Hold to DELTA-4 and
checks it walks created → sent → wilco → executing, classifies a track hostile and checks the next update still
says hostile, and acknowledges an alert and checks it stays acknowledged.

*Done when:* the smoke script passes against a running node and sim.

### Step 7 — The browser on the stream

**`App.tsx`.** Replace the `useState<World>` + `setInterval(stepWorld)` pair with a `useNodePicture()` hook
(`src/lib/useNodePicture.ts`) that returns the same shape (`time`, `assets`, `tasks`, `tracks`, `zones`,
`alerts`), so `MapView`, the panels and the hover card don't change:
- Connect as an operator named `browser` and subscribe to everything with `rate_limit_ms: 250`.
- Keep maps by id, converted back with `entityToAsset`, `entityToTrack`, `entityToZone`, `protoToTask`,
  `protoToAlert`, routed by `ontology.template`.
- **Time.** The browser calls `setEpoch(0)`, so every time it converts is plain wall-clock seconds, the same
  scale the sim publishes on (step 6, fix 1). Only differences are ever shown ("Last heard 3 s ago", stale
  tracks), so the scale doesn't matter. But first `grep` the components for any place that shows `time` or
  a stored time as an absolute number, and make it relative or a wall-clock time.
- `time` itself: heartbeats come every 5 s, too coarse for a clock the UI counts in seconds. Take the offset
  `node_ms - Date.now()` from `Welcome.time` and each heartbeat, and tick `time = (Date.now() + offset) / 1000`
  locally once a second.
- Batch React updates: apply incoming events to a ref and flush to state at most every 100 ms
  (`requestAnimationFrame` or a timer). One `setState` per message would re-render the map hundreds of times a
  second.

**Operator actions become requests.** Every `setWorld(...)` call in `App.tsx` (lines that call `assignTask`,
`stopTask`, `classify`, `acknowledge`, `acknowledgeAll`, `withZones`) maps to one request:

| Today | Becomes |
| --- | --- |
| `assignTask(w, assetId, spec)` | `CreateTask { assignee_id, spec }` |
| `stopTask(w, assetId)` | `CancelTask` on that asset's live task |
| `classify(tracks, id, d, time)` | `OverrideEntity { field_path: "mil_view.disposition" }` |
| `acknowledge(alerts, id)` / `acknowledgeAll` | `AcknowledgeAlert` per id |
| add, rename, re-kind a zone (`withZones(...)`) | `PublishEntity(zoneToEntity(zone))` with a newer stamp |
| remove a zone | `DeleteEntity` |

Show a refusal (`Rejected`) the way failures show today, in the detail panel's warn tint.

**Zones move to the node.** `lib/zoneStore.ts` (localStorage) is no longer the source of truth. On first
connection, if the node has no zones and localStorage does, publish the saved ones once, so nobody loses zones they
drew. Then `zoneStore.ts` is deleted. With no saved zones, the browser publishes `INITIAL_ZONES` once.

**Link status.** The top bar's Live badge also reflects the node link: "Node offline" in amber when the socket is
down or heartbeats stop, alongside the existing links-down count.

**One command.** `npm run dev` starts all three with `concurrently` (add as a dev dependency):
`cargo run --manifest-path ../node/Cargo.toml -j 2`, `npm run sim`, and `vite`. Document the three separate
commands in `docs/PROGRESS.md` too.

**Remove the in-browser simulation path** once this works: `App.tsx` no longer imports `stepWorld` or
`initialWorld`. The sim workload is now the only thing running them.

*Done when:* the app looks and behaves as before phase 2 (check the whole UI by hand: orders and the handshake,
stop and refusal, classify, zone draw/rename/delete, alerts and acknowledge, FOXTROT-6's dropout); `npm run
check:schema` still passes; closing the browser and reopening it shows the same picture, because it lives in the
node; and restarting the node keeps zones, classifications and task history.

---

## Out of scope

More than one node, peer sessions and replication (phases 3–4), certificates and signed commands (phase 5), the
gateway profile and bridges (phase 6), and the MCU and real workloads (phase 7).
