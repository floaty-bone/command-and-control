# Item 20 log: the route planner in its own process

Plan: [PLANNER_PROCESS_PLAN.md](./PLANNER_PROCESS_PLAN.md).

| # | Step | Status | Commit |
| - | ---- | ------ | ------ |
| 1 | Every route search in a planner process the node supervises | ✅ | 5540944 |

**Step 1 done 2026-11-15.** Every route search (`plans::plan_for`: orders, bids, routes asked for, replans; and
`plans::sweep`) runs in a `c2-node planner` process the node starts from its own executable: the same functions, on a
node of its own in memory, given each job what a plan reads (entities with their owners, zones, presets, tasks, the
editions in force) over a pipe, reading terrain, weather and sheets from the node's database read-only. The node kills
it past its deadline and starts it again; a Job Object (Windows) or `RLIMIT_AS` (Linux) holds it to `--planner-mb`
(4096), at a lower priority. `--planner inline` plans in place. New check `npm run sim:planner` (test mesh 7340–7345).
Notes:
- **The planner first planned without terrain:** sheets were read only through the mesh. Fixed; the check now
  compares safe altitudes.
- **`sim:fleet`'s far point fails** with the fuel dev switch off, the same in place: in ISSUES.md.
- The edge build, rebuilt from scratch for a new Tokio feature, was stopped once by Claude Code for low memory; built
  again at one job.

**Fix 2026-11-16: long routes ran the planner out of memory.** Orders past ~1,000 km said "The planner stopped (it ran
out of memory or crashed); restarted": reproduced on the demo stack, a 1,500 km route query took ops-1's planner to
its 4,096 MB limit in 117 s. Measured on the 5,866 km Atlantic replay (jet 700 km north), peak 3,870 MB:
- **Each search kept its own copy of every join's profile** (what it crosses, ~7 KB a join): 470–630 MB a search,
  and the plan's options search side by side. Now one per corridor (`search::Profiles`), shared by every search
  across it; the terrain kept as the raster's own `f32`s (they were `Option<f64>` pairs, 32 bytes a sample), the
  viewshed column empty where no threat has one. 585 → 165 MB, once.
- **The air grid held the whole box round a bent tube**, about three times the points it reads, and every search
  with a horizon copied its tailwind table. Now only the points the tube reads are held (`AirGrid::slot`) and the
  tables are shared: samples 874 → 354 MB, tailwinds 428 → 173 MB.
- **The limit** is half the machine's memory by default (`--planner-mb` still sets it), not a fixed 4 GB.

Checked: the replay's routes are the same, point for point (each route's hash), peak 2,014 MB; `c2-route` 162 pass;
`npm run sim:planner` passes; the 1,500 km query on that check's mesh (new build) answers in 103 s, its planner at
1,798 MB at most.


**Fix 2026-11-16 (2): long routes still ran the planner out of memory, on the terrain.** A Move across the Atlantic
still said "The planner stopped (it ran out of memory or crashed)". The replay that measured the first fix reads no
terrain; the node does. For a route it read every terrain square it holds in a disc round the route (radius three
quarters of the distance) and kept them all decoded for the whole plan. Over 5,000 km that disc holds all of Morocco:
1,872 squares of 0.25°, about 8 GB, above the 8 GB limit on its own. Now:
- **A square is read the first time a height in it is asked for** (`HeldGround::lazy`), and the oldest read are let
  go past an eighth of the machine's memory (2 GB on 16 GB; a quarter of the planner's limit). A square that can't be
  had reads as not held, as before.
- **The terrain raster reads the posts in bands along the route**, 25 km wide (about a square's side), each band's
  rows on every core (`compile/terrain.rs`), so only the squares round one band are held at once. The same raster,
  bit for bit (a test, lazy at three squares' cap against all held).
- `Node::shared()`: the node from a borrow of it, for the squares read after the call that set them up.

Checked: `c2-route` 162 pass, `c2-node` lib 298 pass (the new test among them); a 5,000 km Move given to an asset
node holding 996 squares (4.3 GB decoded) planned its route in 193 s, its planner at 3,573 MB at most (8 GB limit).
Before, the same check's mesh holding 80 squares reached 3.4 GB. Found: the plan ran 193 s on a 120 s budget
(ISSUES.md).
