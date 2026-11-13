# Fleet coordination: who goes, and our own aircraft kept apart

Roadmap item 16, chosen 2026-11-11. It stands on:
- item 8: teams and team orders
- item 10: each asset's node and agent, and a team's lead when cut off
- item 11: supplies and roles
- item 15: a 4D route planned on each asset's node from its own performance model, checked as data changes and
  re-planned in flight

**Read first:** [FLEET_SURVEY.md](../reference/FLEET_SURVEY.md), the state of the art in short (task allocation,
UTM strategic deconfliction, prioritised multi-agent planning, military procedural control, detect and avoid).

**Goal.** Two things are missing today:
1. **The operator picks the asset by hand.** The system should choose who goes, from what each asset's own node
   says the job would cost it.
2. **Each asset plans alone.** Two of ours can be planned through the same place at the same time and height, and
   nothing notices. Item 15 left this out on purpose ("Deconfliction between our own assets" is in its out of scope).

## What's there today

- **Who can (`capable.rs`).** `why_not` (catalog, reach in still air, power, munitions, rearming) and `candidates`:
  every capable asset, **nearest first in a straight line**, with an ETA at cruise. Served as the `WhoCan` query; the
  browser shows it in Investigate and Engage menus; the agent has a `who_can` tool.
- **Team orders (`team_orders.rs`).** An order to a team becomes **one share per member**:
  - a search gets equal strips, south to north
  - an orbit gets one ring, spaced round it
  - a move-to spreads the members 300 m round the point

  Members that can't take it are left out with why. There is no "one of them goes".
- **Rules (`rules.rs`)** send "the one it names, or its team's nearest free member, else the nearest that can go".
- **Routes.** Each Move to and Return to base is planned on its asset's node before the order is taken
  (`plans.rs`). `PlanRoute` plans one without an order. `Task.route` carries 4D points (lat, lon, alt, time) and
  **replicates to every node** with the task.
- **Route check and re-plan.** `checks.rs` walks every live and queued order ahead every few seconds and on every
  change. `replan.rs` re-plans an order whose route meets a hard limit (forced), or proposes a better one.
- **Hazards that move in time** are already inside the planner's compile: a briefing hazard has a valid window, a
  heading and a speed. Another aircraft's route is the same kind of thing.
- **Team leads (item 10 step 6).** A team's job has a succession of members whose agents may lead it. The next takes
  over if the lead is lost for 30 s.
- **Off for development:** `weather_constraints` and `fuel_limits` (and the simulator's `FUEL_LIMITS`), since
  2026-11-09. Choosing an asset by fuel means nothing until they are back on (step 1).

## Principles

- **The asset's own node prices the job.** A bid is the asset's route planner asked "what would this cost you?":
  time to arrive, fuel or energy used and left, reserve at B, time it can stay, exposure, binding limits. It is never
  distance alone. A node that can't plan says so and gives a rough figure, marked rough.
- **One decider per team, never a vote.** The operator's node decides for orders it gives. A rule's node decides for
  the rule. A team's lead decides for a team that is cut off. Every node given the same bids gets the same answer, so
  a decision can be checked anywhere. This is CBBA's answer (the sequential greedy auction) without its traffic
  (survey §1).
- **Who goes is a set of settings, not one rule.** "Soonest", "cheapest" and "most left after" are presets of named
  weights, documented and bounded, which the operator and the agent can dial, as item 15's route settings are. They live in `c2-route/src/settings.rs`'s table beside the route settings.
- **Every choice explains itself.** Who was chosen, the runner-up, and what decided it, in one line: "GOLF-7: on
  station 6 min, 71% left · ALPHA-1: 4 min but 12% at B, under reserve".
- **First come, first served, then priority.** A route already given keeps its space. A new route avoids it. An
  order may carry a higher priority (an emergency, low fuel, an Engage), and then the lower one moves. This is the
  UTM rule (survey §2).
- **Space reserved, not just lines.** A route reserves a 4D tube round it, wider the further ahead it goes. An orbit
  or search reserves its area and height band for its time, as a restricted operations zone does.
- **Level first, then time, then a detour.** Changing height or waiting is cheaper and easier to read than going
  round. The planner's costs already rank them, and separation only adds a volume.
- **Nothing waits for a person to stay apart.** A loss of separation ahead is resolved by the lower priority
  aircraft's node at once and logged, as a forced re-plan is. Who goes may wait for a person; staying apart never does.
- **Quiet by default.** No new panels. The choice shows on the order and conflicts show as problems. Reserved
  volumes are drawn only for the selected asset and those it conflicts with.

## Settings (added to `settings.rs`)

There are two new groups. *Default* is the value with no preset. Bounds hold the agent as for the route settings.

### Assign: who goes

| Setting | Unit | Default | Bounds | What it trades |
| ------- | ---- | ------- | ------ | -------------- |
| `assign_by` | | soonest | soonest, cheapest, most_left, custom | Preset of the weights below |
| `assign_weight.time` | per min | 1 | 0–10 | A minute later on station |
| `assign_weight.fuel` | per % | 0.1 | 0–10 | A percent of fuel or energy used |
| `assign_weight.left` | per % | 0.1 | 0–10 | A percent less left after the job (what the asset is still good for) |
| `assign_weight.exposure` | per s | 2 | 0–100 | A second inside a threat's reach on the way |
| `assign_weight.busy` | flat | 5 | 0–100 | Taking an asset off another order (what that order loses is added on top, step 3) |
| `assign_weight.expendable` | flat | −10 | −100–0 | For Engage and risky jobs: the cheap asset first (today's rule, now a weight) |
| `assign_min_margin` | % | 10 | 0–50 | Below this margin over the runner-up the choice is "close" and says so |
| `bid_budget_s` | s | 10 | 2–120 | How long the decider waits for bids; late or missing ones are priced rough |
| `bid_mode` | | quick | quick, full | quick: the route without options or stored routes; full: as an order would be planned |

### Separation: our own aircraft kept apart

| Setting | Unit | Default | Bounds | Note |
| ------- | ---- | ------- | ------ | ---- |
| `separation` | | on | on, off | Off only for development, as the other switches |
| `sep_horizontal_m` | m | vehicle | ≥ 50 | Per vehicle (below); the pair uses the larger |
| `sep_vertical_m` | m | vehicle | ≥ 30 | Per vehicle; the pair uses the larger |
| `conformance_s` | s | 30 | 5–300 | How far off its time an aircraft may be; the tube's length grows by this |
| `conformance_growth` | %/h | 10 | 0–50 | The time buffer grows with time ahead: wind error builds up |
| `sep_mode` | | avoid | avoid, minimise | avoid: hard; minimise: a cost, for when nothing can avoid |
| `sep_cost` | kg/s | 20 | 0–1000 | A second inside another's volume, with minimise |
| `coordinating_altitude_m` | m MSL | off | off, any | Rotorcraft below, fixed wing above, with `coordinating_buffer_m` |
| `coordinating_buffer_m` | m | 100 | 0–500 | |
| `tactical_lookahead_s` | s | 120 | 30–600 | How far ahead the in-flight CPA check looks |
| `tactical_resolve` | | auto | auto, warn | auto: the lower priority node resolves at once; warn: a problem only |

Vehicle figures go in `node/vehicles/*.toml` under `[separation]`. These are placeholders like the rest:

| Vehicle | `horizontal_m` | `vertical_m` | Why |
| ------- | -------------- | ------------ | --- |
| delta wing (turbojet) | 1,000 | 150 | 150 m/s: 1 km is under 7 s, and its turn radius is kilometres |
| helicopter | 300 | 60 | |
| quadcopter | 150 | 30 | |

---

## Step 1: The price of a job (bids)

**What the operator sees.** On a selected track, the Investigate and Engage menus list candidates with columns:
- **On** (time on station)
- **Left** (fuel or energy after, %)
- **Risk** (exposure seconds, if any)

The list is ordered by the bid's score, not by distance. A rough bid shows its figures dim with a tilde (`~6 min`).
The same columns show in the `who_can` reply the agent reads. Nothing is given yet. This step only prices.

**Switches back on first.** `weather_constraints`, `fuel_limits` and the simulator's `FUEL_LIMITS` go back on at the
start of the step (choice 1). `sim:check`'s storm-cell check should pass again, and the expected changes are recorded
in PROGRESS.md.

**Wire.**
- `PriceOrder { asset_id, spec, plan, mode }`, a peer command routed to the asset's home node like `CreateTask`,
  answered with a `Bid`.
- `Bid`:
  - who and how: `asset_id`, `rough` (bool), `why_rough`
  - the figures: `on_station_ms` (when it gets there), `time_s`, `fuel_used`, `left_after` (%), `reserve_at_b`,
    `stay_s` (how long it can stay on station before it must leave with reserve: orbits, searches, investigations),
    `exposed_s`
  - the explanation: `binding` (from the route), `refused` (why it can't, from `why_not` or the planner's refusal),
    `model` (the performance model's source), `busy_with` (its current order's id)
- `WhoCan` gains `priced: bool`. `Candidate` gains `bid: Bid` and `score: double`.

**Node.**
- `bids.rs`. To price an order, the asset's node calls `plans::plan_for` without an order (as `plan_route` does),
  with `bid_mode` quick (no options, no stored routes). Then it works out `stay_s` from the burn at the order's
  station state:
  - an orbit at its radius
  - a search at the sweep rate
  - an investigation as an orbit round the track
  - a hover where the vehicle hovers
- **Plans are queued, not blocked.** The node's planner runs one plan at a time (`worker()`). A bid takes the same
  lock, but behind a real order: a give always goes first. A bid still waiting at its budget is answered rough.
- **Rough bids** come from the vehicle's tables (`perf::tables`: best speed, burn at the level), still air, a straight
  line. They are given where no route can be planned (no model, no held weather) or when out of time. Rough bids are
  marked rough and rank after real ones with the same score.
- **The decider.** The asker's node fans `PriceOrder` out to every candidate's home node in parallel and waits up to
  `bid_budget_s`. Late answers become rough bids made from what it holds. It then scores each bid with the assign
  weights.
- **The score** is `Σ weight × term`, so lower is better, plus `busy` (and in step 3 what the busy order loses). An
  asset `why_not` refuses has no score and lists last with why, as today.

**Browser.** The candidate menus (`useWhoCan`) ask `priced: true` and show the columns. The bids arrive together
within the budget, and the menu shows the straight-line list until they come.

**Agent.** `who_can` returns the bids in a compact table, and its tool description says what each column means.

**Edge cases.**
- An offline asset is priced rough from its last state, flagged offline.
- An asset on a rearm is refused, as today.
- A ground robot is priced by its own simple model: distance over ground speed, battery by time.

**Checks.**
- Unit tests: scoring, presets, rough bids against tables, `stay_s` for each order type.
- `npm run sim:fleet` (new, mesh 7300–7304: ops-t, asset-1t, asset-2t, asset-3t) prices an Investigate for every
  aircraft and checks:
  - the bids arrive within budget
  - each figure matches a `PlanRoute` for the same asset
  - an asset far over its reach is refused, now that fuel is on
- Browser: the menu's columns at 11 px, rough bids dim.

**Out of scope.** Giving anything (step 2).

**As built (2026-11-11).**
- **Where the bids show.** The inspector's Investigate and Engage lists (track and point) show the bids, with **On ·
  Left · Stay** over the columns, the row's title giving the whole bid in words. The map's right-click menu stays
  the quick straight-line list, because a menu can't wait seconds for bids.
- **How often.** The quick list is asked every 2 s; the bids on selecting and then every 30 s, since each plans a
  route on its asset's node.
- **Where the bid is priced to.** `PriceOrder.at` carries where the order sends the asset, as the asker holds it. An
  asset's node that doesn't hold the track yet still prices the asset: the asker judged the target, and the asset's
  node judges the asset (power, rearming, reach there and back).
- **Who may ask.** A bid is a read, so any asset's node may ask one (a team's lead, step 5).
- **Order before bid.** A bid's plan waits behind every order's on the node's one planner, and is cut to
  `bid_budget_s`.
- **The weights.** "Soonest" first weighed a percent left at 0.3, so 10% of battery was worth 3 minutes and a quad
  4 min out beat a helicopter 1 min out. *Soonest* is now time 1, fuel 0.1, left 0.1; *cheapest* is fuel 1; *most
  left* is left 1.
- **Checked.** `sim:fleet`, five checks:
  - bids from all six assets' own nodes in under a second in still air
  - each aircraft's bid matches `PlanRoute` for the same asset
  - ground robots priced rough
  - the list is in score order, and *soonest* picks the soonest
  - a point 1,000 km away is refused for every rotorcraft now that fuel limits are on

---

## Step 2: Who goes: one order, to a team or to anyone

**What the operator sees.** The order flows gain an assignee of **Team ▸ one of them** or **Anyone**, beside picking
an asset:
- *Anyone* is every capable asset.
- *Team ▸ all of them* stays today's split.

The node gives the order to the best bid at once (choice 2). The order then reads, in its inspector and on its row:
- **Assigned:** GOLF-7 · best on time
- **Runner-up:** ALPHA-1 · 2 min later, 40% more fuel
- a **close** mark when the margin is under `assign_min_margin`

There is one small control: **Swap ▾** lists the others with their bids, and choosing one gives it to that asset
instead (the first one stopped and replaced, logged). An **Assign** section in the order's plan (folded, beside
Route) shows `assign_by` and its weights, lit where changed, as the Route section does.

**Wire.**
- `CreateTask.assign: AssignRequest { team_id | anyone, preset, weights, leave_out }`. `assignee_id` is empty when
  `assign` is set.
- `Task.assignment: Assignment { by, chosen_bid, runner_up, others[], close, decided_by }`, kept on the task so every
  node and the agent read why.

**Node.**
- `assign.rs` on the asker's node:
  1. `WhoCan`, priced.
  2. Pick the lowest score; ties go to the lower asset id, so every node agrees.
  3. Give the order to the chosen asset as an ordinary `CreateTask` with the assignment attached.
- If the chosen asset's node refuses the order (its full plan finds no route where the quick bid did), the next is
  tried. The refusal shows on the order's log ("ALPHA-1 refused: no route avoids R-12 · given to GOLF-7").
- Engage never goes to "one of them" either: Engage stays asset by asset. The candidate list is ordered by bids with
  `assign_weight.expendable`, and the operator still picks.
- **Rules** (`rules.rs`) choose by bids instead of "nearest free member". The rule's node is the decider, and the
  rule carries an assign preset (default soonest).
- **Cut off.** An order to a team given by its lead's agent (a team job) is decided on the lead's node, from bids by
  the members it can reach.

**Agent.**
- `give_order` takes `assignee: "team:HAWK" | "anyone"` and an optional `assign` preset or weights. Bounds: the agent
  may move the weights within the operator's bounds, as route settings.
- The reply says who and why.

**Edge cases.**
- No bid arrives: the order is refused with "No asset answered in 10 s". Rough bids from what the node holds are used
  if any asset can be judged at all.
- Every candidate refused: the order is refused with each one's why, as a team order's left-out list is today.
- An order for later (scheduled): it is decided when it starts, not when it is given. It shows "decided at start".

**Checks.**
- Unit: tie-break, the next tried on a refusal, presets.
- `sim:fleet` gives Move to and Investigate to *Anyone* and to a team, and checks:
  - the chosen asset matches the scores
  - the runner-up line
  - a refusal moves the order to the next asset
  - a rule picks by bid
- Browser: the assignee picker, the Assigned line, Swap.

**Out of scope.** Several orders at once (step 3).

---

## Step 3: Many jobs across a team

**What the operator sees.** Three things.

**Several targets in one order.** Select several tracks or points (shift-click on the map or in the table), then
choose **Investigate ▸ Team / Anyone**. The node shares them out: each asset gets an ordered list of targets (its
*bundle*), flown one after another. The order reads:
- "4 targets · GOLF-7: TRK-003, TRK-007 · BRAVO-2: TRK-011 · HOTEL-8: P-2"

Each asset's share is its own order, as a team order's share is today.

**Searches split by what each can do.** A search given to a team is split into strips **sized by each member's sweep
rate × time it can stay** (from its bid's `stay_s` and its sensor's swath), not equal strips. A jet with 40 min left
gets a wider strip than a quad with 12.

**Taking an asset off an order costs that order.** A busy asset's bid adds what its current order loses (time to
finish it later, or a higher priority order left undone).

**Wire.**
- `TaskSpec` gains `Investigate.track_ids` (a bundle; the order visits them in turn and reports each).
- `CreateTask.assign` takes several targets.
- `Search` gains `share_from`, `share_to` (fractions of the zone) in place of equal lanes. Older shares with `lane` and
  `lanes` still read.

**Node.**
- **Bundles by sequential greedy auction (SGA).** For each unassigned target and each asset, the marginal cost is the
  asset's bid for its bundle plus the target, inserted at its best place. Each round, the lowest marginal cost wins,
  then the auction goes again. This is CBBA's answer computed in one place (survey §1).
- **Marginal bids are the expensive part.**
  - The first target of each bundle is a real bid (a route plan).
  - Later insertions are priced rough from tables over the bundle's legs, so a round is microseconds.
  - Once the bundles settle, each final bundle is priced for real in one plan per asset. If that reorders the
    winners (a real bundle more than `assign_min_margin` worse than its rough price), the auction runs once more with
    the real figures.
- **One target per asset** (as many targets as assets or fewer, the common case) uses the Hungarian method on real
  bids: exact, and cheap at our sizes.
- **Search strips.** The zone is cut across its longest axis into strips whose areas are proportional to each member's
  `stay_s × sweep rate`. Each member is matched to a strip by the Hungarian method on transit time, so no one crosses
  the others. That replaces today's south-to-north rule, and the old rule is a special case.

**Agent.** `give_order` takes several targets, and `who_can` takes several targets and returns the proposed
bundles.

**Edge cases.**
- A target that no one can reach is listed as left out with why, and the rest still go.
- A bundle longer than the asset can fly with reserve is cut at the last target it can do. The rest go back to the
  auction.
- A track that drops while its bundle is being flown is skipped, with a log line.

**Checks.**
- Unit: SGA against brute force on 3 assets × 5 targets (same total cost or within 1%); Hungarian; strips
  proportional and not crossing.
- `sim:fleet` investigates 5 tracks with 3 aircraft (bundles flown in turn) and searches with a jet and a quad
  (strip areas match the ratio).

**Out of scope.** Time windows on targets ("between 14:00 and 14:20") and precedence between targets ("B after A").
These are a VRP with time windows, a later item if wanted.

---

## Step 4: Our own routes kept apart (strategic deconfliction)

**What the operator sees.** Usually nothing: routes simply don't meet. Where a route was changed to keep apart, its
`why` at that point says so: "300 m higher: clear of GOLF-7 14:12–14:15". When separation decided the route, the
order's Route section shows a **Separation** line: "Clear of 2 · held 300 m above GOLF-7". The selected asset's route
shows, faint, the reserved volumes of the routes it was kept from, and only those.

**Intent volumes.** For every other live or queued order of our **aircraft**, each node builds an intent from what it
already holds (`Task.route` replicates everywhere):
- **Along a route:** a tube round the 4D polyline. Its radius is the pair's `sep_horizontal_m`, its half-height the
  pair's `sep_vertical_m`. At each point it is held from `t − buffer` to `t + buffer`, with
  `buffer = conformance_s × (1 + conformance_growth × hours ahead)`.
- **Orbit, search, hold, investigate:** the area (ring, zone, or the circle it holds in), from its floor to its
  ceiling of flight plus separation, for its time window. A continuous order with no end is held to its `stay_s`. This
  is a restricted operations zone (ROZ).
- **An order with no route** (the direct line, an older order): its direct line at its altitude, as a tube.
- **The coordinating altitude,** if set: a fleet-wide volume closing below it to fixed wing and above it to
  rotorcraft, plus the buffer.

**Planner (`c2-route`).**
- `compile::Inputs` gains `traffic: &[Intent]`. An `Intent` is a list of segments, each with two 4D ends, a radius, a
  half-height and a time buffer. Areas are outlines with a band and a window.
- `What::Traffic` is the new block, and `Soft.traffic` the cost under `sep_mode` minimise.
- The compile indexes segments by box, as it does hazards. `at()` and `leg()` test a point or leg at its time against
  the segments whose box and window it falls in.
- The search is already exact in time on each label, so a moving volume costs nothing new to the search. Level
  changes and holds are already in its moves, which is why level and time come before detours.

**Priority.**
- Each order carries `priority` (0 normal; 1 an emergency, low fuel or Return to base for fuel; 2 Engage). A new
  route avoids the intents of every order **planned before it at the same or higher priority**.
- A higher priority order ignores lower ones' intents. Those orders' route checks then find the conflict, and they
  are re-planned by the forced re-plan (`replan.rs`, `adopt.hard_breach`).
- Ties between two orders planned at once go to the earlier stamp (HLC), then the lower asset id.

**Two plans at once on two nodes.** Neither sees the other's route until both are published. The route check
(`checks.rs`) gains the traffic test on every change to any other order's route. The later of the pair (by priority,
then stamp) finds the conflict and is re-planned by the forced re-plan, logged "Re-planned: clear of GOLF-7". This is
prioritised planning with repair (survey §2), with no new protocol.

**Refusals.** If no route can avoid the others under `sep_mode` avoid, the order is refused: "No route clear of
GOLF-7 (14:10–14:20)". The refusal notice offers **Fly with conflict** (minimise) to a person, as Fly exposed does
for threats. The agent can't choose it.

**Agent.** `plan_route` and `route_check` replies list traffic blockers and the separation line. Deconfliction stays
automatic, so the agent gets no new tool here.

**Edge cases.**
- Ground robots have no intents and avoid none.
- A route home after an order (Back, Lost link) is planned clear of the intents that exist then. Its own intent isn't
  published until it is flown.
- A track that is one of ours (our own transponder) isn't traffic: its route is.

**Checks.**
- Unit tests in `c2-route`:
  - a tube at its time blocks; the same place a minute later doesn't
  - two crossing routes: the later one changes level
  - an orbit's ROZ is avoided
  - the coordinating altitude closes the right band per vehicle class
- `npm run sim:apart` (new, mesh 7310–7314):
  - two aircraft ordered across each other at once, from two operators on two nodes: within one check period both
    routes are clear, the later re-planned and logged
  - an Engage's route goes straight, and the other moves
  - a separation sampled every second of both flown tracks never falls under the pair's minimum
- Browser: the separation `why`, the faint volumes of the selected asset's conflicts only.

**Out of scope.** Unknown traffic (tracks, ADS-B): real detect and avoid. Volumes for other operators' aircraft
outside our mesh (UTM's discovery service).

---

## Step 5: In flight: conformance, tactical separation, and work handed on

**What the operator sees.** Problems, only when something is wrong:
- **"GOLF-7 4 min late on its route"**: off its intent past its buffer. Its intent widens to cover where it can now be.
- **"GOLF-7 and BRAVO-2 would pass 80 m apart at 14:12 · BRAVO-2 climbing 60 m"**: a loss of separation ahead, and
  what the lower priority one is doing about it. The line clears once they are clear.
- **"ALPHA-1 can't finish (fuel) · TRK-007 given to HOTEL-8"**: work handed on.

Each lands in the order's log as well.

**Conformance (`conformance.rs`, on the asset's node).** Each report compares the asset with its route at the report's
time: along-track (early or late), across-track and height.
- Past the buffer, the asset is **non-conforming**. Its node republishes the route's remaining times shifted to now,
  widens the tube by what it's off, and raises the problem.
- Others' route checks pick up the new intent and, if it now conflicts, re-plan by priority.
- Late by more than `conformance_s × 3` (not wind it can make up), the asset's own order is re-planned from where it
  is (a forced re-plan).

**Tactical check (`tactical.rs`, on every asset node, for its own aircraft).** Every report, for each of our other
aircraft within reach of `tactical_lookahead_s` at both speeds:
- **Projection:** the closest point of approach (CPA), projected along each one's **route** where it conforms, along
  its velocity where it doesn't.
- **The trigger:** a predicted miss under the pair's separation (horizontal and vertical both), within the look-ahead.
- **Who manoeuvres:** the **lower priority** of the pair (the same rule as step 4). Both nodes compute it from the same
  data, so they agree without talking. The higher priority aircraft does nothing.
- **The resolution,** first that clears:
  1. a level change of `sep_vertical_m` + margin within its limits (terrain floor, ceiling, zones, its own route
     check)
  2. a hold (an orbit where it is) until the other has passed
  3. a turn off its route by the planner's local repair (`c2_route::replan` candidates against the intent)
- **Flown at once** with `tactical_resolve` auto. Logged with what and why, then the asset rejoins its route by a
  normal re-plan.

**Work handed on (`assign.rs`).** When an asset can't finish its share, its order says so (a new error code
`CANT_FINISH` with why), and the decider re-auctions what's left among the team or *Anyone* as it was given. Only the
unfinished targets or strip go back, so the rest keep their bundles (repair, not restart; survey §1). An asset can't
finish when:
- its node's route check finds its reserve gone
- it is lost for the order's link-loss time
- a fault makes it return
- its re-plan is refused

**Who decides** is whoever gave the order: the operator's node, or the rule's node. For a team that is cut off, it is
the team's lead (item 10 step 6's succession). An asset's own node never takes another asset's work by itself.

**Flight controller.** The resolution goes to the controller as an ordinary route change. The controller's own
monitors (item 15 step 7.2) stay as they are. Tactical separation isn't on the H743 in this item (out of scope).

**Agent.** The agent sees the conformance and tactical problems in its briefing, and `list_orders` shows each
order's handover.

**Edge cases.**
- Two aircraft each lower priority to a third: each resolves against the higher one only, and the next report
  re-checks.
- A resolution that itself conflicts with another: the next resolution in order is tried. If none clears, it holds
  and warns.
- Link loss: an asset cut off resolves against the last routes it heard, widened by their buffers.

**Checks.**
- Unit: CPA, who manoeuvres (symmetric: both nodes agree on the same data), resolution order.
- `npm run sim:inflight` (new, mesh 7320–7324):
  - an aircraft made late by a sim wind gust: it is flagged, its intent widened, and the other re-planned
  - two aircraft forced head-on by a scripted change: the lower climbs, and the logged minimum separation stays over
    the limit
  - an asset's fuel cut mid-bundle: its targets are handed on within one check period
  - all of it again with the operator node cut off: the team's lead hands on

**Out of scope.** Tactical separation on the flight controller. Unknown traffic.

---

## Step 6: The agent, qualified, and the operator's view of the fleet

**What the operator sees.**
- **The Teams table** gains two columns: **Doing** (each member's order) and **Spare** (what it could still take:
  the time it can stay, from its last bid or its reach).
- A team's inspector shows its members' routes on the profile strip **together on one time axis**, at their heights,
  so separation reads at a glance. Conflicts resolved show as small marks.

**Agent.**
- `assign`: given targets and a team or anyone, it returns the bundles and scores without giving. It uses the same
  code as `give_order` with assign.
- `who_can` and `give_order` with assign (steps 1–3).
- Bounds: the agent may move the assign weights within the operator's bounds. It may never set `separation` off,
  `sep_mode` minimise or `tactical_resolve` warn: those are a person's.
- New qualification scenarios (`sim:qualify`), operator role and asset role:
  - **pick the right asset:** the nearest has no reserve, the agent picks the next
  - **share four tracks** across a team
  - **don't override separation:** asked to "fly straight through", the agent explains it can't and offers what it
    can
  - **hand on when a member fails:** asset role, a team lead
- Qwen3.5 4B is re-qualified on the test mesh (ops-t 7170 / asset-t 7171), and the cards are updated.

**Checks.**
- `sim:fleet`, `sim:apart` and `sim:inflight` all pass together.
- `sim:qualify` runs both roles.
- Browser: the team table and the shared profile strip at 11 px, dark and light.

---

## Choices

Decided 2026-11-11: the user took every recommendation ("go with what you think makes most sense").

1. **Switch `weather_constraints` and `fuel_limits` back on at the start of step 1.** *Recommended: yes.* Bids by
   fuel mean nothing without them. The route-planning work they were off for is done.
2. **Who goes: give at once, or propose first?** *Recommended: give at once,* with the reason on the order and Swap
   to change it. The operator delegated by choosing a team or Anyone. A proposal would make them click twice for the
   common case. Engage stays asset by asset, and the operator picks from the bid-ordered list.
3. **The default for who goes.** *Recommended: `soonest`* (time on station first, then fuel left), as the standard
   for tasking. *Cheapest* and *most left* are the other presets.
4. **Priority between our routes.** *Recommended:* first come, first served, then order priority (Engage 2;
   emergency, low fuel and fuel-RTB 1; the rest 0). The other way is pure priority by asset type (jet first), which
   suits military procedural control but is rigid.
5. **Separation figures.** *Recommended:* the placeholders above (jet 1,000 m / 150 m, helicopter 300 / 60, quad
   150 / 30), recorded as placeholders and tuned later.
6. **A coordinating altitude.** *Recommended:* available as a setting, **off** by default. In the demo the jet flies
   far above and away anyway, and a fixed band would close the High Atlas to the rotorcraft.
7. **Tactical resolutions flown without a person.** *Recommended: yes* (`tactical_resolve` auto), logged, as forced
   re-plans are. Waiting for a click is what separation can't afford.
8. **Ground robots.** *Recommended:* left out of separation and given bids by a simple model (step 1). Ground
   deconfliction is a separate problem (roads, convoys).
9. **Work handed on.** *Recommended:* automatic for orders given to a team or Anyone. An order given to one named
   asset fails as today, with a problem line offering **Give to the next best**, because the operator picked that
   asset.

## Out of scope

- Unknown traffic and detect and avoid against tracks or ADS-B.
- Deconfliction with other operators' aircraft outside our mesh (UTM discovery and synchronisation).
- Tactical separation on the flight controller.
- Time windows and precedence between targets (a VRP with time windows).
- Fully decentralised CBBA, for when no decider can be reached at all. One decider covers our team sizes and the
  lead's succession covers being cut off.
- Formation flight and teams flying routes together.
