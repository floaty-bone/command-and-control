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
