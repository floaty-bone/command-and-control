# Missions: tasking for real operations

Roadmap item 8. Benchmark rows T12–T18 and E23 ([LATTICE_BENCHMARK.md](../reference/LATTICE_BENCHMARK.md)).

**Goal:** today an order goes to one asset, now, while its link is up, and the operator gives every order by hand.
Real operations need more than that. Links drop, so an order has to wait for the asset and get through when the
link comes back. Several people give orders, so each one says who gave it and what happened to it. Assets work in
teams, so the operator gives one order to the team and the members split the work. Some orders are for later. And
in an automated system the routine reactions (a track enters a watched zone, someone goes to look) should come
from rules the operator sets once, not from the operator noticing every time.

What's already there: the task model has `delivery_state`, `deliver_before`, `complete_before` and `provenance`
on the wire (`proto/c2/v1alpha/task.proto`), and the node signs each command with a 10 s delivery window
(`mesh.rs`, `DELIVER_WITHIN`). None of it is used past that window: an order to an asset whose link is down is
refused with "Link down".

It's split into six steps. Each ships something visible and leaves the app working.

---

## Steps

### Step 1 — Orders that wait for the link (T15) ✅

- An order to an asset that is offline, or whose link drops before the order arrives, is kept by the operator's
  node as *Pending* instead of being refused. It is resent when the asset is heard again, with backoff while it
  stays quiet.
- Each order has a deadline for delivery (default 5 min, set per order type: a Move to is still worth sending
  late, an Engage is not). Past it, it ends as *Not delivered* with the reason.
- Delivery is tracked apart from execution: Pending → Delivered → the asset's own handshake. The Tasks table and
  the asset's panel show it, and a pending order can be stopped like any other.
- A newer order to the same asset replaces a pending one instead of queueing behind it.
- Housekeeping: the node drops finished tasks after an hour, so a client doesn't get every order ever given each
  time it connects.

*Done when:* in the demo, an order to FOXTROT-6 during its silent window shows Pending, goes through when it is
heard again, and one given with a short deadline ends Not delivered. `npm run sim:partition` checks the same
across a cut mesh link.

*As built:* two places hold an order. **The asset's node**, when the asset hasn't been heard for 5 s, creates the
task with `delivery_state` Pending and hands it over (Delivered, version up) on the asset's next publish; the
simulator takes an order up only once it is delivered. **The operator's node**, when the asset's node is
unreachable, keeps the order under an id of its own (`ops-1~<ms>`, version 0, never shared or offered to
anti-entropy) and resends it every 2 s (`spawn_delivery`); `CreateTask` now carries that id and the deadline,
so a resend is the same order and the asset node's copy, at version 1, replaces the held one. Deadlines are by
order type (`tasks::delivery_window`: Engage 1 min, Investigate 2 min, the rest 5 min); past it the order ends
DONE_NOT_OK with error TIMEOUT, "Not delivered: …". Stopping a held order ends it on the spot. Agent reports no
longer wipe the node's fields (who gave the order, when, its deadline and delivery). Finished orders are dropped
after an hour (`RETENTION`), from memory and the database, and a peer that hasn't caught up can't bring one back.
The browser reads Pending in the Tasks table, the asset's Order section and the map label, and the asset reads
"Order pending" rather than the order's activity; the "Link down" refusal is gone.

*Verified:* node tests (126, including new ones in `tasks.rs` and the mesh tests now expecting a held order);
`npm run sim:delivery` (new): FOXTROT-6 silent, an order due in 8 s ends Not delivered, a Move to waits Pending
and is delivered and executing as soon as it is heard; `npm run sim:partition`: an order across the cut is held,
reaches the asset node under the same id after the heal, and both nodes agree; in headless Chrome the Tasks
table and FOXTROT-6's panel show the pending Move to.

### Step 2 — Who did what: the audit trail (T17, T16) ✅

- Each task keeps a short log: created (by whom, from which node), delivered, each status change, cancel asked
  (by whom), refused or accepted, ended. Every entry carries who and when, ordered by the hybrid clock, so two
  operators' actions read in the right order.
- The asset panel's activity and a selected task show it. The Tasks table gets a *By* column, and can be
  filtered by status, asset and who gave it.

*Done when:* an order given from ops-2 and stopped from ops-1 shows both, with names and times, on both nodes.

*As built:* `Task.history` (`TaskLogEntry`: kind, who, hybrid-clock time, status, why), written only by the node
that owns the order (`tasks.rs`, each change takes a `Stamp`): Created or Held by the operator
("<node>/<client>"), Delivered by the node, each status change the agent reports (progress reports with no
change add nothing), Cancel requested by whoever asked, a refused stop with the asset's reason, Replaced by
whoever gave the newer order, Not delivered by the node. What an agent sends in `history` is ignored, and the
list keeps the first entry and the latest 31. It replicates with the task, so every node reads the same list.
In the browser: a *By* column in the Tasks table (the giver's node, or a TAK user's name), a *By* row in the
asset's Order section, search on the Tasks tab (number, order, asset, status, reason, who: `ops-2 failed`), and
the asset's Activity now built from the histories, with real times on every operator's screen: how each order
ended, who asked it to stop, and who replaced it, named only for people's decisions.

*Verified:* node tests (128, with the history in `tasks.rs` and across two nodes in `mesh.rs`);
`npm run sim:audit` (new): a Hold given from ops-2 and stopped from ops-1 ends with the same history on both
operators, in clock order (given by ops-2, sent, wilco, executing by the asset, stop asked by ops-1, done);
`sim:delivery` and `sim:partition` still pass; in headless Chrome the Tasks table shows *By*, a search for
`ops-2` finds that order, and DELTA-4's Activity reads "Hold · Stop asked · ops-1".

### Step 3 — Teams (E23, T13)

- A team is an entity with members (BRAVO-2 and GOLF-7 as "Hawk", say), made, renamed and changed from the
  Assets list. It replicates like zones do.
- A team has its own row in the Assets list, its members under it, its health rolled up from theirs (worst
  first), and its own panel.
- On the map, selecting a team selects its members.

*Done when:* a team can be made from two assets, shows on both operators' screens, and reads its members'
problems in one place.

### Step 4 — Orders to a team (T12, T13)

- An order to a team becomes one parent task with a child task per member (`parent_task_id`). The parent's status
  rolls up from its children: running while any runs, done when all are, failed with the reason of the one that
  failed.
- The work is split, not copied: a zone search gives each member its own lanes, an orbit spaces members around
  the circle, a move-to keeps them apart at the destination. Members that can't take the order are left out and
  said so.
- The Tasks table shows the parent with its children folded under it. Stopping the parent stops them all.

*Done when:* "Hawk, search zone AO" splits AO between the two members, each flying its own lanes, and the parent
finishes when both have.

### Step 5 — Orders for later (T14)

- An order can be given a start time ("at 14:30", "in 10 min") and an end time. Until it starts, it waits on the
  node as *Scheduled*, then goes out as an ordinary order, through step 1's delivery.
- Scheduled orders show in the Tasks table in their own group, with the time to go, and can be changed or
  stopped before they start.

*Done when:* an order scheduled two minutes ahead waits, then goes out on time, also when given by an operator
whose node is cut off at the time it starts.

### Step 6 — Rules: the picture gives routine orders (T18)

- A rule is a trigger and a response: *a track enters zone X* (optionally only hostile, or only air) → *the
  nearest capable asset investigates it*. Rules are entities, made from a zone's panel, and replicate.
- A rule's order goes through the same path as an operator's, with the rule as its author in the audit trail. An
  Engage from a rule always waits for the operator's confirmation, as the asset panel already holds it.
- One rule fires once per track until it has left the zone; a rule can be switched off; each firing is logged
  where its zone and its order are.

*Done when:* with a rule on AO, a track crossing into it gets an asset sent to investigate without anyone
clicking, and the task says which rule sent it.

---

## Not in this item

- Lattice. We won't be connecting to it; the benchmark stays only as a list of what a C2 needs.
- Range rings, uncertainty ellipses and other map symbology (E17, E18, E30): a picture item, not tasking.
- Optimal allocation across many assets and tasks (an auction or solver). Step 4 splits one order across one
  team; choosing which team does what stays with the operator, or with a rule.
