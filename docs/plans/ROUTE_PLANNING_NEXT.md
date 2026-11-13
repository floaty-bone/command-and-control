# Route planning: what comes after item 15

Recorded 2026-11-08, after a review of the solver as built through step 4.2. These are the improvements past
[ROUTE_PLANNING_PLAN.md](./ROUTE_PLANNING_PLAN.md), ranked by how much each makes real routes better. None is
planned in full yet; each is to be planned before it is built.

Not on this list because it is a given: **calibrating each vehicle from its own flights.** The refit exists (plan
step 2.3); it needs real flights with logged fuel flow or pack current. Until then every route is only as good as the
estimated drag polar and engine map in `node/vehicles/*.toml`, and that error (10–15% of drag is 10–15% of fuel)
is bigger than any of the solver's own.

## Where the solver stands

- **Physics:** a point-mass model (BADA's structure). Each leg is integrated every 10 s: lift from weight and climb
  angle, drag from the polar (`cd0 + k·cl² + stores + wave`) at the air's density, thrust = drag + weight·sin γ,
  fuel flow from the engine map at that thrust, pressure, temperature and Mach, mass falling as fuel burns. Ground
  speed from the full wind triangle.
- **Search:** a time-dependent multi-label A* over a 3D graph: an adaptive quadtree mesh across the ground (1 km
  within 3 km of A, B and every outline, 2 km elsewhere), cruise levels every 300 m, time exact on each label, the
  forecast read where and when each label is. Provably cheapest on the mesh within its budget.
- **Approximations:** the mesh (up to ~16% more fuel on a tight detour round a keep-out, ~0.2% in the open); speed
  taken from the tables per leg, not searched; climbs and descents priced from the tables; steady flight (turns a flat
  `turn_cost`, no acceleration); the forecast taken as truth; refinement only round outlines.

## The ranking

| # | Improvement | Effect | Cost |
|---|---|---|---|
| 1 | Measured wind corrects the forecast | Very large for slow vehicles, moderate for the jet | Medium |
| 2 | In-flight re-planning (plan step 6.1) | Large | Medium, already planned |
| 3 | A continuous refinement pass after the search | Medium; largest on tight routes | High |
| 4 | Robust to the forecast's spread | Medium; mostly safety | Medium |
| 5 | Turns and speed changes in the physics | Small to medium | Medium |
| 6 | Mesh refined where the wind changes | Small to medium; overlaps 3 | Low to medium |
| 7 | Finer weather sources | Medium low down in terrain; small for the jet | Medium |
| 8 | A faster search | Enables 3, 6 and finer defaults | Medium |
| 9 | The battery model calibrated | Small to medium for the rotorcraft | Low to medium |

---

## 1. Measured wind corrects the forecast (preferred next)

**Why it ranks first.** A global model's wind aloft is commonly 2–5 m/s off. The jet cruises near 150 m/s, so that is
about 2% of its ground speed; the quadcopter cruises near 15 m/s, so it is 15–30%, enough to flip which level is best
and to turn a reachable objective into an unreachable one. The search is exact on whatever wind it is given; the
cheapest way to better routes is a better wind.

**The idea.** Every asset in flight is a wind sensor. Wind = ground velocity (GNSS) − air velocity (true airspeed
along the heading). Each asset measures the wind where it is, every node shares what its assets measured, and every
plan reads a field that is the forecast corrected by those measurements.

**What it takes.**
- **The estimate, on the vehicle.** The firmware's estimator already holds ground velocity and attitude. Airspeed:
  the jet from its pitot; the rotorcraft have none, so their wind is estimated from tilt and thrust against the
  rotor model (a known technique for multirotors), less accurate but far better than nothing. Reported with a
  variance, at the controller report's rate, smoothed over ~30 s.
- **On the wire.** A wind sample per asset: position, height, time, east/north (m/s), its variance, and the source
  (pitot or model). Kept on the asset's node and replicated like telemetry.
- **The correction.** Per forecast run, the bias between the forecast and what was measured: a field of corrections
  that decays with distance (tens of km) and time (an hour or two) from each sample and with height (a band or two),
  weighted by each sample's variance. Optimal interpolation is the standard method; a simple inverse-distance
  weighting is the first cut. `Winds` returns forecast + correction, so the search, the reach and the 4D check all
  use it without change.
- **Other sources.** Aircraft reports in the briefing (PIREPs with wind), METAR surface wind for the lowest band, and
  later ADS-B-derived winds (Mode S EHS) where a feed is held.
- **The operator.** The wind layer shows the corrected field with measured samples as small barbs; the route's
  profile strip marks where the plan relied on a correction. A plan made on corrected wind says so.

**Checks.** On the simulator, with a forecast deliberately biased by a known field: the correction recovers the bias
within its variance near the samples and falls back to the forecast away from them; a quadcopter's plan through the
biased wind changes level or is refused where the truth says it should.

**Out of scope here.** Assimilating into the model itself (rerunning a forecast); that is a weather centre's job.

## 2. In-flight re-planning

Already the plan's step 6.1: candidate changes on events (new forecast run, new zone or threat, fuel off its plan,
the measured wind of 1 diverging from the forecast), offered when they save past a threshold, forced when the route
breaks a hard limit. This is what corrects every error the others leave. It gains from 1: a re-plan on measured wind
is the airliner's in-flight optimisation.

## 3. A continuous refinement pass

**Built 2026-11-12 as MINCO** ([MINCO_PLAN.md](./MINCO_PLAN.md)): the search's route refined in space and time by a
minimum-jerk MINCO trajectory in a safe corridor of boxes, priced by the vehicle's model at its energy-height rate,
kept only where it is flyable and cheaper. It also takes in §5's speed changes and turn limits. The design below was
the first sketch (direct collocation); MINCO replaced it.

After the A*, a trajectory optimiser starting from its route: path, height and speed as continuous variables
(direct collocation or multiple shooting, solved as a sparse nonlinear program), the same point-mass physics as the
dynamics, the compiled constraints as inequalities, the same cost. It removes the mesh's error (the corner-cutting
round a keep-out, the 300 m level steps), rides wind boundaries the mesh straddles, and optimises speed along the
route instead of taking it from the tables. The A* stays: it finds the right corridor and topology (which side of
the zone, which gap), and the refinement can't. Its budget is part of the order's 8 s; a refinement that doesn't
converge or breaks a constraint is dropped and the A* route kept. Candidate solvers in Rust: IPOPT through bindings,
or a hand-written sequential quadratic program over the few hundred variables a route has.

## 4. Robust to the forecast's spread

Today the forecast is taken as truth. Plan against the spread: the difference between GFS and ECMWF where both are
held, ensemble members (GEFS, ECMWF ENS) when held (the plan lists ensembles out of scope until held). The plan's
cost becomes the expected cost, or a quantile; the reserve at B is set from the spread rather than a fixed share; a
route good only if the forecast is exactly right loses to one that is good across it. The options list shows each
route's fuel as a range.

## 5. Turns and speed changes in the physics

A banked turn needs lift / cos φ, so its induced drag rises; at the jet's speeds a turn's radius is kilometres and
its cost real. Acceleration and deceleration, and the VTOL's transitions (already in the model as fixed costs), are
flown steady today. Price a join's turn from the bank it needs at its speed, and speed changes from the kinetic
energy they take. Most of this comes for free with 3.

## 6. Mesh refined where the wind changes

Refinement today follows outlines only. Refine also where the wind's gradient across the ground or with height
passes a threshold (jet-stream edges, fronts, shears, inversions) and over steep terrain, laterally and with finer
levels in those bands. Cheap to add to the quadtree's split rule; overlaps 3, which handles it continuously.

## 7. Finer weather sources

GFS and ECMWF are 13–25 km grids: valley winds, lee waves and sea breezes are averaged away. Regional models at
2–3 km (HRRR aloft over the US, ICON-D2 over Europe, AROME over France) for the boxes they cover, held and tiled by
the same pipeline (item 14), preferred over the global grid where both are held. Matters for low flight in terrain
and the rotorcraft; little for the jet at height.

## 8. A faster search

Everything finer costs time inside the same 8 s. Candidates: a tighter heuristic (the backward search over the
actual corridor wind rather than its strongest), dominance on fewer counts where they can't matter, landmarks or
contraction for repeated plans in the same area, more parallelism across levels. Measured by the benchmark already
in step 4.1; the goal is the 250 m fine spacing back within budget and fewer falls to the greedy search.

### Long routes, as built (2026-11-10)

The 5,711 km Atlantic order (dump `ops-1_1794231967118`) took 254 s in the replay to build its corridor and was out
of its 120 s budget before the search began; given 600 s, the search ran its 500 s out without proving a route.
Measured phase by phase, then fixed where the time went, in this order of effect:

| Where | Before | Why | Now |
| ----- | ------ | --- | --- |
| The mesh | 767,167 points × 24 levels | 2 km everywhere, over open sea far from anything | 55,094 points: past `lateral_spacing`, up to `OPEN_SPACING_M` (16 km) where the cell, grown by its own size, is open (`Constraints::open`: no volume's box, terrain floor flat within 100 m or held nowhere, no weather cost); graded 16→8→4→2 km by the same doubling rule |
| The heuristic's state | 11 backward searches, bound 21% under the route | with fuel limits off the vehicle never lightens, yet the bound priced it empty | one, at the start's share (`Model::endless`) |
| The heuristic's 1% | 400,000 expansions, 100 s, to prove the route | the whole 1% `MARGIN` sat between the bound and the route over 5,700 km | cruise levels priced at their own height, every 1 K of the air's temperature range, less 0.1% (`LEVEL_MARGIN`, the measured shortfall between samples at most 0.016%, tested): 4,563 expansions, 0.2 s |
| A join's check | 22 s of the search | 64 samples along a 16 km join with nothing near | a quiet join clear of floor and ceiling answers from its profile's highest floor |
| The terrain raster | 145 s | 400 M samples, one core, mostly where no ground is held | blocks of 32 cells where `Ground::may_hold` says none is held are skipped; the rest on every core: 5 s |
| The air grid | 5.4 s in calm air (122 s on the node through GFS) | 40 M forecast reads and the tailwind bins, one core, the bins re-reading the hours 72 times | every core; the hours gathered once a point; the node reads 3 fields, not 8 (`Winds::wind_and_temp`) |

The Atlantic order now: corridor 5.0 s compile, 0.4 s mesh, 0.7 s air, 1.6 s estimate; the same route as the
exact search's at 600 s (275.0528, proven) in 0.2 s; 11.9 s with its options. The second dump
(`ops-1_1794234024925`) likewise. The benchmark's routes are all the same, with 2–7 times fewer expansions.
Still to do: the terrain raster over held ground (5 s here, 3″ samples over the held disc) and a long route inside a
keep-in (a keep-in makes no join quiet); the 48-hour window fuel limits off give the air grid.

### Long routes adapted to the distance (2026-11-11)

The 901 km order over the Atlas (`ops-1_1794427591477`) took 57 s of search on the node. Replayed through an archived
GFS run (`C2_REPLAY_WX=node/archive/wx npm run bench:route -- --all --only 17944275`) it ran out of its budget unproven,
157 s in all; in calm air the same order searches in 0.5 s. Two causes:

- **Points grow with the square of the distance.** `corridor_width = auto` is a quarter of the distance, so a fixed
  2 km mesh over 900 km is 53,149 points × 23 levels. Over land (terrain everywhere) `Constraints::open` rarely lets
  it coarsen.
- **In wind the bound was loose.** The heuristic's tailwind was the most any hour of the window gives; with fuel
  limits off the window is 48 hours. The bound sat 16% under the route, and the search filled the corridor.

Tried first: a coarse first pass over the corridor, then the set mesh in a tube round its route. Measured, the tube
never won. The 2 km mesh's best route over 900 km costs more than the 8 km mesh's (40.892 against 40.822 kg): short
joins pay turns to follow a line the coarse mesh flies in long ones, and the long joins give more headings. So it was
dropped for the simpler of the two:

| Set-up (901 km, forecast wind) | Points | Search | Plan | Route |
| --- | --- | --- | --- | --- |
| 2 km, as before | 53,149 | not proven in 58 s | 157 s with options | greedy, 44.38 |
| 2 km, with the horizon | 53,149 | 50 s | 83 s | 40.892 |
| 8 km first pass + 2 km tube, horizon | 7,567 + tube | 15 + 20 s | 52 s | 40.822 (the first pass's) |
| **8 km, 1 km near outlines, horizon** | **7,567** | **7–12 s** | **23–29 s** | **40.822** |

As built:

- **Spacing from the distance** (`mesh::auto_lateral`). `lateral_spacing` and `fine_spacing` are auto by default:
  2 km and 500 m on a short route; on a long one `lateral_spacing` is a hundredth of the distance as 2 km × 2ⁿ (4 km
  from 400 km, 8 km from 800 km, 16 km from 1,600 km) and `fine_spacing` an eighth of it, never under 500 m. Set,
  either is as set. Where the auto mesh finds no route (a gap narrower than its points round an outline) the same
  corridor is tried at 2 km and 500 m before a wider one.
- **The horizon** (`plan::horizon`). Every second of a route costs at least the least the vehicle can burn a second
  (`tables::least_per_s`: every share, altitude, temperature and airspeed, level or descending, less a tenth) plus its
  cost index, and no other term is below nothing. So no route cheaper than one found flies past that route's cost
  over that rate, and the heuristic bounds the wind only over the hours to then (`AirGrid::until`, the samples shared).
  Exact: the test `within_the_horizon_the_route_is_the_same_for_less_work` has a gale twelve hours out, past the
  horizon, and the same route for fewer expansions. In wind a quick greedy search (inflation 3, a fifth of the budget)
  finds the first route; each option's cost index takes its horizon from the route found flown at that index
  (`Corridor::horizon_for`). Not the direct line (its own corridor) nor another exposure mode.

The Atlantic dumps: 12,554 points (was 55,094), their routes as cheap or cheaper (274.94 against 275.05; 267.77 the
same). The benchmark (all under 400 km): every route the same. Left: the ci 1.0 option over 900 km (16 s, 155,000
expansions: time priced high magnifies the bound's wind slack, the 5° course bins and the 2 × 2 cells), and the
search's own rate (~10,000 expansions a second in wind).

### The track pass (2026-11-12/13)

The straight corridor is a quarter of the distance and widens only when no route is found, so it can't reach a jet
stream far to one side. [TRACK_PLAN.md](./TRACK_PLAN.md): from 800 km in wind, a greedy search across two fifths of
the distance at a fiftieth of it (64 km on the Atlantic) finds the track; where it strays past half the straight
corridor's half-width, the corridor is a tube along it, half as wide. Over 5,866 km with a 20 m/s jet 700 km north it
rides the jet, 4.8% cheaper; on real GFS (1,107–2,131 km) every route is the same, for 2–3 s. Left: in wind over an
ocean crossing the exact search runs out in any corridor (§8, docs/ISSUES.md), so where the tube is taken the plan
takes 160 s against 20 s.

## 9. The battery model calibrated

`perf/battery.rs` has capacity against temperature and an RC pair for sag. Fit it from flight logs like the
airframe (the refit's job for the pack): capacity fade with cycles, cold capacity, internal resistance. Sharpens the
rotorcraft's reserves and their reach in the cold.
