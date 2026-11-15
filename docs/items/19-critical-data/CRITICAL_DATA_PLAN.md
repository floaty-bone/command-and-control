# Critical data: tiers, editions, trust

*Planned 2026-11-14. Roadmap item 19, before items 18 and 16 (the user, 2026-11-14).* The problem, as the user put
it: terrain is critical for path planning and navigation, as obstacles will be and more data after them; unlike
weather it changes rarely; how should data sources be organised for the most robust system? This item answers that
question only: **the tiers data comes in, from static to perishable, and how each tier is fetched, versioned, held,
checked and aged.** Which datasets come next (obstacles first), and what the planner does with them, are later items.

## The idea

Every source belongs to a **tier** by how its data changes, and the tier decides how it is handled. The slow tiers are
handled as an aircraft's navigation database is: a known **edition**, signed by whoever made it, checked wherever it
is held, loaded before it is needed, valid for a window, the next one loaded before it takes effect. The fast tiers are
kept and **aged**: the last copy stays useful, less and less, and says how old it is. Nothing a tier holds is edited:
the published data is kept as published, uncertainty beside it.

## The tiers

| Tier | Changes | Examples, today and later | Fetched | Versioned | With the internet cut |
| ---- | ------- | ------------------------- | ------- | --------- | --------------------- |
| **Static** | Years | Terrain (GLO-30), geoid, coastline, later land cover | Once per region, by a store | Edition (the publisher's release) | Already in the mesh; nothing lost |
| **Cycled** | On a published schedule | Later: airspace, UAS zones, published obstacles (28-day AIRAC) | Ahead of each cycle | Edition with an effective window; next held beside current | Current edition until it expires, then out of date |
| **Updated** | Irregularly, days to weeks | Later: OSM obstacles, power lines | On a period (`every`) | Edition per snapshot | Last edition, its age shown, out of date after `stale_after` |
| **Event** | Minutes, each item with its own window | SIGMET, G-AIRMET, later NOTAMs | Every few minutes | Per item: valid from / to | Items in effect kept to their end, nothing new |
| **Perishable** | Minutes to hours | Forecast grids, METAR, TAF, PIREP, radar, lightning, storm cells | Every few minutes | Per run / observation time | The last kept and aged; old after `max_age` |

The mesh's own data (tracks, orders, routes) never needed the internet and is not a source.

Every source file in `node/sources/` names its tier; today's 21 files are assigned in step 1. The tier sets defaults
(how long before out of date, whether it carries an edition, whether it is held on board) that a file may tighten.

## What exists

- Source files (`node/sources/*.toml`) with `shape` (live, reference, grid), `every`, `onboard`. No notion of tier, of
  an edition, or of when data stops being good.
- The terrain store (item 17): GLO-30 kept as published, squares as objects named by their SHA-256, listed on the
  terrain source's entity.
- Objects check themselves by hash, but only against an id from an entity already trusted; entities are trusted by the
  sender's seal on the wire (`Sealed`), which is dropped once taken, and any node of the group may publish a source.
- `onboard.rs` pins each source's objects for the assets' reach; `HeldData` says what a node holds.
- Weather runs carry their run time; a route records `forecast_run`.

## Steps

| Step | What ships | Status |
| ---- | ---------- | ------ |
| 1 | Tiers: every source names its tier; each tier's rules in one place; the tier and an old age shown | ✅ |
| 2 | Editions: the signed envelope for static, cycled and updated data; terrain first; routes say what they were planned on | ✅ |
| 3 | Verified where held: signatures on arrival, held objects scrubbed, a failure fetched again and said | ✅ |
| 4 | Over time: next editions loaded ahead and switched when effective; events kept to their end; perishable data aged | ✅ |
| 5 | Readiness and carried data: each node's data per tier at a glance; an edition exported to a file and loaded with no network; a no-internet switch | ✅ |

---

## Step 1 — Tiers

**Source files.** A new required key, `tier = "static" | "cycled" | "updated" | "event" | "perishable"`; a file
without one is refused with the reason, as unknown keys are. Optional per file: `stale_after` (updated, cycled),
`max_age` (perishable). Today's files:

| Tier | Files | Defaults |
| ---- | ----- | -------- |
| Static | terrain | edition; never out of date |
| Updated | ourairports (map only: none of our assets uses an airport) | edition; `stale_after` 30 d (fetched every 7 d) |
| Event | sigmet, us-sigmet, g-airmet | items kept until their valid-to |
| Perishable | wx-gfs, wx-ecmwf, wx-hrrr, wx-rtma, wx-dafs, wx-wafs | `max_age` = two runs past due (GFS 12 h, HRRR 3 h) |
| Perishable | metar, taf, pirep | `max_age` 2 h, TAF to its end |
| Perishable | radar-*, tops-mrms, lightning-*, storm-cells | `max_age` 30 min |

No cycled source exists yet; the tier is built so the first one (airspace) is only a file.

*As built (2026-11-14).* "Two runs past due" is measured from the run's time, as every age of a run is shown:
`available_after` + 2 × the gap between runs (GFS 4 h 30 + 12 h = 16 h 30, HRRR 1 h 20 + 2 h = 3 h 20, ECMWF 32 h).
An updated source without `stale_after` gets 4 × `every`. Perishable sources fetched every few minutes default to
30 min; METAR, TAF and PIREP files say `max_age = "2h"`. A file's own value replaces the default.

**One place for the rules.** `node/c2-node/src/sources/tier.rs`: the tier enum, its defaults, and one function per
question every other module asks (`versioned()`, `is_current(fetched, now)`, `age_state()`), so onboard, the store,
the route check and the browser read one answer.

**Proto.** `Source.tier` (enum `SourceTier`), `Source.stale_after_s`, `Source.max_age_s`: the limit as resolved by
the node that publishes the source, so the browser only compares an age with it.

**What the operator sees.** *As built:* there is no list of every source to group (the Layers menu groups them by
subject, which is how the operator picks what to draw, and stays so). The tier shows where a source is looked at:

- The source's inspector gains a **Tier** line, first in its Source section: `Perishable · old after 16 h`,
  `Static · never out of date`, `Updated · out of date after 30 d`, `Event · each item to its end`.
- An age past its tier's limit reads in the warning colour, in the Layers menu's line and the inspector's State line
  (`Old` in place of `Working`). The existing *stale* (two fetches missed) stays as it is.

Nothing else on screen changes.

**Verify.** Unit tests for every tier's defaults and limits; every file in `node/sources` loads; a file without a tier
refused; browser: the Tier line, and an old source's age in the warning colour.

## Step 2 — Editions

For the static, cycled and updated tiers. Event and perishable data keep their per-item and per-run times.

```proto
// One edition of a versioned source (CRITICAL_DATA_PLAN.md step 2).
message Edition {
  string source_id = 1;
  string version = 2;          // the publisher's: "GLO-30 2023_1 · EGM96 v1"
  uint32 revision = 3;         // the same version grown (squares added for a new reach); higher replaces lower
  google.protobuf.Timestamp made_time = 4;
  google.protobuf.Timestamp effective_from = 5;   // unset: as soon as held
  google.protobuf.Timestamp effective_until = 6;  // unset: until replaced
  string vertical = 7;         // what heights are measured from: "EGM96 m", "" when none
  string licence = 8;
  repeated string inputs = 9;  // the publisher's files it was made from, with their checksum where published
  repeated Sheet sheets = 10;  // the 5° blocks it covers; one sheet for a small source
  string made_by = 11;         // the node that made and signed it
}
// A 5° block's list of objects, itself an object (EDITION_SHEET), so a node fetches the sheets of its reach and not
// the world's list (a world terrain edition lists 420,000 squares).
message Sheet { double lat0 = 1; double lon0 = 2; string object_id = 3; uint32 parts = 4; }
message SheetList { repeated SheetPart parts = 1; }
message SheetPart {
  double lat0 = 1; double lon0 = 2; double size_deg = 3;
  string object_id = 4;        // empty where the part is known empty (an all-sea terrain tile)
}
// As its maker signed it: the encoded Edition, an Ed25519 signature over exactly those bytes, and the maker's
// certificate, so any node can check it from any holder at any time (as SignedCertificate is checked).
message SignedEdition { bytes edition = 1; bytes signature = 2; SignedCertificate certificate = 3; }
```

**The chain.** The signature covers the edition, which names each sheet by its hash, which names each part by its
hash: one signature vouches for every byte wherever it came from. `Source` gains `repeated SignedEdition editions`
(current, and from step 4 the next). Known empty (`object_id` empty) and not held (no part listed) are different
things, and the edition says which.

**Who may sign.** A certificate gains `repeated string rights`; `c2-node pki --node gw-1:operator:data` issues the
`data` right. A node accepts an edition only from a certificate of its group with `data`, unexpired, not revoked: a
compromised drone can't forge terrain. The demo's gw-1, which runs the store and the source fetchers, gets it;
`ensure-node.mjs` re-issues its certificate if it lacks the right.

**Terrain first.** The store signs a new revision whenever it adds squares. `version` is GLO-30's release (the AWS
folder, 2023_1) and our conversion's own (`EGM96 v1`: if how squares are made ever changes, the version changes).
`inputs` lists each raw tile with its S3 ETag (the MD5 of a file uploaded in one part; GLO-30 publishes no other
checksum), which the store checks its raw files against. `TerrainSet.tiles` is kept, filled from the edition, until
every reader reads sheets.

**Terrain only, for now.** None of our assets uses an airport (the user, 2026-11-14), so airfields are not decision
data and don't serve as the second example; the envelope is proven on a second shape by the next dataset that is
(obstacles, its own item). Other updated sources keep their snapshots until then.

**Routes.** `Route.data_used`: each source's version the planner read (terrain's edition, the forecast run, which
`forecast_run` already holds). Shown as the order's Route section's last line, `Data  GLO-30 2023_1 ·
GFS 06Z`. A record for audit and the agent, not a trigger: the route check already re-checks against current data.

**What the operator sees.** The Sources inspector's line for a versioned source gains its edition, `GLO-30 2023_1 ·
signed gw-1`; the Route section its Data line.

**Edge cases.** A lower revision is ignored. Two signers of one source: the later `made_time` wins, the other said in
the Sources inspector. A store without the right publishes nothing and says why on its node entity.

**Verify.** Unit tests for signing, the chain, revisions, the right; `check:terrain` passes; `sim:editions`
(mesh 7330-7331): a forged edition (no right, revoked, bytes changed after signing) refused with an alert, a real one
taken; browser: the edition line, the Data line.

*As built (2026-11-14):*

- **Version.** GLO-30's bucket names no release (its files are dated 2022-05; checked against AWS), so the version
  is `GLO-30 · EGM96 v1`, and `inputs` pin the files exactly: `N31_00_W008_00/DEM.tif md5:…`, the MD5 worked out
  once per file and kept beside it (`md5.txt`). It equals the S3 ETag (checked on N31 W008's DEM).
- **Where it is checked.** At the mesh's door (`Mesh::receive`), which holds the CA, the group and the revocations:
  a peer's record whose editions don't all check out is refused whole, the node keeping what it held, and raised as
  a Warning alert on the source (`Edition refused`), cleared when a good one comes. Terrain squares with no edition
  at all are refused the same way, or a drone could publish squares without signing anything.
- **Without the right** the store publishes its source with no squares, refused, saying why on the source (not on
  the node entity: the source's inspector is where the operator looks for its data).
- **Test meshes:** a gateway, or any node given `--sources` or `--terrain-store`, gets the right (`testMesh.ts`,
  `ensure-node.mjs`).
- **`sim:editions` became a Rust test on an in-process mesh** (`c2-node/tests/editions.rs`, ports 17701-17703), as
  `tests/mesh.rs` does: it needs to sign with keys that have and lack the right, which a browser-side sim can't.
  Revoked signers are covered by the unit tests.
- **Routes:** an in-flight re-plan keeps the order's `data_used` (it re-plans on the same held terrain).

*Superseded by item 18 step 6 (2026-11-15): a higher revision no longer replaces a lower one alone; one version's editions, every maker's, are read as one union, and each node keeps each maker's newest revision; see [MESH_DATA_PLAN.md](../18-mesh-data/MESH_DATA_PLAN.md).*

## Step 3 — Verified where held

**On arrival:** an edition's signature, certificate and right; a sheet's and a part's hash against the id that names
it. A part named by no held edition is not used.

**Held:** every node re-hashes its pinned objects of versioned sources, at low priority (`C2_SCRUB_MBPS`, default 4:
a drone's 5 GB of terrain in about 20 minutes), all of them once a day, and each one before its first use after the
node starts. The store also checks its raw files against `inputs`. This catches what the wire can't: a drone's flash
going bad, a disk error, a database edited by hand.

**A failure** is dropped and fetched again from any holder (the hash says which copy is right). Until then its part is
not held, which every reader already handles (*Terrain not held*), never the bad bytes. Said on the node's problem
line, `ops-1  Terrain square N31.25 W7.50 failed its check · fetched again`, cleared when the copy is good.

**Data.** `HeldSource.verified_time` (the last full pass), `HeldSource.failed` (since start).

**Verify.** `sim:verify` (mesh 7332-7333): a square's bytes changed in a node's database are found within a pass,
said, fetched again; the planner never read them.

*As built (2026-11-14):*

- **Only named parts are used.** Every terrain reader (TerrainAt and the ground along a path, the planner's held
  ground, masking, the map's tiles) takes the squares through `editions::named_tiles`: those the edition in force's
  sheets name, the sheets fetched by their hashes and kept decoded. This also closes a gap step 2 left: a node could
  attach a genuine edition to a source listing squares of its own; they are now never read. Sheets are held on board
  before the squares.
- **Said** as a Caution alert on the node (`Held data failed its check`: `ops-1: Terrain square N31.00 W8.00 failed
  its check; fetched again`), cleared once a good copy is held. Problems are per asset; a node's data isn't one.
- **The store's raw files** are checked against the MD5 kept when an edition first named them; one that differs is
  removed, said, and downloaded again by the store. The first pass starts 2 minutes after the node, then every day.
- **`sim:verify` became a Rust test** on two in-process nodes (`tests/verify.rs`, ports 17711-17712), as in step 2.

## Step 4 — Over time

One rule per tier, all in `tier.rs`:

- **Static and updated:** a new edition replaces the current one when the node holds it whole for its reach; until
  then the old one is used and the Sources inspector says `GLO-30 2024_1 · loading 40%`. An updated source
  past `stale_after` with nothing newer is out of date.
- **Cycled:** the next edition is fetched and pinned beside the current one as soon as it is published, switched to at
  `effective_from` if whole, and the current one is out of date past its `effective_until`. Tested with terrain
  given a future `effective_from` by a test-only setting, since no cycled source exists yet.
- **Event:** each item kept until its valid-to, even with no fetch since; dropped after it. An item with no valid-to
  gets the source's `max_age`.
- **Perishable:** the last run or observation kept and used, its age carried everywhere it is shown; past `max_age`
  it is *old*: still shown, with its age, and said once on the node. (What the planner does with old weather, wider
  margins, is under Later in item 18's plan: the planner using uncertainty.)

**Out of date** is a problem on the node that holds it, said once: `asset-1  GFS 14 h old`. Old editions are
let go once no live order's route names them (`data_used`), then age out as other objects.

**Verify.** `sim:editions` gains a test clock: next edition held but unused before its time, switched at it; a node
short of part of it keeps the old and says so; events dropped at their end with the internet cut; perishable data
past its age said.

*As built (2026-11-14):*

- **In force, per node.** Each on-board pass chooses, per versioned source, the newest edition in effect that the
  node holds whole over its reach (`editions::in_force`; the parts within reach all pinned), else the one before;
  the next is pinned beside it. Readers take the squares of the edition in force from its sheets, so an older one
  stays usable while the newer fills in. `HeldSource` carries `edition`, `next_edition`, `next_percent`; the source's
  inspector shows a **Next** line per node loading one (`GLO-30 · EGM96 v2 r1 · loading 40% · asset-2`).
- **The publisher** keeps the edition before beside a new one while the new one isn't in effect yet or is of another
  version (one back, no more). `C2_EDITION_EFFECTIVE_IN_S` delays a new terrain edition's `effective_from`.
- **Events** live to their valid-to with no fetch since (were capped at 3 × `every`, at least 15 min); one with none
  gets the source's `max_age`, which an event file may now set. **Perishable live items** live at least to their
  observation time plus `max_age`.
- **Out of date / old** is said once per node and source as a Caution alert (`asset-1: GFS 0.25° (NOAA) 14 h old`,
  `asset-1: Airfields out of date`), cleared when current. A cycled edition past `effective_until` is out of date.
- **Old editions let go:** a node pins only the in-force and next editions' parts, so a superseded edition's squares
  are unpinned and age out. Not done: keeping them while a live order's route names them. Its route was checked
  against current data on every change anyway, and `data_used` still records which edition it was planned on.
- **The test clock** is a mesh test with a real clock (`tests/editions.rs`: an edition effective 4 s later switches in
  at that time), and unit tests for the rest.

*Superseded in part by item 18 step 2 (2026-11-14): an edition whose sheets aren't all in yet is never whole, and
nothing of a source is let go until its editions' sheets are in. A new revision named no parts while its sheets were
on their way, so over a slow link it went into force and every square held was let go; see
[MESH_DATA_PLAN.md](../18-mesh-data/MESH_DATA_PLAN.md). And by step 3: the edition a node holds whole stays in force
until a newer one is whole there, even once its publisher lists only the newer (a store lists only its newest
revision, and over a radio a node takes minutes to read each one's sheets).*

*Superseded by item 18 steps 2, 3 and 6 (2026-11-15): an edition whose sheets aren't in is never whole; the one held stays in force between versions until a newer is whole, and within a version the union is in force at once; see [MESH_DATA_PLAN.md](../18-mesh-data/MESH_DATA_PLAN.md).*

## Step 5 — Readiness and carried data

**At a glance.** The asset inspector's Held data section: one line per tier that holds anything for its reach,
`Static     Terrain GLO-30 2023_1 ✓ 100%`, `Perishable GFS 06Z 3 h`. A reach not fully
held by verified, current data is a problem on that asset, `BRAVO-2  Terrain 82% of reach held`. This is the start of
item 18's readiness, which adds loading ahead for a planned operation.

**Carried on a file.** `c2-node data export --db <node db> --area <s,w,n,e> --out <file>.c2data`: the signed
editions, sheets and parts over the area in one archive of objects named by their ids. `c2-node data import <file>
--db <node db>`: every signature and hash checked as if from the network, then held and pinned. For a drone loaded on
the ground with no network, or a mesh cut off before its store was reachable.

**No-internet switch.** `--no-internet`: the node refuses every outside fetch, so the cut is tested at will (item 18
reuses it).

**Verify.** `sim:offline` (mesh 7334-7335): a node with `--no-internet` and no peers imports an export of the Atlas
and plans the same route there as a networked node (same hash); a file with one byte changed is refused whole.
Browser: the Held data lines.

*As built (2026-11-14):*

- **At a glance.** The asset inspector's On board section lists its node's sources under their tier, the tier said
  on the first of each (`Static  Terrain 100%  ✓ 1 min`; a versioned source's line: how much of the reach is held,
  and when it was last checked, or how many failed). `HeldSource.tier` carries it.
- **A short reach** is an asset problem, derived by every node from the asset node's own `HeldData`
  (`Data  Terrain heights 82% of reach held`), for versioned sources only (a model run filling in is not one).
- **The file** (`data.rs`): `C2DATA 1`, then length-framed records: sources (`PeerEntity`), then each sheet before its
  parts (`PutObject`), then an end record, so a cut-short file is refused. Import reads it twice: once checking
  everything (editions against the CA in `--pki`, the group and the database's revocations; every object hashed and
  named by an edition), once keeping it in one go. Objects are pinned to their source.
- **`sim:offline`** uses ports 7334-7336 (Zenoh 7690-7692: 7680 is Windows' Delivery Optimization). It checks that the
  offline node reads the same ground as the networked one at 100 points in the Atlas, every one held, and that its own
  METAR source is refused with "No internet". It doesn't plan a route: the demo's aircraft can't be routed in the
  Atlas at all, being above their own ceilings there (an open issue).

---

## Changes earlier work

- **Source files (items 13, 14, 17).** DATA_SOURCES_PLAN, WEATHER_PLAN and TERRAIN_PLAN define the three file
  readers (`SourceFile`, `WeatherFile`, `TerrainFile`); each gains the required `tier` key, so a file written to
  their rules without it is now refused. Every shipped file gains its tier in step 1.
- **Stale (item 13).** DATA_SOURCES_PLAN's *stale* (two fetches missed) stays; the tier's *old* is added beside it,
  not in its place.
- **Who may publish (node core, SECURITY_PLAN).** Any node of the group could publish a source entity; from step 2 an
  edition is taken only from a certificate with the `data` right. The demo's gw-1 is given it.
- **Terrain squares (item 17).** `TerrainSet.tiles` stays and is filled as before; the edition and its sheets are
  added beside it (step 2), and readers take only parts an edition names (step 3).

## Decided

- Item 19 comes before items 18 and 16 (the user, 2026-11-14).
- Only nodes whose certificate carries the `data` right may publish editions (recommended in the chat; the safe
  default, a configuration line to change). *Extended 2026-11-14 (this item's LOG):* every source, not only those
  with editions, and rights per source (`data/<source id>`).

## Later

Obstacles and the other datasets are their own items, each an adapter on these tiers; what the planner does with
them is decided with them. Also later: an offline publisher key kept off the mesh.

## Related

[TERRAIN_PLAN.md](../17-terrain/TERRAIN_PLAN.md), [MESH_DATA_PLAN.md](../18-mesh-data/MESH_DATA_PLAN.md) (item 18: moving this data round the
mesh), [DATA_SOURCES_PLAN.md](../13-data-sources/DATA_SOURCES_PLAN.md) (the source files).

*Superseded by item 18 step 1 (2026-11-14): readiness is checked per order, and an order whose asset is short asks the operator to confirm; see [MESH_DATA_PLAN.md](../18-mesh-data/MESH_DATA_PLAN.md).*
