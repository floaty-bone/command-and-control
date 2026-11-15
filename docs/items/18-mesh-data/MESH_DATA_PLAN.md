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
- The link popover lists each node with its **class** now: `Reachable · cable`, `Via ops-1 · radio`. Satcom and
  cellular read `satcom (outside network)`, dimmed further: someone else's network. The presets carry a class:
  Good and Lossy are cable, Radio is radio.
- On a node not on a cable, an asset's On board line says what waits for one: `Terrain 44% · waits for cable ·
  1.3 GB` (in the warning colour, since it is short). On a cable it loads as in step 2, `Terrain 44% · 38 MB/s · ~1
  min`, and the Data column turns ✓.
- Readiness (step 1) is unchanged: an order short of its data still asks to be confirmed, and its *Order* line says
  `waits for cable` the same way.

**Wire.**
- `LinkClass` (`CABLE`, `RADIO`, `SATCOM`, `CELLULAR`). `LinkImpairment` gains `class`, set by the harness like rate:
  per node (`NodeLink`) or for the group.
- `NodePresence` and `PeerEvent` gain `link_class`: the class a node is on now, so every node and the browser know.

**Node.**
- **A connection's class comes from configuration:** `--connect tls/10.0.0.2:7447#radio`, `--listen
  tls/0.0.0.0:7447#radio`; cable when not said, so today's demo and tests stay as they are. The suffix is taken off
  before Zenoh sees the endpoint.
- **A node's class is that of its best live connection**, read every few seconds from Zenoh's open links (each link's
  local and remote endpoint matched against the configured ones: a link we opened by its remote end, one we accepted
  by our listening end). A cable unplugged drops its link, and the node is on radio. The harness's class, when set,
  overrides it.
- **Bulk is an object sent in pieces** (over `piece_over_kb`). It moves only between two nodes that are both on a
  cable now: the asker doesn't ask for pieces otherwise, and the holder answers a manifest of a large object or a
  piece only when it is on a cable and the asker says it is (`?class=` beside `?from=`; a lie only spends the liar's
  own airtime). A small object, sent whole, still goes over any link.
- **Budgets by class** for everything below commands, per node: cable none, radio 2 KB/s, satcom 200 B/s, cellular
  20 KB/s (the plan's settings table), under the harness's rate when that is lower. Commands are never held to a
  budget. The tiers stay as they are (command, alert, durable, positions, bulk), which already order the classes of
  DATA_STRATEGY.md §4.4.
- **The loader** checks the class before each piece; off a cable, it stops with the pieces held, and the next pass
  after a cable returns resumes it. `HeldSource` gains `waits_bytes`: what is wanted and not held while the node can't
  load bulk.

**Edge cases.** A node with only radio links never loads bulk; its readiness says so before any order. A class that
changes mid-load stops at the next piece and resumes on a cable without fetching a piece twice. A holder on a cable
asked by a node on radio answers nothing large: the asker's own check stops it first. Weather tiles and sheets small
enough to go whole still reach a node on radio, within its budget.

**Limits, said.** A node judges by its own class and the asker's, not the path between them: a node on a cable to one
peer and on radio to another could still receive pieces from the second over the radio, if Zenoh routed them that
way. A real asset is either plugged in at the ground station or flying, so this is left until it bites.

**Checks.**
- Unit tests: endpoint and class parsing, the class of a set of links, the budget in the outbox (a position under
  a 2 KB/s radio budget, a command never held).
- `sim:ready` adds: ALPHA-1's node on radio loads nothing bulk while an order is taken as fast as idle and its line
  says `waits for cable`; switched to cable, it loads; switched to radio mid-square, it stops; back on cable, it
  finishes from the pieces held, with no more crossing than was missing.
- A mesh started with `#radio` on the asset's connection reads `radio` in the popover; the class from Zenoh's links,
  checked once by hand in the log, as the harness test overrides it.
- `sim:offline` still passes (cable by default).

**Out of scope.** Choosing which holder to ask (step 4); the in-flight updates for each route (Later); the path
between two nodes as opposed to each node's own class.

**As built (2026-11-15).** ✅
- **As designed:** `LinkClass` on `LinkImpairment`, `NodePresence`, `PeerEvent` and `LinkStatus` (the node's own,
  for the popover); `#class` on `--connect` and `--listen` (`links.rs`, taken off before Zenoh); a node's class read
  from Zenoh's open links every 2 s (its `unstable` feature, for `session.info().links()`), the harness's when set;
  bulk asked and answered only between two nodes on a cable (`?class=` beside `?from=`); budgets by class in the
  outbox; the loader skipping what is known to be bulk off a cable; `HeldSource.waits_bytes`.
- **The On board line** reads `Terrain 79% · waits for cable`, the sizes in its title (`256 of 323 MB loaded, 63 MB
  waits for cable`): with the size in the line it was cut short at the word that mattered. The *Order* line adds
  `· waits for cable` when short.
- **Airtime in slices for everything below commands.** On a radio, a command waited behind a whole route check's
  airtime (10 to 20 KB at 2 KB/s): orders took a second or two longer. The drain now owes data's airtime and spends
  it a tenth of a second at a time, a command going between; a cancel's record crosses in 19 to 48 ms on radio (19
  to 139 ms idle).
- **A piece waiting for airtime gives up off a cable.** The four pieces already asked for each waited out 32 s of a
  radio's budget, so the load didn't stop when it should, and in one run that square later loaded from scratch
  (`resumed=0`; where its pieces went wasn't pinned down). Now each gives up within a quarter second, the load stops
  with its pieces kept, and the square resumes from them.
- **The edition held whole stays in force** until a newer one is whole, though the store lists only its newest
  revision. On a radio a node reads each new revision's sheets slowly (38 KB at 2 KB/s), the store signs one every
  25 s while it makes squares, and the newest, its sheets not in, went into force: readiness read 0% of a route held
  whole, which would have refused orders. Item 19's choice of edition is changed again (Changes earlier work). A
  sheet's load carries on past its 20 s wait, so what came isn't lost.
- **The checks measure a cancel, not an order.** The operator hears an order once its asset's node has done the work
  of taking it (reach, diverts, the routes home: 3 s here, up to 10), which is this PC's load, not the link.
- **Checked.** Unit tests: an endpoint's class, a node's class from its links (opened by us, accepted on a listening
  port, best of several), only a cable carries bulk, the budget in the outbox (data at the budget, a command not
  held, bulk waiting). `sim:ready`, 13 checks: on radio, `waits for cable` and 0 KB in 15 s, a cancel heard as fast
  as idle; on a 64 KB/s cable it loads; back on radio mid-square the load stops (41 of 60 pieces), and after a cut
  and back on a cable that square resumes from 41 with no square loaded twice (from the node's own log); on radio
  for 75 s of new revisions the order stays ready (9 of 9, r6 in force). A two-node mesh with the asset's
  connection `#radio`: the asset reads radio from its live link, the operator node cable, and the popover says
  `Reachable · radio`. `sim:offline` passes. In the browser: the popover's classes, the On board line one line.
  `C2_MESH_LOG_DIR` gives each test-mesh node its own log file.

---

## Step 4: Holdings announced, the nearest holder asked

*Outlined 2026-11-14; designed in full 2026-11-15 before building.*

**What the operator sees.**
- **A node's detail, in the link popover.** The popover already lists every node (step 3: `Reachable · cable`).
  Clicking a node's row opens one quiet line under it, and clicking again (or another row) closes it: `1.2 TB free of
  2 TB · mains · internet up · Terrain 84 squares, 2 sheets whole · 7.1 GB`. Only what the node says: a node that
  doesn't know its power leaves it out; one that never reaches outside says nothing of the internet. The node's
  role is already on the row, and its class beside it.
- **Where an asset loads from.** While a source loads, its On board line's title (where step 3 put the sizes, to
  keep the line one line) adds the holder: `256 of 323 MB loaded from store-h`. Bulk crosses only cables (step 3), so
  "over cable" is not said; the holder is.

**Wire.**
- `HeldData.capabilities` (`NodeCapabilities`): `disk_total_bytes`, `disk_free_bytes` (the volume holding the node's
  database, read each pass), `power` (`MAINS`, `BATTERY`, unset when unknown), `internet` (`UP`, `DOWN`, `CUT` by
  `--no-internet`, unset when the node never reached out). Its link class is already in its presence (step 3).
- `HeldSource.whole_sheets`: for a versioned source, the object ids of the sheets of the edition in force whose every
  part this node holds. Step 5 counts copies from these; here they are shown as a count.
- `HeldSource.from_node`: the holder most of the source's bytes came from over the last 30 s; empty when nothing
  arrived.

**Node.**
- **Disk and power** read from the system: Windows `GetDiskFreeSpaceExW`, `GetSystemPowerStatus`; elsewhere
  `statvfs` and `/sys/class/power_supply` (mains online, or a battery and no mains online). Unknown is left unset,
  never guessed.
- **Internet** from the node's own outside fetches (`sources/http.rs`): a server answering at all (any HTTP status)
  is up, no connection or no answer in time is down, the last outcome counts. `--no-internet` is cut.
- **The nearest holder asked first.** Every holder of an object already answers its manifest (step 2), so who holds
  it is known per object; what changes is whom the pieces are asked of. Holders are ranked by:
  1. **Not an asset.** An asset's node serves only what no other holder has: its link and time are its own (found
     in step 2: the operator node loaded from the asset and took a third of its link).
  2. **Nearest:** a direct link before a peer reached via another node (the presence's `via`), whose bytes cross
     two links.
  3. **Not slow:** each holder's rate is measured from the pieces it sends (bytes over the time from asking to the
     answer, a running average); a holder at less than a third of the best measured is slow. Unmeasured counts as
     fast, so every holder gets measured once.
  4. Then the node id, so ties are stable.

  The pieces are spread over the holders sharing the best rank (several stores on one LAN share the work) and the
  rest are asked only for a piece the best haven't answered: "a holder behind a slower link is asked only for what
  the faster ones lack". A holder that fails a piece is skipped for that piece; the load stops, as today, when no
  holder is left to try.
- `Received` keeps each piece's holder, so a source's `from_node` is the holder most of its bytes came from.

**Edge cases.** One holder only: it is asked, whatever its rank (an asset with the only copy still serves it). A fast
holder cut mid-load: its pieces fail, the next rank is asked for them and the rest. A holder's rate measured while
the asker's own link was the bottleneck reads all holders alike, so none is slow: right, since none would be faster.
Rates are kept per node for as long as the node runs; a holder that was slow and got faster is measured again by the
pieces it still answers when the faster ones fail, and otherwise stays behind, which costs nothing while the others
answer.

**Limits, said.** The rank uses the node's view of its peers (role from the certificate, `via` from presence), not a
measured path. Small objects sent whole still take the first good answer from any holder, as today.

**Checks.**
- Unit tests: the rank (an asset last, direct before via, slow behind, unmeasured counted fast); the holder of a piece
  (spread over the best, the next rank only after they failed); capabilities read on this PC (a disk size, the
  power); the internet's state from outcomes.
- `npm run sim:holders` (new, test mesh 7346–7348: store, operator, asset; ALPHA-1): its own sim, as `sim:ready` is
  already 13 checks and these need the operator node to hold what the asset lacks.
  1. Both the operator and asset nodes hold ALPHA-1's reach; the operator node's detail reads its disk, the store's
     reads its terrain sheets whole.
  2. ALPHA-1's node on radio; an order 60 km west given anyway; the operator node loads toward it from the store.
  3. The operator node capped at 64 KB/s (the holder behind a slow link); ALPHA-1's node back on a cable capped at
     512 KB/s: it loads toward the order from the store, its line saying `from store-h`, and the operator node serves
     at most a few pieces (each node's log names each object's holders).
  4. The store cut off from everyone, mid-load (no store heard): ALPHA-1's node loads the rest from the operator node
     (cap lifted), its line saying `from ops-h`, and the order turns ready.
- Browser: the popover's detail line, and the title of a loading line, at 11 px.

**Out of scope.** Choosing which node becomes a store from these capabilities (decision 4, later); counting copies
(step 5); the path between two nodes measured rather than inferred (step 3's limit).

**As built (2026-11-15).** ✅
- **As designed:** `HeldData.capabilities` (`machine.rs`: the disk under the database by `GetDiskFreeSpaceExW` or
  `statvfs`, power by `GetSystemPowerStatus` or `/sys/class/power_supply`, internet from `sources/http.rs`'s last
  outcome); `HeldSource.whole_sheets` and `from_node`; holders ranked and picked (`pieces::rank`, `pieces::pick`),
  each holder's rate a running average of its pieces (`Mesh::holder_rates`); the popover's detail line; the loading
  title's `from <node>`. The node making a versioned source announces its own holdings of it as a line, so step 5 can
  count it as a copy.
- **Every holder was `*` since step 2.** A holder answered a manifest on the asker's key, `man/<id>/*`, and the asker
  read the holder from its last segment: every piece went to `piece/*/…`, which any holder answered, so step 2's
  spread over holders never happened and ranking had nothing to rank. A holder now answers on its own key.
- **A group cut off between two revisions stays on the older one** (ISSUES.md, for step 6). The store makes squares
  in rounds and signs a revision after each; cut off mid-way, its newest revision is whole nowhere, the older one the
  laptop holds whole is never listed to the asset, and the asset stays on its first: its order stayed Data short. In
  `sim:holders` the store's region is a box round the test, done in a couple of minutes, and it is cut once the
  laptop holds its newest whole. Step 6's union now covers one maker's revisions too.
- **Checked.** Unit tests: the rank, the pick (spread over the best, the next rank only after they failed, a lone
  holder asked), the disk read here, the power and internet states. `sim:holders`, 5 checks: both nodes hold the
  reach; the detail lines read `3.2 GB free of 238 GB · mains · Terrain 17 squares, 1 sheet whole · 64 MB held` and
  the store's sheets; with the operator node behind 16 KB/s it served 4 pieces and the store 117 (`… loaded from
  store-h`); the store cut off mid-load and unheard, the square in flight finished from the operator node (39 of its
  62 pieces) and every later one came from it (2,690 pieces), and the order turned ready, 9 of 9. `sim:ready` passes
  its 13; on its 64 KB/s cable the asset now takes in 52 KB/s (13 to 74 in step 3, while the operator node loaded
  from it). In the browser: the popover's detail line under the node's name, 11 px.

---

## Step 5: Two copies of critical data

*Outlined 2026-11-14; designed in full 2026-11-15 before building.*

**What the operator sees.**
- **A critical source's detail** (the Sources panel, the source's inspector) gets a line: `Copies  2 · store-c,
  ops-1`. It says how many whole copies the mesh holds of what this operator node holds for (its assets' theatre; on
  a store, the whole edition), as the operator's own node hears it, naming the nodes. A group cut off sees its own:
  `1 · ops-2`.
- **Fewer than `copies` (2)** raises a **Caution alert** on the source, as *Data out of date* does: `Too few copies ·
  Terrain heights: one copy left (ops-2)`, or `no whole copy heard`. It clears once there are enough. Alerts are the
  existing place for a source's trouble (problems are drawn on assets only); clicking it opens the source.
- Not while the source's bytes are arriving at this node (over the last 30 s): it is about to be a copy, so a fresh
  mesh doesn't alarm while its laptops fill. Merely wanting squares no holder has doesn't count as loading.

**What a copy is.** A node, other than an asset's (it may be lost with its aircraft; it holds only its own reach),
that holds every square this node holds for, of the edition in force here: a laptop holding the theatre is a copy
of it, a store holding the region is a copy of anything in it, this node counts itself. A holder on another revision
of the edition doesn't count meanwhile (its sheets have other ids): an undercount while a store grows, never an
overcount.

**Wire.**
- `HeldSource.part_sheets` (`SheetHeld`: a sheet's object id and a bitmap of which of its listed parts are held), for
  the sheets of the edition in force held in part; sheets held whole stay in `whole_sheets` (step 4). A laptop's
  theatre is a few bitmaps of 50 bytes; a store's region is whole sheets.
- `HeldSource.copies`: the nodes this node counts as holding a whole copy, itself included, sorted.

**Node.**
- **`--store`** (decision 4): any node holds every square of each critical edition in force, not only its reach,
  from whichever holders have them (step 4's ranking), over cable at bulk priority. The node making the edition
  needs no flag: it holds what it makes.
- **Counting**, each pass, on every node but an asset's: for each critical versioned source, the squares this node
  wants (each with its sheet id and place in that sheet's list); each up peer's announced holdings (whole sheets,
  bitmaps) and this node's own checked against them. Only peers heard now: a stopped store drops out at once, not
  when its entity expires.
- **The alert** `copies-<source>`, one id whoever raises it, so laptops seeing the same shortage raise one alert.
- `--copies N` (default 2) sets how many are enough, beside `--order-gate`.

**Edge cases.** A node holding for nothing (no assets known) counts nothing and raises nothing. The maker (fetcher)
counts itself only for what its objects hold (`has_object`). A peer that never announced part bitmaps (from before
this step) counts by its whole sheets only.

**Limits, said.** The count is of whole copies of this node's area, not per square: two laptops each holding half
the theatre are no copy. Revisions differing undercount, as above, until step 6's union.

**Checks.**
- Unit tests: the bitmap made and read; a copy found from whole sheets and bitmaps; a holder missing one square isn't
  one; an asset's node never counts.
- `npm run sim:copies` (new, test mesh 7349–7351, the store's region a box round the test as `sim:holders`): the
  maker `store-c`, an operator laptop `ops-c` started with `--store`, ALPHA-1's node.
  1. `ops-c` fills from the maker: it holds the edition's sheets whole, its source line reads `2 · ops-c, store-c`,
     no alert.
  2. ALPHA-1's node on radio; an order 60 km west given anyway.
  3. The maker stopped: `ops-c` reads `1 · ops-c` and raises `Too few copies · Terrain heights: one copy left
     (ops-c)`.
  4. ALPHA-1's node on a cable loads toward the order from `ops-c`, the group's one copy, and the order turns ready.
  5. The maker back: two copies again, the alert cleared.
- Browser: the Copies line in the source's inspector.

**Out of scope.** Choosing stores from capabilities (later); moving copies to where they are short; copies of
perishable data (it ages out; step 6's standbys fetch it again).

**Built 2026-11-15, as designed.**
- **The check, not the node:** the maker plans each round of squares when it starts it, so the revision in progress
  when the order is given doesn't hold the order's squares; stopped then, the group never held the route's far end
  (7 of 9). `sim:copies` waits for the laptop to hold the second revision after the order whole.
- **Checked.** Unit tests: the bitmap, a copy from whole sheets and bitmaps, one square missing is none, another
  revision's sheet counts nothing, the short count's words. `sim:copies`, 5 checks, twice: `2 · ops-c, store-c` and no
  alert; the order waits for a cable and the laptop copies r3; the maker stopped, `1 · ops-c` and `Too few copies ·
  Terrain heights: one copy left (ops-c)`; ALPHA-1's node loads from the laptop alone, 9 of 9 squares along the route,
  ready; the maker back, the alert cleared. Browser (ops-c's page): the source's On board section reads `Copies  2
  ops-c, store-c`.

---

## Step 6: No centre: a cut group keeps going

*Designed in full 2026-11-15 before building, in two parts: **6a** standby fetchers and freshness, **6b** the union
of editions and the alarm (committed together: 6b's edits were in 6a's files before 6a's checks ran). Where this
design and the outline below differ, this holds.*

**6a: standby fetchers.**
- **Rank.** `Source.fetch_rank`: 0 on a store or gateway (a node started with `--store`, or a gateway), 1 on an
  operator node. `lease.rs` yields to a live lease at a lower `(fetch_rank, id)`. Every fetcher already waits its
  turn before it publishes (`lease::turn`), so a standby never overwrites the store's source entity.
- **Who stands by.** An operator node given `--sources` runs only the sources its certificate may publish (the
  perishable and event ones), and skips the rest without a word: a terrain file on a laptop is not an error.
  `--no-standby` turns its fetchers off. The demo gives `ops-1` and `ops-2` the sources folder.
- **Rights.** `c2-node pki --standby <sources dir>` gives every operator certificate issued without rights its
  `data/<id>` for each perishable and event source in that folder, read from their files (`tier`). The demo's and
  the checks' certificates are made that way.
- **What the operator sees.** The source's inspector: `Fetched by  ops-2 · standby, no store heard since 14:20`
  (`Source.standby_since`: the end of the lease it took over; new, because the lease it replaced is gone once it
  publishes). With no live lease at all: `Fetched by  ops-2 · cut off from newer data since 14:20`, dim, and the
  asset's On board line for that source says `cut off since 14:20`. Information, not a problem: item 19's age
  limits say when it is old.
- **The node's line** (step 4's, in the link popover) adds `standby: GFS, ECMWF, …` on a node fetching nothing it
  stands by for; `fetching: GFS` once it holds a lease (`NodeSelf.standby`, `NodeSelf.fetching`: source names).

**6b: one version, one union.**
- **Kept on receipt.** A source entity from a peer is merged with the one held before it is kept: its editions plus
  the held ones, the newest revision per `(version, maker)` (a maker's revisions only add squares). So the second
  store's entity no longer drops the first's editions, and a node keeps a revision after its maker lists only a newer.
- **The union.** `editions::union`: the editions of one version, every maker's, read as one: their sheets together
  (deduplicated by id); a square is taken from the first sheet naming it. The union is named by its newest:
  `GLO-30 · EGM96 v1 r3`.
- **In force.** Within a version, the union is in force once a sheet of it is in, with the in-force edition's sheets
  in it too, so nothing held is let go while new sheets arrive (step 3's reason) and squares made after a cut count
  as soon as they are held (the ISSUES.md case). Between versions, item 19's rule stands: the older stays until the
  newer is whole.
- **The alarm.** The same square under two object ids in one version, or a perishable run's same tile with two ids
  from two fetchers: a **Warning** alert on the source, `Different data · Terrain heights GLO-30 v1: ops-2 and store-c
  made different squares (31.5, -8.0)`; the square or run held first stays in use, the other is refused.
- **Copies (step 5)** count a square held in any sheet of the union that names it.
- **The audit**, in the log: every place a node asks a named node or role for data.

**Checks.** Unit tests: rank then id; operator rights from tiers; merge keeps one revision per maker; the union and
its square from the first sheet; two ids for a square raised and the second refused; copies over a union.
`npm run sim:cut` (test mesh 7343–7345: `store-k` a gateway with GFS from a stub server, `ops-k` with `--sources`,
`asset-k`; `C2_LEASE_S` 6): ops stands by; the store cut off, ops takes the lease (`standby, no store heard since`)
and the asset's node holds the new run; the store back, it takes the lease again and ops stands by; ops's internet
cut too (`--no-internet` at will via the harness) and the store stopped: `cut off from newer data since`, an order
still taken. 6b: `sim:holders`' cut case passes without the small-box workaround; a planted square with another id
raises the alarm. Browser: the fetcher line, the cut-off line, the node line.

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
- `editions.rs` (found in step 4, ISSUES.md: a group cut off between two revisions stays on the older one; one
  maker's revisions are held as a union too): editions of one version from several makers are held together; a reader takes each sheet from any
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


**Built 2026-11-15.** As designed, and:
- **A standby with no internet** extends no lease: it keeps the lease end it found, so the source reads cut off
  since the store was last heard, and orders are still taken. Found writing `sim:cut`: as first built it took the
  lease and renewed it with nothing fetched, and the source never read cut off.
- **A store back from a cut published its older run over the laptop's newer one**, and every asset would have loaded
  the older again. A weather fetcher finding a newer run from another fetcher now carries on from it.
- **Test meshes and the demo:** a node given `--sources` no longer gets the `data` right (every source, terrain
  included): only a gateway or a terrain store does; operators get `--standby`'s rights. An asset's node never
  fetches: `sim:offline`'s last check, which had one refuse a METAR fetch with no internet, now checks it fetches
  nothing.
- **Checked.** Unit tests: rank before id; the standby rights from tiers; a maker's newest revision kept per version;
  the union and its sheets each once with their maker; the fold; two objects for one square refused and raised, then
  cleared; a run's tile under two objects; copies over a union; 300 node tests pass. `sim:cut`, 4 checks: ops stands
  by and skips terrain; the store cut, ops fetches the new run (rank 1, no store heard since) and ALPHA-1's node holds
  it; the store back fetches, carrying on from ops's run, ops stands by; no store and no internet, the lease ended and
  an order taken. `sim:holders` with the cut at once (no wait for the newest revision): ready, 9 of 9, from the
  operator node. `sim:copies`, `sim:ready`, `sim:weather`, `sim:offline` pass. Browser: `Fetched by ops-k · cut off
  from newer data since 17:55`; ALPHA-1's On board `GFS 14Z · 8 · 12 KB · cut off since 17:55`; the popover's `ops-k
  … internet down · standby: GFS stub`.
- **The audit:** history queries ask a gateway (`mesh.rs` `query_history`), and the TAK and Lattice bridges and the
  history store run on a gateway only: none is needed by a cut group. Weather's fine grid is fetched by whoever holds
  the lease; objects and pieces are asked of ranked holders; terrain is made only by a node with its right.

---

## Step 7: A build per role

**What changes.** `c2-core` (protocol, sync, identity and trust, objects and pieces) is split out of `c2-node`; the
jobs become Cargo features: `edge` (drone: own state, planner, guard, link; no store, no gateways, no source
fetchers, no history), `operator` (with the source fetchers, so any laptop can stand by, step 6, and `--store`),
`store`, `compute`. A build contains only its features.

**What the operator sees.** Nothing new on screen. `c2-node --version` names its role build.

**Checks.** The drone build's binary size and memory measured and written down; the demo's nodes run on their role
builds; every sim passes.

*Designed in full 2026-11-15 before building. Where this and the outline above differ, this holds.*

- **Features, not yet a crate.** `c2-node` gets Cargo features by what a build does: `fetch` (the source fetchers:
  `sources::run` and its adapters, the weather, radar and lightning fetchers, the terrain makers and the GLO-30 store,
  with GRIB, NetCDF, TIFF, PNG, CSV, XML and the HTTP client) and `bridges` (TAK, Lattice, history, with Parquet and
  Arrow). Role features name them: `edge = []`, `operator = ["fetch"]`, `store = ["fetch"]`, `gateway = ["fetch",
  "bridges"]`; the default is `gateway`, so every build so far stays as it is. A drone's build is
  `--no-default-features --features edge`: its own state, the mesh, objects and pieces, holding on board, the planner,
  the guard and the flight controller's link, reading weather and terrain, never fetching them.
- **Splitting `c2-core` out as a crate goes to Later.** The mesh, objects, pieces and sync all hang on `Node`, the
  node's 4,400-line hub; a crate of them means cutting `Node` in two first, a refactor of most of the node for no
  difference in what a build holds. The features give each role only its code now.
- **A flag its build hasn't** (`--sources`, `--terrain-store`, `--history`, `--cot-*`, `--lattice-url` on an edge
  build) is said once in the log and ignored, as a gateway-only flag on an operator is today.
- **`c2-node --version`** names its build: `c2-node 0.1.0 (edge)`, `(gateway)`.
- **The demo** runs its asset nodes on the edge build (`target/edge`), the rest on the default; `testMesh` runs an
  asset node on the edge build when `C2_EDGE_BIN` is set.

**Checks.** Each role build compiles (`cargo build` with each feature set), its unit tests pass; the edge build's
binary size, its dependencies and an asset node's memory in `sim:cut` measured against the gateway build's, written
in the log; `sim:cut`, `sim:copies`, `sim:holders` and `sim:offline` pass with their asset nodes on the edge build.

**Built 2026-11-15, as designed.**
- **Measured** (debug builds, one profile): the edge binary 31.9 MB against the gateway's 47.6 MB; 323 crates against
  378 (the operator's 365). In `sim:cut` an asset's node on the edge build peaked at 48 MB, the full-build laptop and
  store at 34 and 33 MB: a node's memory is the data it holds and the runtime, not its code, so the drone's gain is
  its binary and what it can't run, not its memory.
- **What it took:** the fetching halves of `sources` and `weather` (and the terrain makers, the GLO-30 store and its
  map overview, the store's file check) behind `fetch`; TAK, Lattice and history behind `bridges`, history standing
  in with a module that keeps none (`history_none.rs`); `parse_iso` moved from `cot` to `sources`. PNG stays in every
  build: a node draws its page's terrain map.
- **Found by its checks:** a store back from a cut renewed its record with its older run before hearing the laptop's
  newer one, and records are last-writer-wins: the newer run was lost everywhere. A record with an older run than the
  one held now keeps the newer run's tiles, whoever holds the lease.
- **Checked.** The edge, operator and gateway builds compile; unit tests pass on the edge build (199) and the default
  (294). `sim:cut`, `sim:copies`, `sim:holders`, `sim:offline`, `sim:ready` and `sim:weather` pass with every asset node
  on the edge build. `c2-node --version` reads `0.1.0 (edge)`, `0.1.0 (gateway)`.

---

## Changes earlier work

| Earlier | What it built | What changes | Why |
| ------- | ------------- | ------------ | --- |
| Item 19 step 5 | Readiness shown (On board by tier, `reach_short` problem), never enforced | Step 1 checks it per order and asks the operator to confirm when short (the user, 2026-11-14). The problem stays for the area | Drones decide alone under jamming: an order without its data is unsafe (DATA_STRATEGY.md) |
| Item 14 step 3, `onboard.rs` | Every object over any link, one cap for all | Bulk only over cable (step 3); no size cap (removed 2026-11-14) | A radio can't carry terrain; a cap set before each asset's storage is known only cuts data |
| Item 17 step 2, `Mesh::fetch_object` | Whole objects, 5 s | Pieces, resumable, timed by the link (step 2) | ISSUES.md: a square never arrives over a radio |
| Step 2 of this item, `load_pieces` | Pieces spread round-robin over every holder that answers | Holders ranked: not an asset, direct, not slow; the best share the pieces, the rest only for what they lack (step 4) | An operator node took a third of an asset's link loading from it while the store had the same |
| Item 19 step 4, `onboard::choose` | The newest edition whole over the reach in force; what it doesn't name let go | An edition with a sheet not yet in is never whole; nothing of the source let go until its sheets are in (step 2). The edition a node holds whole stays in force until a newer one is whole, listed by its publisher or not (step 3) | Over a slow link a new revision named no parts while its sheets came, and every square held was let go; on a radio, readiness read 0% of a route held whole, as the store lists only its newest revision |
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
- **`c2-core` as its own crate** (step 7's outline): first cutting `Node` in two, the mesh and objects apart from the
  picture and tasks.
- **Storage per asset:** sized from each asset's real capacity, generous on some, tighter on others; where it binds,
  critical data first. No cap until then (the user, 2026-11-14).

## Sizes (why "regions held", never "everything")

GLO-30's heights alone are 589 GB for the world; with the error map and masks kept (88 MB a tile measured, 26,450
tiles) about 2.3 TB. Even a 500 GB laptop holds regions. The design is always "which regions does this node hold".

## Related

[DATA_STRATEGY.md](DATA_STRATEGY.md) (the strategy this item starts), [CRITICAL_DATA_PLAN.md](../19-critical-data/CRITICAL_DATA_PLAN.md)
(tiers, editions, readiness shown), [TERRAIN_PLAN.md](../17-terrain/TERRAIN_PLAN.md) (the store node),
[ISSUES.md](../../ISSUES.md) (the 5 s object fetch).
