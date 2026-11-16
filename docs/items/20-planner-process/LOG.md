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

