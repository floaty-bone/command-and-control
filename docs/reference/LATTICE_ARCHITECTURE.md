# Anduril Lattice: tech stack and data flows

Anduril doesn't publish its internal architecture. This is built from the public Lattice SDK docs, the open protobuf schemas, press releases and Anduril job postings. **[sourced]** marks claims from those; **[inferred]** marks connected dots or details that aren't public. The exact internals of the mesh and the onboard autonomy code are not public.

## 1. The big picture: one data model, one mesh, many nodes

Lattice is not one server. It is the same set of services running on many nodes (towers, drones, vehicles, command posts, cloud enclaves) that sync with each other.

Anduril's first Sentry towers ran computer vision and sensor fusion locally at the edge, and the company has kept pushing processing to the edge rather than centralizing logic in data centers. Lattice is the name for that local-first backbone. **[sourced]**

```
                  ┌──────────── Cloud / gov enclave node ────────────┐
                  │  Lattice services + long-term storage, ML models │
                  └───────────────▲──────────────────────────────────┘
                                  │  (only when links exist)
        ┌─────────────────────────┴──────────────────────────┐
        │               LATTICE MESH (DSB overlay)            │
        │  multi-path routing over radio / SATCOM / wired     │
        └───▲───────────▲───────────▲───────────▲────────▲────┘
            │           │           │           │        │
      Command post   Sentry tower  Drone/Fury  Vehicle  3rd-party
      (Lattice UI,   (CV + fusion  (onboard    node     system via
       C2 apps)       at the edge)   autonomy)           SDK adapter
```

## 2. Main components

### A. Data model (the shared language)
- **Entities** are the common operational picture (COP). An entity is a bag of components; which components are present determines what it is, rather than a type hierarchy. Required fields: ID, `is_live` flag, expiry time, integration name. Three top-level shapes: assets (things you control, which can accept tasks), tracks (things detected by sensors), geo-entities (zones, shapes, points).
- **Tasks** are commands to agents. A task has a description, a JSON specification, a version, and who created and last updated it.
- **Objects** are binary blobs (thumbnails, manifests), distributed by a CDN-style object store, limited to 1 GiB each.
- **Video** has its own ingress and egress stream API. Accepts RTSP, MPEG-TS and SRT.
- **Wire format:** gRPC and Protobuf internally between nodes; REST and gRPC exposed to integrators. Schemas live in a Schema Registry, mirrored publicly on buf.build.

### B. Backend services on every node
Named in the public API reference:
- **Entity Manager**: lifecycle of entities (create, update, delete) and state-change events. An update is detected by `provenance.source_update_time` changing, not by diffing the whole proto.
- **Task Manager**: distribution and persistence of tasks across Lattice; keeps the latest status of each task.
- **Object Store**: the CDN described above.
- **Video Manager**: manages ingress and egress video streams.
- **Auth:** an OAuth2 token endpoint in the reference. Edge and offline environments use a private Anduril-issued CA and an environment token.

### C. The mesh transport layer (the key piece)
- A job posting describes the Distributed Service Bus (DSB): multi-path routing across tactical radios, satellite links and wired networks, providing pub/sub, reliable request/response, bidirectional streaming, gossip-based dissemination and gRPC proxying to every node in the mesh. **[sourced]**
- The same posting mentions link-state routing, Prometheus metrics, Grafana dashboards, and a CLI tool called `dsbtool` for live mesh inspection. It asks for Rust, C, C++ or Go, and Kubernetes familiarity. **[sourced]**
- One third-party write-up (not Anduril's own) adds that QoS headers prioritize traffic and that a backfill mechanism recovers data after outages through collection sink nodes. Treat as secondary.
- Anduril says the Lattice Mesh prioritizes data paths intelligently and runs directly on sensors, weapons, platforms and robots. **[sourced]**

### D. Apps and edge workloads (what sits on top)
- **Lattice C2 and the UI**: the operator front end. Fuses sensor inputs, classifies threats with deep learning models, and presents engagement recommendations while operators keep final authority.
- **Data services**: modules that enrich data in the mesh. Anduril's examples: translation, track correlation, generative-AI synthesis of track pictures.
- **Integrations**: adapters between external hardware or software and Lattice, buildable by anyone through the SDK.
- **Lattice for Mission Autonomy**: the multi-vehicle autonomy stack. Job postings describe it as covering computer vision, motion planning, SLAM, controls, estimation and secure communications.

## 3. Main processes and who serves whom

### Process 1: Sensor to COP (publish)
1. A sensor integration (a radar, a camera with onboard CV, a drone) calls `PublishEntity` on its local Lattice node. Hardware integrations use gRPC.
2. Entity Manager stores it and emits CREATE or UPDATE events. Entities expire automatically (under 30 days), so publishers must keep republishing; after a service restart, entities not republished in the last 5 minutes are not restored.
3. The mesh propagates the change to peer nodes, prioritized by QoS. **[inferred from the DSB description]**
4. Subscribers receive it by streaming or long-polling entity events.

### Process 2: Fusion and cueing
- Tracks from several sources are correlated into one picture. Anduril describes sensor-to-sensor tasking: one sensor's anomaly automatically cues adjacent sensors to verify before an engagement recommendation is made.
- **[inferred]** Fusion runs as data services on the nearest capable node (tower, vehicle or command post), not in one central cloud.

### Process 3: Tasking (command down)
1. An agent publishes an asset entity with a `TaskCatalog` listing the task types it accepts (type URLs), and opens `StreamAsAgent` (REST) or `ListenAsAgent` (gRPC) to receive tasks.
2. An operator or another service creates a task. Lattice sets it to STATUS_SENT.
3. Task Manager routes it to the agent. The stream delivers execute, complete and cancel requests, plus optional heartbeats so the agent can detect dropped connections.
4. The agent reports back through `UpdateTaskStatus`. Lifecycle: SENT, MACHINE_RECEIPT, ACK, WILCO, EXECUTING, then DONE_OK or DONE_NOT_OK, each step incrementing a status version.
5. Agents may reject tasks or reject cancellation. Terminal states can't be updated.

### Process 4: Binary and video
- Objects use a tiered lookup: local cache, then peers at the same mesh layer, then the next layer up, caching on the way back.
- Video is pulled via RTSP or pushed via MPEG-TS or SRT, and attached to an entity through its `media` component. MPEG-TS ingress is edge-only, in closed networks.

### Process 5: Degraded operation
- When cloud connectivity degrades, the mesh lets operators continue and reconnect to core cloud resources only when desired. Anduril cites a core-to-edge setup with Oracle Cloud.
- Upward flow into government cloud enclaves lets ML models there ingest tactical data.

## 4. What runs where

| Node | Likely runs | Evidence |
|---|---|---|
| **Sentry tower / ground sensor** | Local Lattice node, CV and fusion, sensor integrations, publishing tracks | Sentry did CV and fusion locally at the edge. |
| **Drone (Ghost, Altius, Fury, Barracuda)** | Flight control, onboard autonomy stack, a Lattice agent that publishes its entity and listens for tasks | Postings describe the team building Fury and Barracuda plus Lattice for Mission Autonomy; the Maneuver Dominance team builds autonomy for Ghost and Altius. |
| **Fighter-class aircraft (YFQ-44A)** | Mission autonomy layered above a separate flight control layer, swappable by standard interface | YFQ-44A flew Shield AI's Hivemind and Lattice for Mission Autonomy sequentially on one sortie, enabled by A-GRA, which walls flight autonomy from mission autonomy. |
| **Command post / operator laptop** | Lattice UI, C2 apps, local mesh node | **[inferred]** from the C2 description |
| **Cloud / enclave** | Full Lattice deployment, heavy ML, long-term storage | Mesh data flows up into government cloud enclaves. |
| **Third-party systems** | An adapter using the SDK, talking REST or gRPC to a nearby node | SDK and open data models are designed for this. |

**Languages (partly inferred).** Public SDKs: Go, Java, TypeScript, Python, C++ and Rust per one third-party guide. Mesh team postings point to Rust, C, C++ and Go for the networking core; autonomy postings point to C++ for air vehicle autonomy.

## 5. Caveats

- Solid evidence for the data model, APIs, task lifecycle, Objects tiering, video protocols and the DSB's role. Thin on the consistency model, entity merge rules across nodes, and the onboard process layout of any specific aircraft.
- The "Phils Blog" write-up describes behavior trees, multi-hypothesis tracking and gossip-based state sync. That is the author's reconstruction, not Anduril documentation; used only for the QoS and backfill points.
- Public documentation is a developer-facing slice. Classified or government-specific Lattice deployments will differ.

---

# Part 2: deeper benchmark (second pass)

This part is a second research pass. It (a) closes gaps Part 1 flagged as thin — consistency model, stream mechanics, deployment hardware, accreditation — and (b) benchmarks Lattice against the platforms it actually competes or interoperates with.

## 6. Gaps from Part 1, now closed

### 6.1 The consistency model: last-write-wins, with local override

Part 1 said the consistency model was unknown. The protobuf reference answers it for the one place it matters most — **entity correlation** (deciding that two tracks are the same object).

- `CorrelationReplicationMode` has three values: invalid, **local**, **global**. A local correlation stays on the originating node and is not distributed. A global one is shared mesh-wide. **[sourced]**
- **Precedence: local beats global, always.** A locally-made correlation overrides correlations arriving from other nodes. **[sourced]**
- **Among global correlations: last-write-wins**, because an entity can belong to only one correlation. The correlation is also persisted on the originating node, which prevents it from being overridden there. **[sourced]**

So the model is **eventually consistent with LWW and a node-local escape hatch**. That is the right call for a partitionable tactical mesh: the operator physically nearest the thing wins ties, and nodes never block waiting for consensus. There is still no public evidence of vector clocks, version vectors, or a formal partition-reconciliation spec. **[inferred]**

The second ordering mechanism, from Part 1, is `provenance.source_update_time` — an update is detected by that timestamp changing, not by diffing the proto. Combined with LWW, that makes **publisher clock skew a real correctness risk**: a node with a fast clock wins every tie. **[inferred]**

### 6.2 Entity overrides are a first-class API

Part 1 missed this. The API has `OverrideEntity` / `RemoveEntityOverride` (REST: "Override entity", "Delete entity override"). There is also an event type `EVENT_TYPE_POST_EXPIRY_OVERRIDE`. **[sourced]**

This is how an operator corrects machine output — reclassify a track the fusion engine got wrong — without the publishing integration stamping the correction back out on its next republish. Overrides are a separate layer above published state, and they survive entity expiry. Public docs do not explain the merge semantics. **[inferred]**

### 6.3 Stream mechanics: a real server-side filter language

`StreamEntities` carries a **boolean expression tree**, not a query string. **[sourced]**

```
Statement
 ├─ and    : AndOperation   { predicateSet | statementSet }
 ├─ or     : OrOperation    { predicateSet | statementSet }
 ├─ not    : NotOperation   { predicate | statement }
 ├─ list   : ListOperation  { listPath, listComparator, statement }
 └─ predicate : Predicate   { fieldPath, comparator, value }
```

- **Predicate** reads `{entity value} {comparator} {fixed value}`.
- **Comparators:** `MATCH_ALL`, `EQUALITY`, `CASE_INSENSITIVE_EQUALITY`, `IN`, `CASE_INSENSITIVE_EQUALITY_IN`, `LESS_THAN`, `LESS_THAN_EQUAL_TO`, `GREATER_THAN`, `GREATER_THAN_EQUAL_TO`, `RANGE_CLOSED`, `WITHIN`, `EXISTS`.
- **Value types:** `booleanType`, `numericType`, `stringType`, `enumType`, `timestampType`, `boundedShapeType`, `positionType`, `headingType`, `listType`, `rangeType`. `enumType` takes the integer (`DISPOSITION_HOSTILE` = 2). `WITHIN` is the geospatial one and can't be used on booleans.
- **`ListOperation`** evaluates a sub-tree against each member of a repeated field — e.g. `listPath: "sensors.sensors"` with `listComparator: LIST_COMPARATOR_ANY_OF` and child predicates relative to the member (`sensor_id`, `operational_state`).
- **Filters are dynamic, and membership changes are framed as lifecycle events.** An entity that starts matching arrives as `CREATED`; one that stops matching arrives as `DELETED`. The subscriber therefore cannot distinguish "left my filter" from "actually gone". **[sourced]** That is a deliberate simplification — the client only ever maintains the set it asked for. **[inferred]**

Other knobs:

| Parameter | Behaviour |
|---|---|
| `heartbeatIntervalMS` | Default **30 s**; emits `event: heartbeat` with a timestamp so clients can detect a dead link |
| `preExistingOnly` | Default `false` (persistent stream). `true` = one-time snapshot, then the stream closes |
| `componentsToInclude` | Streams only entities having the listed components, and trims the payload to them. `snake_case` in SDKs, `camelCase` over raw REST |
| `RateLimit` | Per-entity down-sampling: minimum ms between successive updates **for the same entity**. Documented minimum **500 ms** |

`RateLimit` is per-entity, not per-connection — it's a jitter/bandwidth control, not a quota. **No API request quotas are published anywhere.** **[sourced]**

Event types in full: `PREEXISTING`, `CREATED`, `UPDATE`, `DELETED`, `POST_EXPIRY_OVERRIDE`, `INVALID`.

### 6.4 The long-poll path is much weaker than the stream path

Elastic's Lattice integration documents the REST long-poll endpoint from the consumer side, and the contrast is sharp. **[sourced]**

- Endpoint `POST /api/v1/entities/events`; tokens from `POST /api/v1/oauth/token`.
- **No server-side filtering** — it returns every entity in the environment. The only levers are batch size (default 100, max 2000) and poll interval (default 5 s).
- A **session-token cursor** is stored client-side between polls to resume. An empty token returns a snapshot of all live entities as `PREEXISTING`.
- After a cold restart the cursor is gone, so the API **re-sends the full snapshot and downstream consumers must expect duplicates**.
- Large environments emit thousands of snapshot events spread over several polling cycles.

So the real guidance is: **gRPC `StreamEntityComponents` or REST `StreamEntities` for anything operational; long-poll only for firewall-constrained or batch consumers.** Filtering, per-entity rate limiting and payload trimming all live on the streaming path. **[inferred]**

### 6.5 Auth, concretely

- **Two modes:** a static long-lived bearer token (rotated by hand; retained for existing deployments) and **OAuth 2.0 client credentials** with **30-minute** access tokens, auto-refreshed. Client-credentials auth landed for Sandboxes in Jan 2026 and is the forward path. **[sourced]**
- Sandbox environments additionally require an `Anduril-Sandbox-Authorization` header. **[sourced]**
- Edge and offline deployments fall back to a private Anduril-issued CA plus an environment token (Part 1). **[sourced]**

### 6.6 Deployment: Menace is the node, Kubernetes is unconfirmed

The runtime substrate at the edge is the **Menace** family of rugged C4 boxes. Every Menace runs Lattice and joins the Lattice Mesh. **[sourced]**

| Variant | Form factor |
|---|---|
| **Menace-T** | Man-portable: compute, routers and SATCOM/cellular backhaul in two rugged cases, one operator, set up in ~10 minutes |
| **Menace-X** | On-the-move expeditionary |
| **Menace-I** | Shelter-based, "high-density compute" on Voyager rugged edge hardware; petabyte-scale processing claimed |

- Nodes **retain models and rules to keep operating offline**, then resynchronise — which matches the LWW/local-override model in §6.1. **[sourced]**
- Menace became the **preferred hardware for Palantir's Edge stack** in May 2025, so one box can host both vendors' software natively. **[sourced]**
- **No public compute specs** (CPU/GPU, RAM, storage, power) for any Menace variant. **No public confirmation that Lattice services are orchestrated by Kubernetes**, despite DSB job postings asking for Kubernetes familiarity — that posting is the only hint. **[inferred, weak]**

### 6.7 Accreditation: inherited, not standalone

- Lattice is being deployed on **Oracle Cloud Isolated and National Security Regions** (air-gapped), plus Oracle Government Clouds in the US, UK and Australia and the EU Sovereign Cloud. **[sourced]**
- Oracle lists the Isolated Region as holding DISA **IL5 and IL6** authorisation, internet-disconnected, for secret and top-secret data, under a zero-trust model. **[sourced]**
- **There is no public evidence of a separate ATO or IL accreditation for Lattice as an application.** A deployment would presumably inherit the region's authorisation boundary, but that is not documented. Do not repeat the common claim that "Lattice is IL6 accredited" — the *region* is. **[inferred]**

### 6.8 Platform timeline (what shipped when)

Reading the changelog as a roadmap is the clearest signal of where the platform is actually going: **away from polling, toward streams, schemas and short-lived credentials.** **[sourced]**

| Date | Change |
|---|---|
| Jul 2025 | REST SDKs launch: Go, Java, Python, TypeScript |
| Aug 2025 | `StreamEntities` gains `preExistingOnly`, `heartbeatIntervalMS`, `componentsToInclude` |
| Oct–Dec 2025 | Breaking SDK majors; `status` and `centerRayPose` components restructured |
| Jan 2026 | OAuth 2.0 client credentials (short-lived tokens) for Sandboxes |
| **Feb 2026** | **Server-sent events for tasking: `StreamTasks` / `StreamAsAgent` replace polling** |
| Apr 2026 | `CancelTask` (agent may accept or reject); `StreamTasks` over gRPC |
| Jun 2026 | Lattice Developer Console at `/developer-console`; operator view stays at `/c2` |
| Jul 2026 | **Lattice Schema Registry** — publish and share your own protobuf schemas |
| Sep 2026 | Schema propagation to Sandbox within 15 min; **Video API (preview)** |
| Oct 2026 | **Rust SDK** on crates.io (`anduril-lattice-sdk`) |

Two reads worth drawing out. First, the **Schema Registry plus 15-minute propagation** turns the data model from a fixed vocabulary into a user-extensible one — the same move CoT made with its free-form `detail` element, but typed. **[inferred]** Second, the operator UI and the developer console being separate routes on the same environment says the UI is just another API client. **[inferred]**

## 7. Benchmark: Lattice against the field

### 7.1 The layer cake

Most "Lattice competitors" are not competitors; they sit at different layers. Mapping them that way is more useful than ranking them.

```
 Decision support / targeting   Palantir MSS, AIP          "what should we hit"
 ─────────────────────────────────────────────────────────────────────────────
 Mission C2 + fusion mesh       LATTICE, Helsing Altra     "coordinate sensors
                                Northrop IBCS (AMD only)    and effectors"
 ─────────────────────────────────────────────────────────────────────────────
 Edge situational awareness     TAK (ATAK/WinTAK/iTAK)     "what do I see"
 ─────────────────────────────────────────────────────────────────────────────
 Vehicle mission autonomy       Shield AI Hivemind,        "fly the mission"
                                Lattice for Mission Auto.
 ─────────────────────────────────────────────────────────────────────────────
 Flight control / vehicle OS    AuterionOS (PX4), A-GRA    "keep it in the air"
```

Lattice is unusual in spanning two of these bands: the mesh/C2 layer **and**, via Lattice for Mission Autonomy, the vehicle autonomy layer. That vertical reach is the actual differentiator, not any single feature. **[inferred]**

### 7.2 Head-to-head

| | **Anduril Lattice** | **Palantir MSS / TITAN** | **TAK ecosystem** | **Helsing Altra** | **Shield AI Hivemind** |
|---|---|---|---|---|---|
| **Job** | Edge mesh C2: fuse sensors, task effectors | Enterprise decision support, target packages | Small-unit shared picture | Battlefield mgmt + strike coordination | Onboard autonomy for air vehicles |
| **Where it runs** | Every node: sensor, drone, Menace, cloud | Command post, enterprise cloud; Edge on Menace | Phone/tablet + TAK Server broker | Edge + ground station | On the aircraft |
| **Topology** | **Decentralised P2P mesh, no single point of failure** | Centralised platform with edge extension | **Centralised broker** (TAK Server federates) | Edge + resilient network stack | Per-vehicle, swarm coordination |
| **Data model** | Typed protobuf: component-bag entities, tasks, objects, video | Palantir ontology | **CoT XML**, object-centric, free-form `detail` | Proprietary | Proprietary |
| **Wire** | gRPC/protobuf internal; REST+gRPC external | REST | CoT over TCP/TLS | — | — |
| **Openness** | Public SDK (Go/Java/TS/Python/Rust/C++), public schemas on buf.build, Schema Registry | "open, extensible", third-party integrations | **ATAK-CIV genuinely open source**; ATAK-MIL restricted | Closed | Closed, with Design/Commander tooling |
| **Degraded ops** | **Designed for it**: offline operate + resync, QoS, backfill | Weaker — enterprise-centric | Works offline per-device, server needed to share | Claims degradation-resilient networking | **Designed for it**: no GPS, no comms |
| **Ownership risk** | Vendor platform, open interfaces | Vendor platform | **Government-owned** | Vendor | Vendor |

### 7.3 Reading the benchmark

**Lattice's genuine advantages.** A typed, versioned, publicly-published schema with real SDKs in six languages is well ahead of CoT's XML-with-an-untyped-extension-bag, and ahead of anything IBCS or Helsing publishes. The decentralised mesh with no central broker is architecturally stronger than TAK Server for contested environments. And the span from flight-adjacent autonomy up to C2 is unmatched.

**Lattice's genuine weaknesses.** It is a **vendor platform**: TAK is government-owned, which is why Breaking Defense frames the pairing as "Lattice as the data layer, TAK as the government-owned edge interface" rather than Lattice replacing TAK. The consistency story is LWW — adequate, but not something you'd want arbitrating a weapons-release decision without an audit trail. And the published developer surface is explicitly a slice; the mesh internals, fusion algorithms and real deployment topology are not public.

**Where competitors are ahead.** Palantir's ontology and data-integration tooling is more mature for heterogeneous enterprise data. TAK's install base and coalition ubiquity are enormous and CoT is the de facto lingua franca. Hivemind's edge autonomy is proven enough that the **YFQ-44A flew Hivemind and Lattice for Mission Autonomy on a single sortie** (Part 1, §4) — which is simultaneously a compliment to both and proof that the autonomy layer is now **commoditised and swappable**. The interface (A-GRA) became the valuable thing, not the autonomy. **[inferred]**

**The convergence.** Anduril and Palantir have partnered since Dec 2024, Menace is Palantir Edge's preferred hardware, and a joint "glue layer" has reportedly been tested in missile-shield C2. The market is consolidating into a stack, not picking a winner. **[sourced, with the glue-layer claim secondary]**

### 7.4 Standards context

Lattice sits deliberately outside the formal government open-architecture catalogue — MOSA (the umbrella), CMOSS (the Army's hardware-centric implementation over OpenVPX/MORA/VICTORY), OMS/UCI (Air Force, UAV-oriented, and criticised for a weak data architecture), CoT (MITRE, 2002, the tactical lingua franca). Lattice's play is **"publish a better data model and real SDKs, then interoperate via adapters"** rather than conforming to one of these. The SDK's integration pattern is exactly that bet. CMOSS systems have been validated against OMS, UCI and CoT at Army network events, so the adapter approach is the normal cost of doing business. **[inferred]**

## 8. What this means for our own C2 build

Design lessons worth stealing, independent of defence context:

1. **Component-bag entities over a type hierarchy.** What an entity *is* = which components it has. Adding a capability never means a schema migration or a new subclass. This is the single most portable idea in Lattice.
2. **Expiry by default, with republish as the liveness signal.** Required `expiry_time` under 30 days, plus "not republished in 5 minutes ⇒ not restored after restart", means stale data deletes itself. No reaper job, no tombstone sweep.
3. **Separate the override layer from the published layer.** Operator corrections must not be clobbered by the next publisher heartbeat. `OverrideEntity` + `POST_EXPIRY_OVERRIDE` is the pattern.
4. **Ship a server-side filter tree, not a query string.** A boolean AST of typed predicates is introspectable, composable client-side, and cheap to validate. Pair it with `componentsToInclude` so clients pay only for the fields they use.
5. **Model filter membership as lifecycle events.** "Stopped matching" delivered as `DELETED` keeps every client a dumb set-follower. Simpler clients, at the cost of conflating two meanings.
6. **Per-entity rate limiting (≥500 ms), not per-connection.** The right throttle for a map full of moving things.
7. **Heartbeats on every long-lived stream.** 30 s default. Both the entity stream and the agent task stream have them; dropped links are otherwise undetectable.
8. **An explicit task state machine with monotonic versions.** SENT → MACHINE_RECEIPT → ACK → WILCO → EXECUTING → DONE_OK / DONE_NOT_OK, terminal states immutable, agents may reject tasks *and* reject cancellation. That last point is the mature bit: the executor is not a slave.
9. **Local-beats-global conflict resolution.** When partitions are normal, let the node closest to the truth win, and don't block on consensus.
10. **The operator UI is just another API client.** `/c2` and `/developer-console` on the same environment. If the UI can't be rebuilt against the public API, the API is incomplete.

Caveat on #9 and LWW generally: it depends on trustworthy clocks across publishers. Our own build should carry a logical counter alongside the timestamp.

## 9. Still unknown after two passes

- Mesh internals: actual routing protocol, QoS header format, backfill/collection-sink mechanics (only a third-party write-up describes these).
- Whether entity replication beyond correlations is also LWW, and how partitions reconcile formally.
- Override merge semantics.
- Any API request quotas.
- Orchestration (Kubernetes or not) and per-node service layout.
- Menace compute specifications.
- Fusion and correlation algorithms; the onboard process layout of any specific aircraft.
- Whether Lattice holds an application-level ATO distinct from its hosting region's.

## Sources

### Part 1
- [Building with Lattice (developer docs)](https://developer.anduril.com/guides/concepts/overview)
- [Entities overview](https://developer.anduril.com/guides/entities/overview)
- [Tasks overview](https://developer.anduril.com/guides/tasks/overview)
- [Integrate an agent](https://developer.anduril.com/guides/tasks/integrate-an-agent)
- [Objects overview](https://developer.anduril.com/guides/objects/overview)
- [Video overview](https://developer.anduril.com/guides/video/overview)
- [Connect to offline environments](https://developer.anduril.com/guides/best-practices/configure-certificates)
- [Lattice SDK principles](https://developer.anduril.com/guides/concepts/principles)
- [Anduril job posting: Data Distribution (DSB)](https://job-boards.greenhouse.io/andurilindustries/jobs/5202000007)
- [Anduril job posting: Air Vehicle Autonomy](https://job-boards.greenhouse.io/andurilindustries/jobs/4673939007)
- [Anduril: Interoperability at the edge](https://www.anduril.com/news/the-contours-of-war-are-changing-we-must-prepare-for-interoperability-at-the-edge)
- [Anduril: CDAO Edge Data Mesh](https://www.anduril.com/news/cdao-awards-anduril-production-agreement-to-deliver-edge-data-mesh)
- [YFQ-44A dual autonomy flight](https://defenceleaders.com/news/andurils-yfq-44a-flies-dual-autonomy-software-in-single-sortie-marking-cca-milestone/)
- [Foreign Affairs Forum on Lattice architecture](https://www.faf.ae/home/2026/4/21/andurils-lattice-platform-architecture-accountability-and-the-future-of-autonomous-warfare-in-american-defense-strategy)

### Part 2 — primary (Anduril / vendor)
- [The Lattice API reference](https://developer.anduril.com/reference/overview/overview)
- [StreamEntities REST reference (filter tree, comparators, event types)](https://developer.anduril.com/reference/rest/entities/stream-entities)
- [Watch entities guide](https://developer.anduril.com/guide/entity/watch)
- [Lattice changelog](https://developer.anduril.com/changelog)
- [entitymanager.v1 protobuf docs (CorrelationReplicationMode, RateLimit, overrides)](https://buf.build/anduril/lattice-sdk/docs/main:anduril.entitymanager.v1)
- [Lattice SDK product page](https://www.anduril.com/lattice/lattice-sdk)
- [lattice-sdk-python on GitHub](https://github.com/anduril/lattice-sdk-python)
- [Anduril Menace-T](https://www.anduril.com/menace-t)
- [Anduril: Connected Warfare](https://www.anduril.com/connected-warfare)
- [Anduril at USMC Steel Knight (edge compute, unified Menace mesh)](https://www.anduril.com/news/anduril-showcases-advanced-edge-computing-and-communications-capabilities-at-usmc-steel-knight)
- [Anduril & Oracle partnership](https://www.anduril.com/news/anduril-and-oracle-partner-to-deliver-ai-powered-defense-solutions-from-the-datacenter-to-the)

### Part 2 — third-party integration and consumer view
- [Elastic's Anduril Lattice integration (long-poll endpoint, cursors, batch limits, auth)](https://www.elastic.co/docs/reference/integrations/anduril_lattice)

### Part 2 — benchmark targets
- [Inside Palantir's Maven Smart System](https://www.spatialintelligence.ai/p/inside-palantirs-maven-smart-system)
- [Palantir: Maven Smart System — Innovating for the Alliance](https://blog.palantir.com/maven-smart-system-innovating-for-the-alliance-5ebc31709eea)
- [Anduril and Palantir to accelerate AI capabilities (Dec 2024)](https://investors.palantir.com/news-details/2024/Anduril-and-Palantir-to-Accelerate-AI-Capabilities-for-National-Security/)
- [DefenseScoop: Menace is preferred hardware for Palantir Edge (May 2025)](https://defensescoop.com/2025/05/07/anduril-palantir-partnership-menace-edge-software/)
- [Breaking Defense: evolution and future of the Tactical Assault Kit](https://breakingdefense.com/2025/11/evolution-and-future-of-the-tactical-assault-kit-for-soldiers-and-special-operators/)
- [TAK Server open-sourced](https://www.civtak.org/2022/06/28/takserver-pr/)
- [Open-source TAK ecosystem guide](https://corvusintell.com/blog/field-apps/open-source-tak-ecosystem-guide/)
- [Cursor on Target: the XML standard behind tactical awareness apps](https://corvusintell.com/blog/c2-systems/cursor-on-target-cot-format/)
- [The Developer's Guide to Cursor on Target (MITRE)](https://tutorials.techrad.co.za/wp-content/uploads/2021/06/The-Developers-Guide-to-Cursor-on-Target-1.pdf)
- [Shield AI: delivering Hivemind](https://shield.ai/delivering-hivemind-a-software-ecosystem-to-enable-autonomy-on-the-edge/)
- [Shield AI mission autonomy](https://shield.ai/mission-autonomy/)
- [Helsing company breakdown (Altra)](https://research.contrary.com/company/helsing)
- [Auterion vs Shield AI comparison](https://droneintelligence.ai/compare/auterion-vs-shield-ai)
- [Shield AI vs Anduril vs Palantir: the autonomy decision stack](https://droneintelligence.ai/insights/shield-ai-vs-anduril-vs-palantir-autonomy)
- [Breaking Defense: CDAO and Anduril open the tactical mesh](https://breakingdefense.com/2024/12/decentralizing-battle-data-cdao-anduril-open-tactical-mesh-to-third-party-developers/)
- [Anduril UK edge data mesh on Project Asgard](https://defence-industry.eu/anduril-uk-demonstrates-edge-data-mesh-capability-for-british-army-on-project-asgard/)

### Part 2 — hosting, accreditation, standards
- [Oracle Cloud Isolated Region](https://www.oracle.com/government/govcloud/isolated/)
- [Oracle Defense Alliances (IL5/IL6 listing)](https://www.oracle.com/government/govcloud/defense-alliances/)
- [Oracle secures IL6 authorization for three regions](https://www.potomacofficersclub.com/three-oracle-cloud-regions-attain-impact-level-6-clearance-for-department-of-defense-use/)
- [OUSD(R&E) review of MOSA tools and practices (2022)](https://www.cto.mil/wp-content/uploads/2023/06/MOSA-Tools-2022.pdf)
- [CMOSS: true MOSA with high readiness level](https://militaryembedded.com/comms/vetronics/cmoss-true-mosa-with-high-readiness-level)
- [A comparison of avionics open system architectures (OMS/UCI critique)](https://sigada.org/conf/hilt2016/paper-Tokar.pdf)
- [NAVAIR MOSA](https://www.navair.navy.mil/MOSA)