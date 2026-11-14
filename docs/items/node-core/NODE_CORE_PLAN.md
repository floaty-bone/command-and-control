# Node core: one node

Phase 2 of [ARCHITECTURE.md §14](../../architecture/ARCHITECTURE.md#14-from-todays-app-to-this). The Rust process that holds the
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
feature, now parts 6a and 6b of step 6.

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

*Reviewed:* 39 tests pass (27 unit, 8 API, 3 persistence, 1 schema), clippy and fmt clean, matches the plan. Two
things to know, neither a problem yet: SQLite is written from inside the async lock on a runtime thread, which
is fine at one sim's dozen writes a second but wants a writer thread or `spawn_blocking` at gateway volumes; and
every moving asset and track rewrites its R*Tree row on each publish, though only zones are kept. Restarting
with step 5 in place is what exposed the id collisions that step 6 now handles (6a part 2, and run ids in 6d).

### Step 6 — The simulator as a workload ✅

The simulation leaves the browser and runs as its own process, talking to the node over the same API the browser
will use in step 7. It publishes assets, tracks and alerts, carries out the tasks the node routes to it, and reads
zones, classifications, stops and acknowledgements back from the node.

Do the parts in order. Each ends with something that can be tested on its own.

#### 6a — Node changes (Rust)

1. **Connection status is the node's call.** The schema says `ConnectionStatus` is "set by the receiving node,
   not the asset", and a silent asset republished with an unchanged stamp is refused as stale, so offline could
   never show the other way.
   - `Store::set_connection(&mut self, id, ConnectionStatus) -> Option<Change>`: a node-side write that skips the
     ownership check, sets `health.connection_status` and, when offline, `health.status = OFFLINE`, and **leaves
     `provenance` alone**, so the owner's next publish isn't refused as stale and puts it back online itself.
     Returns `None` if nothing changed or the entity isn't an asset.
   - `spawn_link_watch(node)` in `node.rs`, beside `spawn_expiry`, every second: any `TEMPLATE_ASSET` whose
     `provenance.source_update_time.physical_ms` is more than `LINK_TIMEOUT` (60 s, a `pub const`) behind the
     wall clock goes offline, announced as an `Updated` event. Nothing is persisted (assets aren't). Make the
     timeout a parameter of the watch so the test can use 200 ms. Start it in `main.rs`.
   - Tests: a `store.rs` unit test (offline set, provenance unchanged, a newer publish brings it back), and an
     API test with a short timeout: publish an asset, wait, see an `UPDATE` with `CONNECTION_STATUS_OFFLINE`,
     republish, see it online.
2. **The node names every task, including the ones an agent brings.** Today `Tasks::update` takes an unknown id
   from a workload as-is. When the sim restarts it would register its opening orders as `task-1` to `task-6`
   again, colliding with tasks the node restored from its database (step 5). Instead:
   - `UpdateTask` for an unknown id from a workload **registers** it: the node gives it the next id and name
     (`task-13`, `TASK-013`) and replaces the assignee's live task, exactly as `create` does. The `Accepted`
     reply's `id` carries the new id. Split this out as `Tasks::register(task) -> Vec<TaskChange>`, called by
     `update` for unknown ids; drop the "keep numbering past the agent's id" rule, which is no longer needed.
   - Update the step 3 unit test `an_agent_can_register_an_order_it_already_had` to the new behaviour, and add
     one that registering replaces the assignee's live task.

*Done when:* `cargo test`, clippy and fmt pass.

#### 6b — Converter fixes (`frontend/src/proto/convert.ts`)

1. **Real time, not a 2026-01-01 epoch.** Simulation seconds become wall time from `SIM_EPOCH_MS = 2026-01-01`,
   so an asset's `expiry_time` (last heard + 5 min) is in January and the node's expiry sweep, on the real clock,
   would delete every sim entity within a second. Replace the constant with `let epochMs = Date.UTC(2026, 0, 1)`
   and `export function setEpoch(ms: number)`; export `epoch()` for readers. The sim calls `setEpoch(Date.now())`
   before its first tick. The round-trip check keeps the default.
2. **Stamp tracks with the publish time.** `trackToEntity` stamps `provenance.source_update_time` with `lastSeen`,
   which stops moving once no sensor holds the track, so its quality draining and `trackedBy` emptying would be
   refused as stale. Make it `trackToEntity(t, now)` and stamp with `now` (`world.time`). `lastSeen` already
   travels in `tracked.last_measurement_time`, which is where `entityToTrack` reads it. Update the call in
   `roundtrip.check.ts`.

*Done when:* `npx tsc -b` (six known errors only), `npx oxlint src` and `npm run check:schema` pass.

#### 6c — The client (`frontend/src/lib/nodeClient.ts`)

One small typed client, used by the sim now and the browser in step 7. No React in it.
- `class NodeClient` with `constructor(url, hello: { role, name })`. Uses the global `WebSocket` (Node 24 has
  one, browsers too), `binaryType = 'arraybuffer'`, frames encoded with `toBinary(ClientMessageSchema, ...)` and
  decoded with `fromBinary(ServerMessageSchema, ...)`.
- `connect(): Promise<Welcome>`: opens, sends `Hello`, resolves on `Welcome`.
- `request(body): Promise<string>`: sets `requestId` to an increasing counter, resolves with `Accepted.id`,
  rejects with `Rejected.reason`. Pending requests are rejected if the socket closes.
- `subscribe(sub): Promise<void>`: resolves on its `Accepted`. **The server sends the whole snapshot before
  that `Accepted`,** so when it resolves every `PREEXISTING` event has already been delivered. The sim relies on
  this to have the zones before its first tick.
- Callbacks: `onEntity(type, entity)`, `onTask(type, task)`, `onAlert(type, alert)`, `onStatus(up: boolean)`.
- Reconnect: when the socket closes or no frame arrives for 12 s (heartbeats come every 5 s), close it and retry
  with backoff (1 s doubling to 10 s); on reconnect send hello and the last subscription again, then
  `onStatus(true)`.

#### 6d — The simulator (`frontend/sim/main.ts`)

**Running it.** Add to `frontend/package.json`:
`"sim": "rolldown sim/main.ts --format esm --platform node --file node_modules/.cache/sim.mjs --log-level warn && node node_modules/.cache/sim.mjs"`.
The node URL comes from `C2_NODE_URL` (default `ws://localhost:7070/api`). Hello as `{ role: WORKLOAD, name: 'sim' }`.
`name` is the owner key, so it must stay `sim` across restarts.

**Ids that survive restarts.** Track and alert ids restart at `trk-1` and `alert-1` every time the sim starts,
and the node keeps corrections and alerts across its own restarts (step 5). A new `trk-1`, a different contact,
would inherit the last run's classification, and a new `alert-1` the last run's acknowledgement. Give each run
an id, `run = Date.now().toString(36)`, and publish tracks and alerts as `${run}-${id}` (`lc3x9-trk-1`). Display
names (`TRK-001`) don't change. Strip the prefix when reading the node's events back. Keep it in two small
helpers in `main.ts`, not in `data/`.

**Startup.**
1. `setEpoch(Date.now())`; `world = initialWorld([])`. Zones come from the node, not localStorage.
2. Connect, then `subscribe({ templates: [GEO, TRACK], tasks: true, alerts: true })` and wait for it. Tracks are
   in the subscription only to read operator overrides back. The sim ignores everything else in its own echoes.
3. Apply the snapshot's zones (see *Inputs*).
4. **Register the opening orders:** for each task in `world.tasks`, `UpdateTask` with `taskToProto(task)` and
   `status_version: 1`. Await the `Accepted` and rename the task in the world to the node's id and name with a
   new `renameTask(world, oldId, newId, newName)` in `data/tasks.ts`. Do this before the first tick, so every
   later update uses the node's id.
5. Start the tick.

**The tick**, once a second (`setInterval`, as `App.tsx` does today):
1. `world = stepWorld(world, 1)`.
2. **Assets:** publish `assetToEntity(a)` for every asset **except those silent right now**
   (`isSilent(a.id, world.time)`). A silent asset sends nothing; the node marks it offline after 60 s (6a).
3. **Tracks:** publish `trackToEntity(t, world.time)` for every track. A track gone from `world.tracks` since the
   last tick gets `DeleteEntity` (keep the previous tick's id set).
4. **Alerts:** publish `alertToProto(a)` for each alert whose encoded bytes differ from what was last sent (keep a
   `Map<id, string>` of the last `JSON.stringify`, or compare fields). Unchanged alerts aren't resent.
5. **Tasks:** for each task that changed since last tick (same comparison), send `UpdateTask` with
   `status_version` one higher than the last sent for it (`Map<taskId, number>` in the sim).
6. Requests aren't awaited one by one inside the tick; collect the promises and log any rejection except
   `older than what the node holds`, which is expected noise after a reconnect.

**Inputs from the node** (from the `onEntity`, `onTask` and `onAlert` callbacks; each applies only if it changes
the world, which keeps the sim's own echoes from looping):
- **Zones:** keep a `Map<id, Zone>` of every `TEMPLATE_GEO` entity (`entityToZone`); on create, update or delete,
  `world = withZones(world, [...map.values()])`. The sim never publishes zones: the operator owns them.
- **Classifications:** on a `TEMPLATE_TRACK` event whose `overrides` include `mil_view.disposition`, read the
  disposition from the event's `mil_view`. If the world's track (prefix stripped) has a different disposition,
  `classify(world.tracks, id, disposition, world.time)`. Keep publishing the sensed `unknown`: the node's
  override layer is what makes the classification stand, as in Lattice.
- **New orders:** a task event of type `CREATED` with status `TASK_STATUS_CREATED`, for an assignee in
  `world.assets`, and not already in the world → `world = adoptTask(world, protoToTask(task))`. `adoptTask` is new
  in `data/tasks.ts`: what `assignTask` does (refusal check, replacing the live order, starting the handshake),
  but keeping the given id and name instead of numbering its own. Make `assignTask` number a task and call
  `adoptTask`, so the logic exists once. Set the sim's version map entry to the node's `status_version`.
- **Stops:** a task event with `cancel_requested` true for a task the world has and that isn't already
  cancel-requested → `world = stopTask(world, task.assigneeId)`. The asset's accept or refusal goes back through
  step 5 of the tick.
- **Acknowledgements:** an alert event with `acknowledged` true for an alert the world has unacknowledged →
  `world = { ...world, alerts: acknowledge(world.alerts, id) }`.

**Reconnects and restarts.**
- The node restarts: the client reconnects and resubscribes. The sim keeps ticking and publishing; tasks
  continue because the node restored them with their versions.
- The sim restarts: new run id, so its tracks and alerts are new. Its old assets are overwritten by the new
  publishes (same ids, owner `sim`, newer stamps). Its opening orders are registered again and replace the old
  run's live orders (6a, part 2).

#### 6e — Smoke test (`frontend/sim/smoke.ts`)

Run like the sim (`"sim:smoke"` script). It starts nothing: with `c2-node` and the sim running, it connects as an
operator named `smoke` and checks, failing with a clear message on a 20 s timeout for each:
1. Six assets arrive, and at least one track within a minute.
2. Publishing `INITIAL_ZONES` (as the browser will in step 7) is accepted, and the sim starts raising zone alerts
   for CHARLIE-3 crossing NO-GO.
3. A Hold for DELTA-4 walks created → sent → wilco → executing.
4. Classifying a track hostile: the next update of that track still says hostile.
5. Acknowledging an alert: it stays acknowledged over the next three ticks.
6. FOXTROT-6 goes `CONNECTION_STATUS_OFFLINE` about 60 s after it goes quiet (90 s into the sim), then online
   again. This one takes up to four minutes, so put it last behind a `--long` flag.

*Done when:* 6a's Rust tests pass; 6b's checks pass; `npm run sim:smoke` passes against a running `c2-node` and
`npm run sim` (and `--long` once). Then mark the step done and record the commands in `docs/PROGRESS.md`.

*As built:*
- **6a** (`742e378`): `Store::set_connection` and `silent_assets`; `node::spawn_link_watch` with `LINK_TIMEOUT`, started in `main.rs`; `Tasks::register`, called by `update` for an unknown id, and `update` now returns the changes it caused (the new task last). 44 tests.
- **6b:** `setEpoch`/`epoch` replace `SIM_EPOCH_MS`; `trackToEntity(t, now)`.
- **6c:** `src/lib/nodeClient.ts`, `NodeClient`, as specified. Heartbeats arm a 12 s watchdog; the first `connect()` keeps retrying until the node is up.
- **6d:** `sim/main.ts`, `npm run sim`. `adoptTask` and `renameTask` in `data/tasks.ts`; `assignTask` calls `adoptTask`. `sim/` is in `tsconfig.app.json`, so `tsc -b` checks it.
- **6e:** `sim/smoke.ts`, `npm run sim:smoke [-- --long]`. Passed against a running node and sim, including `--long` and after a sim restart.

*Reviewed:* 44 Rust tests pass, clippy and fmt clean; frontend type check, lint and `check:schema` clean. Run for real
against a node on a scratch database: `npm run sim:smoke -- --long` passed all six checks (assets and tracks, zone
alerts, the Hold handshake, classification standing, acknowledgement sticking, FOXTROT-6 offline and back), with
no refusals in the sim's log. The node was then killed and restarted on the same database: it restored 3 zones,
1 correction, 7 tasks and 4 alerts, the sim reconnected by itself, and the smoke test passed again. Two follow-ups
found, both now part 7a: updates in flight when the link drops are never resent, and alerts from a sim that died
stay active forever.

*Differences and things found:*
- **Opening orders are registered under a run-prefixed id**, not `task-1`…`task-6`: that is the node's own namespace, so a restarted sim hit "the task has already ended" on the ids a previous run had left behind.
- **Track ids in orders are prefixed too.** An investigate or engage order carries the run-prefixed track id on the wire; the sim strips it on adopting.
- **The sim learns the node's side of a task** (replaced, or cancelled before it was sent) from the task event, and marks its own copy to match rather than publishing an update the node would refuse.
- **Leftovers from an earlier run stay visible** until they expire: its tracks for up to 5 minutes, and its alerts for good (an active alert nobody clears). Fixing it belongs with the alert lifecycle in step 7 or later.
- **Escalation can't un-acknowledge.** The alert engine un-acknowledges an alert whose subject turns hostile, but the node's acknowledgement is sticky by design (step 4), so it stays acknowledged. Worth deciding in step 7 whether the node or the sim owns that.

### Step 7 — The browser on the stream ✅

The browser stops running the simulation and draws what the node streams to it. Every operator action becomes a
request to the node. Nothing on screen should look different.

Do the parts in order; each leaves the app working.

#### 7a — Two sim follow-ups found reviewing step 6

1. **Updates in flight when the link drops are lost.** The tick marks a task or alert as sent (`sentTasks`,
   `sentAlerts`) before the node answers. If the socket closes first, the request is rejected with "connection
   closed" and the change is never resent, so a task can sit at EXECUTING on the node after the sim finished it.
   Fix: in `client.onStatus`, when the link comes back up, clear `sentTasks` and `sentAlerts` so the next tick
   resends everything current. Keep `versions` (resending at a higher version is always accepted).
2. **Alerts from a sim that died stay active forever.** The node persists alerts (step 5), and nothing clears
   one whose run is gone. A new run doesn't own the old ids, but alerts carry no owner check. Fix: after the
   startup subscribe, for every `PREEXISTING` alert that is active (no `clearedTime`) and not from this run,
   publish it again with `clearedTime = now` and `detail` suffixed " (simulation restarted)". Tracks from old
   runs need nothing: they expire 5 minutes after they were last seen.

*Done when:* `npm run sim:smoke` still passes, and by hand: stop the node for 15 s while a task is executing,
start it again, and the task reaches the same state the sim has. Restart the sim while an alert is active and the
old alert shows as cleared.

#### 7b — The picture comes from the node (read-only)

New `src/lib/useNodePicture.ts`, a hook returning `{ time, assets, tasks, tracks, zones, alerts, linkUp, client }`:
- One `NodeClient` for the page (create it in the hook with `useRef`, close it on unmount). URL from
  `import.meta.env.VITE_C2_NODE_URL`, default `` `ws://${location.hostname}:7070/api` ``. Hello as
  `{ role: OPERATOR, name: 'browser' }`. `name` is the owner of the zones this browser draws.
- Subscribe to everything: `{ templates: [], tasks: true, alerts: true, rate_limit_ms: 250 }`.
- **Convert at the edge and keep plain maps** in a ref: `Map<id, Asset>`, `Map<id, Track>`, `Map<id, Zone>`,
  `Map<id, Task>`, `Map<id, Alert>`. Route entities by `ontology.template` (`ASSET` → `entityToAsset`, `TRACK` →
  `entityToTrack`, `GEO` → `entityToZone`); `DELETED` removes. Tasks with `protoToTask`, alerts with
  `protoToAlert`. **Use the ids exactly as the node has them** (the sim's run prefix included): the browser never
  strips them, and task specs already refer to tracks by those same ids.
- **Time:** call `setEpoch(0)` once, so every converted time is wall-clock seconds, the scale the sim publishes on
  (6b). Every time the UI shows is relative (`ago(time, …)` in `AlertPanel`, `TrackDetail`, `DetailPanel`;
  `isStale`), so the scale doesn't show. `time` itself ticks locally: keep `offsetMs = node_ms - Date.now()` from
  `Welcome.time` and each heartbeat (heartbeats only come every 5 s), and a 1 s interval sets
  `time = (Date.now() + offsetMs) / 1000`.
  - `NodeClient` doesn't expose heartbeats yet: add an `onHeartbeat(hlc)` callback (and call it for `Welcome` too).
- **Batch renders:** events update the ref maps; a 100 ms interval copies them into React state only if
  something changed (a dirty flag), producing arrays ordered as today: assets by id as the sim lists them, tracks
  by `firstSeen`, tasks and alerts in arrival order.
- `linkUp` from `client.onStatus`.

In `App.tsx`, replace `useState<World>(() => initialWorld(loadZones()))` and the `setInterval(stepWorld)` effect with
the hook. Leave every `setWorld(...)` call in place for now but make them do nothing (a temporary
`const setWorld = (_: unknown) => {}`), so this part can be checked on its own.

*Done when:* with `c2-node` and the sim running, the app shows the live picture exactly as it did: assets moving,
tracks appearing and going stale, alerts, tasks and their handshake, FOXTROT-6 going offline (grey, "Last heard"),
with the type check and lint clean.

#### 7c — Operator actions become requests

Replace each `setWorld(...)` in `App.tsx` with a request through `client` (from the hook). One small helper,
`act(body, onAccepted?)`, sends it and shows a refusal.

| Today in `App.tsx` | Request |
| --- | --- |
| `assignTask(w, assetId, spec)`: move to, orbit, hold, return to base, investigate, engage, search | `createTask { assigneeId, spec: taskToProto-style spec }`. Add `specToProto` as an export of `convert.ts` (it exists privately) |
| `stopTask(w, assetId)` | `cancelTask { taskId }` for `taskFor(tasks, assetId)` |
| `classify(tracks, id, disposition, time)` (two places: detail panel and context menu) | `overrideEntity { entityId, fieldPath: 'mil_view.disposition', value: { milView: { disposition } } }`; map the disposition with the table in `convert.ts` (export a `dispositionToProto`) |
| `acknowledge(alerts, id)` | `acknowledgeAlert { alertId }` |
| `acknowledgeAll(alerts)` | one `acknowledgeAlert` per alert where `needsAttention` |

- **Refusals happen in the sim now.** An order an asset won't take (low battery, link down) comes back as a task
  ending `rejected` with its reason, which the detail panel already shows. A `Rejected` reply from the node
  itself (role, validation) is rarer: show it as a one-line message in the inspector's warn tint that clears on the
  next selection.
- **Where the app selected the task it just created** (the code near line 59 that reveals "the acknowledgement
  handshake they just set off"), use the id from the `Accepted` reply.

*Done when:* every order type, stop (accepted and refused), classify from both places, acknowledge and acknowledge
all work as before.

#### 7d — Zones live in the node

- Drawing, renaming, re-kinding and deleting a zone become requests: the zone functions in `data/zones.ts`
  (`addZone`, `renameZone`, `setZoneKind`, `removeZone`) still compute the new zone; then
  `publishEntity(zoneToEntity(zone))`, or `deleteEntity { entityId }` for a delete. Leave `provenance` unset:
  the node stamps every publish, so each edit is newer than the last.
- **Rename publishes on commit** (blur or Enter), not on every keystroke. Check what `ZonePanel`/`ZoneDetail` do
  today and keep the text field's local state while typing.
- A drawn zone is selected right away by its id (`z-<uuid>`, already generated in `App.tsx`); it appears as soon
  as the node echoes it back, a few milliseconds later.
- `withZones` no longer runs in the browser: the sim re-evaluates alerts when the zone event reaches it.
- **One-time migration:** after the first snapshot, if the node has no zones: publish the zones saved in
  localStorage (`loadZones()`), or `INITIAL_ZONES` if there are none. Then delete `lib/zoneStore.ts` and its
  `saveZones` effect.

*Done when:* zones drawn, renamed, re-kinded and deleted show in a second browser tab at once, and survive a
node restart; a keep-out drawn across a vehicle's path raises its alert.

#### 7e — One command, link status, clean-up

- **Link status:** the top bar's Live badge shows **"Node offline"** in amber while `linkUp` is false, ahead of the
  links-down count. The map keeps the last picture rather than emptying.
- **One command:** add `concurrently` as a dev dependency. `package.json`: rename today's `dev` to `dev:web`
  (keep the `predev` Cesium copy on it as `predev:web`), and make
  `"dev": "concurrently -k -n node,sim,web -c blue,green,magenta \"cargo run -q -j 2 --manifest-path ../node/Cargo.toml -- --db ../node/c2-node.db\" \"npm run sim\" \"npm run dev:web\""`.
  The sim and the browser both reconnect, so start order doesn't matter.
- **Remove the in-browser simulation:** `App.tsx` no longer imports `stepWorld`, `initialWorld`, `assignTask`,
  `stopTask`, `classify`, `acknowledge*` or `withZones`. They stay in `data/` for the sim. Delete the temporary
  `setWorld`.
- **Docs:** `docs/PROGRESS.md` gets a short "Running it" section (the one command, and the three separate ones),
  phase 2 marked done, and the **Now** line pointing at phase 3. `ARCHITECTURE.md` §14 marks phase 2 done.

*Done when*, checked by hand in the browser: orders and the handshake for every type; stop, both accepted and
refused; classify; zone draw, rename, re-kind and delete; alerts, acknowledge, acknowledge all; FOXTROT-6's dropout
and return; the hover card and right-click menus. Then: closing and reopening the browser shows the same picture;
restarting the node keeps zones, classifications and task history; stopping the node shows "Node offline" and the
app recovers by itself when it's back. `npm run check:schema`, `npm run sim:smoke`, the type check and lint pass.

*As built:*
- **7a** (`sim/main.ts`): `sentTasks` and `sentAlerts` are cleared when the link comes back; alerts active from an earlier run are published again as cleared, with " (simulation restarted)". Checked: a 15 s node outage with the sim running recovers by itself and the smoke test passes after it.
- **7b** (`src/lib/useNodePicture.ts`): the hook as specified, plus `NodeClient.onHeartbeat`. Each collection (assets, tracks, zones, tasks, alerts) keeps its array identity until something in it changes, because `MapView` rebuilds zones and tasks on identity, not on content. `ready` is exposed for the zone migration.
- **7c** (`App.tsx`): `act()` sends a request and shows a node refusal in `.app__notice` until the next selection. `specToProto`, `dispositionToProto` and `DISPOSITION_PATH` are exported from `convert.ts`.
- **7d**: zone edits are `publishEntity` or `deleteEntity`; rename already committed on blur or Enter. **`lib/zoneStore.ts` became `lib/legacyZones.ts`, not deleted:** the one-time migration needs its validation. `takeLegacyZones()` returns the saved zones once, then sets `zones-migrated` and removes the old key, so deleting every zone later doesn't bring them back.
- **7e**: "Node offline" in the top bar after 1.5 s of no link; `npm run dev` runs node, sim and web together; the in-browser simulation is gone from `App.tsx`.

*Not checked by hand:* the browser walk-through in *Done when*. The only Chrome available during this work stalled under the map's software rendering (the pre-step-7 app did the same), so orders, zones and menus were checked at the API level by `sim:smoke` and by the type check and lint, not clicked through. A live page was seen once with the sim running: tasks with their statuses, alerts, the Live badge, and "1 link down" for FOXTROT-6.

---

## Out of scope

More than one node, peer sessions and replication (phases 3–4), certificates and signed commands (phase 5), the
gateway profile and bridges (phase 6), and the MCU and real workloads (phase 7).
