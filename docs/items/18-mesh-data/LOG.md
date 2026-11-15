# Item 18 — Data held in the mesh: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Every asset holds what it decides with before it needs it, and data moves round the mesh without starving the link,
with no centre. Plan: [MESH_DATA_PLAN.md](MESH_DATA_PLAN.md); strategy: [DATA_STRATEGY.md](DATA_STRATEGY.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Ready for the order: critical data along the route, the operator confirms when short | ✅ | 23508e2 |
| 2 | Transfers in pieces | ✅ | 9ec65ce |
| 3 | Links by class, and the load over a wire | ✅ | 8ac7543 |
| 4 | Holdings announced, the nearest holder asked | ✅ | 756306a |
| 5 | Two copies of critical data | ✅ | 0ee749a |
| 6 | No centre: a cut group keeps going | ✅ | 52f93ea |
| 7 | A build per role | ✅ | 52f93ea |

*Outlined 2026-11-13, after item 17; to be planned in full before it starts.* The user: the internet can be cut from
every node, and critical data (terrain first) must stay available; the mesh mixes drones, operator laptops and
tablets, and big storage and compute machines, and the dev PC holds only a slice (Morocco) because of its disk. Agreed
design in [MESH_DATA_PLAN.md](MESH_DATA_PLAN.md): data sorted by what happens when the internet is cut
(critical data pre-positioned, perishable data aged, the mesh's own never needing it); every node speaks the same
language (`c2-core`: protocol, sync, identity, objects) but each kind is its own build (edge, operator, store,
compute, by Cargo features; the drone build contains no store or gateways, measured); capabilities and holdings
announced; the nearest holder asked, transfers in pieces; two copies of critical data; readiness per node before an
operation; heavy work offloaded, never required. First step: the core and role builds.

*Planned in full 2026-11-14.* After the data strategy ([DATA_STRATEGY.md](DATA_STRATEGY.md)) and its two safety fixes
(item 17's and item 19's logs), the plan was reordered by risk with the user: 1 ready for the order (the gate),
2 transfers in pieces, 3 links by class and the load over a wire, 4 holdings announced and the nearest holder,
5 two copies of critical data, 6 a build per role. Compute offload and the in-flight updates per route went to Later.

*No centre added 2026-11-14.* The user: the mesh is peer to peer, like a nervous system with no single brain, and a
group of assets and operator nodes cut off from the rest must keep operating normally. Asked first whether operator
laptops should be kept from fetching weather (only stores touching the internet): wise for keys and consistency, but
"only stores" would be a centre, leaving a cut group's weather to age while a laptop has internet. Decided: stores
fetch first; standby laptops, given perishable rights only, fetch when no store is heard; drones never fetch. A store
process on each laptop was weighed and dropped: its key would sit on the same disk, so it protects nothing more.
Two gaps found in what is built: the lease goes to the lowest node id (a laptop could take weather from a store), and
terrain's `revision` is one maker's counter (two stores in a split would both make "r8"). New step 6 (leases by
rank, standbys, editions named by their upstream run and held as a union, the same name with different bytes an
alarm, "cut off since"); role builds become step 7. DATA_STRATEGY.md gains principle 9 and §4.10. Still the user's:
which laptops stand by.
Then decided the same day, on the no-centre principle: **every operator laptop stands by**, not a chosen few. Which
group gets cut off can't be foreseen, and a designated standby is a small centre; the cost (a weather-signing key on
each laptop) stays small with rights per source, perishable only, named makers and the disagreement alarm.
`--no-standby` opts a laptop out.

**Step 1 done 2026-11-14.** An order is checked, on its asset's own node and only against what that node holds,
for every critical source (`critical = true` in its file: terrain) along its route: the squares within 10 km of it
and round its end, held, named by the edition in force, not short for a failed check (`readiness.rs`). Short, it
is refused "Not ready: ALPHA-1 · Terrain heights 4 of 8 squares along the route (50%)", and the browser's notice
offers **Give anyway**, which only a person may use (never an agent, a rule or a team's lead; `--order-gate refuse`
stops it too). A given order says "Data short" on its route check until the data arrives, and its readiness lines
show in the inspector's On board as an *Order* line. The Assets table has a **Data** column (✓, %, !). Found on the
way: the planner flies through ground it doesn't hold (ISSUES.md), so withheld tiles aren't safe yet, which I had
told the user they were. Committed together with the other session's removal of every storage cap (the user's
request): assets hold their whole reach with no MB limit, and `sim:ready` was reworked for it. Details and checks
in the plan's *As built*.

**Step 2 done 2026-11-14.** Objects over 256 KiB travel between nodes in 64 KiB pieces: the asker gets each holder's
manifest (every piece's hash), asks for the pieces four at a time, checks each, and keeps them in a `pieces` table
until the whole is in and matches its id, so a cut transfer resumes (a restart too). Each piece waits as long as the
slower link needs, never the old 5 s. Pieces spend airtime at the lowest priority at both ends, a tenth of a second
at a time, so commands and positions go first. Loading runs beside the on-board pass, and the On board line says it:
`Terrain 44% · 34 KB/s · ~40 min`, the sizes in its title. ISSUES.md's *A terrain square is fetched from a peer
within 5 s* is closed.
Notes, found on a link capped at 64 KB/s in `sim:ready`:
- **A new edition let go every square held.** The store signs a revision each time it adds squares and publishes only
  the newest; with its sheets still on their way it named no parts, counted as whole, went into force, and the pass
  unpinned everything (Held 1 KB). An edition with a sheet not yet in is no longer whole, nothing of its source is let
  go meanwhile, and sheets get 20 s rather than 5. A bug since item 19, hidden while sheets arrived at once.
- **Plans waited 5 s a square.** The planner reads squares on demand one by one; on the slow link each read ran out
  its 5 s (108 s for a 60 km route). A read out of time, or a load still going after 5 s, now makes reads on demand
  use only what is held for 30 s.
- **The check's own mistakes:** the line's 30 s rate still counted the reach loaded uncapped before the cap, so the
  cap is measured from bytes received over 20 s; the busy orders are now the same 3 km order as the idle ones, so
  only the link differs, and the middle of three is compared each way, as one order's time on the asset's node varies
  (3.0 to 10.3 s idle in one run); the cut waits until a megabyte of a square is in, as the first version cut between squares and
  tested no resume.
- **Left for step 4:** the asset's radio also serves the operator node's loads, so it takes in 13 to 74 KB/s of its
  64 KB/s. A holder behind a slower link should be asked only for what faster ones lack (in step 4's design).

**Step 3 done 2026-11-15.** Every link has a class (cable, radio, satcom, cellular) from a `#radio` after its endpoint,
cable when not said; a node is on its best live connection's class, read from Zenoh's open links, so an unplugged
cable drops it to radio. Bulk (an object in pieces) moves only between two nodes on a cable; on the others everything
below commands keeps to a budget (radio 2 KB/s). The link popover shows each node's class; an asset's On board line
says `Terrain 79% · waits for cable`. The design was fleshed out in the plan first (it had been an outline).
Notes, found in `sim:ready`:
- **Commands waited behind data on a radio.** A route check's airtime at 2 KB/s held an order's record for seconds;
  data's airtime is now spent a tenth of a second at a time, commands going between (a cancel crosses in tens of ms).
- **A load didn't stop on going to radio** while its four pieces waited out their airtime at the radio's budget (32 s
  each); a piece now gives up as soon as its node is off a cable, and the load resumes from the pieces held.
- **Readiness read 0% of a route held whole on radio.** The store lists only its newest revision, signing one every
  25 s while it makes squares, and a node on radio reads each one's sheets slowly; the newest went into force before
  its sheets were in. The edition held whole now stays in force until a newer one is whole (item 19's rule, kept even
  when the publisher no longer lists it).
- **The checks' own mistakes:** an order's time to the operator is mostly its asset's node working it through (3 to
  10 s), so the link is timed with a cancel; the bytes crossing after a cut can't prove a resume while the asset
  flies and its reach moves, so the node's own log is read instead (`C2_MESH_LOG_DIR`); a regex escape lost in a
  shell edit.
- **Left in ISSUES.md:** once, a square's kept pieces were gone and it loaded from scratch (cause not found); an order
  reaches the operator only after its node has worked it through.

**Step 4 done 2026-11-15.** Designed in full in the plan first (it was an outline). Each node says what it is on its
node entity: disk free and total under its database, mains or battery, internet up, down or cut (from its own
fetches), and per versioned source the sheets it holds whole; the store announces its own. Clicking a node in the link
popover opens one line: `3.2 GB free of 238 GB · mains · Terrain 17 squares, 1 sheet whole · 64 MB held`. The loader
ranks an object's holders: not an asset's node, direct before via, not slow (rate measured from its pieces), then id;
the best share the pieces and the rest are asked only for what they don't send. A loading line's title names the
holder: `129 of 192 MB loaded from store-h`. New check `npm run sim:holders` (test mesh 7346–7348).
Notes:
- **Every holder was `*` since step 2:** manifests were answered on the asker's wildcard key, so the asker never knew
  who held what and every piece went to whoever answered. Fixed: a holder answers on its own key.
- **A group cut off between two revisions stays on the older one** (ISSUES.md, given to step 6's union): the store
  signs a revision after each round of squares, and cut off mid-way its newest is whole nowhere. The sim's store holds
  a small box so it finishes, and is cut once the laptop holds its newest whole.
- **The checks' own mistakes:** the asset's test cap left on after the cut (260 MB at 0.5 MB/s outran the wait); the
  square in flight at the cut legitimately holds pieces from the store; a regex escape lost in a shell edit, again.
- **Left in ISSUES.md:** a source's wanted counts a square twice while two editions name it.
- Two runs were stopped by Claude Code for low memory while the store made all of Morocco; the small region fixed it.


**Step 5 done 2026-11-15.** Designed in full in the plan first (it was an outline). Each node but an asset's counts,
for each critical source, the nodes heard now that hold a whole copy of what it holds for, of the edition in force
(itself included): from the sheets each announces whole and, new on the wire, a bitmap of the parts held of each sheet
held in part. A critical source's inspector says `Copies  2 · ops-c, store-c`; fewer than `--copies` (default 2) raises
a Caution alert on the source, `Too few copies · Terrain heights: one copy left (ops-c)`, one id whoever raises it, not
while the source's bytes are arriving here; it clears once there are enough. `--store` has any node hold every square of
each critical edition, not only its reach. New check `npm run sim:copies` (test mesh 7349–7351): a laptop started with
`--store` fills from the maker and counts two copies; the maker stopped, one copy and the alert; ALPHA-1's node loads
toward its order from the laptop alone and turns ready (9 of 9 squares); the maker back, the alert clears.
Notes:
- **The check stopped the maker too early.** The maker plans each round of squares when it starts it, so the revision
  in progress when the order is given was planned without it; the check now waits for the laptop to hold the second
  revision after the order, the first planned with it.
- **C: filled to 0 bytes** and nothing could run: every stopped or killed check had left its mesh (terrain databases)
  in the system temp folder since 2026-11-08. The checks now keep them in `target/tmp` on D: (`frontend/sim/scratch.ts`,
  `C2_SCRATCH` overrides), `bench:route` too; the project's local Claude Code settings put its temp and the npm cache on
  D: as well.
- One run was stopped by Claude Code for low memory while the demo stack ran beside it (the maker uses ~1 GB).

**Step 6 done 2026-11-15.** Designed in full in the plan first, in two parts committed together. **6a, standby
fetchers:** a source's lease goes by `(fetch_rank, id)`: a store or gateway 0, an operator laptop 1. A laptop given the
sources folder runs only those its certificate may publish (`c2-node pki --standby <dir>` gives operators the
perishable and event sources' rights, one by one, never terrain's), fetches while no store is heard and yields when one
is back. It extends its lease only once a fetch since taking over has reached the internet, so with none the source
reads cut off. The source's inspector: `Fetched by  ops-2 · standby, no store heard since 14:20`, or `cut off from
newer data since 14:20`; an asset's On board line `cut off since 14:20`; the link popover's node line `fetching: GFS` /
`standby: GFS, ECMWF`. **6b, one version, one union:** a source's record is merged with the one held on receipt (each
maker's newest revision per version); a version's editions read as one union, each square from the first sheet naming
it; within a version the union is in force at once with the held edition's sheets folded in, between versions item
19's rule stands. A square under two objects, or one run's tile from two fetchers under two objects, is a Warning
(`Different data`): the one held first used, the other refused. Copies count a square held in any sheet naming it. New
check `npm run sim:cut` (test mesh 7343–7345); `sim:holders` cuts the store at once.
Notes:
- **Fixed from ISSUES.md:** a group cut off between two terrain revisions stayed on the older (now one union); a
  source's wanted counted a square twice (now each object once).
- **Found by `sim:cut`:** a standby with no internet took the lease and renewed it, so the source never read cut off;
  a store back from a cut published its older run over the laptop's newer one (every asset would load the older
  again), then, carrying on from the newer, never published at all and never took its lease back. All three fixed.
- **Rights narrowed:** the demo and the test meshes gave the `data` right (every source, terrain included) to any node
  with `--sources`; now only to a gateway or a terrain store. An asset's node never fetches: `sim:offline`'s last check
  now checks that.
- **The checks' own mistakes:** `sim:holders`' stage 2 took a revision planned before the order as holding toward it
  (as `sim:copies` had); a lost backslash in a shell edit, again; `testMesh` rebuilt the node with no `-j` limit while
  other checks ran, and Claude Code stopped them for low memory (now `-j 2`).
- **The audit:** see the plan's step 6 Built note.

**Step 7 done 2026-11-15.** Designed in full in the plan first. `c2-node` is built per role by Cargo features: `fetch`
(the source fetchers, the terrain makers, the GLO-30 store) and `bridges` (TAK, Lattice, history), named by role:
`edge` (a drone: neither), `operator`, `store` (fetch), `gateway` (both, the default). A flag its build hasn't is said
once and ignored. `c2-node --version` names the build. The demo's asset nodes run the edge build (`target/edge`);
`C2_EDGE_BIN` does the same in the test meshes. The edge binary is 31.9 MB against the gateway's 47.6 MB, 323 crates
against 378; its memory in a run is no lower (data and runtime dominate). Splitting `c2-core` out as a crate went to
Later: it means first cutting `Node` in two, for no difference in what a build holds.
Notes:
- **Found by the checks on the edge build:** a store back from a cut renewed its older run over the laptop's newer one
  before hearing it, and records are last-writer-wins. A record with an older run than the one held keeps the newer.
- Every mesh-data check passes with the asset nodes on the edge build: `sim:cut`, `sim:copies`, `sim:holders`,
  `sim:offline`, `sim:ready`, `sim:weather`.
