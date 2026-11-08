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

## 9. The battery model calibrated

`perf/battery.rs` has capacity against temperature and an RC pair for sag. Fit it from flight logs like the
airframe (the refit's job for the pack): capacity fade with cycles, cold capacity, internal resistance. Sharpens the
rotorcraft's reserves and their reach in the cold.
