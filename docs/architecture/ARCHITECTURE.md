# Architecture

The target system: what runs on each node, how nodes talk, how data is shaped and replicated, and where we
deliberately depart from Lattice. Today's app is a single React frontend running a local simulation
([PROGRESS.md](../PROGRESS.md)); §14 explains how it grows into this. This is the design; the code as it stands is
drawn in [diagrams/](./README.md), and outside data has its own page, [DATA_SOURCES.md](./DATA_SOURCES.md).

Sources: Lattice's public model ([LATTICE_ARCHITECTURE.md](../reference/LATTICE_ARCHITECTURE.md),
[LATTICE_BENCHMARK.md](../reference/LATTICE_BENCHMARK.md), [LATTICE_TECH_STACK.md](../reference/LATTICE_TECH_STACK.md)),
plus our own design review. From Lattice we take the data model, the task lifecycle and the stream API. The parts
Lattice doesn't publish, or gets wrong for us, are our own: clocks, merge rules, the vehicle process split and the
transport.

---

## 1. Principles

1. **Local-first, peer to peer, no centre.** Nodes share data directly with each other (§5.2). Every node holds the picture it needs and keeps working alone. Links make it
   better but are never required. There is no broker and no master.
2. **One binary, three roles.** Asset, Operator and Gateway run the same node core with different profiles (§3).
3. **The vehicle never depends on the node.** The flight/drive controller accepts only validated setpoints plus a
   heartbeat, and falls back to a contingency on its own (§2).
4. **Isolation by process.** A crash in perception or planning never takes down the situational picture.
5. **Data has a class, and the class decides how it moves.** Ephemeral, durable, collaborative or command. Each
   class has its own replication rule (§4.2).
6. **One writer per thing.** Whoever produces an entity owns it. Others correct it through overrides, never by
   writing over it.
7. **Commands are not state.** Orders are signed, acknowledged and they expire. They are never merged.
8. **The UI is just another client.** If the operator UI can't be built on the public node API, the API is
   incomplete.

---

## 2. Inside one vehicle

Three layers, each one able to outlive the layer above it.

```
 ┌─────────────────────────── Companion computer (Jetson / ARM / x86) ───────────────────────────┐
 │                                                                                               │
 │   ┌──────────────┐   ┌──────────────┐   ┌──────────────┐                                      │
 │   │  Perception  │   │   Planning   │   │   ML / other │   workloads: may crash, restart,     │
 │   │ (CV, CUDA)   │   │ (mission,    │   │   data svcs  │   be swapped; any language           │
 │   │              │   │  routes)     │   │              │                                      │
 │   └──────┬───────┘   └──────┬───────┘   └──────┬───────┘                                      │
 │          └──────────── shared memory (Zenoh SHM) ─────────────┐                               │
 │                                                               │                               │
 │   ┌───────────────────────────────────────────────────────────▼───────────────────────────┐   │
 │   │  NODE CORE (Rust, own process)                                                        │   │
 │   │  entity store · task manager · fusion · replication · auth · link adapters · API      │   │
 │   └───────────────▲───────────────────────────────────────────────────────▲───────────────┘   │
 └───────────────────┼───────────────────────────────────────────────────────┼───────────────────┘
                     │ setpoints + heartbeat (narrow, validated)             │ Zenoh over radio /
                     │ state + health                                        │ SATCOM / wired / acoustic
 ┌───────────────────▼──────────────────────┐                                ▼
 │  MCU: our MPC + inner loops + contingency│                            the mesh
 └──────────────────────────────────────────┘
```

### 2.1 The MCU

- Runs **our own MPC** and the inner control loops. Solvers are code-generated for short horizons (acados, TinyMPC
  or OSQP codegen) so they fit an MCU's timing and memory.
- Its only input from the companion computer is a **narrow setpoint stream**: a small, versioned message
  (target state, limits, mode) with a sequence number and a heartbeat. The MCU bounds-checks every field against
  the vehicle envelope and drops anything out of range, stale or out of sequence.
- **Contingency is pre-loaded and local.** If the heartbeat stops for longer than a timeout set per vehicle, the MCU runs
  its contingency without asking anyone: **loiter**, **return**, **surface** or **stop**, chosen per vehicle class
  and per mission phase. The node can update which contingency is armed, but can't be needed to trigger it.
- It publishes its own state and health upward (attitude, position, battery, faults, active contingency). Those feed
  the asset's `health` and `powerState` components.

### 2.2 The node core

The Rust process that holds the picture. It is the only thing that talks to radios and the only thing that talks to the
MCU. It runs as its own process with its own watchdog. A restart reloads from SQLite and rejoins the mesh.

Route searches run beside it, in a planner process it starts from its own executable (`c2-node planner`;
PLANNER_PROCESS_PLAN.md): the same code on a node of its own in memory, given what a plan reads with each job over a
pipe, reading terrain and weather from the node's database read-only, held to `--planner-mb` (4 GB) at a lower
priority, killed past its deadline and started again. A search that runs out of memory or crashes takes down the
planner, never the node; the route check's walk and the reach table stay in the node.

| Service | Job | Lattice equivalent |
| --- | --- | --- |
| Entity store | Components, ownership, expiry, overrides, events | Entity Manager |
| Task manager | Task lifecycle, delivery, retries, persistence | Task Manager |
| Fusion | Correlation, covariance intersection, provenance | Data services (correlation) |
| Replication | Per-class sync, anti-entropy, bandwidth budgets | DSB (proprietary) |
| Link adapters | Zenoh transports, plus the acoustic adapter (§5.4) | DSB |
| Auth | Node identity, ACLs, command signatures, revocation | OAuth / private CA |
| Object store | Blobs (thumbnails, plans), tiered lookup | Object Store |
| API | Streams, filters, task calls for local clients and the UI | Entities / Tasks API |

### 2.3 Workloads

Perception, planning and ML run as **separate processes** that exchange data with the core over **shared memory**
(Zenoh's shared-memory transport, so the API is the same locally and over the mesh). A CUDA fault in the vision stack
kills the vision process and nothing else. The core marks the affected sensor `DEGRADED` and keeps serving the picture.

Workloads publish through the same entity API as anything else. A detector publishes tracks, and a planner reads tasks
and publishes setpoint intents that the core validates before forwarding them to the MCU.

ROS 2 is optional for workloads. If used, it runs on `rmw_zenoh` so it shares the transport, pinned to an **LTS distro**.
Kilted's support ends November 2026.

---

## 3. One binary, three roles

Same codebase, same schemas, same protocol. A role is a config profile that switches services on and sets limits.

| | **Asset** | **Operator** | **Gateway** (group control centre) |
| --- | --- | --- | --- |
| Runs on | Vehicle companion computer, sensor tower | Laptop, tablet, command post | Rack or rugged server |
| Storage | **Bounded**: rolling window, oldest evicted | Session and mission scope | **Long history**: Parquet / DuckDB |
| Data held | **Need-to-know subset**: own entities, tasks addressed to it, nearby tracks, its zones | The operator's area of interest | Everything in its group |
| UI | None | **Yes**: the web app served locally | Optional |
| Fusion | Own sensors only | Local correlations | Group-wide, heavier models |
| ML | Small ONNX models on the vehicle | None | **Heavier ML**: training data, re-ID, predictions |
| WAN | No | No | **Bridges** to other gateways and the cloud |
| Bridges | — | — | CoT/TAK, Lattice adapter |

A drone carries only an asset's code (MESH_DATA_PLAN.md step 7): `c2-node` is built per role by Cargo features,
`edge` (an asset: no fetchers, no bridges, no history; 323 crates, a third smaller than a gateway's), `operator` and
`store` (with the fetchers), `gateway` (with the bridges, the default). `c2-node --version` names the build.

Mobile operators get the core as a library (UniFFI for Android/iOS) behind the same UI.

---

## 4. Data model

### 4.1 Entities, tasks, objects (from Lattice)

We keep Lattice's shape because it's the best part of Lattice:

- **Entities are a bag of components.** What an entity *is* comes from which components it has (`location`,
  `milView`, `health`, `sensors`, `geoShape`…), not from a class hierarchy. Adding a capability never needs a
  migration. Templates (asset, track, geo, SPI, SOI) only set the minimum required components.
- **Tasks** are typed specifications with a lifecycle (§6).
- **Objects** are content-addressed blobs (SHA-256) attached to entities through `media`.
- **Schemas are Protobuf**, managed with Buf, with breaking-change checks in CI. New versions are new packages
  (`v1alpha` → `v1`), never edits in place. One schema generates Rust, TypeScript and Python.

Our frontend types already follow this vocabulary (`Asset`, `Track`, `Zone`, `Task`, `health.components`,
`TaskStatus`), so the move to Protobuf is a translation, not a redesign.

### 4.2 Four classes of data

The class decides how a message moves and how conflicts resolve. This is the main place we go beyond Lattice,
which publishes one replication story for everything.

| Class | Examples | Rule | On reconnect |
| --- | --- | --- | --- |
| **Ephemeral** | Position, telemetry, health, sensor state | Latest value wins, lossy is fine, rate-limited per entity | Send current value only. History is not replayed |
| **Durable** | Track identities, missions, annotations, classifications, task records | Replicated with anti-entropy, prioritised to the link budget | Exchange digests, send what's missing, highest priority first |
| **Collaborative** | Zones, plans, routes being edited by several operators | **CRDT** (Automerge or Loro) | Merge. No edit is lost |
| **Command** | Tasks, cancel and complete requests, contingency arming | Signed, acknowledged, expiring, never merged (§6) | Re-deliver until `deliverBefore`, then fail visibly |

CRDTs only go where people genuinely co-edit. Everything else has a single owner, so it doesn't need merging.

### 4.3 Ownership, time and ordering

- **Single owner.** Each entity has exactly one writer: the node that produces it. A track belongs to the node whose
  sensor made it. An asset belongs to itself. No one else writes its components.
- **Overrides are a separate layer** on top of published state: an operator re-classifying a track, attaching a
  thumbnail, merging or splitting tracks. They carry who/when/why, survive the owner's next republish and survive
  expiry (Lattice's `OverrideEntity` and `POST_EXPIRY_OVERRIDE`). Ours carry a track's classification, its threat
  and high-value flags, and merges and splits (`correlation` on the secondary), each with who and when (item 5).
- **Hybrid logical clocks, not wall clocks.** Every update is stamped with an HLC (physical time plus a logical counter
  plus the node ID). Wall clocks drift without GPS, and with Lattice-style last-write-wins on `sourceUpdateTime`, a node
  with a fast clock wins every tie. An HLC is ordered across nodes and stays close to real time when GPS is available.
- **Local beats global** for correlations and overrides, as in Lattice. The node closest to the truth wins, and nobody
  blocks on consensus.
- **Expiry by default.** Every entity carries an expiry. Publishers republish as a liveness signal. Stale data removes
  itself without a reaper job. Assets go offline after one missed minute (already implemented).

### 4.4 Provenance and double counting

The same observation can reach a node by two paths (direct radio and via a relay). If it gets fused twice, the
picture becomes overconfident.

- **Every report carries provenance**: originating node, sensor, measurement time (HLC), and the IDs of the
  observations it was derived from.
- Fusion skips any input whose provenance it has already consumed.
- Where provenance is incomplete or cross-correlation is unknown, fuse with **covariance intersection**, which stays
  consistent even when inputs share hidden information. Use Kalman-style fusion only on inputs known to be independent.

### 4.5 Predictions

ML output is its own entity type, never mixed with observations:

- Marked `predicted`, with the model, version and input provenance.
- **Uncertainty grows with time since last observation**: the covariance inflates with unobserved time, and the map
  draws a growing ellipse that fades.
- Trained in Python, exported to **ONNX**, run with ONNX Runtime (`ort` crate) or TensorRT on Jetson.

---

## 5. Transport

### 5.1 Zenoh

The mesh is **Zenoh**: peer-to-peer, mesh and routed topologies over constrained links, written in Rust, with
Zenoh-Pico (TLS/mTLS via Mbed TLS) for small devices. We rejected the alternatives for these reasons:

- **DDS:** discovery is chatty and multicast-dependent, which behaves badly over lossy radio.
- **MQTT and NATS:** assume a broker or hub, which is the single point of failure we're avoiding.
- **Lattice's DSB:** not available, and only reachable through Anduril's SDK.

Key expressions mirror the data classes, so routing and QoS can be set by prefix:

```
c2/<group>/eph/<entityId>/<component>     ephemeral   best-effort, drop-oldest, low priority
c2/<group>/dur/<entityId>                 durable     reliable, anti-entropy queryable
c2/<group>/crdt/<docId>                   collaborative  CRDT sync messages
c2/<group>/cmd/<agentId>/<taskId>         command     reliable, highest priority, signed
```

### 5.2 Peer to peer

Nodes connect to each other directly. Data moves node to node, never through a server.

```
        Operator ─────── Asset A ─────── Asset B          every line is a direct peer session;
           │  ╲            │               │              B reaches the operator through A
           │    ╲          │               │              when it has no link of its own
        Gateway ─────── Asset C        Asset D ┄┄┄ (acoustic, via C or B)
```

- **Every node is a Zenoh peer.** Any two nodes in radio range open a direct, mutually authenticated session (mTLS,
  §10). Assets talk to assets, operators to assets, and operators to each other. No message has to pass through an
  operator or a gateway.
- **Discovery** happens on each link. Nodes announce themselves (scouting) on local links where that works, and fall
  back to a configured list of peer addresses on links without multicast (most tactical radios, SATCOM). A new peer is
  accepted only once its certificate checks out.
- **Multi-hop.** A node relays for peers that can't hear each other: Zenoh's router mode, switched on per node by its
  role and its links. Routes follow the links that are actually up, so if A goes down, B's data finds another path
  through C when one exists. Every relay is just another node; none of them is special.
- **What flows over a peer link** is decided by interest. A node subscribes to the key expressions in its scope
  (§3), and publishers only send matching data, so each node holds the picture it needs and nothing more:
  - *Ephemeral*: pushed straight from the owner to the peers that subscribe. Lost samples are replaced by the next one.
  - *Durable*: when two peers connect or reconnect, they exchange digests of what each holds in their shared scope,
    then send each other only what's missing, highest priority first. Anything learned this way is passed on to the
    next peer the same way (store and forward), so data crosses a partition as soon as any node bridges it.
  - *Collaborative*: CRDT sync messages exchanged peer to peer. Any two copies merge to the same result.
  - *Command*: routed to the assignee over whatever path exists. The acknowledgement returns the same way.
- **Partitions are normal.** When the mesh splits, each side carries on with what it has. Owners keep publishing, and
  operators can still task any asset on their side. When the sides meet again, the anti-entropy exchange merges them.
  The rules in §4.3 (single owner, HLC ordering, local beats global) mean that merge never needs a vote.
- **The gateway is a peer**, just one with more storage and a WAN link. Assets and operators keep sharing data with
  each other when no gateway is reachable. Losing the gateway loses long history and the WAN bridge, not the picture.

### 5.3 Bandwidth budgets

Each link gets a budget (bytes/s), and the replication service fills it in priority order:

1. Commands and their acknowledgements
2. Health changes and alerts
3. Durable deltas (new tracks, classifications, mission edits)
4. Ephemeral updates, down-sampled per entity (minimum interval per entity, as Lattice's `RateLimit`)
5. Objects and history backfill, only with spare capacity

When a link degrades, the low tiers starve first. The operator sees older positions, never a lost order.

Objects are the bulk tier (`impair.rs`, `pieces.rs`; MESH_DATA_PLAN.md step 2). One over 256 KiB travels as 64 KiB
pieces: the asker gets each holder's manifest (every piece's SHA-256), asks the holders for the pieces, four in
flight, checks each, and keeps them until the whole is in and matches its id, so a cut transfer resumes. Both ends
spend a piece's airtime in the outbox below positions, in slices of a tenth of a second, so a command waits at most
that long behind a transfer.

Links have a class (`links.rs`; MESH_DATA_PLAN.md step 3): cable, radio, satcom, cellular, from a `#radio` after the
endpoint (cable when not said). A node is on its best live connection's class, read from Zenoh's open links, so an
unplugged cable drops it to radio; the harness can set it instead. Bulk moves only between two nodes on a cable: the
asker doesn't ask, and the holder doesn't answer a piece, otherwise. Everything below commands keeps to its class's
budget (radio 2 KB/s, satcom 200 B/s, cellular 20 KB/s), its airtime spent a tenth of a second at a time, so a command
goes between those slices: a cancel crosses a radio busy with route checks in tens of milliseconds.

The nearest holder is asked first (`pieces::rank`; MESH_DATA_PLAN.md step 4). Every holder of an object answers its
manifest; the asker ranks them: not an asset's node (its link and time are its own), then direct before reached via
another node, then not slow (each holder's rate measured from the pieces it sends; under a third of the best is
slow), then by id. Pieces are spread over the holders sharing the best rank, and the rest are asked only for what the
best haven't answered. Each node also announces what it is (`machine.rs`: disk, power, internet as its own fetches
found it) and, per versioned source, the sheets it holds whole, on its node entity's `HeldData`.

Critical data is held in two copies (`copies.rs`; MESH_DATA_PLAN.md step 5): each node but an asset's counts the nodes
heard now that hold every square it holds for, from the sheets each announces whole and a bitmap for each held in
part; fewer than `--copies` (2) raises a Caution alert on the source. `--store` makes any node, a laptop included, hold
every square of each critical edition.

There is no centre (MESH_DATA_PLAN.md step 6). A source's lease goes by rank, then id: a store or gateway first, every
operator laptop standing by for the perishable and event sources it has the rights for, fetching while no store is
heard. A source's record is merged on arrival with the one held, each maker's newest revision kept, and one version's
editions are read as one union, each square from the first sheet naming it, so two halves of a split mesh merge on
heal with no counter between them; the same square or run's tile under two objects is refused and raised.

### 5.4 Acoustic links

Underwater acoustic links run at hundreds of bits per second, so no general middleware fits. A dedicated link adapter
encodes a fixed subset (own position, health roll-up, task status, very short commands) with **DCCL** bit-packed
schemas. It appears to the node core as just another, very narrow, link with its own budget.

---

## 6. Commands and tasking

The lifecycle is Lattice's, and our frontend already runs a simplified version of it:

```
created → sent → machine_receipt → ack → wilco → executing ⇄ waiting → done_ok | done_not_ok
side states: replaced · cancel_requested · complete_requested
```

What we add for real links:

- **Authenticated.** Every task and cancel request is signed by the issuing operator's key. The asset verifies the signature
  and checks that the issuer holds the right role for that task type before it gets as far as `machine_receipt`.
- **Explicit acknowledgement.** Delivery state is tracked separately from execution state (`pending`, `delivered`,
  `not_acknowledged`, `timeout`). Silence is never read as acceptance.
- **Expiry.** Every order carries `deliverBefore` and `completeBefore`. An order that arrives late is rejected, not
  executed. Retries stop at `deliverBefore` and the task fails visibly.
- **Monotonic status versions.** A stale update is refused. Terminal states can't change.
- **The agent decides.** Assets validate against their catalog and envelope, and may reject a task or reject a
  cancellation, with a reason (implemented today).
- **Down to the MCU, only setpoints.** A task becomes a plan in the planner. The plan becomes a setpoint stream through the core's
  validator. The MCU never sees a task.

---

## 7. Fusion and correlation

- **Tiered.** An asset fuses its own sensors. An operator node correlates within its area. The gateway runs group-wide
  correlation and the heavier models.
- **Correlation metadata** follows Lattice: `MANUAL` or `AUTOMATED`, `LOCAL` or `GLOBAL`. A manual split always
  beats an automated merge, so correlators can't re-merge tracks an operator separated.
- Provenance and covariance intersection as in §4.4.
- **Cueing**: one sensor's detection can auto-task an adjacent sensor to confirm (the Lattice auto-recon pattern), as a
  task like any other, so it shows up in the task list and can be refused.

---

## 8. Storage

| Where | Store | Holds |
| --- | --- | --- |
| Every node | **SQLite** with the **R\*Tree** module | Live entities, overrides, tasks, outbox; spatial queries (what's inside this zone, what's within sensor range) |
| Every node | Content-addressed blob dir | Objects, with TTL |
| Gateway | **Parquet** files queried by **DuckDB** | Long history, replay, training data |
| A terrain store node (`--terrain-store`) | Copernicus GLO-30's 1° tiles as published, on disk | Its held regions in full, the rest as asked under a cap; the map's zoomed-out terrain made from them, and Mapzen's backdrop kept |

Asset storage is encrypted at rest and bounded. On an asset, eviction is by age and by need-to-know scope.

**Terrain is held in the mesh** (TERRAIN_PLAN.md, the first small form of store nodes, MESH_DATA_PLAN.md item 18).
A node started with a terrain store keeps GLO-30 for its held regions (today Morocco north of 27°N, 7 GB on this PC)
and makes from it the 0.25° squares every other node fetches as objects, and the map's terrain tiles at zoom 0–8.
Every node serves the browser `/terrain/{z}/{x}/{y}.png` at zoom 0–14 from those, so neither the planner nor the map
reaches outside for terrain: with the internet cut, the held region draws and plans exactly as before. What the store
doesn't hold it still fetches from AWS while it can (the "temporary pull"), and a map tile it can't complete is said
to be partial and made again later.

---

## 9. Client API

Local clients and the UI use one API, served by the node core.

- **Stream entities** with a **server-side filter tree** (and / or / not / list / predicate, typed comparators
  including `WITHIN` for areas), `componentsToInclude` to trim payloads, and per-entity rate limits.
- **Filter membership as lifecycle events.** An entity that starts matching arrives as `created`. One that stops matching
  arrives as `deleted`. Clients just follow a set.
- **Heartbeats on every long-lived stream** (default 30 s), so a dead link is detected rather than assumed alive.
- **Snapshot then live**: `preexisting` events first, then changes, with a resumable cursor so reconnects don't
  re-send the world.
- **Browser transport: WebSocket with Protobuf frames.** This replaces Lattice's REST polling default, which adds up to
  one poll interval of staleness to a live picture. gRPC is used for native clients and workloads.
- **Tasks**: create, cancel, complete, query and stream, plus an agent-side stream for anything that executes tasks.
- **The node's judgement, for every client.** Who can take an order (`Query` / `WhoCan`), how an order to a team
  splits between its members, and what is wrong with each asset (the derived `problems` component) are worked out
  by the node, so the browser, an agent, a rule and a TAK user all get the same answer. A client draws; it doesn't
  judge.

---

## 10. Security

Assume an asset will be captured.

- **Per-node identity.** Each node has its own key pair and certificate from our CA. Zenoh runs mTLS on every link,
  with access-control rules per key expression. An asset can publish only under its own entity IDs and subscribe only to its
  need-to-know scope.
- **Revocation.** The revocation list is signed by our CA and spreads peer to peer like any durable data, so it reaches
  every node without a gateway. A revoked node is dropped from every link, and its future publications are rejected.
  Keys are short-lived and renewed when a gateway is reachable.
- **Least data.** An asset holds only what it needs. Storage is encrypted at rest, with the key in the secure element or TPM
  where the board has one.
- **Untrusted input.** Everything from a radio is parsed by Rust in the node core, with size limits and schema
  validation before it reaches the store. Memory safety removes the bug class behind most remote exploits in C/C++
  network code. That is the main reason the core is Rust.
- **Signed commands** (§6), and an audit log of every override and order on the gateway.
- **Signed data** ([DATA_SOURCES.md](./DATA_SOURCES.md)). Data every node decides with
  (terrain first) travels as an edition signed by the node that made it, whose certificate must carry the `data`
  right. One signature covers the edition, which names each sheet and part by its hash. Every node checks it on
  arrival and refuses a record whose edition doesn't check out, so a captured drone can't forge the ground. Held data
  is hashed again now and then, and a bad copy is fetched again from any holder. An edition can be carried on a file
  and loaded with no network (`c2-node data export` / `import`), every byte checked as if it came over the mesh.

---

## 11. Interoperability

- **Cursor-on-Target bridge** on the gateway (optionally on operator nodes). It maps entities to CoT events and back, so
  operators already on ATAK/WinTAK/iTAK join without new software. Ownership is respected: CoT edits arrive as
  overrides.
- **Lattice adapter** (roadmap item 7). Our component model is Lattice's, so an adapter on the gateway publishes to
  and reads from a Lattice environment over its REST API (`PUT /api/v1/entities`, the `entities/events` long poll),
  with disposition overrides going both ways.
- **ROS 2** via `rmw_zenoh` for autonomy stacks (§2.3).

---

## 12. Where we diverge from Lattice

| Topic | Lattice | Us | Why |
| --- | --- | --- | --- |
| Ordering | `sourceUpdateTime` + last-write-wins | Hybrid logical clocks | Clock skew decides LWW ties without GPS |
| Replication | One story, mostly LWW | Four data classes, each with its own rule | Telemetry, identities, co-edited plans and orders have different needs |
| Co-editing | LWW on overrides | CRDTs for zones and plans | Two operators editing a zone shouldn't lose work |
| Double counting | Not documented | Provenance on every report, covariance intersection | Multi-path meshes double-count by default |
| Mesh | Proprietary DSB | Zenoh (open) | Open, P2P, constrained-link native, MCU variant |
| Vehicle split | Mission autonomy above a separate flight layer (A-GRA) | Same idea, enforced: MCU with its own MPC and contingency, node core isolated from workloads | A node crash must never become a vehicle loss |
| Roles | Separate products (Menace, Lattice UI, cloud) | One binary, three profiles | One codebase makes a mixed fleet manageable |
| Browser data | REST polling by default | WebSocket + Protobuf streaming | No poll lag on a live picture |
| Credentials | Long-lived environment token by default | Per-node certs, short-lived, revocable | Captured assets |
| Predictions | Generated synthesis, not separated | Their own entity type with growing uncertainty | Never confuse a guess with a sighting |

---

## 13. Stack

| Layer | Choice |
| --- | --- |
| MCU firmware | C++20 (freestanding: no exceptions, RTTI or heap) on STM32, with TinyMPC's algorithm for the MPC. One folder per vehicle (its envelope, model and controller tuning) and one per board, so each vehicle can go on the chip its cost allows ([firmware/README.md](../../firmware/README.md)). Rust on Embassy is an option later |
| Node core | Rust: tokio, zenoh, rusqlite (R\*Tree), prost, automerge or loro, ort |
| Workloads | Any language. Python/C++ for perception and planning, ROS 2 LTS optional |
| Transport | Zenoh (Zenoh-Pico on small devices), DCCL acoustic adapter |
| Schemas | Protobuf + Buf, breaking-change checks in CI |
| Storage | SQLite + R\*Tree on every node; Parquet + DuckDB on gateways |
| ML | Python training → ONNX → ONNX Runtime / TensorRT |
| Operator UI | React + TypeScript + Cesium (today's app), served by the operator node |
| Mobile | Node core as a library via UniFFI |
| Interop | CoT bridge, Lattice adapter |

Rust's cost is a steeper learning curve and a smaller hiring pool. C++ would suit a team already deep in ROS 2 but
weakens the security posture where it matters most, in the radio parser. Go suits gateways but not MCUs or mobile.

---

## 14. From today's app to this

Today, `frontend/src/data` *is* the node: the `World` tick simulates assets, contacts, sensing, tasks and health in the
browser. We grow out of it without a rewrite:

1. **Schemas.** Write the Protobuf for the entities, components and tasks we already have. Generate TypeScript types and
   check that they match `data/*.ts`. ✅ Done: `proto/`, see [SCHEMA_PLAN.md](../items/node-core/SCHEMA_PLAN.md).
2. **Node core, single node.** A Rust process with the entity store, task manager and the stream API. The simulator moves
   behind it as a workload that publishes assets and tracks. The UI switches from the in-browser tick to the WebSocket
   stream and looks the same. ✅ Done: `node/` and `frontend/sim`, see [NODE_CORE_PLAN.md](../items/node-core/NODE_CORE_PLAN.md).
3. **Two nodes.** An operator node and a simulated asset node over Zenoh on localhost. Ownership, HLCs, overrides and
   the task handshake now cross a real link. Add link impairment (loss, latency, bandwidth caps) to test budgets.
   ✅ Done: `node/c2-node/src/mesh.rs`, see [TWO_NODES_PLAN.md](../items/node-core/TWO_NODES_PLAN.md).
4. **Data classes and replication.** Anti-entropy for durable data, CRDT zones, the bandwidth scheduler.
   ✅ Done: see [REPLICATION_PLAN.md](../items/node-core/REPLICATION_PLAN.md).
5. **Security.** Node certificates, mTLS, ACLs, signed commands, revocation.
   ✅ Done: `node/c2-node/src/pki.rs`, see [SECURITY_PLAN.md](../items/node-core/SECURITY_PLAN.md).
6. **Gateway and bridges.** History in Parquet/DuckDB, the CoT bridge, the Lattice adapter.
   ✅ Done: `node/c2-node/src/{history,cot}.rs` and `src/lattice/`, see [GATEWAY_PLAN.md](../items/node-core/GATEWAY_PLAN.md).
7. **Hardware.** The setpoint and heartbeat contract with a real MCU running our MPC, with contingency tested by killing the
   companion computer mid-mission. Done on the PC, and compiled for the STM32H743VIT with its suites passing under
   QEMU; the run on the chip waits for the board. See [HARDWARE_PLAN.md](../items/node-core/HARDWARE_PLAN.md) and
   [FIRMWARE_VEHICLES_PLAN.md](../items/firmware/FIRMWARE_VEHICLES_PLAN.md).

Each of these becomes its own plan in its item's folder under `docs/items/` when it starts.

---

## 15. Open questions

- Contingency selection per vehicle class: a fixed table, or armed per mission phase by the planner?
- Need-to-know scope for assets: by geography, by group, or by task?
- Automerge or Loro for collaborative objects. Decide on payload size over a narrow link.
- HLC drift bound to accept from a peer before treating its timestamps as suspect.
- Gateway federation: do gateways replicate everything to each other, or only what crosses group boundaries?

---

## 16. Draft: telemetry store-and-forward over a p2p mesh

> **Status: first sketch, not a design.** This came out of one conversation and has not been thought through. Treat
> every point below as a hypothesis to challenge before building on it.

**The scenario.** Drones stream telemetry (e.g. battery temperature), some of it lost. An operator's machine keeps what it
receives while offline. Later it syncs with other operators and a central system. Two operators may hold different
fractions of the same drone's data (one has 100%, another joined late and has 20%) and must converge.

**Core idea.** Model telemetry as immutable facts, not state. A sample is *source, metric, seq, ts, value*. Facts never
conflict, so the set of samples is grow-only and converges by union, in any order, with duplicates harmless.

- **Storage:** an append-only table separate from the entity store (own table, probably own file), keyed
  `(source_id, seq)`. Entities stay latest-state blobs; history does not belong in them.
- **Ordering:** the drone's own timestamp and per-source sequence number. Peer clocks only say when data was received.
- **Finding what's missing:** each peer summarises what it holds as ranges per source ("X: 1-400, 650-700"), peers
  exchange summaries and transfer only the missing ranges. Set reconciliation (Merkle / range-based) is the fallback
  when sequence numbers aren't available.
- **Upload:** mark a sample synced only after the receiver acknowledges it; resend is safe because inserts are idempotent.
- **Central:** just another peer that retains everything.

**Not thought through yet**
- Authenticity: signed batches so a peer's copy can't be altered in the mesh. Who holds the signing key on a drone?
- Access control: which peers may see which sources, and how replication is scoped to that.
- Retention and priority: per-peer disk and link limits, recent-first fetching, downsampling old data.
- Sequence numbers across a drone reboot or a replaced drone.
- How a lost-forever gap is shown versus a not-yet-synced one.
- Relationship to the existing HLC sync, which is state replication. Telemetry needs a separate delivery path.
- Whether the volume ever exceeds what SQLite handles comfortably, and what replaces it then.

---

## 17. Agents: every node thinks

> **Status: the direction, agreed 2026-11-01.** Item 9 ([AGENT_PLAN.md](../items/09-agent/AGENT_PLAN.md)) built the first
> piece, beside the operator's node; item 10 ([NODE_AGENT_PLAN.md](../items/10-node-agent/NODE_AGENT_PLAN.md)) put it on any node, as
> built below.

Links drop, so a node that can only act when someone talks to it is useless at exactly the moment it matters. Each
node should be able to think for itself: understand what it was asked, look at what it holds, and act within the
authority it was given. Today that takes a large model behind an internet link; edge chips are closing the gap fast,
and in months to years a capable vision-language model will run on a vehicle's companion computer. The design
assumes that future and works today.

**One agent program, beside every node.** `c2-agent` runs as a workload next to its node (§2.3): on the operator's
laptop, the gateway, and later each asset. Never inside the node core: inference runs out of memory, faults on the
GPU and takes seconds, and the core holds the picture and the links (§1 principle 4). The node supervises it (`c2-node --agent <model>`: started, restarted and stopped with the node) and
gives it the tools its role allows; it talks to the node only through the client API (§9), like any other client.

**The model sits in a slot,** as the MPC does in the firmware: a cloud model now, a local one when it qualifies.
Each vehicle's model is sized to its power budget the way its controller is sized to its chip. A small quadcopter
may carry a tiny model or none and rely on its team's lead; a delta wing or helicopter can carry a capable one.
Qualification scenarios score a model, and the score sets what it may do: look, propose (every change put to
the operator) or act (orders within approved limits on its own). The card is for that model with that prompt and
those tools, by their fingerprint; a model without a valid card only looks. The agent says its authority to its
node, which refuses a looking agent's changes and holds a proposing one to asking each time
([AGENT_PLAN step 6](../items/09-agent/AGENT_PLAN.md#step-6--qualifying-models)).

**Never in the control loop.** A model is too slow, too variable and too hard to certify to fly a vehicle. The
agent works at the mission layer: it chooses tasks, where to go and what to look at, and reads the scene. Its output
is tasks and setpoint intents, checked by the node core and then by the MCU's envelope like any planner's (§2.1).
A vision-language-action model that drives actuators directly is not part of this design.

**Authority in layers, enforced from the bottom.** The node enforces hard limits whatever any agent asks: roles,
signatures, never Engage. The agent program enforces the operator's mode and the job's limits. The model only
proposes. An asset's agent controls its own asset, and other nodes only by explicit delegation, so a captured
vehicle, or a model fooled by something in its camera view, stops at that vehicle.

**Mission command.** A commander gives intent, limits and authority; nodes act on their own within them. Intent
travels as orders and rules; each task has one assignee and one owner; agents create tasks and never go around
them, so independent agents don't race each other for the same track or work against an operator. Agents prefer
what the nodes run by themselves (rules, team orders, orders for later) to watching and reacting.

**Hierarchy is delegation, not a tree.** A fixed parent node orphans its children when it is lost. Instead a team
has a lead its operator delegates to ("split this order between your team"), and when the lead is lost another
member takes over. Teams and team orders (item 8) are the base for it.

**As built (item 10, [NODE_AGENT_PLAN.md](../items/10-node-agent/NODE_AGENT_PLAN.md)).** An agent is optional on any node, never
integral: `c2-node --agent <model>`, and a card for that model in that role. Every node's agent is seen on the mesh
in its presence. An operator gives an asset's agent a *job*: an order of its own (`Job`: what for, the assets, zone,
time and count it stays within, *On its own* or *Ask each*), delivered to the asset's node like any order, whose
agent gives the asset's orders as its children; the node holds each child to the job whatever the agent asks.
Cut off from every operator node, the agent carries the job on within its limits, or holds its vehicle and waits
when a change needs a person; a person's order to the vehicle stands it down; what it reported comes back marked
"cut off" once the link returns; at the job's end time the asset's own node sends it home or holds it. A team's job
goes to the member whose node has the best-qualified agent that may take it, with the rest in a *succession*; the
lead orders the team's members, whose nodes take orders from an asset's node only as a team job's lead. A lead
unheard, or without its agent, for 30 s is succeeded by the first member after it that is alive, which writes so on
the job; after a split heals, the one earlier in the succession keeps the lead; with no one left, the node the job
was given at warns that the team's job has no lead.
