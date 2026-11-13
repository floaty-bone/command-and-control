# MINCO: the route refined in continuous space and time

After the A*, a trajectory optimiser starting from its route ([ROUTE_PLANNING_NEXT.md §3 and §5](./ROUTE_PLANNING_NEXT.md#3-a-continuous-refinement-pass)),
built on MINCO (Wang, Zhou, Xu & Gao, *Geometrically Constrained Trajectory Optimization for Multicopters*, IEEE T-RO
38(5), 2022; the GCOPTER planner). Built 2026-11-12 at the user's request ("a complete implementation and integration
of MINCO with the current path planning algo").

## Why MINCO here, given the survey

The survey ([route-planning/README.md](../reference/route-planning/README.md)) filed MINCO under quadrotor planners
that don't transfer to long-range routing. That holds for MINCO as a *planner*: it needs a front end to find the
topology, and its usual safe corridors are local occupancy maps of metres. It is not used that way here. The A*
stays the planner: it finds the corridor and the topology (which side of a zone, which gap, which level) over the
compiled 4D constraints, as before. MINCO is the *back end* the survey's fixed-wing layering calls for
(global search, then local trajectory optimisation, then tracking): a continuous refinement of the A*'s answer in
space and time together. What carries over from GCOPTER is the method, not the multicopter physics: the minimum-
control trajectory class, the O(m) gradient to waypoints and durations, the safe corridor from the front end's path,
and penalties sampled along each piece. The physics is the vehicle's own model and the same cost the search prices.

## What it does (`node/c2-route/src/minco.rs`, `search/refine.rs`)

1. **MINCO** (`minco.rs`): m polynomial pieces of degree 2s−1 through m−1 waypoints with durations T, start and end
   fixed to derivative s−1; the coefficients are the solution of one banded system A(T)c = b(q) (rows ordered so
   no pivoting is needed), so a trajectory costs O(m). Any cost's gradient by coefficient is carried to the waypoints
   and durations by the adjoint (Aᵀλ = ∂J/∂c) in O(m). s = 3 minimises jerk (quintic pieces, the default), s = 4
   snap. Durations through GCOPTER's smooth map (never 0). L-BFGS with a weak-Wolfe line search (Lewis–Overton).
   Tested: the rest-to-rest quintic, continuity to derivative 2s−2, gradients against finite differences (s = 3, 4),
   the time–effort balance's closed form, Rosenbrock.
2. **Priced the same** (`price`, `price_from`): a polyline flown through the wind and the vehicle's model in legs of
   at most 2 km (`perf::leg`; a VTOL's vertical legs in the hover), checked against the compile (`Constraints::leg`),
   summing the search's terms: fuel, the cost index on each minute, hazards, exposure, being seen, level changes (by
   the metre, as the search's band at a time) and turns. The search's route is priced by it too, so both are compared
   on one scale. Tested to agree with the search within 3% on a calm straight line.
3. **The part across the ground only.** What the route climbs or descends on the spot at either end (a VTOL's take-off)
   stays as the search had it, with its time and fuel from the search's own states.
4. **String-pulled.** The route's points joined straight where the straight way is clear (terrain and every hard
   limit; a threat's reach or a costed term only where the route itself is in one) and no steeper than it climbs.
5. **A safe corridor** (GCOPTER's, as boxes): about each straight stretch, how far across and up and down it stays
   clear, probed outwards (doubling from 25 m, then bisected) up to `refine_lateral` and `refine_vertical`. The terrain
   floor, keep-outs (with their soft band) and threats' reaches are penalties of their own, by their distance
   (`Constraints::clearances`), with the margin the search's route itself keeps up to 60 m: a box isn't cut to
   nothing beside a zone the route skirts, and the curve bulges round a zone's corner. A route the search ran along
   its corridor's edge is in the corridor (to a metre).
6. **The cost MINCO minimises**, in seconds of the search's route's own cost: the model's fuel flow at each sample's
   airspeed (through the wind) and energy-height rate (`vs + V·dV/dt / g`: climbing and speeding up both take
   thrust, so a dive bought with a climb isn't free), its gradient by finite differences, with the wind's own gradient;
   the cost index on time; the level-change and turn terms as the search prices them; `refine_smoothness` on the
   jerk; cubic penalties on leaving a box, the floor (+15 m) or the ceiling, airspeed outside its limits (0.5 m/s
   spare), climb or descent past 95% of its limit, a level turn's bank or load factor past 90% of the vehicle's, and
   `refine_accel` along the path or vertically.
7. **Flown as points.** The trajectory sampled every 100 m and thinned (Douglas–Peucker) to within
   `refine_tolerance` across, half that in height and 3 m/s in airspeed; heights held to the ceiling. These points
   are the route: what is flown, checked (`check::walk`), stored and drawn, as before.
8. **Kept only if flyable.** Priced (2): taken where it breaks nothing, is no more exposed and costs no more than
   `refine_accept` (3%) over the search's route. The search's route is priced with its corners turned on the spot,
   which no fixed wing can fly, so the smooth route may cost a little more and still be the one to fly; otherwise tried again (up to three tries) with the boxes shrunk by 0.7 each time and penalties ten
   times heavier, and past that, or out of `refine_budget`, the search's route is kept and says why.

## Where it runs

`search::describe_with` refines every route it describes: the route, each cost-index option, the direct line, the
exposure allowance's, each arrive-at bisection step, the stored routes (Back, Lost link), sweeps and bids. Each with
its own search settings (`describe_with` now takes them, so a ci 0 option is refined at ci 0). The node needs no
change: the route's points come back the same way, and the plan's note says `Refined (MINCO): 0.9% cheaper` where it
was. A refined route's reasons are read as manoeuvres (`why_smooth`): a curve says once, on all its points, why it
turns (`Round R-1`, `For the wind`), a climb says where it is going and, at its top, why.

## Settings (search group, every preset the same)

| Key | Default | Meaning |
| --- | ------- | ------- |
| `refine` | minco | `off` keeps the search's route as it was |
| `refine_order` | jerk | `snap` for a gentler trajectory |
| `refine_smoothness` | 0.01 | The first guess's jerk is worth this share of the route's cost |
| `refine_budget` | 3000 ms | Time a route; past it the search's route is kept |
| `refine_iterations` | 500 | L-BFGS iterations a try |
| `refine_piece` | 5000 m | A piece's length; longer on long routes (160 pieces at most) |
| `refine_lateral` | 3000 m | Farthest across the search's route it may move, where clear |
| `refine_vertical` | 1500 m | Farthest above or below its heights, where clear |
| `refine_tolerance` | 20 m | How closely the points flown follow the trajectory |
| `refine_accept` | 3% | The most the smooth route may cost over the search's |
| `refine_accel` | 2 m/s² | The most speed or climb rate gained or lost a second |

All the agent's to set (`Agent::Free`): they change what is preferred, never what is allowed; the refined route is
held to every limit the search's is.

## Checked

- `c2-route` 153 tests (6 MINCO, 7 refinement, every earlier test with the refinement on by default).
- The dumped demo orders replayed (`npm run bench:route` / `replay`, `C2_REFINE_DEBUG=1` for each try and
  `C2_REFINE_POINTS=1` for both profiles): see the results in [PROGRESS.md](../PROGRESS.md) under item 15.
- Every refined route taken by the node's 4D check (`CHECK taken`) in the replay.

## Fixed after the first try in the demo (2026-11-12)

The user's move-to (dump `ops-1_1794452469054`, 63 km between ZONE-02 and ZONE-03) came back as the A*'s route: the
refinement was dearer and dropped, silently. Causes: the route skirts a zone's soft band and runs along the 40 km
corridor's edge, so its boxes were zero wide (the soft band counted as closed; the edge read 1e-11 m outside), and the
keep-out margin then pushed it into the corridor's wall (box and clearance penalties at 40× the fuel). Now: zone bands
and reaches by distance, the margin the route itself keeps, the edge to a metre, `refine_accept`, and the plan's note
says when it wasn't smoothed. That order: smoothed, 0.8% dearer, its sharpest turn 11° a point on ~2.2 km arcs (the
A*'s: 27° at a point), taken by the 4D check.

## Limits, and what is left

- **Gains are small where the mesh was already good:** 0.3–1.4% on the demo's Atlas orders. The A*'s route is
  optimal on its mesh at the tables' speeds; what MINCO adds is the mesh's corners cut, speed set along the route
  (slower in turns, faster into wind), and a flyable, smooth path. Where the search's route is better on the common
  scale (its level steps priced by the band), it is kept, and says so.
- **More points** than the search's route (tens on a 40 km route, where the search's had about 15): curves need
  them. Hover points are drawn only for the selected order.
- **The time-dependence of the wind** is read at each sample's time but not differentiated through earlier pieces'
  durations; the final pricing is exact.
- **Bids refine too** (FLEET_PLAN step 1). A bid's budget (`bid_budget_s`) bounds the search; the refinement adds up
  to `refine_budget` on top. Set `refine = off` in a bid's settings if bids should stay quicker.
- Not done: a refinement across levels the search didn't consider (the box keeps within `refine_vertical`), and
  gradients of the exposure and hazard terms (the boxes keep the route out of what it was out of).
