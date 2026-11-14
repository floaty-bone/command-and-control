# Missions: tasking for real operations

Roadmap item 8. Benchmark rows T12–T18 and E23 ([LATTICE_BENCHMARK.md](../../reference/LATTICE_BENCHMARK.md)).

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

### Step 3 — Teams (E23, T13) ✅

- A team is an entity with members (BRAVO-2 and GOLF-7 as "Hawk", say), made, renamed and changed from the
  Assets list. It replicates like zones do.
- A team has its own row in the Assets list, its members under it, its health rolled up from theirs (worst
  first), and its own panel.
- On the map, selecting a team selects its members.

*Done when:* a team can be made from two assets, shows on both operators' screens, and reads its members'
problems in one place.

*As built:* a `TeamDoc` (`zone.proto`) replicated like a zone: any operator's to edit, merged rather than
replaced (`teams.rs`). The name keeps its newest value; each member is in or out by its own stamp, so two
operators adding different assets while cut off both keep theirs, and a later removal beats an earlier add.
Disbanding is a delete stamp, as a zone's. It travels as `PeerBody::Team` / `RECORD_KIND_TEAM` (taken only from
operators, exchanged by anti-entropy whenever stamps differ), is kept in a `teams` table, and clients see it as a
`TEMPLATE_TEAM` entity with a `Team` component (its member ids); only operators may publish one. In the browser
(`data/teams.ts`, `TeamDetail.tsx`): the Assets list puts each team first as a row of its own, its members folded
under it (`DataTable`'s new `childrenOf`), with its health rolled up: Offline only when no member is heard, a
member out of contact otherwise counting as Failed, and the Health column saying what is wrong with how many
("1 offline · 1 warning"). A team is made with the + in the Assets header (with the selected asset in it) or
from an asset's menu (*Team* ▸ a team, or *New Team…*); an asset is in one team at a time. Its panel lists every
member's problems with whose they are, then its name, then its members with what each is doing (one click to
the asset, × to take it out) and an *Add* list. Selecting a team lights its members on the map and frames them.
Searching a team's name lists the team.

*Verified:* node tests (133: merge in `teams.rs`, two operators across a cut in `mesh.rs`, a restart in
`persistence.rs`); in headless Chrome against a test mesh of its own (asset-1, ops-1, ops-2 on other ports, the
demo's untouched): HAWK made on ops-1 from BRAVO-2, named in place, GOLF-7 added from the panel, shown with both
members on ops-2; ECHO-5 added from its menu, and the team reads "1 warning" with ECHO-5's battery and sensor in
its panel; a search for `hawk` lists the team; disbanding it on ops-2 takes it off ops-1.

### Step 4 — Orders to a team (T12, T13) ✅

- An order to a team becomes one parent task with a child task per member (`parent_task_id`). The parent's status
  rolls up from its children: running while any runs, done when all are, failed with the reason of the one that
  failed.
- The work is split, not copied: a zone search gives each member its own lanes, an orbit spaces members around
  the circle, a move-to keeps them apart at the destination. Members that can't take the order are left out and
  said so.
- The Tasks table shows the parent with its children folded under it. Stopping the parent stops them all.

*Done when:* "Hawk, search zone AO" splits AO between the two members, each flying its own lanes, and the parent
finishes when both have.

*As built:* a team's order is its shares: one ordinary order per member, each carrying the team order's id
(`Task.parent_task_id`, set from `CreateTask`) and the team (`team_id`). The node keeps both whatever the agent
reports, and an order held for an unreachable node keeps them when resent. There is no record for the team order
itself: every node holds the shares, so every operator reads the same team order from them (`data/teamOrders.ts`,
`teamOrders`, `rollUp`). It runs while any share runs, is complete when all are, and fails with the reason of the
share that failed, said with whose it was. The browser splits the work (`splitOrder`). A search gives each member
an equal north–south strip of the zone (`Search.lane` of `lanes`, the southernmost member the southern strip),
which the simulator's `searchRoute` sweeps. An orbit puts everyone on one ring wide enough for all, each a
fraction of a lap apart (`Orbit.phase_deg`), flown at a pace the slowest can keep (`lap_s`); the simulator speeds
each member up when it is behind its place and slows it when ahead. A move-to spreads them 300 m round the point.
Members that can't take the order (not in their catalog, can't reach the track, too low on power) are left out,
and the operator is told which and why. Engage is not offered to a team: it is confirmed asset by asset. In the
browser, a team's panel has the same order matrix as an asset's (what any member can do), then its order: status,
who gave it, progress, and each member's share ("Strip 1 of 2 · Executing"), with Stop stopping every share. Its
right-click menu has the orders and Stop too. The Tasks table lists a team's order as one row, its shares folded
under it.

*Verified:* node tests (134, with a share keeping its team order whatever the agent reports); `npm run sim:team`
(new) against a test mesh: a team of BRAVO-2 and GOLF-7 searches AO in two strips (31.0350–31.0525° and
31.0525–31.0700°), each member inside its own strip in all 114 looks, and the team order completes when both shares
have; then orbits AO's centre at 204 s a lap, the two drawing from 126° to 180° apart within one lap. In headless
Chrome: HAWK (BRAVO-2, GOLF-7, DELTA-4) told to search AO leaves DELTA-4 out ("Can't search"), the panel shows
"Strip 1 of 2 · Executing" and "Strip 2 of 2", and the Tasks table shows the team's row over its two shares.

### Step 5 — Orders for later (T14) ✅ (redone 2026-11-01: see [REWORK_PLAN.md](./REWORK_PLAN.md) section 2)

*The first build, below, offered only offsets up to an hour and moved an order by stopping it and giving it
again. It was redone with exact times, in-place moves and a time field; this section is kept as it was built.*

- An order can be given a start time ("at 14:30", "in 10 min") and an end time. Until it starts, it waits on the
  node as *Scheduled*, then goes out as an ordinary order, through step 1's delivery.
- Scheduled orders show in the Tasks table in their own group, with the time to go, and can be changed or
  stopped before they start.

*Done when:* an order scheduled two minutes ahead waits, then goes out on time, also when given by an operator
whose node is cut off at the time it starts.

*As built:* an order for later carries its start (`CreateTask.start_time`, kept as `Task.start_time`) and, if
given one, its end (`complete_before`). It goes to the asset's node at once, which keeps it as `SCHEDULED`: it
replaces nothing and the asset isn't given it. The node's sweep (every 2 s) starts it when due. It replaces the
asset's live order and goes out as a new one, at once if the asset is heard, otherwise waiting for it as in step 1
(its delivery deadline counts from the start). The history says "Its start time". So it goes out on time whatever
became of the operator's node. An order held by an operator's node for an asset node out of reach keeps its times
and is scheduled when it gets there. Past its end time an order still running is ended by the node: a continuous
one (hold, orbit, investigate, engage) as done, any other as failed, "Not done by its end time". Stopping it
before it starts cancels it on the spot ("Cancelled before it started"). In the browser, a small clock tool in the
Orders header of an asset's and a team's panel sets when the next order goes (now, or in 1 min to 1 h) and for how
long (until done, or 5 min to 1 h). It is lit in the accent while set, the map's prompt says it ("… · In 5 min"),
and the next order takes it, team orders too, and sets it back to Now. The Tasks table has a Scheduled group above
Active, soonest first, with a countdown and Stop; its right-click menu has Start Now, Delay 5 min and Stop. A
change is the order stopped and given again for the new time, as the same share of the same team order.

*Verified:* node tests (138: scheduling, starting, stopping and the end time in `tasks.rs`; in `mesh.rs`, an order
for later given from ops-1, then ops-1 cut off, started on asset-1 at its time, delivered). In headless Chrome
against a test mesh: ALPHA-1 told to return to base in 1 min sits under Scheduled and the tool goes back to Now;
Delay 5 min and Start Now each stop it ("Cancelled before it started") and give it again, the second at once; one
left alone counted down from 2:43 and started on its own when due, and the simulator flew it to Complete.

### Step 6 — Rules: the picture gives routine orders (T18) ✅

- A rule is a trigger and a response: *a track enters zone X* (optionally only hostile, or only air) → *the
  nearest capable asset investigates it*. Rules are entities, made from a zone's panel, and replicate.
- A rule's order goes through the same path as an operator's, with the rule as its author in the audit trail. An
  Engage from a rule always waits for the operator's confirmation, as the asset panel already holds it.
- One rule fires once per track until it has left the zone; a rule can be switched off; each firing is logged
  where its zone and its order are.

*Done when:* with a rule on AO, a track crossing into it gets an asset sent to investigate without anyone
clicking, and the task says which rule sent it.

*As built:* a rule (`Rule` on a `TEMPLATE_RULE` entity; `RuleDoc` between nodes, `rules.rs`) is collaborative
like a zone. What it does (zone, hostile only, air only) and whether it is on are separate fields, so one operator
switching it off never undoes another's edit. It is kept in a `rules` table and travels as `RECORD_KIND_RULE`.
Its only response is Investigate: an Engage is never a rule's to give, rather than one held for confirmation as
the plan had it. **It runs on the node that owns the track** (in the demo, asset-1, where the simulator publishes
tracks), so a crossing sends one asset, not one per operator. Each time a local workload publishes a track, the
node checks it against every rule on: inside the rule's zone (polygon or circle), past its filters, and not
already fired for since it entered. It then sends the nearest of its own assets that has Investigate in its
catalog, is in contact, can reach it (only aircraft for a track in the air) and isn't already on a track. The
order goes through the same task store as an operator's, its author "<node>/rule:<id>", which the Tasks table
and the asset's activity read as *Rule*. A track leaving the zone, or dropped, re-arms the rule for it. A rule
just made or switched on counts the tracks already inside as fired for, so it reacts to what comes in, not
everything already there. In the browser, a zone's panel has a Rules section: *Add* makes one; each rule is a
line with a square light as its on/off switch, what it watches for, *Hostile* and *Air* switches, and delete on
hover. Under the rules are the zone's recent firings ("TRK-003 → GOLF-7 · 25 s ago"), each one click from the
asset. Deleting a zone deletes its rules. The fired-for list is in memory: after a restart, a track already
inside could set its rule off once more.

*Verified:* node tests (145: merge, firing once a visit and again after leaving, polygon containment in
`rules.rs`; nearest capable asset, ground and air reach, switched off, filters, workloads refused, tracks already
inside left alone in `tests/rules.rs`; a rule made on ops-1 reaching asset-1 in `mesh.rs`). `npm run sim:rule`
(new) against a test mesh: a 500 m watch zone ahead of the hostile UAV with an air-only rule. When TRK-003 flew
in, ALPHA-1 was sent to investigate it, "given by asset-1/rule:…", once for the visit (a second run sent
GOLF-7). In headless Chrome: a rule added to ROAD on ops-1, switched off and on, shows on ops-2. The rule
check's zone on ops-2 lists "TRK-003 → GOLF-7 · 25 s ago", and the order reads By *Rule* in its Tasks table.

---

## Not in this item

- Lattice. We won't be connecting to it; the benchmark stays only as a list of what a C2 needs.
- Range rings, uncertainty ellipses and other map symbology (E17, E18, E30): a picture item, not tasking.
- Optimal allocation across many assets and tasks (an auction or solver). Step 4 splits one order across one
  team; choosing which team does what stays with the operator, or with a rule.
