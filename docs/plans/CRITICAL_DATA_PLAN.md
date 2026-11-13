# Critical data: editions, trust, obstacles

*Planned 2026-11-14. Roadmap item 19, after item 17 (terrain) and before item 18 (data held in the mesh), which moves
what this item defines.* The user: terrain is critical for path planning and navigation, as obstacles will be and
more data after them; unlike weather it changes rarely; how should it be handled for the most robust system? The
answer agreed (chat of 2026-11-14) is below; this plan designs every step of it.

## The idea in one paragraph

Critical data is not weather. It is **loaded ahead, versioned, signed, verified where it's held, never edited, and
honest about where it is missing**, the way an aircraft's navigation database is: a known edition, loaded before
flight, valid for a window, checked, and the next one preloaded before it takes effect. Each kind of critical data is
a **dataset** with the same envelope (an **edition**); terrain becomes the first, obstacles the second, and every
later one (airspace, ground risk, landing fields) only adds an adapter. The published data is a **base** that is never
changed; what we add (an operator's obstacle, one a drone measured, a temporary crane) is an **overlay** beside it,
merged when the planner asks. **No data is not "clear"**: every dataset says, square by square, whether it was
surveyed, only partly, or not at all, and the planner treats the difference.

## What exists (item 17 and before)

- The terrain store (`node/c2-node/src/weather/store.rs`, `terrain.rs`): GLO-30 kept as published on a store node,
  made into 0.25° squares of its own posts (`TERRAIN_TILE` objects, ~4 MB), listed on the terrain source's entity
  (`Source.terrain`, `TerrainSet.tiles`: square → object id).
- Objects are named by their SHA-256 (`objects.rs`): a copy from any peer checks itself, *given an id from an entity
  already trusted*. Entities are trusted because every mesh message is sealed by its sender's key (`Sealed`,
  `security.proto`); but the seal is dropped once the message is taken, so a node that relays or stores the terrain
  source can't prove later who published it, and any node of the group may publish a terrain source.
- On board (`onboard.rs`): every node pins the squares of its assets' reach and answers `TerrainAt` / `TerrainAlong`.
- The planner (`c2-route/src/compile/terrain.rs`): each cell's highest ground, the highest within
  `terrain_clearance_radius` plus `terrain_clearance`, or ground plus `floor` where higher. Ground not held is NaN; the
  route check says *Terrain not held* (a caution) over it.
- A route already records what it was planned through: `Route.forecast_run`, `model_source`.
- Obstacles: none. Item 13 designed OSM power lines and masts as *picture* layers (DATA_SOURCES_PLAN step 3), not
  built; nothing the planner reads.

## Principles (each step holds to them)

1. **The base is never edited** ([terrain-accuracy-first]): no rounding, smoothing, margins baked in. Uncertainty is
   data beside the values. Margins are the planner's settings, applied when it reads.
2. **Err high, and say so**: where a height is assumed (an obstacle with no height tag), the assumption is high, and
   the operator can see it was assumed.
3. **Every critical value traceable**: which dataset, which edition, which source file, signed by whom.
4. **With the internet cut from every node** nothing here needs it after loading; a node can be loaded from a file.
5. **Quiet**: critical data shows up in the operator's attention only when it is missing, out of date, failed a check
   or disagrees with what a drone measured ([operator-attention]); everything else is one click away.

## Steps

| Step | What ships | Status |
| ---- | ---------- | ------ |
| 1 | Editions: the dataset envelope, signed; terrain as the first; a route says what data it was planned on | ⬜ |
| 2 | Verified where held: signatures checked on arrival, held objects scrubbed, a failure fetched again and said | ⬜ |
| 3 | Obstacles: OpenStreetMap's towers, masts, turbines and the wires between pylons, held on board, in the planner's ground, on the map | ⬜ |
| 4 | Surveyed or not: coverage per square; the planner and the route check treat data that isn't there | ⬜ |
| 5 | Overlays: obstacles the operator marks (some for a time) and ones a drone measures; the base untouched | ⬜ |
| 6 | Editions over time: the next loaded ahead and switched to when whole and effective; age limits | ⬜ |
| 7 | Readiness and carried data: a data check per asset; an edition exported to a file and loaded with no network | ⬜ |

---

## Step 1 — Editions

**What the operator sees.** In the Sources inspector, the Terrain section's first line becomes the edition:
`GLO-30 2023_1 · EGM96 · signed gw-1 · 14/11 09:12`, in the secondary grey; nothing else changes. In an order's
Route section, a new last line `Data  Terrain GLO-30 2023_1 · GFS 06Z` (the forecast run moves onto this line, it
was shown elsewhere before; one line, not two).

**Data.** New in `source.proto`:

```proto
// One edition of a critical dataset: what it is, what it covers, who made it (CRITICAL_DATA_PLAN.md).
message Edition {
  string dataset = 1;          // "terrain", "obstacles"
  string version = 2;          // "GLO-30 2023_1", "OSM 2026-11-14"; what the publisher calls it, then ours
  uint32 revision = 3;         // the same version grown (squares added for a new reach); a higher one replaces
  google.protobuf.Timestamp made_time = 4;
  google.protobuf.Timestamp effective_from = 5;   // unset: as soon as held
  google.protobuf.Timestamp effective_until = 6;  // unset: until replaced
  uint32 stale_after_s = 7;    // older than this past made_time: out of date (step 6); 0 never
  string vertical = 8;         // "EGM96 m" (what heights are measured from)
  string measures = 9;         // "surface (tree tops and roofs)", "structure tops"
  string licence = 10;
  repeated string inputs = 11; // the publisher's files it was made from, with their checksum where published
  repeated Sheet sheets = 12;  // the 5° blocks it covers, each a list object
  string made_by = 13;         // the node that made and signed it
}
// A 5° block's list: every square of the edition in it, as an object of its own (EDITION_SHEET), so a drone fetches
// the few sheets of its reach and not the world's list (a world terrain edition lists 420,000 squares).
message Sheet { double lat0 = 1; double lon0 = 2; string object_id = 3; uint32 squares = 4; }
message SheetList { repeated SheetSquare squares = 1; }
message SheetSquare {
  double lat0 = 1; double lon0 = 2; double size_deg = 3;
  string object_id = 4;        // empty where the square holds nothing (all sea for terrain)
  Coverage coverage = 5;       // step 4
}
// An edition as its maker signed it: the encoded Edition and an Ed25519 signature over exactly those bytes, with
// the maker's certificate, so it can be checked by any node, from any holder, any time later (like SignedCertificate).
message SignedEdition { bytes edition = 1; bytes signature = 2; SignedCertificate certificate = 3; }
```

The chain: the signature covers the edition, which names each sheet by its hash, which names each square by its hash.
One signature vouches for every byte, wherever the bytes came from. `Source` gains `repeated SignedEdition editions`
(the current and, from step 6, the next). `TerrainSet.tiles` stays for the map and the old readers until step 7 and is
filled from the edition.

**Who may sign.** A certificate gains `repeated string rights` (`security.proto`); `c2-node pki` issues `data` when
asked (`--node gw-1:operator:data`). A node accepts an edition only signed by a certificate of its group with `data`,
unexpired, not revoked (choice 1). The demo's gw-1 (the store) gets it; `ensure-node.mjs` re-issues gw-1's certificate
if it lacks the right.

**Store.** When the store makes or adds squares it re-makes the affected sheets, bumps `revision`, signs, publishes.
`version` is GLO-30's release from the tile's file name (`Copernicus_DSM_COG_10_…`) plus the AWS release folder
(2023_1 today), and our conversion's own version (`EGM96 v1`): if we ever change how squares are made, the version
changes. `inputs` lists each raw tile and its S3 ETag (an MD5 for files uploaded in one part; GLO-30 publishes no other
checksum), which the store also checks its raw files against.

**Provenance.** `Route` gains `repeated string data_used`, each "dataset version": filled by the planner from the
editions its `Ground` read. The check loop already re-checks every route against current data, so this is a record
(audit, the agent's answers, step 6's "planned on an older edition"), not a trigger.

**Edge cases.** An edition with a revision lower than held is ignored. Two signers publishing the same dataset: the
one with the later `made_time` wins, the other is said in the Sources inspector (`also from gw-2, older`). A store
with no `data` right publishes nothing and says why on its node entity.

**Verify.** `cargo test` for sign/verify, the chain, the revision rule; `check:terrain` still passes; browser: the
Terrain line and the Route's Data line. **Out of scope:** keys other than the node's own (an offline signing key for a
publisher kept off the mesh; FUTURE).

## Step 2 — Verified where held

**What the operator sees.** Nothing while all is well. When a check fails, a problem on the node's own line, e.g.
`ops-1  Terrain square N31.25 W7.50 failed its check · fetched again` (an info that clears itself once the copy is
good), or for a refused edition, an alert: `Terrain edition from gw-3 refused: not allowed to publish data`.

**Rules.**
- **On arrival**: an edition's signature, certificate and right; a sheet's and a square's hash against the id that
  names it (already done for objects). A square named by no held edition is not used by the planner.
- **Scrubbing**: every node re-reads its pinned objects from its database and re-hashes them, a few MB a second at low
  priority (`C2_SCRUB_MBPS`, default 4: a drone's 1,300 squares, 5 GB, in about 20 minutes), the whole set once a
  day and every object at start before it is used by a planner. The store also scrubs its raw files against `inputs`.
  This catches what transport checks can't: flash going bad on a drone, a disk error, a database touched by hand.
- **A failed object** is dropped and fetched again from any holder (the hash says which copy is right); until then
  the planner treats its squares as not held (the existing *Terrain not held* caution), never as the bad bytes.

**Data.** `HeldSource` gains `verified_time` (the last full scrub) and `failed` (count since start). Problems use the
existing node problem line (`problems.rs`).

**Verify.** A test corrupts a square's bytes in a node's database (`sim:verify`, mesh 7330-7331): the node finds it
within a scrub, says so, fetches it again, the planner never read the corrupt one. A forged edition (signed by a node
without the right, by a revoked node, bytes changed after signing) refused with an alert.

## Step 3 — Obstacles

**Source.** `node/sources/obstacles.toml`, a grid source like terrain, made by the store node: OpenStreetMap by
Overpass, per 1° tile, everything that stands up into the air:

| OSM | Class | Height when not tagged (choice 2) |
| --- | ----- | ----------------------------------- |
| `power=tower` | Pylon | 60 m |
| `power=pole` | Pole | 15 m |
| `power=line`, `minor_line`, `cable` (overhead) | Wire, between its pylons | the higher of its two ends |
| `man_made=mast`, `communications_tower`, `tower` (not a church's bell tower) | Mast / tower | 150 m (mast), 100 m (tower) |
| `man_made=chimney` | Chimney | 100 m |
| `generator:source=wind` / `power=generator` + wind | Wind turbine | 200 m (hub and blade) |
| `aerialway=pylon` and its lines | Cable car | 40 m |
| `man_made=crane` | Crane | 80 m |

Heights from `height`, else `est_height`, else the table, each marked `tagged` or `assumed`. The heights assumed are
high on purpose (a mast's real height runs from 20 m to 300 m+; the table is the high end of what is common, and an
operator's or a national source's height replaces it).

**Made into squares** of the terrain's 0.25°, one `OBSTACLE_TILE` object each (protobuf `ObstacleSquare`: points with
lat, lon, base and top in m EGM96, class, `tagged`/`assumed`, OSM id; spans between two points with their top). The
base is the **highest of GLO-30's four posts round it**, the top is the base plus the height: GLO-30 is a surface model
and may already include part of the structure, so this errs high (principle 2). A wire's top is the higher of its two
pylons' tops along the whole span: sag only lowers a wire, so this errs high too. A weekly edition
(`version = "OSM 2026-11-14"`, `stale_after` 35 days), held on board as terrain is (`onboard = ["asset",
"operator"]`), its squares a few KB (Morocco's power network: ~1,500 lines).

**The planner.** `Ground` gains the obstacles (`c2-route`, a new `obstacles.rs`): the terrain raster's *highest ground
in a cell* becomes the highest of the terrain's posts, the obstacle tops in the cell and the span tops crossing it
(spans drawn into the raster with a line walk at quarter-cell steps, both neighbours marked, as `floor_max_along` errs
high). Everything after that (radius, clearance, floor) is unchanged, so an obstacle gets the terrain's clearance,
as an approach chart's minimum altitudes do. `TerrainAt` / `TerrainAlong` answer the obstacle there besides the
ground (`TerrainSample.obstacle_m`, `obstacle`). A new setting, `obstacles` (on), in the route settings with a sentence
in its explanation, so the effect can be compared ([expose-planner-settings]). The route check's terrain finding
names the obstacle when it is one: `Below Pylon (assumed 60 m) by 12 m`.

**What the operator sees.** Layers menu, Terrain group: `☐ Obstacles · 2,140 · 3 d` (count held, age), off until
ticked. Ticked: each obstacle a hairline vertical stick from its base to its top, quiet grey; wires hairlines between
the tops; nothing below 1:200k. Those the selected route's floor is set by are lit ([map-clutter]): you see why the
route climbs there. Click a stick: the inspector shows `Pylon · 60 m assumed · top 1,912 m · OSM way 123…`.

**Verify.** Unit tests for class heights, base from posts, span rasterising (a wire crossing a cell corner);
`sim:obstacles` (mesh 7332-7333): a route planned at a low floor under a real power line in the Souss climbs over it
by the clearance and not elsewhere; same route with `obstacles` off goes under it. Browser: sticks, wires, the lit ones.

## Step 4 — Surveyed or not

**Coverage per square** (`SheetSquare.coverage`): `SURVEYED` (an authoritative, complete survey: a national
obstacle file, a lidar terrain), `PARTIAL` (OSM: mapped by volunteers, a known minimum, never complete), `NOT_HELD`.
Terrain from GLO-30 is `SURVEYED` everywhere it has a tile, all-sea tiles too (known sea). Obstacles from OSM are
`PARTIAL` everywhere, which is honest: in Morocco nothing better is open.

**The planner.** Two new settings:
- `unsurveyed_obstacles`: what to do below `unsurveyed_agl` over squares not surveyed for obstacles: `note` (the route's
  Data line says `obstacles partial`), `caution` (a finding), `floor` (the floor is at least ground + `unsurveyed_agl`
  there). Choice 3; recommended `caution`, `unsurveyed_agl` 120 m.
- Not held stays as it is (the *Not held* caution), now said for each dataset: `Obstacles not held · 14 km of it`.

**Route check findings** (caution): `Below 120 m where obstacles are partly mapped · 6.2 km from 3 km ahead`. On the
map, the stretch drawn as other cautions are.

**What the operator sees.** The route's Data line: `Terrain GLO-30 2023_1 · Obstacles OSM 14/11 partial`. The Sources
inspector shows each dataset's coverage counts (`1,344 squares · surveyed 0 · partial 1,344`).

**Verify.** `sim:obstacles` gains a low route: caution said with `caution`, floor raised with `floor`, nothing with
`note`; a route over squares never fetched says *Obstacles not held*.

## Step 5 — Overlays

**Marked by the operator.** In the map's right-click menu, beside Mark Landing Site: **Mark Obstacle**. Point (a crane,
a mast) or line (a wire, two clicks), with height above ground, and an optional window `from` / `until` in the
scheduler's dd/mm/yyyy HH:MM fields ([scheduler-ui]) for a temporary one (what a NOTAM says). It is an entity
(`PointOfInterest.obstacle`: height, top, line points, window, `from`: the operator), spread like zones and kept in the
audit trail, drawn as the obstacle layer's sticks but in the primary grey with a small "M" (marked).

**Measured by a drone.** Telemetry gains `ground_range_m` (a downward rangefinder; 0 when none or out of range). The
simulator models one on the quad and helicopter (lidar, 0–200 m) against its truth: GLO-30 plus a truth file of a
few unlisted masts near the demo's routes (`frontend/sim/truth-obstacles.json`), so the data is wrong in a known way.
The asset's node compares: expected height above ground = altitude − (ground with obstacles). Where the measured is
shorter than expected by more than `max(3 × GLO-30's height error there, 15 m)` for 3 samples running, something
stands there that the data hasn't: an **observed obstacle** overlay at that point, top = altitude − range, `from:
measured by ALPHA-1`. Used by every planner at once (choice 4) and shown to the operator as a problem to confirm or
dismiss: `ALPHA-1  Unlisted obstacle near Tiznit · 85 m above ground · Keep · Dismiss`. Kept → an operator obstacle;
dismissed → deleted, and the same spot not raised again for a day. Where the measured is *longer* (the data is higher
than the ground), only recorded (`node/flights/…`, beside the flight log): the data errs high, which is safe.

**Merged when asked.** The planner's `Ground` reads base squares and overlays together; an overlay never changes an
object. The route's Data line counts them: `· 2 marked · 1 measured`.

**Verify.** `sim:overlays` (mesh 7334-7335): an operator obstacle with a window refuses nothing outside its window
and is climbed over inside it; the simulated quad flies past a truth mast and the observed obstacle appears within
10 s, the next plan climbs over it. Browser: the menu, the fields, the problem's Keep/Dismiss.

## Step 6 — Editions over time

**Next edition loaded ahead.** A node holds the current and, when published, the next edition of a dataset, both
pinned for its reach. It switches when the next is effective (`effective_from`) **and** whole for its reach; until
then the Sources inspector says `Obstacles OSM 21/11 · loading 40%`. An edition past `effective_until` with no
successor held, or past `stale_after`: a problem on the node, `Obstacle data 40 days old`, and a caution on routes
planned on it. OSM editions are effective as soon as held (no cycle); the mechanism is built for those that have one
(airspace on the 28-day AIRAC cycle, item 13's OpenAIP) and tested with obstacles by a test-only `effective_from`.

**Routes.** On a switch, every route is re-checked as it already is every 5 s; one planned on an older edition gets
an info in its Route section, `Planned on obstacles OSM 14/11 · re-plan`, not a problem: the check against the new data
is what matters, and it already runs.

**Old editions** are unpinned once no live order's route names them (`data_used`), then age out as other objects.

**Verify.** `sim:editions` (mesh 7336-7337) with a test clock: next edition published with a future `effective_from`,
held but not used until then; switched at the time; a node short of part of it keeps the old one and says so;
staleness said.

## Step 7 — Readiness and carried data

**The data check per asset.** The asset inspector's Held data section gains one line per critical dataset:
`Terrain   GLO-30 2023_1  ✓ verified  100% of reach` / `Obstacles  OSM 14/11  ✓  100%  partial`. An asset whose reach
isn't fully covered by verified, effective data has a problem: `BRAVO-2  Terrain 82% of reach held` (choice 5: a
caution before launch, or Launch refused). This is the start of item 18's readiness (which adds loading for a planned
operation's area ahead).

**Carried on a file.** `c2-node data export --db <node db> --area <s,w,n,e> --out <file>.c2data`: the signed editions,
the sheets and the squares over the area, in one file (a plain archive of objects named by their ids). `c2-node data
import <file> --db <node db>`: every signature and hash checked as if from the network, then held and pinned. For a
drone loaded on the ground with no network, or a mesh cut off before its store was reachable.

**A no-internet switch** (`--no-internet`, which item 18 reuses): the node refuses every outside fetch.

**Verify.** `sim:offline` (mesh 7338-7339): a node with `--no-internet` and no peers imports an export of the
Atlas made by the store, and plans the same route over the Atlas as a networked node does (same hash); a file with one
byte changed is refused whole. Browser: the Held data lines, the problem.

---

## Choices for the user

1. **Who may publish critical data.** Only nodes the CA gives a `data` right (recommended: a compromised drone can't
   forge terrain), or any node of the group (today's rule).
2. **Heights assumed** for obstacles with none tagged: the table in step 3 (recommended: high end of common), or
   lower, typical heights (fewer climbs, less safe).
3. **Below 120 m where obstacles are only partly mapped**: `caution` (recommended), `floor` (raised; safest, routes
   fly higher everywhere in Morocco), or `note`. A setting either way, per order and per preset.
4. **An obstacle a drone measured**: used by every planner at once and confirmed by the operator after (recommended,
   errs safe), or used only once the operator keeps it.
5. **An asset short of data for its reach**: a caution (recommended; the route check already says where), or Launch
   refused.
6. **When**: this item before item 18 and item 16 (recommended: item 18 copies editions, so it should copy the final
   form), or after them.

## Later (FUTURE.md)

Datasets after obstacles, each one adapter on this envelope, in the order they bear on a drone's decisions: airspace
and UAS zones (OpenAIP with its key; national ED-269/ED-318 files), national obstacle files where they exist (FAA
DOF, eTOD) as `SURVEYED`, ground risk (GHSL / WorldPop population, ESA WorldCover land cover) and landing fields
from it, the World Magnetic Model, GNSS availability with terrain masking, link coverage from cell towers, national
lidar terrain where open, buildings with heights (Overture). Also: a second terrain (NASADEM) as a cross-check only,
flagging where GLO-30 disagrees by more than its error; an offline publisher key kept off the mesh; the MCU's own
rangefinder.

## Related

[TERRAIN_PLAN.md](./TERRAIN_PLAN.md), [MESH_DATA_PLAN.md](./MESH_DATA_PLAN.md) (item 18: moving this data round the
mesh, readiness for an operation), [DATA_SOURCES_PLAN.md](./DATA_SOURCES_PLAN.md) (picture layers),
[ROUTE_PLANNING_PLAN.md](./ROUTE_PLANNING_PLAN.md) (the floor, the check).
