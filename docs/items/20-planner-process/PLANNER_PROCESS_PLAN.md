# Item 20: The route planner in its own process

*Planned 2026-11-15.* The problem: the route planner (`c2-route`) runs inside the node's process, on its blocking
threads. A panic is caught, but running out of memory, a stack overflow or an abort in a search takes the whole node
down, and on a drone that is the guard, the flight controller's link and the mesh with it. A search also shares the
node's CPU and memory with nothing to limit it.

The answer: every route search runs in a planner process the node starts, supervises and restarts; the node stays up
whatever a search does.

## What crosses, and what doesn't

Every search goes through `plans.rs`: `plan_for` (an order's route with its options and stored routes, a bid's, a
route asked for, and a replan's, which plans the order again) and `sweep`. Those two run in the planner process,
unchanged. The rest stays in the node: the route check's walk (`checks.rs`), the replan's walk of candidates
(`replan.rs`), and the reach and divert table (`diverts.rs`), which the flight guard reads and which must stay up when
the planner is not. A stored route's divert table (`plans::stored`) is planned with the order, so in the planner.

`c2-route` has no serialisation, and its results hold `&'static str`; adding it would touch much of its 20,000 lines.
So the boundary is one level up, in the node's own protobuf: the planner process is the same `c2-node` binary
(`c2-node planner`), running the same functions on a node of its own, in memory, given what a plan reads.

- **In:** a `PlanJob`: the order (`CreateTask`, with whether it is the asset's own order and whether a bid's quick
  route) or a `PlanRoute` or `PlanSweep`; and the state a plan reads: every entity with its owner (`home_here` reads
  owners), the zone documents, the presets, the tasks, and each versioned source's edition in force here
  (`node.in_force`).
- **Read by the planner itself:** terrain squares, weather tiles and edition sheets, from the node's database through
  a second, read-only connection. Hundreds of megabytes per plan are never piped. The vehicle library is loaded at
  its start from the same `--vehicles` folder.
- **Out:** a `PlanDone`: the `Route` or `Sweep`, an error in words, or nothing to plan. Its log goes to the node's log.

## What the operator sees

Nothing new while it works. When the planner process dies or overruns, the order's route says why: `The planner
stopped (it ran out of memory or crashed); restarted`, or `The planner took over 2 min 30 s; stopped and restarted`,
and the order is handled as any order with no route found. The node carries on: positions, orders, the guard and the
mesh never stop.

## Node

- **`planner.rs`**: starts `c2-node planner --db <its database> --vehicles <its folder> --node-id <its id>` from its
  own executable, one job at a time (plans already queue behind one worker), length-prefixed protobuf over the
  child's stdin and stdout, its stderr into the node's log.
- **Supervised.** A job's deadline is its search budget (`budget`, 120 s by default) plus a minute for gathering and
  stored routes; past it the process is killed and the job answered as above. A dead process is started again at the
  next job; a node that can't start it at all plans in its own process and says so once in its log.
- **Limited.** Its memory, by `--planner-mb` (default 4096; 0 none): a Job Object on Windows, `RLIMIT_AS` on Linux;
  past it the search fails, the node lives. Its priority below the node's.
- **`--planner inline`** keeps planning in the node's own process (the default `process`): for a machine where a
  second process isn't wanted, and to compare the two.
- **The planner's node**: in memory, its state restored from the job (entities set with their owners, zones, presets,
  tasks, editions in force), its objects read through the read-only connection after its own (sheets and squares it
  decoded stay cached between jobs). It has no mesh, so it never asks a peer: an object the node doesn't hold, the
  planner doesn't either.

## Edge cases

- The node's database changes while the planner reads it: SQLite's WAL gives every reader a consistent view.
- A square the node loads mid-plan: the planner reads what was committed when it asked, as the node itself would.
- Two caches of decoded terrain, the node's and the planner's: memory counted against `--planner-mb`.

## Out of scope

The route check's walk and the reach table out of the node (the guard reads the reach); a planner on another machine.

## Checks

- Unit tests: a job made and read back whole; the deadline worked out from the budget.
- `npm run sim:planner` (new, test mesh 7340–7342): an order planned through the planner process gives the same route
  as `--planner inline` on the same picture; the planner process killed mid-plan, the node answers with the stopped
  line and keeps answering, and the next order is planned by a new planner process; `--planner-mb 64` makes a search
  fail with the node up.
- `sim:route`, `sim:sweep`, `sim:fleet`, `sim:ready`, `sim:copies` pass with the planner in its own process.

**Built 2026-11-15, as designed.**
- **Found by its check:** the planner first planned without terrain. An edition's sheets were read only through the
  mesh, which the planner's node hasn't; with no mesh a sheet is now read from what is held. The check compares each
  point's safe altitude (read from the terrain), not only the route's line, so a planner without terrain fails it.
- A sweep's deadline is its budget for each point it plans; an asset's own order three searches' (its route, Back, Lost
  link).
- **Checked.** Unit tests: a job across the pipe whole; the deadline. `sim:planner`, 4 checks: the same route, cost and
  safe altitudes (782, 658 m) from ops-p's planner process and from ops-i in place (2.4 and 2.2 s); ALPHA-1's order
  planned by its node's planner process, its node on the edge build; ops-p's planner killed mid-plan, "The planner
  stopped (it ran out of memory or crashed); restarted", and the next route from a new one; ops-m's planner held to
  48 MB stopped the same way, ops-m answering on. `sim:route`, `sim:sweep`, `sim:ready` pass; `sim:fleet` fails its
  far point as it does in place, with the fuel dev switch off (ISSUES.md). 296 node unit tests pass.

## Changes earlier work

| Earlier | What it built | What changes | Why |
| ------- | ------------- | ------------ | --- |
| Item 15 (ROUTE_PLANNING_PLAN.md), `plans.rs` | Searches on the node's blocking threads | In the planner process; the same code | A search that runs out of memory took the node down |

## Later

- The route check's walk and the reach table out of the node, once the guard can do without the reach for a moment.
