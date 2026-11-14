# Data held in the mesh: loaded before it is needed, moved without starving the link

*Outlined 2026-11-13. Planned in full 2026-11-14, after the data strategy ([DATA_STRATEGY.md](DATA_STRATEGY.md)) and
its two safety fixes (missing tiles read as sea; sources taken unsigned). Roadmap item 18.* The steps were reordered
by risk with the user (2026-11-14): first what keeps a drone flying when its links are jammed (data held before the
order, loaded over a cable, moved in pieces, links used by class), then copies and holders, then no centre (a cut
group keeps going; added with the user the same day), the builds per role last.

## The rule

The internet can be cut from **every** node, and datalinks are often jammed. Our assets decide alone (the user,
2026-11-14), so each must hold everything it decides with for its area **before** it needs it. Nothing that keeps a
drone safe depends on what arrives in flight. Big, slow data is loaded over a wire; small, fast data goes over
whatever link is up; the drone's own sensors win in the moment (DATA_STRATEGY.md §1).

## What's there today

- **Held for reach (item 14, `onboard.rs`).** Every 20 s each node works out the discs round its assets (where each
  is, its home, its live order's target, as far as it can reach plus a margin) and pins every object of every
  `onboard` source over them, nearest first, with no cap on size (the user, 2026-11-14: the area is the bound; each asset's storage sizes it later). Its `HeldData` (per source: held,
  wanted, bytes, run) goes on its node entity, so every node sees what every other holds.
- **Readiness shown, not enforced (item 19 step 5).** The inspector's *On board* section lists what an asset's node
  holds by tier. A versioned source not fully held over the reach raises a Caution problem on the asset,
  `Data  Terrain heights 82% of reach held` (`problems::reach_short`). Nothing stops an order.
- **Signed, checked data (item 19, and 2026-11-14).** Terrain arrives as signed editions; every source only from a
  node with the right for it; objects named by their hash, checked on arrival and while held (`scrub.rs`).
- **Objects fetched whole in 5 s (`Mesh::fetch_object`).** One query to every peer, the first good reply taken,
  `COMMAND_TIMEOUT` 5 s. A 4 MB terrain square never arrives over a real radio link (ISSUES.md).
- **One link, four priorities (`impair.rs`).** The outbox drains Command, Alert, Durable, Ephemeral (latest position
  only) under a byte-rate cap. The test harness sets loss, latency, rate and cut per node or per link
  (`LinkImpairment`, `NodeLink`, the link popover). There is no notion of what kind of link it is.
- **One program made different by flags** (`--sources`, `--terrain-store`, `--history`, gateways, the agent).
- **Data on a file** (`c2-node data export/import`), checked byte for byte like the mesh.

## Principles

- **The order is the gate, not the launch.** There is no "on the ground" state in the system, and a re-task in
  flight needs the same check as a first launch. So an order is checked against the data its route needs: held,
  checked, in force. Launch is the first order.
- **Bulk travels by wire.** Terrain, imagery, model runs go over a cable link (cable, LAN, Wi-Fi at the ground
  station). Over a radio only what is small and urgent goes. A node always knows which kind each of its links is.
- **Nothing starves a command.** Big transfers go in pieces, at the lowest priority, resumable, each piece timed by
  the link it crosses.
- **Ask the nearest holder.** Nodes say what they hold and what they are (disk, power, internet, links); a node asks
  holders over its best link first.
- **Critical data in two places at least**, on different nodes.
- **No centre** (the user, 2026-11-14; DATA_STRATEGY.md §1.9, §4.10). A group of assets and operator nodes cut off
  from every store and gateway keeps operating normally. Store, fetcher and signer are roles a node takes up, never
  places the rest depend on; every step here is checked against a cut group as well as the whole mesh.
- **Same language, different software.** One core every node shares; a build per role, the drone's smallest.

## Settings

New, beside the existing link settings; defaults shown, each the user's to change (choices below).

| Setting | Default | What |
| ------- | ------- | ---- |
| `order_gate` | `warn` | An order whose asset doesn't hold its critical data over the route: `warn` (the operator confirms, the user's choice), or `refuse` |
| `piece_kb` | 64 | Size of one piece of a large object |
| `piece_over_kb` | 256 | Objects larger than this travel in pieces |
| Link class budgets | cable: none · radio: 2 KB/s for data · satcom: 200 B/s · cellular: 20 KB/s | Bytes per second a class may spend on data (not commands), per link |
| `copies` | 2 | Whole copies of each critical edition the mesh keeps |
| Fetch rank | stores and gateways 0 · operator nodes 1 · `--no-standby` never | Who holds a source's lease: the lowest rank heard, then the lowest id (step 6) |

---

## Step 1: Ready for the order

**What the operator sees.**
- An order whose asset doesn't hold its critical data along the route **asks the operator to confirm**, with why:
  `BRAVO-2 not ready: Terrain heights 1,204 of 1,468 squares along the route (82%) · Give anyway`. Confirmed, it is
  given and carries the shortfall as a route finding until the data arrives. With `order_gate = refuse` it is refused
  instead, the way an order no route can be found for is.
- The **Assets table gains a Data column**: `✓` when everything the asset's area needs is held and checked, the
  percentage held when short, `!` when something held failed its check or is out of date. 11 px, dim when ✓.
- The inspector's **On board** section gains a first line for the live order: `For this order: Terrain ✓ ·
  Obstacles — · GFS 12Z 2 h ✓`. A source the asset doesn't need shows `—`.
- A live order whose data falls short later (an edition recalled, a square failing its check) gets a route-check
  finding, `Data: terrain along leg 3 no longer held`, and the re-plan treats that ground as unknown.

**What "ready" means.** For each `onboard` source the asset's role holds:
- **Static, cycled, updated (versioned):** every part the route needs is held whole on the asset's node, checked (on
  arrival or by the scrub) and named by the edition in force. "The route needs" is the squares within the terrain
  clearance radius of the route, plus the reach discs round its end, its divert and its home (today's discs).
- **Perishable:** the run or observation held is within its tier's limit. Out of date never refuses (it widens
  margins later): it shows, and warns.
- **Event:** nothing to check; items in force are held.
- **Unknown ground** (a withheld tile, `NaN`) counts as held. *Corrected 2026-11-14:* the planner does **not**
  refuse to route over it: it plans through ground it doesn't hold with no floor, and the route check only cautions
  "Terrain not held" (ISSUES.md). The gate doesn't catch it either.

**Wire.**
- `Readiness { ready: bool, lines: [ReadyLine { source_id, name, held, wanted, state }] }`, where `state` is one of
  `ok`, `short`, `old`, `bad`. On `Task` (with the route check) and, for the asset's whole area, on the asset's
  entity beside its problems.
- `CreateTask` refusal text as above.

**Node.**
- `readiness.rs`: given an asset's node state, its sources and a route (or none, for the area), returns `Readiness`.
  It reads what `onboard.rs` already tracks (pinned, held, checked); no new bookkeeping.
- `plans.rs`: after a route is planned on the asset's node, readiness is checked before the order is taken. Short,
  the order comes back *needs confirming* with the readiness lines; `CreateTask` gains `confirm_not_ready` to give it
  anyway.
- `checks.rs`: the walk ahead re-checks readiness for live and queued orders, and raises the finding.
- `problems::reach_short` stays for the asset's area as a whole; the Data column reads the asset's `Readiness`.

**Agent.** Its `give_order` result says the asset isn't ready and why; the agent asks the operator, as for any
order beyond its authority, and never confirms one itself. `who_can` marks an asset not ready.

**Edge cases.**
- An order with no operator to confirm it (a rule, a team's lead while cut off, the agent acting alone) is not given
  while its asset isn't ready: it waits, said, and goes once the data is held.
- An asset whose node is offline is judged from its last `HeldData`, marked stale.
- A group cut off from every store: nothing changes. Readiness reads only what the asset's own node holds, never
  whether a store or gateway is up, so a cut group's orders are judged exactly as before.
- A team order checks each member; members not ready are left out with why, as members that can't go are today.

**Checks.**
- Unit tests: readiness over a route with squares missing, a part failing its check, an edition not yet in force, an
  old forecast.
- `npm run sim:ready` (new, test mesh 7340–7342: ops, asset, store): an order to a place whose squares the asset
  doesn't hold comes back needing confirmation with the count; confirmed, it is given with the finding; once loaded
  the finding clears and a new order is taken at once; a square corrupted on disk turns the Data column
  `!` and raises the route finding.
- Browser: the Data column and the On board line at 11 px.

**Out of scope.** How the data gets there (steps 2–4).

**As built (2026-11-14).** ✅
- **Gated on criticality, not tier.** A source's file says `critical = true` (terrain only today); readiness reads
  only those. OurAirports is versioned but not critical (no asset uses airports), obstacles will be "updated" but
  critical (DATA_STRATEGY.md principle 3). `Source.critical` and `HeldSource.critical` carry it.
- **What the route needs:** the squares within `CORRIDOR_M` (10 km) of the route and round its end, not the reach
  discs round its end, divert and home: those are the asset's area, which the Data column reads. Every square is
  counted, none cut short (the user's no-cap rule, 2026-11-14).
- **Confirming.** A refusal starts `Not ready:` (`readiness::NOT_READY`); the browser's notice offers **Give anyway**
  (beside *Fly exposed*), which resends with `CreateTask.confirm_not_ready`. Honoured only from a person: an
  operator client, never "<agent> for <operator>" (an agent's change is made with the operator's role, so the
  confirmation is stripped there), never a command from an asset's node (a team's lead). `--order-gate refuse`
  ignores it.
- **An order with no person to confirm it is refused, not queued.** A rule or a team's lead gets the refusal with
  why; it does not wait and go once the data is held, as planned. Left for later.
- **The route check** says the shortfall as a caution finding, `Data short`, on each live and queued order, and
  publishes the per-order lines in `OrderCheck.ready`; the inspector's On board shows them as an *Order* line. The
  asset's problem lines carry the finding.
- **The Data column** reads the asset's node's `HeldData` for its critical sources: `✓`, the percentage, `!` for a
  failed check. The folded On board line now says a short versioned source by its percentage ("Terrain 16%"), not
  the time of its last check.
- **`who_can` doesn't mark an asset not ready** yet. Left for later.
- **Checked.** Unit tests (only critical sources decide; the corridor; only a person gives one anyway); an
  integration test on a node (squares pinned one by one, a known-empty square counts as held, a route off the
  edition holds nothing); all c2-node tests; `sim:ready` (new, six checks): the whole reach held and the Data
  column ✓; an order 3 km off taken; one 60 km off refused "Not ready: ALPHA-1 · Terrain heights 4 of 8 squares
  along the route (50%)"; given anyway, "Data short" on its route check; once ALPHA-1's node had loaded toward it,
  cleared at 8 of 8. Seen in the browser: the Data column, the problem line, the On board note.
  `sim:offline` passes; `sim:check` fails only at its known storm-cell check (weather off, ISSUES.md). Not checked:
  a square corrupted on disk turning the column `!` (the scrub's own tests cover the failure count).

---

## Step 2: Transfers in pieces

**What the operator sees.** On board lines that are loading show progress and rate: `Terrain heights loading 40% ·
12 of 30 MB · 6 KB/s · ~50 min`. Over a slow link, commands and positions keep flowing while it loads.

**Wire.**
- Every object is still named by the hash of the whole and asked for by it. An object over `piece_over_kb` travels as
  `piece_kb` **pieces**: the asker asks every peer for its **manifest** (`man/<id>`: content type, size, piece size,
  each piece's SHA-256; an object at or under `piece_over_kb` comes whole in the reply instead), then asks the holders
  that answered for the pieces one by one (`piece/<holder>/<id>/<n>`), several in flight. It checks each piece
  against the manifest and the whole against its id. A lying manifest fails at assembly: its pieces are dropped, its
  sender counted as rejected, and another holder's manifest used.
- Old peers still ask `obj/<id>` and are answered whole (mixed versions during the change).
- `Tier::Bulk` in the outbox, below `Ephemeral`: whatever the object store serves, whole or a piece, waits there,
  and so does what a node takes in (a radio carries both ways). It leaves only when nothing else waits, in slices of
  a tenth of a second of the link's rate, so a command queued behind a piece waits at most that long.

**Node.**
- `pieces.rs`. Objects are **stored whole** as today, and the manifest is worked out when first served (kept in
  memory): no change to the store or to every reader, and a holder that predates this serves too. Pieces received
  are kept in a `pieces` table until the whole assembles, so a cut transfer resumes where it stopped (a restart
  too); then they go. Pieces of an object no longer wanted on board go when the next pass lets it go.
- **Loading runs beside the pass.** The onboard pass sets what is wanted, nearest first, and a loader works through
  it, so what is held and loading is said every pass while a square takes minutes to arrive. One object at a time,
  four pieces in flight.
- Each piece waits for a time sized to the link's rate (the slower of this node's and the holder's as the harness
  sets them): four pieces at 2 KB/s wait 128 s plus latency, never 5 s. A piece that times out, or whose bytes are
  wrong, is asked of the next holder; the one that sent wrong bytes is counted as rejected. With no holder answering,
  the object waits for the next pass.
- A read on demand (a route check, an order's acceptance, the browser) loads the same way but gives up after 5 s,
  as a command does (`pieces::ON_DEMAND`); what it got stays for the loader, which carries on.
- `piece_kb` and `piece_over_kb` are `--piece-kb` and `--piece-over-kb`. The holder's split is in the manifest, so
  nodes set differently still trade.

**Wire, held data.** `HeldSource` gains `wanted_bytes` (the sizes the sheets and runs give), `loading_bytes` (pieces
of objects not yet whole) and `rate_bytes_per_s` (what arrived over the last 30 s). `HeldData` gains
`received_bytes`: every piece and whole object taken in since the node started.

**Edge cases.** A piece whose bytes don't match its hash is dropped and asked of another holder, the sender counted
as rejected (as today). A manifest naming a piece no holder answers for: the object stays loading and says so. A node
or its peer cut: no piece is asked or answered; on heal the loader resumes from the pieces held.

**Checks.**
- Unit tests: split and assemble, resume from half the pieces, a wrong piece refused, a lying manifest; the outbox
  draining bulk in slices behind every other tier.
- `sim:ready` adds, after the order given anyway: ALPHA-1's node capped at 64 KB/s (a 4 MB square in about a
  minute, so the run stays short; the plan's 6 KB/s is the same arithmetic); its On board loading line with a rate; a
  Move order's record reaching the operator node within 1 s of an idle link's; the link cut mid-square and restored,
  the load finishing with no more bytes received than the objects' sizes plus one round of pieces in flight.
- The ISSUES.md entry *A terrain square is fetched from a peer within 5 s* is closed.

**Out of scope.** Which link carries the pieces (step 3); asking the nearest holder first (step 4); serving pieces of
an object not yet whole.

**As built (2026-11-14).** ✅
- **As designed:** `pieces.rs` (manifest worked out when first served, four recent ones kept in memory; pieces
  checked one by one, the whole against its id), `man/<id>/<holder>` and `piece/<holder>/<id>/<n>` queryables beside
  `obj/<id>`, a `pieces` table that survives a restart, `Tier::Bulk` spending airtime in tenths of a second at both
  ends, the loader beside the pass (one object at a time, four pieces in flight, each timed by the slower link), the
  held-data fields, `--piece-kb` / `--piece-over-kb`.
- **Reads on demand wait 5 s, as a command does**, not 30 s (`pieces::ON_DEMAND`); what came stays for the loader.
- **Too slow for reads on demand.** Planning a 60 km route on the capped link took 108 s: the planner reads squares
  one at a time and each waited its 5 s. Now a read that runs out of time, or a load still going after 5 s, makes
  reads on demand take only what is held for 30 s (`pieces::TOO_SLOW`); the loader carries on. The order then took as
  long as on an idle link.
- **Sheets wait 20 s.** An edition's sheets are small and everything else is judged by them, so the pass waits for
  one longer than a read on demand (`editions::SHEET_WAIT`).
- **An edition with a sheet not yet in is never whole, and nothing of its source is let go meanwhile.** Found on
  the capped link: the store signs a new revision each time it adds squares, and publishes only the newest. Its
  sheets on their way, it named no parts, so it counted as whole (0 of 0), went into force, and the pass let go of
  every square held (Held 1 KB, the order 0 of 9). Item 19's choice of edition is changed (Changes earlier work).
- **The On board line** reads `Terrain 44%` with `34 KB/s · ~40 min` beside it and the sizes in its title
  (`267 of 548 MB loaded`), one line in the inspector: the planned `loading 40% · 12 of 30 MB · …` wrapped to three.
  An inspector link and its figure no longer wrap; the figure is cut short instead.
- **The line's rate** averages the last 30 s, so for half a minute after a link slows it still counts what came
  before (2.2 MB/s just after the cap). Left as planned.
- **Checked.** Unit tests: split and assemble, a small object whole, resume from part of the pieces, a wrong piece,
  a lying manifest, a manifest not adding up, the timeout by link, bulk leaving in slices behind every tier (276
  c2-node unit tests, the integration tests). `sim:ready` (nine checks): over a 64 KB/s link the asset takes in no
  more than the cap; its line `Terrain 66% · 1.4 MB/s · ~47 s (128 of 191 MB loaded)`; the same 3 km order heard in
  3.4 s while loading, 4.2 s idle (the middle of three each way; single orders took 3.0 to 10.3 s); the link cut with
  2.2 MB of a square in and restored, the square finished from
  its kept pieces (`resumed=17` of 65 in the node's log on an earlier run), 189.2 MB crossed for 189.2 MB missing.
  In the browser on a capped link for a minute of new revisions: Held stayed 255 to 271 MB, the line one line.
  How much of the cap the asset gets varies (13 to 74 KB/s) while its link also serves the operator node's loads;
  step 4.

---

## Step 3: Links by class, and the load over a wire

**What the operator sees.**
- Each link in the link popover and the asset's inspector shows its **class**: `cable`, `radio`, `satcom`,
  `cellular`. In the test harness the class is set there, like loss and rate.
- On a radio, an asset's On board says what waits for a wire: `Bulk held back: 1.3 GB to load on cable`.
- On a cable, it loads at the link's speed: `loading over cable 38 MB/s`, and the Data column turns ✓.
- Satcom and cellular show as *outside network* (someone else's), dimmed.

**Wire.** `LinkImpairment` gains `class`. A node's presence lists its links with their class.

**Node.**
- A link's class comes from configuration: `--connect tcp/10.0.0.2:7447#radio` (cable when not said, so today's
  demo stays as it is), or from the harness.
- **Priorities by class** (DATA_STRATEGY.md §4.4): commands and recalls, then hazards, tracks and telemetry, own
  measurements, routine data, bulk. Each class has a budget for everything below commands; bulk goes only on a cable,
  never a radio (the user, 2026-11-14).
- **Bulk is held back at the answer.** Zenoh routes for us, so a node can't pick the link a reply leaves by; instead
  it answers a piece request at once over a cable link, and holds it back (answering "later") over any other.

**Edge cases.** A node with only radio links never loads bulk; its readiness says so (step 1) before any order. A
link whose class changes mid-load stops at the next piece and resumes when a cable returns.

**Checks.**
- `sim:ready` adds: the asset on a radio link loads nothing bulk while its positions and orders flow; switched to
  cable, it loads its area and turns ready; switched back mid-load, it stops; switched again, it finishes without
  fetching a piece twice.
- `sim:check` and `sim:offline` still pass (cable by default).

**Out of scope.** Choosing which holder to ask (step 4); the in-flight updates for each route (Later).

---

## Step 4: Holdings announced, the nearest holder asked

**What the operator sees.**
- A node's inspector says what it is and holds: `gw-1 · store · disk 1.2 TB free · mains · internet up · Terrain
  Morocco 84 tiles 7.1 GB · GFS 12Z`.
- An asset's On board line says where it loads from: `from gw-1 over cable`.

**Wire.** `HeldData` gains, per versioned source, the sheets held whole (their ids), and the node's capabilities:
disk total and free, power (mains or battery), internet (up, down, cut by `--no-internet`), links and their class.

**Node.** `fetch_object` asks the nodes announcing the object's sheet first, best link first (cable, then radio,
then satcom), and only then every peer, as today. Found in step 2: a loader spreads its pieces over every holder
that answers, so a node on a slow radio spends its own airtime serving a peer that could have asked a store over a
wire (`sim:ready`'s asset took in 13 to 74 KB/s of its 64 KB/s while the operator node loaded from it too). A holder
behind a slower link than another's is asked only for what the faster ones lack.

**Checks.** `sim:ready` adds a second holder behind a slow link: the asset loads from the near one; the near one cut,
it loads the rest from the far one. Then the store is cut off from the operator and the asset: an asset given a new
area inside the operator laptop's theatre loads it from the laptop, and turns ready, with no store heard.

---

## Step 5: Two copies of critical data

**What the operator sees.** Each critical source says how many whole copies the mesh holds for each region: `Terrain
heights · 2 copies (gw-1, store-2)`. Fewer than `copies` raises a Caution problem on the source: `one copy left
(gw-1)`.

**Node.**
- A **store** is a node started with `--store` (decision 4), any node: a store machine, or an operator laptop
  carried to a site with no store. It holds every critical edition whole for its configured regions, copying from
  any whole holder over cable at bulk priority.
- Every node counts whole copies from the holdings announced (step 4), **from every whole holder, not only stores**:
  an operator laptop holding the theatre whole is a copy of it. The count is of the holders this node hears, so a
  group cut off sees its own: `Terrain heights · 1 copy here (ops-2)`.

**Checks.** `sim:ready` with two stores: the second fills from the first; the first stopped, the problem is raised
and an asset still loads its area from the second. Both stores cut off: the operator laptop's theatre counts as the
group's one copy, and the asset still loads from it.

---

## Step 6: No centre: a cut group keeps going

A group cut off from every store, with the internet still up on one of its laptops, must not let its weather age;
two halves of a split mesh must merge on heal without a central counter deciding between them (DATA_STRATEGY.md
§4.10).

**What the operator sees.**
- A source's detail says who fetches it and why: `GFS · fetched by ops-2 (standby) · no store heard since 14:20`.
  When the store is back: `fetched by gw-1`, and ops-2 stands by again.
- With no fetcher heard at all, the source and every On board line for it say `cut off from newer data since 14:20`,
  dim. That is information, not a problem: held data is still used, and the age limits (item 19) say when it is old.
- Two makers disagreeing raises a **Warning** problem on the source: `GFS 12Z: ops-2 and gw-1 made different data`.
  The copy already held stays in use; the other is refused; both makers are named, so the wrong one can be revoked.
- A node's inspector names its roles: `ops-2 · operator · standby fetcher: GFS, ECMWF, radar, lightning, hazards`.

**Wire.**
- `Source` gains `fetch_rank` (of the fetcher holding the lease) beside `fetcher` and `lease_until`.
- An edition's `version` names the upstream release or run and our converter's version (as it does for terrain:
  "GLO-30 · EGM96 v1"); `revision` stays, but per maker: sheets of one version from **any** maker with the right are
  held as one union, since the same square is the same bytes whoever fetched it.
- A perishable run is named the same way (model, run time, converter version) in its source entity's tile list, so
  two fetchers' lists for one run can be compared tile by tile.

**Node.**
- `lease.rs`: a node yields to a live lease held at a lower `(fetch_rank, id)`, not a lower id. A store that comes
  back fetches at its next pass and publishes its lease; the standby, hearing a lower rank, yields, as the higher
  id does after a split today. Every operator node stands by at rank 1 (decided: every laptop, DATA_STRATEGY.md
  §4.10); stores and gateways are 0; `--no-standby` takes a node out. An operator node carries the source files
  (`--sources`) by default, as a gateway does.
- Certificates: `pki` gives every operator certificate the perishable sources' rights, listed source by source
  (`data/wx-gfs,data/wx-ecmwf,...`). No `data/perishable` shorthand: a source's tier is said by its own publisher, so
  a right by tier would let a standby call terrain perishable and sign it.
- `editions.rs`: editions of one version from several makers are held together; a reader takes each sheet from any
  of them. The same sheet (or, for a perishable run, the same tile) with different bytes from two makers is the
  alarm above, and the second is refused.
- Freshness from the lease: no live lease on a source means no fetcher is heard; the source entity's last
  `lease_until` is the *since*. Nothing new is sent.
- An audit, written in the log: every place a node finds data or a service by naming another node or a role (a
  gateway, a store) is listed and made to ask holders instead, or noted as not needed by a cut group (TAK and Lattice
  gateways, history).

**Edge cases.**
- Several laptops in one cut group: rank ties, the lower id fetches, the others stand by (today's rule).
- A standby with no internet: it stands by as if it weren't one; freshness says cut off.
- Decoding must be deterministic for the comparison to mean anything: the same converter version gives the same
  bytes. A converter change is a new version, never a false alarm.
- A standby never fetches a critical source even if given its file: it has no right to sign it, and the source is
  refused at publish (as built 2026-11-14).

**Checks.**
- Unit tests: yields by rank then id; a union of two makers' sheets; the same sheet with different bytes refused and
  raised; a standby's certificate refused for terrain.
- `npm run sim:cut` (new, test mesh 7343–7345: store, ops, asset; weather from fixture files, not
  the internet, `C2_LEASE_S` short): the store cut off from ops and the asset; ops takes the forecast's lease and the
  asset holds its new run with no store heard; an order in the held area is taken. Healed: the store takes the lease
  back, the two halves' editions merge with no alarm. A tile planted with different bytes under the same run raises
  the problem. Ops's internet cut too: the source reads `cut off from newer data since`, and orders are still taken.
- Browser: the fetcher line, the cut-off line and the problem at 11 px.

**Out of scope.** Revoking a captured node from inside a cut group (the root is offline by design; *Trusting what
nodes say*, Later); sandboxed intake (*Intake*, Later).

---

## Step 7: A build per role

**What changes.** `c2-core` (protocol, sync, identity and trust, objects and pieces) is split out of `c2-node`; the
jobs become Cargo features: `edge` (drone: own state, planner, guard, link; no store, no gateways, no source
fetchers, no history), `operator` (with the source fetchers, so any laptop can stand by, step 6, and `--store`),
`store`, `compute`. A build contains only its features.

**What the operator sees.** Nothing new on screen. `c2-node --version` names its role build.

**Checks.** The drone build's binary size and memory measured and written down; the demo's nodes run on their role
builds; every sim passes.

---

## Changes earlier work

| Earlier | What it built | What changes | Why |
| ------- | ------------- | ------------ | --- |
| Item 19 step 5 | Readiness shown (On board by tier, `reach_short` problem), never enforced | Step 1 checks it per order and asks the operator to confirm when short (the user, 2026-11-14). The problem stays for the area | Drones decide alone under jamming: an order without its data is unsafe (DATA_STRATEGY.md) |
| Item 14 step 3, `onboard.rs` | Every object over any link, one cap for all | Bulk only over cable (step 3); no size cap (removed 2026-11-14) | A radio can't carry terrain; a cap set before each asset's storage is known only cuts data |
| Item 17 step 2, `Mesh::fetch_object` | Whole objects, 5 s | Pieces, resumable, timed by the link (step 2) | ISSUES.md: a square never arrives over a radio |
| Item 19 step 4, `onboard::choose` | The newest edition whole over the reach in force; what it doesn't name let go | An edition with a sheet not yet in is never whole; nothing of the source let go until its sheets are in (step 2) | Over a slow link a new revision named no parts while its sheets came, and every square held was let go |
| `impair.rs` | Four priorities, one link | `Tier::Bulk`; a class per link with budgets (steps 2, 3) | DATA_STRATEGY.md §4.4 |
| Item 14 step 3, `sources/lease.rs` | One fetcher per source, the lowest id holding the lease | The lowest `(fetch_rank, id)`; standby laptops (step 6) | A laptop with a lower id than the store would take weather from it; a cut group needs its own fetcher |
| Item 19 step 2, `editions.rs` | One maker's `revision` counter replaces a lower one | Editions of one version from any rightful maker held as a union; different bytes for the same name an alarm (step 6) | Two stores in a split would both make "r8"; no central counter (DATA_STRATEGY.md §4.3) |
| This plan's outline (2026-11-13) | Role builds first; compute offload as step 7 | Role builds last; compute offload to Later | Reordered by risk with the user (2026-11-14) |

On ship, each old plan gets its *Superseded by item 18 step K* line, and ARCHITECTURE.md §5.3 (the outbox) and
DATA_SOURCES.md are updated.

## Decided (the user, 2026-11-14)

1. **The order gate warns**, and the operator confirms; an order no operator can confirm waits for its data.
2. **Bulk never crosses a radio.**
3. A link's class comes from configuration per connection, and from the harness in tests.
4. **A store is a node started with `--store`**, any node, laptops included; chosen from capabilities later.
5. **Compute offload goes to Later.**
6. **No centre:** a group of assets and operator nodes cut off from the rest keeps operating normally. Stores fetch
   first; every operator laptop stands by for the perishable sources and fetches when no store is heard
   (`--no-standby` opts out); drones never fetch (step 6).

## Later

Each its own item, from DATA_STRATEGY.md:
- **Updates in flight for each route:** hazards touching a route as shapes, wind along the corridor when it changes,
  drones' measured wind up. Best after weather is back on in the planner (item 16 step 1).
- **Trusting what nodes say:** keys in hardware, rights per kind of message, the cautious-first rule, quarantine; a
  cut group ceasing to trust a peer for itself, reported on heal (it can't revoke: the root is offline).
- **Obstacles and wires.**
- **Decision layers on board:** basemap, buildings, imagery.
- **Intake:** quarantine, the expected list, the second source.
- **The planner using uncertainty:** GLO-30's error, age margins, escape-manoeuvre look-ahead.
- **Encryption at rest and the wipe rules.**
- **Compute offload.**
- **Storage per asset:** sized from each asset's real capacity, generous on some, tighter on others; where it binds,
  critical data first. No cap until then (the user, 2026-11-14).

## Sizes (why "regions held", never "everything")

GLO-30's heights alone are 589 GB for the world; with the error map and masks kept (88 MB a tile measured, 26,450
tiles) about 2.3 TB. Even a 500 GB laptop holds regions. The design is always "which regions does this node hold".

## Related

[DATA_STRATEGY.md](DATA_STRATEGY.md) (the strategy this item starts), [CRITICAL_DATA_PLAN.md](../19-critical-data/CRITICAL_DATA_PLAN.md)
(tiers, editions, readiness shown), [TERRAIN_PLAN.md](../17-terrain/TERRAIN_PLAN.md) (the store node),
[ISSUES.md](../../ISSUES.md) (the 5 s object fetch).
