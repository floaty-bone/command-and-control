# Node core: data classes and replication

Phase 4 of [ARCHITECTURE.md §14](../../architecture/ARCHITECTURE.md#14-from-todays-app-to-this). Builds on the two nodes from
[TWO_NODES_PLAN.md](./TWO_NODES_PLAN.md).

**Goal:** a mesh of three nodes, where each kind of data moves by the rule its class needs (§4.2). Two operators edit
the same zone without losing either edit. A node that can only reach another through a third still gets the
picture. Catch-up sends only what is missing. An asset node holds only what it needs to know.

---

## Decisions

| Topic | Choice | Why |
| --- | --- | --- |
| Third node | `ops-2`, a second operator node that connects **only to `ops-1`** | One topology tests co-editing (two operators) and multi-hop (asset → ops-1 → ops-2) |
| Anti-entropy | Per-kind digests (`id → HLC`) exchanged on peer up and every 30 s; a peer sends what the other lacks or holds older. **Every** durable record a node holds is offered, not only its own | §4.2 durable class. Offering everything is what makes store-and-forward work across a partition |
| Collaborative zones | A zone is a map of last-writer-wins registers (`name`, `kind`, `shape`), each with its own HLC, plus a delete stamp. Any operator may edit any zone; merging two copies keeps the newest value per field | No edit to a *different* field is lost, and a shape is one atomic value anyway. Automerge or Loro would add a large dependency for no gain on three fields; revisit for routes and plans |
| Multi-hop | Operator nodes run Zenoh in **router** mode (`--relay`); asset nodes stay peers. Positions and commands are routed by Zenoh; durable data also travels by anti-entropy, hop by hop | §5.2: relays are just nodes. Zenoh already routes; anti-entropy covers what routing missed |
| Bandwidth scheduler | Per-entity minimum interval for positions, widened automatically while the queue is backing up and narrowed again as it drains | §5.3 tier 4: down-sample per entity instead of letting the queue grow |
| Need-to-know | An asset node subscribes only to: its own tasks, zones, corrections, alerts, and tracks within `--scope-km` of its assets | §3: assets hold a need-to-know subset. Done with Zenoh key expressions and a filter on what is offered in anti-entropy |

**Workflow:** one commit per step, with the step marked ✅ here and an *As built* note, and `docs/PROGRESS.md`
updated.

---

## Steps

### Step 1 — Digests instead of a full resend ✅

- `PeerMessage` gains `Digest { kind, entries: [(id, Hlc)] }` and `Want { kind, ids }`. On peer up and every 30 s,
  each node sends a digest per durable kind (zones and other no-expiry entities, corrections, tasks, alerts). The
  receiver answers with `Want` for what it lacks or holds older, and pushes what the sender lacks.
- Records are offered whoever owns them, so a node passes on what it learned from a third (store and forward).
  The receiving rules don't change: ownership and ordering are still checked on arrival.
- Replaces step 4 of phase 3's full resend. Positions still aren't digested: the owner republishes them.

*Visible:* the link popover shows **"In sync"**, or **"Syncing 12"** while records are moving. Test: two nodes with
divergent stores converge, and only the differing records are sent.

*As built:* `Node::records` lists every durable record a node holds, whoever owns it: no-expiry
entities, corrections, tasks (stamped by `status_version`) and alerts (stamped by raised or cleared time, with the
acknowledgement as the logical part). Each record carries its owning node. On peer up, on a healed cut, after a
lag on the replicate channel, and every 30 s, `Mesh::sync_with` sends each peer one `Digest` per kind on
`sync/<peer>`. The peer answers with a `Want` for whatever it lacks or holds older, skipping records it owns
itself, and the sender pushes those records. A record passed on for another node carries `record_owner`. The
receiver now checks ownership against that, not the sender, so store-and-forward works and still keeps a single
writer. Phase 3's full resend (`Node::owned`, `Mesh::resync`) is gone. `LinkStatus.syncing` counts records asked
for and not yet arrived (dropped after 15 s), and the popover ends its line with "In sync" or "Syncing N".
**Known gap:** a deleted zone can come back from a peer that still holds it, because there are no tombstones yet.
Step 3's zone delete stamps fix it. Test: `digests_send_only_what_differs` takes a node off the mesh with its
store, changes 2 of 11 zones, and checks that exactly 2 records are sent when it rejoins. `two_nodes_see_each_other…`
now skips link events before the first peer event. Live: `sim:smoke` and `sim:partition --seconds 20` pass.

### Step 2 — A third node, through a relay ✅

- `--relay` puts a node's Zenoh session in router mode. `npm run dev` starts `ops-2` (port 7072, Zenoh 7449),
  connected only to `ops-1`, and `ops-1` runs with `--relay`.
- Presence lists the node's direct peers, so the popover can show who is reached through whom.
- A command from `ops-2` to `asset-1` is routed through `ops-1` by Zenoh.

*Visible:* a browser on `ops-2` (`VITE_C2_NODE_URL=ws://localhost:7072/api`) shows the live picture and can give
orders. The popover lists asset-1 as "via ops-1". Stopping ops-1 makes both other nodes unreachable from ops-2.

*As built:* **Every node is a Zenoh router, and there is no `--relay` flag.** Zenoh 1.10 dropped
link-state routing for peers (`routing.peer.mode` is deprecated and has no effect). With gossip off, so that links
stay as configured, peers can only reach each other directly. Routers run link-state routing among themselves, so
making every node a router lets any node relay, as ARCHITECTURE.md §5.2 says, and leaves one less option to set.
Presence now carries the node's Zenoh id and the nodes it has a direct session with (`links`). Each node works out
which peers it reaches through another (`Mesh::route`), and `PeerEvent.via` reports it. The popover reads "Via
ops-1". `npm run dev` starts `ops-2` (port 7072, Zenoh 7449), linked only to `ops-1`. `?node=7072` in the page URL
points a tab at another node on the same host. Checked live: `sim:smoke` passes against ops-2, two hops from the
sim. The popover on ops-2 shows asset-1 via ops-1, and stopping ops-1 turns the badge into "2 nodes unreachable".
Test: `a_node_reaches_another_through_a_relay` (route, picture and an order across two hops).

### Step 3 — Zones anyone can edit (collaborative class) ✅

- `zone.proto`: `ZoneDoc { id, name: Lww<string>, kind: Lww<ZoneKind>, shape: Lww<GeoShape>, deleted: Hlc }`.
  The node keeps zones as `ZoneDoc`s, merges any two by newest field, and still shows each zone to clients as a
  `TEMPLATE_GEO` entity, so the browser and sim don't change.
- An operator's `PublishEntity` of a zone becomes a field-level edit: only the fields that differ from the held
  copy get a new stamp. A delete sets `deleted`; an edit stamped after the delete brings the zone back.
- Zones replicate on `crdt/<id>` and in digests by the newest stamp in the doc.
- Phase 2 and 3 databases: a stored zone entity is converted to a `ZoneDoc` on load.

*Visible:* cut the link; on ops-1 rename a zone, on ops-2 change its kind; heal. Both edits are there on every
node. Test: merge is commutative and idempotent; a later delete wins, a later edit undeletes.

*As built:* `zone.proto`'s `ZoneDoc` holds name, kind and shape, each as a value with an HLC stamp,
plus a delete stamp and who drew the zone. `src/zones.rs` has the merge rules as plain data: newest stamp per
field, commutative and idempotent. A delete stands unless an edit is stamped after it. `entity` derives the
`TEMPLATE_GEO` entity clients see. `edit` turns a publish into stamps on only the fields that differ, so a client
that sends the whole zone with one field changed doesn't overwrite another operator's edit to a different field.
The node keeps the docs in `State::zones`. It shows each standing zone through `Store::set_derived` under the owner
`*/zones`, so subscriptions, the area index and the sim are unchanged. Any client may draw or edit a zone; only
operators may delete one. Docs travel on `crdt/<id>` and in digests as `RECORD_KIND_ZONE`. For zones a peer asks
whenever the stamps differ, not only when the peer's is newer, because each copy may hold an edit the other lacks.
They are stored in a new `zones` table. Zones kept as entity rows by phase 2 and 3 databases become docs on load,
and the old rows are deleted. Tests: three in `zones.rs` (both fields survive in either order, the same field keeps
the newest, a later delete wins and a later edit revives), `zones_kept_as_entities_become_docs_once` in `db.rs`, and
`two_operators_edit_one_zone_across_a_cut_and_keep_both_edits` (rename on ops-1 and re-kind on ops-2 during a cut,
both kept after the heal, then a delete that stays deleted). Live, on phase 3 databases: the sim got its 3 zones
from the converted rows, and `sim:smoke` (from ops-2) and `sim:partition` passed.

### Step 4 — The bandwidth scheduler ✅

- Each position has a minimum send interval, starting at the publisher's rate. While the outbox's ephemeral tier
  holds more than one second of airtime, the interval doubles (up to 30 s); once it drains, it halves back.
- `LinkStatus` reports the current interval, and how old the oldest queued position is.

*Visible:* on the Radio preset the popover reads "positions every 4 s", markers still move (less often), and the
queue stays short instead of growing. Back on Good it returns to "every 1 s".

*As built:* The `Outbox` keeps, per entity, when its position last went out, and a position whose
entity was sent within the current interval waits. Newer positions overwrite it while it waits, which is the
down-sampling. `Outbox::adapt` runs once a second. The interval doubles (1 s up to 30 s) while a waiting position
is more than 1 s past the interval, and halves back to "every update" while the node sent under half its byte
budget. **Changed from the plan:** the plan's trigger, more than a second of airtime queued, is always true. The sim
republishes every entity each second, so a full round of positions always sits in the queue, and the interval ran
straight to 30 s. Measuring lateness and link use instead settles at 4 s on the Radio preset. Each node's presence
carries its interval, and `LinkStatus.position_interval_ms` reports the widest in the mesh, because positions are
only as fresh as their slowest sender makes them. `oldest_queued_ms` reports the oldest wait. The popover reads
"9.6 kbps · 150 ms · positions every 4 s · In sync", and is 30 px wider so that line fits. Checked in Chrome
against three nodes and the sim: Radio settled at every 4 s, `sim:smoke` passed on that link (Hold handshake
included), and Good went back to "Full speed". Test: `a_backed_up_link_spaces_positions_out_and_recovers`.

### Step 5 — Need-to-know on the asset node ✅

- `--scope-km` on an asset node. It subscribes to `eph/` only for entities its own assets can use: its assets,
  tracks within the scope of any of them, and every zone. Tasks and alerts it receives are filtered to those about
  its assets. Anti-entropy offers it only records in its scope.
- The scope moves with the assets: recomputed every 5 s from their positions.

*Visible:* the asset node's entity count in the popover is smaller than the operator's when a track is far from
every asset, and the sim still raises the same alerts (zones are always in scope).

*As built:* **Generalised from asset nodes to any node's area of interest.** In the demo, every position
comes from the one sim on asset-1, so an asset-only rule would have nothing to filter and nothing to show.
`--scope-km` (with an optional `--scope-center lat,lon`) makes a node keep positions from other nodes only if they
are within that distance of the centre or of one of its own assets. The second half is the plan's asset rule. Zones
and everything without a position are always kept. Out-of-scope positions are refused on arrival
(`State::in_scope`). One that moves out is dropped at once, and a sweep every 5 s drops what has fallen out as the
node's own assets move (`sweep_scope`). **Not done:** filtering on Zenoh key expressions. Positions are keyed by
entity, not by place, so the filter runs on arrival and the bytes still cross the link. A geographic key space
(`eph/<cell>/<id>`) would move the filter to the subscription and is left for when a real link budget needs it.
Tasks and alerts aren't scoped either: they are small and few. In the demo, ops-2 runs with a 1 km scope over the
western valley. `LinkStatus.scope_km` makes the popover say "Showing positions within 1 km of this node's area",
so a shorter list doesn't look like a fault. Checked in Chrome: ops-2 listed 3 of the 6 assets, and `sim:smoke`
on ops-1 still passed. Test: `a_node_keeps_only_what_is_in_its_scope` (near kept, far refused, a zone kept, and a
track that moves away dropped).

### Step 6 — Three-node partition test ✅

- `sim/partition.ts` gains `--three`: cut ops-1 from ops-2 only (impairment per peer link, not group-wide), edit the
  same zone on both sides (name on one, kind on the other), classify a track on each side, heal, and check all three
  nodes agree, with both zone edits kept and the later classification winning.
- Per-peer impairment: `SetLinkImpairment` gains an optional `peer`; empty keeps the group-wide setting.

*Visible:* the popover offers the presets per peer. Then: update ARCHITECTURE.md §14 (phase 4 done) and
PROGRESS.md's **Now** line to phase 5.

*As built:* **A cut targets one node, not a link between two.** Zenoh delivers a publish to every
subscriber, and routers relay it. Dropping traffic between ops-1 and ops-2 alone would still let ops-2's edits
reach asset-1 and come back to ops-1 through anti-entropy, a partition that leaks. `SetLinkImpairment.node`
gives one node its own setting (`NodeLink` on the mesh, `State::node_links`). That node sends under it and, when
cut, takes nothing from anyone. Every other node takes nothing from it. For ops-2, whose only link is to ops-1,
that is the same as cutting the link. The popover's peer rows have a quiet Cut / Reconnect control, and
`LinkStatus.cut_nodes` lists who is cut off. **Found and fixed:** a zone's digest stamp was its newest field stamp.
Two copies holding different edits to other fields could show the same stamp and never merge. The stamp now
carries a hash of the whole doc in its logical part. `sim:partition -- --three` connects to all three nodes,
cuts ops-2 off, renames a shared zone on ops-1, makes it a keep-out on ops-2, and classifies the same track on
both. After the reconnect it checks that all three agree, with both zone edits and the later classification.
Passed live with a 30 s cut. The two-node `sim:partition` still passes. Checked in Chrome: Cut on the ops-2
row turned the badge into "Operator node unreachable" and the row into "Cut off · Reconnect"; Reconnect brought
back "Live · 3 nodes". Test: `one_node_cut_off_in_a_mesh_of_three_rejoins_and_all_agree`.

---

## Out of scope

Security (certificates, mTLS, signed commands: phase 5), the gateway and its long history (phase 6), merging or
splitting tracks across nodes (fusion, §7), and CRDTs for anything but zones.
