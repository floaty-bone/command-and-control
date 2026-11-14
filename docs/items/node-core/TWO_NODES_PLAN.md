# Node core: two nodes

Phase 3 of [ARCHITECTURE.md §14](../../architecture/ARCHITECTURE.md#14-from-todays-app-to-this). Builds on the single node from
[NODE_CORE_PLAN.md](./NODE_CORE_PLAN.md).

**Goal:** the same app, but split across two `c2-node` processes joined by Zenoh on localhost. An **asset node**
hosts the simulator; an **operator node** serves the browser. Everything the operator sees and does crosses a
real link: ownership, HLC stamps, overrides and the task handshake. A link-impairment layer (loss, latency,
bandwidth caps, cut) lets us watch the picture degrade the way §5.3 says it should, and heal by itself.

---

## Decisions

| Topic | Choice | Why |
| --- | --- | --- |
| Transport | `zenoh` crate, peer mode, TCP on localhost, scouting off, peers from `--connect` | ARCHITECTURE.md §5.1–5.2. Explicit peers is the tactical-radio case and keeps tests deterministic |
| Key expressions | `c2/<group>/eph/<entityId>`, `c2/<group>/dur/<kind>/<id>`, `c2/<group>/cmd/<agentNode>/<taskId>`, `c2/<group>/node/<nodeId>` | §5.1. Routing and QoS by prefix. One group (`demo`) for now |
| Wire format | The same Protobuf messages, wrapped in a new `PeerMessage` (`peer.proto`) carrying the origin node id and HLC | One record format; additive schema change |
| Ownership across nodes | The owner key becomes `node_id/client` (`asset-1/sim`). A node accepts a remote write only for entities owned by the sending node | §4.3 single owner, now enforced between nodes |
| Who owns a task | The **assignee's node** (where its agent runs) owns the task record and its `status_version`. Other nodes send requests to it on `cmd/` and mirror the record | §6. One writer per task, as one writer per entity |
| Zones, overrides, alert acks | Still single-owner records, replicated as durable data with last-writer-wins on HLC. CRDT zones wait for phase 4 | Two operators co-editing is phase 4's problem; one operator node has nothing to merge |
| Durable catch-up | On (re)connect, peers exchange a digest (`id → HLC`) per durable kind and send what the other lacks or holds older | §4.2 anti-entropy, simplest form. Merkle ranges only if digests get too big |
| Impairment | A small in-process shim on the outgoing peer path (`--impair loss=0.2,latency=300ms,rate=8kbps`), plus a runtime toggle over the API | Repeatable from tests and from the UI without OS tooling (no `tc` on Windows) |

## For whoever implements this

Same environment and commands as phase 2 (see NODE_CORE_PLAN.md: Windows, `-j 2`, watch disk space). Zenoh is a
large dependency: check free space before the first build and expect it to take several minutes. Pin the zenoh
version in `Cargo.toml`.

**Workflow:** one commit per step; in it, mark the step ✅ here with an *As built* note and update
`docs/PROGRESS.md`.

---

## Steps

### Step 1 — Two nodes see each other ✅

- `cargo add zenoh`. New `src/mesh.rs`: opens a Zenoh session from `--listen tcp/127.0.0.1:<p>` and repeated
  `--connect tcp/...`; `--group` (default `demo`); `--role asset|operator` (only a label for now).
- Each node publishes a presence record on `c2/<group>/node/<nodeId>` every 2 s (node id, role, HLC, entity
  count) and keeps a peer table with last-heard time; a peer is down after 6 s of silence.
- `peer.proto`: `PeerMessage { origin_node, hlc, oneof body }` and `NodePresence`. Lint, breaking check, regenerate.
- The client API gains `PeerEvent` (node up / down) in `ServerMessage`, so the browser can show peers.
- `npm run dev` starts two nodes (`asset-1` on 7071 for the sim, `ops-1` on 7070 for the browser) with
  separate databases.

*Visible:* the top bar shows **"2 nodes"**; killing the asset node turns it to **"Asset node unreachable"** in amber
within 6 s and back when it returns.

*As built:* `src/mesh.rs` (`Mesh::start`, presence every 2 s, peer table, `close`), zenoh 1.10 with only the TCP
transport. `--group`, `--role`, `--listen`, `--connect` in `main.rs`. `peer.proto` holds every peer message for the
later steps too; `api.proto` gained `PeerEvent`. Owner keys are now `<node>/<client>` (set in `server.rs`); owners
restored from a phase 2 database are prefixed with the node id on open. The badge reads "Live · 2 nodes", or
"Asset node unreachable". `scripts/ensure-node.mjs` builds once and starts both nodes; the sim now defaults to port
7071. `tests/mesh.rs`: two nodes in one process see each other, and one closing is noticed.

### Step 2 — The picture crosses the link (ephemeral) ✅

- Every accepted entity change on a node is published on `eph/<entityId>` if the entity is owned locally.
  Remote samples go through `Store::publish` with the owner `origin_node/client`; the store refuses remote
  writes for entities the sending node doesn't own, and `clock.observe` runs on every received stamp.
- Remote entities are never re-published (no echo loops); deletes travel as a tombstone on the same key.
- Rate-limit per entity on the outgoing side (§5.3 tier 4), reusing the step 4 subscription limiter.
- The sim connects to `asset-1`; the browser connects to `ops-1`.

*Visible:* assets move and tracks appear in the browser exactly as before, though no workload is attached to
the browser's node. Tests: two nodes in one test process over Zenoh; an asset published on A arrives on B with
A's owner; B can't overwrite it; stamps order across nodes.

*As built:* `Node::apply` queues each local entity write (`State::share_entity`: the entity as published, before
corrections, or a delete) on `Node::replicate`, and the mesh sends it on `eph/<id>`. `Node::apply_peer` takes a peer's
record only when its owner is `<origin>/…`, through the same `Store::publish`, so ordering and ownership are the
store's existing rules. When a peer comes up, each side sends everything it owns (`Node::owned`); the same covers the
replicate channel lagging. **Not done here:** an outgoing per-entity rate limit, which moves to step 5's scheduler (the
sim publishes once a second, so nothing needs it yet). Checked live: `sim:smoke` against `ops-1` sees 6 assets and 5
tracks published on `asset-1`. 3 tests in `tests/mesh.rs`.

### Step 3 — Orders cross the link (commands) ✅

- `CreateTask` and `CancelTask` on the operator node are sent to the assignee's node on
  `cmd/<agentNode>/<taskId>` (the node owning the asset entity). That node runs `Tasks::create`/`cancel` and is
  the only writer of the task; every task change is published on `dur/task/<id>` and mirrored on all nodes.
- The requesting node answers the browser `Accepted` only once the owning node accepts; a refusal comes back
  with its reason; no answer in 5 s is `Rejected { "asset node unreachable" }`.
- Commands are retried until delivered or until a `deliver_before` deadline (new task field, 30 s default),
  then fail visibly (§4.2 command class).

*Visible:* every order type and stop works from the browser, with the full handshake, while the sim only talks
to the asset node. An order to an asset whose node is down shows a clear refusal instead of hanging.

*As built:* `Node::apply` first asks `State::home_of` where an operator's request belongs: an order goes
to the node whose client owns the assignee, and a stop goes to the node the task came from. A request for another
node goes out as a Zenoh query on `cmd/<node>` (`Mesh::command`), and that node's queryable runs it through
`Node::apply_here` as the operator's request. Its `Accepted` or `Rejected` is the browser's answer. The owning node
publishes every task change on `dur/task/<id>`. Other nodes keep a mirror (`Tasks::mirror`, newer `status_version`
wins) and remember where it came from. An order for a peer that is down is refused at once with "asset-1 is
unreachable". The 5 s query timeout gives the same answer when the peer looks up but doesn't reply. **Not done:**
`deliver_before` and retrying until it passes. A command either reaches the owning node now or fails visibly,
which covers the operator-facing half; queued delivery belongs with partitions in step 6. Test:
`orders_go_to_the_assets_node_and_come_back_as_mirrors` (create, agent progress, stop, refusal when down).

### Step 4 — Durable data and catch-up ✅

- Zones, overrides, task records and alerts are published on `dur/<kind>/<id>` with their HLC; receivers keep
  the newer by HLC. Each node persists what it receives (step 5 of phase 2), so either side survives a restart.
- On peer up: exchange `Digest { kind, entries: [(id, hlc)] }`, then send each other what's missing or older.
- Alert acknowledgement stays sticky across nodes (an OR, not LWW).

*Visible:* draw a zone, stop the asset node, rename and re-kind the zone, start it again: the sim's alerts follow
the new zone within seconds. Restart the operator node: classifications and task history are still there.

*As built:* Corrections are sent on `dur/correction/<id>` and alerts on `dur/alert/<id>`. Zones travel as
entities (step 2), and each node persists what it receives through the existing write-through. A correction is
taken only from the node that made it (`provenance.source_node_id`), and the newest stamp wins
(`Store::merge_correction`). It is kept even when the entity isn't there yet. A peer's alert merges through
`Alerts::publish`, so an acknowledgement stays sticky, and its origin is remembered so that an acknowledgement
from another node is routed to it (step 3's command path). **Catch-up is a full resend, not digests:** when a peer
comes up, each node sends every record it owns, and the receiver drops whatever isn't newer. That is the same
result for a few hundred records. Digest exchange waits for phase 4's anti-entropy, where volumes make it pay.
Checked live, with the sim on `asset-1` and `sim:smoke` on `ops-1`: all five checks pass. Asset-1 was then killed
and restarted on its database (3 zones, 1 correction, 7 tasks and 3 alerts restored), ops-1 sent it its 4 records,
the sim reconnected, and the smoke test passed again. Test: `what_operators_make_reaches_a_node_that_was_away`.

### Step 5 — Link impairment and budgets ✅

- `src/impair.rs`: a shim on the outgoing peer path with loss, added latency (plus jitter), a byte-rate cap and a
  hard cut. Set from `--impair` or at runtime by a new operator request, `SetLinkImpairment`.
- Under a byte-rate cap, a priority queue drains in §5.3 order: commands, health and alerts, durable deltas,
  ephemeral (latest value per entity only, older ones dropped), so a slow link loses position freshness, never
  an order.
- A small **Link** popover from the top bar's node badge: current rate, loss, latency, queue depth, and four
  presets (Good, Lossy, 9.6 kbps radio, Cut). It lives behind the badge, not on the main screen.

*Visible:* on the 9.6 kbps preset, markers update less often and their "last heard" grows, but an order still
goes through in about a second. On Cut, the asset node shows unreachable and the picture freezes in place.

*As built:* `src/impair.rs`'s `Outbox` holds everything a node sends in four tiers: presence and task
records first, then alerts, then durable records (zones, corrections, deletes), then positions. Positions keep only
the latest per entity. One sender task in `mesh.rs` drains it through the impairment: a cut or a lost message is
dropped, latency delays the put, and a byte-rate cap sleeps for each message's airtime. `SetLinkImpairment` is
operator-only. It is passed to every node in the group (`PeerBody::Impairment`), and that message skips the queue
and the impairment, or a cut link could never be healed. Commands are never dropped: a cut refuses them, and
latency delays them by the round trip. `LinkStatus` (setting and queue depth) goes to clients on subscribe, on
change, and when the queue depth changes. **UI:** with peers present, the node badge is a button ("Live · 2 nodes",
"Asset node unreachable", "Link cut") that opens `LinkPopover`. It lists each peer as reachable or not, offers Good,
Lossy, Radio and Cut, and describes the link ("9.6 kbps · 150 ms"). Checked in Chrome against two live nodes and the
sim: Radio shows its description, Cut turns the badge into "Asset node unreachable" within 6 s, and Good brings it
back. Tests: `impair.rs` (priority order, latest-only, loss rate, airtime) and
`a_cut_link_heals_and_a_slow_one_still_carries_orders`.

### Step 6 — Partition and heal ✅

- Both sides keep working when cut: the sim keeps tasking from its node's tasks, the operator can still draw
  zones and classify (they queue as durable deltas). Orders to the far side fail visibly (step 3).
- On heal, digests reconcile, queued durable data flows in priority order, and HLC ordering decides every
  conflict without a vote.
- `frontend/sim/partition.ts` (`npm run sim:partition`): drives the impairment request to cut the link for 60 s,
  edits a zone and classifies a track on the operator side meanwhile, heals, and checks both nodes converge to
  identical digests within 20 s.

*Visible:* cut, edit, heal: the picture settles to one truth without a reload. Then update ARCHITECTURE.md §14
(phase 3 done) and PROGRESS.md's **Now** line to phase 4.

*As built:* Most of this came free from steps 2 to 5: each side keeps working on what it has, an order
across the cut is refused, and the heal resends what each node owns. Two gaps were fixed. (1) A cut shorter than
the 6 s peer timeout lost whatever it dropped, because nothing marked a peer down and back up. Now any heal from a
cut resends everything owned (`Mesh::set_link`). (2) Loss dropped durable records too. Now only positions can be
lost; everything else is delivered reliably, the way Zenoh's reliable channel would. `sim/partition.ts`
(`npm run sim:partition [-- --seconds N]`) connects to both nodes. It cuts the link and waits for the asset node to
go unreachable. Then it draws a zone and classifies a track on the operator side, checks that an order across the
cut is refused, holds the cut, heals, and waits for both nodes' digests (zones, classifications, task versions,
alert states) to match. Passed live with a 60 s cut: both nodes agreed on 4 zones, 1 classification, 14 tasks and
10 alerts. `sim:smoke -- --long` also passed across the two nodes with a fresh sim, all six checks including
FOXTROT-6's dropout. **Not done:** queuing orders across a cut until a `deliver_before` deadline (step 3's note).
They are refused at once instead.

---

## Out of scope

More than one operator node co-editing (CRDT zones, phase 4), the bandwidth scheduler beyond one link,
anti-entropy over Merkle ranges, multi-hop relays and need-to-know scoping (phase 4), certificates, mTLS and
signed commands (phase 5), and the telemetry store-and-forward in ARCHITECTURE.md §16, which should get its own
plan after phase 4.
